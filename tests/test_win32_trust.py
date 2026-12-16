"""Windows: who may own and write a file Glidewise runs (the Codex CLI), the
running apps app notes offer, and the Windows app's wording. Real ACLs on this
machine; skipped elsewhere."""

import os
import subprocess
import sys

import pytest

pytestmark = pytest.mark.skipif(sys.platform != "win32", reason="Windows ACLs")


def test_own_files_are_trusted_and_writable_by_others_are_not(tmp_path):
    from freefall._win32 import trusted_path

    f = tmp_path / "codex.cmd"
    f.write_text("@echo off\n")
    assert trusted_path(str(f)) and trusted_path(str(tmp_path))
    subprocess.run(["icacls", str(f), "/grant", "*S-1-1-0:(W)"], check=True, capture_output=True)
    assert not trusted_path(str(f)), "Everyone may write it"
    d = tmp_path / "shared"
    d.mkdir()
    subprocess.run(["icacls", str(d), "/grant", "*S-1-5-32-545:(OI)(CI)(M)"], check=True, capture_output=True)
    assert not trusted_path(str(d)), "Users may modify it"
    assert trusted_path(os.environ.get("SystemRoot", r"C:\Windows") + r"\System32\notepad.exe")
    assert not trusted_path(str(tmp_path / "missing"))


def test_codex_is_found_only_when_trusted(tmp_path, monkeypatch):
    from freefall.providers import chatgpt

    assert chatgpt.ownership_issue() is None
    npm = tmp_path / "npm"
    npm.mkdir()
    (npm / "codex.cmd").write_text("@echo off\n")
    monkeypatch.setenv("APPDATA", str(tmp_path))
    found = chatgpt.find_codex(env={"PATH": ""}, home=tmp_path)
    assert found == str(npm / "codex.cmd")
    subprocess.run(["icacls", str(npm / "codex.cmd"), "/grant", "*S-1-1-0:(W)"], check=True, capture_output=True)
    assert chatgpt.find_codex(env={"PATH": ""}, home=tmp_path) is None


def test_running_apps_are_exe_names():
    from freefall._win32 import running_apps

    for exe, name in running_apps():
        assert exe.lower().endswith(".exe") and not name.lower().endswith(".exe")


def test_the_windows_app_names_its_own_settings(monkeypatch):
    from freefall import app_words
    from freefall.server.dispatch import MissingKey

    monkeypatch.delenv(app_words.PLATFORM_ENV, raising=False)
    assert "Settings > Models" in str(MissingKey("openai", "OPENAI_API_KEY"))
    monkeypatch.setenv(app_words.PLATFORM_ENV, "windows")
    assert "Settings > API keys" in str(MissingKey("openai", "OPENAI_API_KEY"))
    assert app_words.app_name() == "the Glidewise app"
