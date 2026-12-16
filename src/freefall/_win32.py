"""Small Win32 helpers shared by the Windows-only backends.

ctypes only: no new dependency, and nothing here is imported on other platforms
except for the shared tag constant (which is plain data).
"""

from __future__ import annotations

import ctypes
import sys

# Marks our own injected events in dwExtraInfo so the input hook can tell
# agent input from real user input, like Quartz's kCGEventSourceUserData tag.
OUR_TAG = 0x05C7D1FE

_DPI_AWARE = False


def ensure_dpi_aware() -> None:
    """Put the process in per-monitor DPI-aware mode (once).

    Display rects, cursor positions and mouse injection then all share the
    same physical virtual-screen pixel space instead of being virtualized by
    Windows at non-100% scaling.
    """
    global _DPI_AWARE
    if _DPI_AWARE or sys.platform != "win32":
        return
    user32 = ctypes.WinDLL("user32", use_last_error=True)
    # Windows 10 1703+ supports per-monitor awareness v2.
    set_context = getattr(user32, "SetProcessDpiAwarenessContext", None)
    if set_context and set_context(ctypes.c_void_p(-4)):
        _DPI_AWARE = True
        return

    # Earlier builds support v1. If the host already set a DPI mode, Windows
    # rejects changes. Verify that the current mode still gives physical pixels.
    shcore = ctypes.WinDLL("shcore", use_last_error=True)
    per_monitor = 2
    if shcore.SetProcessDpiAwareness(per_monitor) != 0:
        current = ctypes.c_int()
        if shcore.GetProcessDpiAwareness(None, ctypes.byref(current)) != 0 or current.value != per_monitor:
            raise RuntimeError("Per-monitor DPI awareness unavailable. Run Glidewise in a fresh Python process.")
    _DPI_AWARE = True


# ------------------------------------------------------------ running apps


def running_apps() -> list[tuple[str, str]]:
    """(exe file name, exe name without .exe) for each app with a visible,
    on-screen top-level window, each once, this process left out. The second
    is the name the Windows client gives an app (Private mode, app notes)."""
    if sys.platform != "win32":
        return []
    from ctypes import wintypes

    user32 = ctypes.WinDLL("user32", use_last_error=True)
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    enum_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user32.EnumWindows.argtypes = [enum_proc, wintypes.LPARAM]
    user32.IsWindowVisible.argtypes = [wintypes.HWND]
    user32.IsIconic.argtypes = [wintypes.HWND]
    user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel32.QueryFullProcessImageNameW.argtypes = [
        wintypes.HANDLE,
        wintypes.DWORD,
        wintypes.LPWSTR,
        ctypes.POINTER(wintypes.DWORD),
    ]
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    pids: list[int] = []

    def visit(hwnd, _):
        if user32.IsWindowVisible(hwnd) and not user32.IsIconic(hwnd):
            pid = wintypes.DWORD()
            user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            if pid.value and pid.value not in pids:
                pids.append(pid.value)
        return True

    user32.EnumWindows(enum_proc(visit), 0)
    skip = {
        "explorer.exe",
        "applicationframehost.exe",
        "shellexperiencehost.exe",
        "searchhost.exe",
        "startmenuexperiencehost.exe",
        "textinputhost.exe",
        "systemsettings.exe",
    }
    out: list[tuple[str, str]] = []
    seen: set[str] = set()
    me = __import__("os").getpid()
    for pid in pids:
        if pid == me:
            continue
        h = kernel32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not h:
            continue
        try:
            buf = ctypes.create_unicode_buffer(1024)
            size = wintypes.DWORD(len(buf))
            if not kernel32.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(size)):
                continue
        finally:
            kernel32.CloseHandle(h)
        name = buf.value.replace("/", "\\").rsplit("\\", 1)[-1]
        if name.lower() in skip or name.lower() in seen:
            continue
        seen.add(name.lower())
        stem = name[:-4] if name.lower().endswith(".exe") else name
        out.append((name, stem))
    return sorted(out, key=lambda a: a[1].lower())


# ------------------------------------------------------------ file trust

# Who may own or write a file we run: this user, SYSTEM, Administrators,
# TrustedInstaller. Anyone else being able to write it (Everyone, Users,
# Authenticated Users, another account) makes it untrusted.
_TRUSTED_SIDS = {
    "S-1-5-18",  # SYSTEM
    "S-1-5-32-544",  # Administrators
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",  # TrustedInstaller
    "S-1-3-4",  # OWNER RIGHTS: whoever owns it, and the owner is checked first
}
# FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES |
# DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_WRITE | GENERIC_ALL
_WRITE_BITS = 0x2 | 0x4 | 0x10 | 0x100 | 0x10000 | 0x40000 | 0x80000 | 0x40000000 | 0x10000000
_ACCESS_ALLOWED = 0  # ACCESS_ALLOWED_ACE_TYPE
_INHERIT_ONLY = 0x8


def _sid_str(advapi32, sid) -> str | None:
    from ctypes import wintypes

    s = wintypes.LPWSTR()
    if not advapi32.ConvertSidToStringSidW(sid, ctypes.byref(s)):
        return None
    try:
        return s.value
    finally:
        ctypes.windll.kernel32.LocalFree(s)


def current_user_sid() -> str | None:
    if sys.platform != "win32":
        return None
    from ctypes import wintypes

    advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.GetCurrentProcess.restype = wintypes.HANDLE
    advapi32.OpenProcessToken.argtypes = [wintypes.HANDLE, wintypes.DWORD, ctypes.POINTER(wintypes.HANDLE)]
    advapi32.GetTokenInformation.argtypes = [
        wintypes.HANDLE,
        ctypes.c_int,
        ctypes.c_void_p,
        wintypes.DWORD,
        ctypes.POINTER(wintypes.DWORD),
    ]
    advapi32.ConvertSidToStringSidW.argtypes = [ctypes.c_void_p, ctypes.POINTER(wintypes.LPWSTR)]
    token = wintypes.HANDLE()
    if not advapi32.OpenProcessToken(kernel32.GetCurrentProcess(), 0x0008, ctypes.byref(token)):  # TOKEN_QUERY
        return None
    try:
        need = wintypes.DWORD()
        advapi32.GetTokenInformation(token, 1, None, 0, ctypes.byref(need))  # TokenUser
        buf = ctypes.create_string_buffer(need.value)
        if not advapi32.GetTokenInformation(token, 1, buf, need, ctypes.byref(need)):
            return None
        sid = ctypes.c_void_p.from_buffer(buf).value  # TOKEN_USER.User.Sid
        return _sid_str(advapi32, sid)
    finally:
        kernel32.CloseHandle(token)


def trusted_path(path: str) -> bool:
    """True when `path` (a file or folder) is owned by this user, SYSTEM,
    Administrators or TrustedInstaller, and no one else may write, replace or
    re-permission it. Anything unreadable counts as untrusted."""
    if sys.platform != "win32":
        return False
    from ctypes import wintypes

    me = current_user_sid()
    if not me:
        return False
    trusted = _TRUSTED_SIDS | {me}
    advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
    advapi32.GetNamedSecurityInfoW.argtypes = [
        wintypes.LPCWSTR,
        ctypes.c_int,
        wintypes.DWORD,
        ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(ctypes.c_void_p),
    ]
    advapi32.ConvertSidToStringSidW.argtypes = [ctypes.c_void_p, ctypes.POINTER(wintypes.LPWSTR)]
    advapi32.GetAce.argtypes = [ctypes.c_void_p, wintypes.DWORD, ctypes.POINTER(ctypes.c_void_p)]
    owner, dacl, sd = ctypes.c_void_p(), ctypes.c_void_p(), ctypes.c_void_p()
    # SE_FILE_OBJECT = 1; OWNER | DACL security information = 0x1 | 0x4
    if (
        advapi32.GetNamedSecurityInfoW(
            path, 1, 0x5, ctypes.byref(owner), None, ctypes.byref(dacl), None, ctypes.byref(sd)
        )
        != 0
    ):
        return False
    try:
        if _sid_str(advapi32, owner) not in trusted:
            return False
        if not dacl.value:
            return False  # a NULL DACL lets everyone do everything
        # ACL header: AclRevision, Sbz1 (bytes), AclSize, AceCount, Sbz2 (words)
        count = ctypes.c_ushort.from_address(dacl.value + 4).value
        for i in range(count):
            ace = ctypes.c_void_p()
            if not advapi32.GetAce(dacl, i, ctypes.byref(ace)):
                return False
            ace_type = ctypes.c_ubyte.from_address(ace.value).value
            flags = ctypes.c_ubyte.from_address(ace.value + 1).value
            if ace_type != _ACCESS_ALLOWED or flags & _INHERIT_ONLY:
                continue  # deny ACEs only take rights away
            mask = ctypes.c_uint32.from_address(ace.value + 4).value
            if mask & _WRITE_BITS and _sid_str(advapi32, ace.value + 8) not in trusted:
                return False
        return True
    finally:
        ctypes.windll.kernel32.LocalFree(sd)
