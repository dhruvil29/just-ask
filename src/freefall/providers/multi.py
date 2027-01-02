"""Just Ask — Multi-Model Streaming Router & Automatic Failover Provider.

Allows Just Ask to use MULTIPLE AI models simultaneously (any combination of
Groq, Gemini, Claude, OpenAI, OpenRouter, DeepSeek, Grok, Mistral, Ollama,
LM Studio, or custom OpenAI-compatible servers) with:
  - `multi:failover`       : Ordered cascade; auto-fails over on HTTP 429/5xx,
                             timeout, XML error (#3721), or empty reply (#3722)
  - `multi:smart_escalate` : Fast model first for sub-second response; auto-
                             escalates to Smart model on complex/multi-turn steps
  - `multi:fastest`        : Tracks live EMA TTFT (ms) and routes to the fastest
                             healthy model automatically
  - `multi:round_robin`    : Rotates turns across healthy models to multiply free
                             rate limits across providers
  - `multi:auto`           : Uses ~/.config/just-ask/models.json if configured,
                             else auto-discovers every model with a key + Ollama
  - `multi:spec1,spec2,...`: Explicit inline failover list
"""

from __future__ import annotations

import copy
import time
from dataclasses import dataclass
from typing import AsyncIterator, Sequence

from ..config import Config, ConfigError, split_spec
from ..model_pool import (
    ROUTING_STRATEGIES,
    ModelEntry,
    ModelPool,
    discover_available_models,
    load_pool,
)
from . import get_provider
from .base import Frame, Message, Provider, ProviderError, StreamTiming, ToolSpec

COOLDOWN_RATE_LIMIT_S = 30.0
COOLDOWN_ERROR_S = 12.0


@dataclass
class ModelHealth:
    spec: str
    calls: int = 0
    successes: int = 0
    failures: int = 0
    ema_ttft_ms: float | None = None
    last_error: str = ""
    cooldown_until: float = 0.0

    def is_cooling_down(self, now: float | None = None) -> bool:
        return (now if now is not None else time.monotonic()) < self.cooldown_until

    def record_success(self, ttft_ms: float) -> None:
        self.calls += 1
        self.successes += 1
        self.last_error = ""
        self.cooldown_until = 0.0
        if self.ema_ttft_ms is None:
            self.ema_ttft_ms = ttft_ms
        else:
            self.ema_ttft_ms = 0.65 * self.ema_ttft_ms + 0.35 * ttft_ms

    def record_failure(self, err: str, status: int | None = None) -> None:
        self.calls += 1
        self.failures += 1
        self.last_error = err[:180]
        dur = COOLDOWN_RATE_LIMIT_S if status == 429 else COOLDOWN_ERROR_S
        self.cooldown_until = time.monotonic() + dur


class MultiModelProvider:
    """Routes each turn across multiple configured AI models with live health
    tracking, role awareness, and seamless mid-turn failover."""

    supports_images = True
    supports_audio_in = False

    def __init__(
        self,
        entries: Sequence[ModelEntry],
        config: Config,
        *,
        strategy: str = "failover",
        provider_factory=None,
    ):
        self.entries: list[ModelEntry] = [e for e in entries if e.enabled and e.spec]
        if not self.entries:
            raise ConfigError(
                "No AI models configured in Just Ask Multi-Model Pool. "
                "Add at least one model (Groq, Gemini, Claude, OpenRouter, OpenAI, or local Ollama) "
                "in the Just Ask Desktop App -> AI Models tab."
            )
        self.config = config
        self.strategy = strategy if strategy in ROUTING_STRATEGIES else "failover"
        self._factory = provider_factory or self._default_factory
        self._instances: dict[str, Provider] = {}
        self.health: dict[str, ModelHealth] = {e.spec: ModelHealth(spec=e.spec) for e in self.entries}
        self._rr_index = 0
        self.turn_counter = 0
        self.active_model: str = self.entries[0].spec
        self.name = f"multi:{self.strategy}({len(self.entries)})"
        self.timing = StreamTiming()
        self.coordinate_space = "pixels"

    def _default_factory(self, entry: ModelEntry) -> Provider:
        cfg = self.config
        if entry.base_url or entry.api_key_env:
            cfg = copy.deepcopy(self.config)
            vendor, _ = split_spec(entry.spec)
            if vendor == "grok":
                vendor = "xai"
            if entry.base_url:
                cfg.base_urls[vendor] = entry.base_url
            if entry.api_key_env:
                cfg.set_key_env(vendor, entry.api_key_env)
        return get_provider(entry.spec, cfg)

    def _get_instance(self, entry: ModelEntry) -> Provider:
        key = f"{entry.id}:{entry.spec}"
        inst = self._instances.get(key)
        if inst is None:
            inst = self._factory(entry)
            self._instances[key] = inst
        return inst

    def _ordered_candidates(self, messages: list[Message], images: Sequence[Frame]) -> list[ModelEntry]:
        now = time.monotonic()
        healthy = [e for e in self.entries if not self.health[e.spec].is_cooling_down(now)]
        cooling = [e for e in self.entries if self.health[e.spec].is_cooling_down(now)]
        pool = healthy if healthy else list(self.entries)

        if self.strategy == "round_robin" and len(pool) > 1:
            start = self._rr_index % len(pool)
            self._rr_index += 1
            ordered = pool[start:] + pool[:start]
        elif self.strategy == "fastest":
            ordered = sorted(
                pool,
                key=lambda e: (
                    self.health[e.spec].ema_ttft_ms
                    if self.health[e.spec].ema_ttft_ms is not None
                    else float("inf")
                ),
            )
        elif self.strategy == "smart_escalate":
            # Turn 0 / short context -> fast models first; later multi-turn or retries -> smart models first
            needs_smart = self.turn_counter >= 2 or len(messages) >= 5
            if needs_smart:
                ordered = sorted(pool, key=lambda e: 0 if e.role == "smart" else (1 if e.role == "all" else 2))
            else:
                ordered = sorted(pool, key=lambda e: 0 if e.role == "fast" else (1 if e.role == "all" else 2))
        else:
            ordered = list(pool)

        # Keep cooling-down models as last-resort backups if every healthy model fails
        if healthy and cooling:
            ordered.extend(cooling)

        # If screenshots are attached, prefer vision-capable entries first
        if images:
            ordered = sorted(ordered, key=lambda e: 0 if e.role in ("vision", "all", "fast", "smart") else 1)
        return ordered

    def set_cache_key(self, seed: str | None) -> None:
        for inst in self._instances.values():
            fn = getattr(inst, "set_cache_key", None)
            if callable(fn):
                fn(seed)

    def health_summary(self) -> list[dict[str, object]]:
        now = time.monotonic()
        rows = []
        for e in self.entries:
            h = self.health[e.spec]
            rows.append({
                "id": e.id,
                "name": e.display_name(),
                "spec": e.spec,
                "role": e.role,
                "calls": h.calls,
                "successes": h.successes,
                "failures": h.failures,
                "ema_ttft_ms": round(h.ema_ttft_ms, 1) if h.ema_ttft_ms is not None else None,
                "cooling_down": h.is_cooling_down(now),
                "last_error": h.last_error,
            })
        return rows

    async def stream(
        self,
        messages: list[Message],
        *,
        images: Sequence[Frame] = (),
        tools: Sequence[ToolSpec] = (),
        max_tokens: int = 800,
    ) -> AsyncIterator[str]:
        self.timing = StreamTiming()
        candidates = self._ordered_candidates(messages, images)
        self.turn_counter += 1
        errors: list[str] = []

        for entry in candidates:
            health = self.health[entry.spec]
            t0 = time.monotonic()
            emitted_any = False
            try:
                provider = self._get_instance(entry)
                if images and not getattr(provider, "supports_images", True):
                    errors.append(f"{entry.spec}: does not support images")
                    continue

                self.active_model = entry.spec
                self.coordinate_space = getattr(provider, "coordinate_space", "pixels")
                buf_first_ttft: float | None = None

                async for delta in provider.stream(messages, images=images, tools=tools, max_tokens=max_tokens):
                    if delta and delta.strip():
                        if not emitted_any:
                            emitted_any = True
                            buf_first_ttft = (time.monotonic() - t0) * 1000.0
                            self.timing.mark_headers()
                            self.timing.mark_token()
                    yield delta

                if emitted_any:
                    # Propagate child provider's token/cost accounting
                    child_t = getattr(provider, "timing", None)
                    if child_t is not None:
                        self.timing.input_tokens = child_t.input_tokens
                        self.timing.output_tokens = child_t.output_tokens
                        self.timing.cached_tokens = child_t.cached_tokens
                        self.timing.cost_usd = child_t.cost_usd
                        self.timing.truncated = child_t.truncated
                    self.timing.mark_done()
                    health.record_success(buf_first_ttft or ((time.monotonic() - t0) * 1000.0))
                    return

                # Empty reply (fixes Freefall #3722!): fail over cleanly to next model!
                err_msg = "empty reply"
                health.record_failure(err_msg)
                errors.append(f"{entry.spec}: {err_msg}")
            except Exception as exc:
                # If we already streamed tokens to the brain, do not mix two partial replies
                if emitted_any:
                    health.record_failure(str(exc), getattr(exc, "status", None))
                    raise
                status = getattr(exc, "status", None)
                health.record_failure(str(exc), status)
                errors.append(f"{entry.spec}: {exc}")
                continue

        raise ProviderError("All models in Just Ask Multi-Model Pool failed: " + " | ".join(errors))


def create(model: str, config: Config) -> MultiModelProvider:
    """Create a MultiModelProvider from:
      - `multi:auto` (user's models.json if present, else auto-discovered keys + local Ollama)
      - `multi:failover` / `multi:smart_escalate` / `multi:fastest` / `multi:round_robin`
      - `multi:spec1,spec2,...` (explicit comma-separated failover chain)
    """
    spec = (model or "auto").strip()
    if "," in spec:
        entries = [ModelEntry(spec=part.strip()) for part in spec.split(",") if part.strip()]
        return MultiModelProvider(entries, config, strategy="failover")

    pool: ModelPool = load_pool()
    strategy = pool.strategy if spec in ("", "auto") else spec
    if strategy not in ROUTING_STRATEGIES:
        # Single explicit spec wrapped inside multi:
        if ":" in spec:
            return MultiModelProvider([ModelEntry(spec=spec)], config, strategy="failover")
        strategy = "failover"

    entries = pool.enabled_models()
    if not entries:
        entries = discover_available_models(config)
    return MultiModelProvider(entries, config, strategy=strategy)
