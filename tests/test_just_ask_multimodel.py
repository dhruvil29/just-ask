"""Tests for Just Ask v3.0 — Multi-Model Pool, Auto-Failover Router,
XML #3721 Recovery, Multilingual Indic Instant Commands, and Zero Lock-In Defaults."""

from __future__ import annotations

import asyncio
from pathlib import Path

from freefall.commands import Command, parse_line
from freefall.config import Config
from freefall.instant import match as match_instant
from freefall.model_pool import ModelEntry, ModelPool, load_pool, save_pool
from freefall.providers import VENDORS, get_provider, spec_problem
from freefall.providers.base import Message, ProviderError, StreamTiming
from freefall.providers.multi import MultiModelProvider


class _StubProvider:
    supports_images = True
    supports_audio_in = False

    def __init__(self, name: str, reply: str | Exception, delay_s: float = 0.0):
        self.name = name
        self._reply = reply
        self._delay_s = delay_s
        self.timing = StreamTiming()
        self.calls = 0

    async def stream(self, messages, *, images=(), tools=(), max_tokens=800):
        self.calls += 1
        self.timing = StreamTiming()
        if self._delay_s:
            await asyncio.sleep(self._delay_s)
        if isinstance(self._reply, Exception):
            raise self._reply
        if self._reply:
            self.timing.mark_headers()
            self.timing.mark_token()
            yield self._reply
        self.timing.mark_done()


def test_default_config_has_no_single_vendor_lock_in():
    cfg = Config()
    assert cfg.provider == "multi:auto"
    assert cfg.decider == "local"
    for vendor in ("multi", "groq", "gemini", "anthropic", "openai", "openrouter", "deepseek", "xai", "grok", "mistral", "together", "fireworks", "nvidia", "ollama", "lmstudio"):
        assert vendor in VENDORS
        assert spec_problem(f"{vendor}:test-model") is None


def test_model_pool_crud_and_persistence(tmp_path: Path):
    path = tmp_path / "models.json"
    pool = ModelPool(strategy="smart_escalate")
    m1 = pool.add(ModelEntry(spec="groq:meta-llama/llama-4-scout-17b-16e-instruct", name="Groq Fast", role="fast"))
    m2 = pool.add(ModelEntry(spec="anthropic:claude-sonnet-4-5", name="Claude Smart", role="smart"))
    m3 = pool.add(ModelEntry(spec="ollama:qwen2.5vl:3b", name="Local Ollama", role="all"))

    assert pool.move(m3.id, -1)
    assert [m.id for m in pool.models] == [m1.id, m3.id, m2.id]
    save_pool(pool, path)

    reloaded = load_pool(path)
    assert reloaded.strategy == "smart_escalate"
    assert [m.spec for m in reloaded.enabled_models()] == [m1.spec, m3.spec, m2.spec]
    assert reloaded.remove(m3.id)
    assert len(reloaded.enabled_models()) == 2


def test_multi_model_failover_recovers_from_rate_limit_and_empty_reply():
    stubs = {
        "groq:fast": _StubProvider("groq:fast", ProviderError("HTTP 429 rate limited", status=429)),
        "gemini:flash": _StubProvider("gemini:flash", ""),  # empty reply (#3722)
        "ollama:qwen2.5vl:3b": _StubProvider("ollama:qwen2.5vl:3b", 'click 120 240\ndone "ok"'),
    }
    entries = [ModelEntry(spec=k, role="all") for k in stubs]
    router = MultiModelProvider(entries, Config(), strategy="failover", provider_factory=lambda e: stubs[e.spec])

    async def run():
        out = []
        async for d in router.stream([Message("user", "click button")]):
            out.append(d)
        return "".join(out)

    text = asyncio.run(run())
    assert "click 120 240" in text
    assert router.active_model == "ollama:qwen2.5vl:3b"
    assert router.health["groq:fast"].is_cooling_down()
    assert router.health["gemini:flash"].failures == 1
    assert router.health["ollama:qwen2.5vl:3b"].successes == 1


def test_multi_model_smart_escalate_and_round_robin():
    fast = _StubProvider("groq:fast", 'say "fast"')
    smart = _StubProvider("anthropic:smart", 'say "smart"')
    stubs = {"groq:fast": fast, "anthropic:smart": smart}
    entries = [
        ModelEntry(spec="groq:fast", role="fast"),
        ModelEntry(spec="anthropic:smart", role="smart"),
    ]
    router = MultiModelProvider(entries, Config(), strategy="smart_escalate", provider_factory=lambda e: stubs[e.spec])

    async def call(msgs):
        return "".join([d async for d in router.stream(msgs)])

    # Turn 1 -> routes to fast model
    assert "fast" in asyncio.run(call([Message("user", "scroll")]))
    assert router.active_model == "groq:fast"
    # Complex multi-turn conversation -> escalates to smart model
    long_msgs = [Message("user", f"step {i}") for i in range(6)]
    assert "smart" in asyncio.run(call(long_msgs))
    assert router.active_model == "anthropic:smart"

    # Round-robin alternates between models
    rr = MultiModelProvider(entries, Config(), strategy="round_robin", provider_factory=lambda e: stubs[e.spec])
    async def call_rr():
        return "".join([d async for d in rr.stream([Message("user", "hi")])])

    assert "fast" in asyncio.run(call_rr())
    assert "smart" in asyncio.run(call_rr())
    assert "fast" in asyncio.run(call_rr())


def test_xml_tool_call_recovery_fixes_3721():
    parsed = parse_line("<tool_call>click 120 340</tool_call>")
    assert isinstance(parsed, Command)
    assert parsed.verb == "click"
    assert parsed.args["x"] == 120 and parsed.args["y"] == 340

    parsed2 = parse_line('<action>open "Chrome"</action>')
    assert isinstance(parsed2, Command)
    assert parsed2.verb == "open"


def test_multilingual_indic_and_just_ask_instant_commands():
    for phrase in ("नीचे स्क्रॉल करो", "neeche scroll karo", "નીચે સ્ક્રોલ કરો", "ਥੱਲੇ ਸਕ੍ਰੋਲ ਕਰੋ", "hey just ask, scroll down"):
        intent = match_instant(phrase)
        assert intent is not None and intent.kind == "scroll" and intent.dy > 0, f"failed on {phrase}"

    for phrase in ("Chrome kholo", "ક્રોમ ખોલો", "ਕ੍ਰੋਮ ਖੋਲ੍ਹੋ"):
        intent = match_instant(phrase)
        assert intent is not None and intent.kind == "open" and intent.text == "Chrome", f"failed on {phrase}"

    for phrase in ("naya tab kholo", "navo tab khol", "nava tab kholo"):
        intent = match_instant(phrase, app="Chrome", platform="linux")
        assert intent is not None and intent.kind == "press" and intent.keys == ("control", "t")


def test_groq_and_xai_providers_instantiate_cleanly(monkeypatch):
    monkeypatch.setenv("GROQ_API_KEY", "gsk_test_dummy_1234567890")
    monkeypatch.setenv("XAI_API_KEY", "xai_test_dummy_1234567890")
    cfg = Config()
    g = get_provider("groq:meta-llama/llama-4-scout-17b-16e-instruct", cfg)
    assert g.name == "groq:meta-llama/llama-4-scout-17b-16e-instruct"
    assert g.base_url == "https://api.groq.com/openai/v1"
    x = get_provider("grok:grok-2-vision-1212", cfg)
    assert x.name == "xai:grok-2-vision-1212"
    assert x.base_url == "https://api.x.ai/v1"
