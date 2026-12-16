"""How the app that started this brain names itself and its key settings.

The macOS app is Freefall.app with keys under Settings > Models. The Windows
app sets FREEFALL_APP_PLATFORM=windows for the brain it starts: there it is
"the Freefall app", with keys under Settings > API keys and speech models on
this PC. Wording only; nothing else depends on it.
"""

from __future__ import annotations

import os

PLATFORM_ENV = "FREEFALL_APP_PLATFORM"


def windows_app() -> bool:
    return os.environ.get(PLATFORM_ENV, "").strip().lower() == "windows"


def app_name() -> str:
    return "the Freefall app" if windows_app() else "Freefall.app"


def keys_place() -> str:
    return "Settings > API keys" if windows_app() else "Settings > Models"


def this_computer() -> str:
    return "this PC" if windows_app() else "this Mac"
