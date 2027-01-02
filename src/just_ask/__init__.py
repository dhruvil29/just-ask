"""Just Ask — Multi-Model Voice & Vision Desktop Agent (derived from MIT-licensed Freefall)."""

from freefall import __version__ as _upstream_version
from freefall.model_pool import ModelEntry, ModelPool, load_pool, save_pool

__version__ = "3.0.0"
__all__ = ["__version__", "_upstream_version", "ModelEntry", "ModelPool", "load_pool", "save_pool"]
