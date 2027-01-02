"""Just Ask — Multi-Model Pool & Catalog (`~/.config/just-ask/models.json`).

Removes single-provider lock-in completely: users can register as many AI models
as they want across any mix of free cloud, frontier cloud, and local offline
providers (Groq, Gemini, Claude, OpenAI, OpenRouter, DeepSeek, xAI Grok, Mistral,
Together, Fireworks, NVIDIA, Ollama, LM Studio, vLLM, or custom OpenAI-compatible).
"""

from __future__ import annotations

import json
import os
import socket
import uuid
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any

from .config import Config

CONFIG_DIR = (
    Path(os.environ.get("APPDATA", Path.home())) / "just-ask"
    if os.name == "nt"
    else Path.home() / ".config" / "just-ask"
)
POOL_PATH = CONFIG_DIR / "models.json"
ROUTING_STRATEGIES = ("failover", "smart_escalate", "fastest", "round_robin")
MODEL_ROLES = ("all", "fast", "smart", "vision")


@dataclass
class ModelEntry:
    """One AI model in the user's Multi-Model Pool."""

    spec: str  # e.g. "groq:meta-llama/llama-4-scout-17b-16e-instruct"
    name: str = ""
    role: str = "all"  # all | fast | smart | vision
    enabled: bool = True
    base_url: str = ""  # optional custom endpoint override
    api_key_env: str = ""  # optional custom env var name
    id: str = field(default_factory=lambda: uuid.uuid4().hex[:8])

    def display_name(self) -> str:
        return self.name.strip() or self.spec

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, raw: dict[str, Any]) -> ModelEntry:
        role = str(raw.get("role", "all")).lower()
        if role not in MODEL_ROLES:
            role = "all"
        return cls(
            id=str(raw.get("id") or uuid.uuid4().hex[:8]),
            spec=str(raw.get("spec", "")).strip(),
            name=str(raw.get("name", "")).strip(),
            role=role,
            enabled=bool(raw.get("enabled", True)),
            base_url=str(raw.get("base_url", "")).strip(),
            api_key_env=str(raw.get("api_key_env", "")).strip(),
        )


@dataclass
class ModelPool:
    """Ordered collection of user-configured AI models + routing strategy."""

    strategy: str = "failover"
    models: list[ModelEntry] = field(default_factory=list)

    def enabled_models(self) -> list[ModelEntry]:
        return [m for m in self.models if m.enabled and m.spec]

    def add(self, entry: ModelEntry) -> ModelEntry:
        self.models.append(entry)
        return entry

    def remove(self, entry_id: str) -> bool:
        before = len(self.models)
        self.models = [m for m in self.models if m.id != entry_id]
        return len(self.models) < before

    def move(self, entry_id: str, delta: int) -> bool:
        idx = next((i for i, m in enumerate(self.models) if m.id == entry_id), -1)
        if idx < 0:
            return False
        new_idx = max(0, min(len(self.models) - 1, idx + delta))
        if new_idx == idx:
            return False
        item = self.models.pop(idx)
        self.models.insert(new_idx, item)
        return True

    def to_dict(self) -> dict[str, Any]:
        return {
            "strategy": self.strategy if self.strategy in ROUTING_STRATEGIES else "failover",
            "models": [m.to_dict() for m in self.models],
        }

    @classmethod
    def from_dict(cls, raw: dict[str, Any]) -> ModelPool:
        strat = str(raw.get("strategy", "failover")).lower()
        if strat not in ROUTING_STRATEGIES:
            strat = "failover"
        entries = [
            ModelEntry.from_dict(item)
            for item in (raw.get("models") or [])
            if isinstance(item, dict) and str(item.get("spec", "")).strip()
        ]
        return cls(strategy=strat, models=entries)


# Ready-to-add presets spanning free cloud, frontier cloud, and 100% local models
MODEL_CATALOG: list[dict[str, str]] = [
    {
        "name": "Groq — Llama 4 Scout Vision (Free & Ultra-Fast)",
        "spec": "groq:meta-llama/llama-4-scout-17b-16e-instruct",
        "role": "fast",
        "env": "GROQ_API_KEY",
    },
    {
        "name": "Groq — Llama 4 Maverick Vision (Free)",
        "spec": "groq:meta-llama/llama-4-maverick-17b-128e-instruct",
        "role": "all",
        "env": "GROQ_API_KEY",
    },
    {
        "name": "Google Gemini 2.5 Flash (Free Vision)",
        "spec": "gemini:gemini-2.5-flash",
        "role": "fast",
        "env": "GEMINI_API_KEY",
    },
    {
        "name": "Google Gemini 2.5 Pro (Smart Vision)",
        "spec": "gemini:gemini-2.5-pro",
        "role": "smart",
        "env": "GEMINI_API_KEY",
    },
    {
        "name": "Google Gemini Computer Use (Native GUI)",
        "spec": "gemini-computer-use:gemini-2.5-computer-use-preview-10-2025",
        "role": "smart",
        "env": "GEMINI_API_KEY",
    },
    {
        "name": "Anthropic Claude Sonnet (Frontier GUI)",
        "spec": "anthropic:claude-sonnet-4-5",
        "role": "smart",
        "env": "ANTHROPIC_API_KEY",
    },
    {
        "name": "Anthropic Claude Haiku (Fast GUI)",
        "spec": "anthropic:claude-haiku-4-5",
        "role": "fast",
        "env": "ANTHROPIC_API_KEY",
    },
    {
        "name": "OpenRouter — Claude Sonnet / Any Model",
        "spec": "openrouter:anthropic/claude-sonnet-4.5",
        "role": "smart",
        "env": "OPENROUTER_API_KEY",
    },
    {
        "name": "OpenRouter — Gemini 2.5 Flash",
        "spec": "openrouter:google/gemini-2.5-flash",
        "role": "fast",
        "env": "OPENROUTER_API_KEY",
    },
    {
        "name": "OpenAI — GPT-4o / GPT-4o-mini",
        "spec": "openai:gpt-4o-mini",
        "role": "all",
        "env": "OPENAI_API_KEY",
    },
    {
        "name": "DeepSeek Chat",
        "spec": "deepseek:deepseek-chat",
        "role": "all",
        "env": "DEEPSEEK_API_KEY",
    },
    {
        "name": "xAI Grok 2 Vision",
        "spec": "xai:grok-2-vision-1212",
        "role": "smart",
        "env": "XAI_API_KEY",
    },
    {
        "name": "Mistral Pixtral Large (Vision)",
        "spec": "mistral:pixtral-large-latest",
        "role": "smart",
        "env": "MISTRAL_API_KEY",
    },
    {
        "name": "Local Ollama — Qwen2.5-VL 3B (100% Free Offline)",
        "spec": "ollama:qwen2.5vl:3b",
        "role": "all",
        "env": "",
    },
    {
        "name": "Local Ollama — Qwen2.5-VL 7B (100% Free Offline)",
        "spec": "ollama:qwen2.5vl:7b",
        "role": "smart",
        "env": "",
    },
    {
        "name": "Local LM Studio (127.0.0.1:1234)",
        "spec": "lmstudio:local-model",
        "role": "all",
        "env": "",
    },
]


def load_pool(path: Path | None = None) -> ModelPool:
    p = path or POOL_PATH
    if not p.is_file():
        return ModelPool()
    try:
        raw = json.loads(p.read_text(encoding="utf-8"))
        if isinstance(raw, dict):
            return ModelPool.from_dict(raw)
    except (OSError, ValueError):
        pass
    return ModelPool()


def save_pool(pool: ModelPool, path: Path | None = None) -> Path:
    p = path or POOL_PATH
    p.parent.mkdir(parents=True, exist_ok=True)
    try:
        os.chmod(p.parent, 0o700)
    except OSError:
        pass
    p.write_text(json.dumps(pool.to_dict(), indent=2), encoding="utf-8")
    return p


def _port_open(host: str, port: int, timeout: float = 0.12) -> bool:
    try:
        with socket.create_connection((host, port), timeout=timeout):
            return True
    except OSError:
        return False


def discover_available_models(config: Config | None = None) -> list[ModelEntry]:
    """Builds an automatic ordered multi-model failover chain from every configured
    API key plus any running local Ollama/LM Studio server."""
    cfg = config or Config()
    found: list[ModelEntry] = []
    candidates = [
        ("groq", "groq:meta-llama/llama-4-scout-17b-16e-instruct", "Groq Llama 4 Scout (Auto)", "fast"),
        ("gemini", "gemini:gemini-2.5-flash", "Gemini 2.5 Flash (Auto)", "fast"),
        ("anthropic", "anthropic:claude-sonnet-4-5", "Claude Sonnet (Auto)", "smart"),
        ("openrouter", "openrouter:google/gemini-2.5-flash", "OpenRouter Gemini Flash (Auto)", "all"),
        ("openai", "openai:gpt-4o-mini", "OpenAI GPT-4o Mini (Auto)", "all"),
        ("xai", "xai:grok-2-vision-1212", "xAI Grok Vision (Auto)", "smart"),
        ("mistral", "mistral:pixtral-large-latest", "Mistral Pixtral (Auto)", "smart"),
        ("deepseek", "deepseek:deepseek-chat", "DeepSeek (Auto)", "all"),
        ("together", "together:meta-llama/Llama-4-Scout-17B-16E-Instruct", "Together Vision (Auto)", "all"),
        ("fireworks", "fireworks:accounts/fireworks/models/llama4-scout-instruct-basic", "Fireworks Vision (Auto)", "all"),
    ]
    for vendor, spec, label, role in candidates:
        if cfg.api_key(vendor):
            found.append(ModelEntry(spec=spec, name=label, role=role, enabled=True))

    if _port_open("127.0.0.1", 11434):
        found.append(ModelEntry(spec="ollama:qwen2.5vl:3b", name="Local Ollama Qwen2.5-VL (Auto)", role="all", enabled=True))
    if _port_open("127.0.0.1", 1234):
        found.append(ModelEntry(spec="lmstudio:local-model", name="Local LM Studio (Auto)", role="all", enabled=True))
    return found
