<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/glidewise-logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/glidewise-logo-light.svg">
    <img src="assets/brand/glidewise-logo-light.svg" alt="Glidewise" width="360">
  </picture>
</h1>

<p align="center"><b>The open-source OpenAI Skydive alternative for Windows.<br>Talk to your PC. It does the clicking.</b></p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/status-early-orange" alt="Status: early">
</p>

Glidewise is a voice and screen agent for Windows. Hold a shortcut, say what you want ("open Notepad and write a shopping list", "reply to the last email in Outlook"), and Glidewise watches the screen and does it with the mouse and keyboard. It works with the model you choose: OpenAI, Anthropic, Google Gemini, OpenRouter, or a model running on your own PC.

Glidewise is built on [Freefall](https://github.com/walidboulanouar/freefall), an open-source voice and screen agent for macOS. Glidewise adds a native Windows app and installer. See [Credits](#credits).

## An OpenAI Skydive alternative for Windows

OpenAI Skydive lets ChatGPT operate your computer by voice, but it runs only in the ChatGPT app for **Mac**. As of December 2026, OpenAI says Windows is coming "soon" and has given no date. Glidewise does the same kind of job on **Windows 10 and 11** today, and it's free and open source.

| | Glidewise | OpenAI Skydive |
|---|---|---|
| Runs on Windows | **Yes**, Windows 10 and 11 | No, Mac only (Windows "soon") |
| Source code | Open source (MIT) | Closed |
| Models | Any: OpenAI, Anthropic Claude, Google Gemini, OpenRouter, or a local model | OpenAI only |
| Price | Free. You pay your model provider for what you use, or nothing with a local model | Needs ChatGPT Pro or Business Premium |
| Works without moving your mouse | Yes, Background mode | Not stated |
| Asks before sending, deleting or paying | Yes, enforced in code on your PC | Not stated |

*Skydive facts are as of 17 December 2026 and may change. OpenAI and Skydive are trademarks of OpenAI. Glidewise isn't affiliated with or endorsed by OpenAI.*

## Install

1. Download `Glidewise-<version>-x64.msi` from the [Releases](../../releases) page.
2. Run it. The installer is **not code-signed yet**, so Windows SmartScreen may warn you: choose **More info > Run anyway**. Check the SHA-256 on the release page first if you want to be sure the file is ours.
3. Glidewise starts in the system tray and walks you through setup: pick a model, paste its key (stored in Windows Credential Manager, never in a file), and try a dry run that only shows where it would click.

No key yet? Pick **Demo** in setup. It's a scripted model that needs no key and no network.

## Use it

| To | Do this |
|---|---|
| Give a task by voice | Hold **Ctrl+Space**, speak, let go |
| Type a task | Click the tray icon and type in the box |
| Stop everything | Press **Esc** twice, or click **Stop** |
| Change model, voice or shortcuts | Tray icon > **Settings** |
| See what it did | Tray icon > **History** |

**Modes.** *Background* (the default) works inside an app while your own pointer stays where it is. *Drive* moves the real mouse and keyboard, for apps that ignore Background input. *Dry run* shows each step without acting.

**It asks first.** Before sending, deleting, paying or typing a password, Glidewise shows a small Allow / Deny card. Point at the card to keep it open while you decide.

**App names by voice.** "Open Claude" works even when speech-to-text hears "open cloud": Glidewise matches what it heard against the apps in your Start menu, on your PC. Loose matches never open uninstallers or reset tools.

## What leaves your computer

While a task runs, Glidewise sends screenshots of your screen (or of one app in Private mode), your voice while you hold the talk shortcut, and the text of the app you're using to **the model provider you chose**, and nowhere else. There is no telemetry. Pick a local model if nothing should leave the PC. Details: [docs/guide.md](docs/guide.md#what-leaves-your-computer).

## Build from source

You need Windows 10 or 11 (x64), [Rust](https://rustup.rs), Python 3.11 or later, and the .NET SDK (for WiX 5).

```powershell
git clone https://github.com/abdul-haadi/glidewise
cd glidewise
python -m venv .venv; .venv\Scripts\pip install -e .   # the brain
cd clients\windows-app; cargo run --release              # the tray app, using the brain from .venv
```

Build the installer (bundles a standalone Python, so users need nothing else):

```powershell
clients\windows\packaging\build-msi.ps1 `
  -PythonUrl "https://github.com/astral-sh/python-build-standalone/releases/download/20261124/cpython-3.13.18%2B20261124-x86_64-pc-windows-msvc-install_only_stripped.tar.gz" `
  -PythonSha256 a455077dd29dd8637b3ab6d745fc0a210d3504a0dd6bd31195ce1e11a81ec9ae
# -> clients\windows\packaging\out\Glidewise-<version>-x64.msi
```

Tests: `pytest` for the brain, and `cargo test` in `clients\` and in `clients\windows-app\`.

## How it's put together

- `src/freefall/` is **the brain** (Python). It plans with the model, checks every step against a safety gate, and runs on `127.0.0.1` only. The package keeps its upstream name, `freefall`, so upstream fixes merge cleanly.
- `clients/windows-app/` is **the Windows app** (Tauri 2): the tray app, popover, settings, voice and overlay.
- `clients/windows/` holds **Windows input, screen capture, UI Automation** and the MSI packaging.
- `clients/core/` and `clients/protocol/` are shared client code.
- `app/` (macOS) and `clients/linux/` come from upstream with the new name. They are kept so the shared tests still cover them, but Glidewise doesn't build or test them yet.

The Windows port's design notes and status are in [WINDOWS-PARITY.md](WINDOWS-PARITY.md). The full command-line and configuration reference is in [docs/guide.md](docs/guide.md).

## Status

Early. Known gaps on Windows:

- The installer isn't code-signed, and update checks aren't set up yet (they need this repo's name and a release signing key).
- In Background mode, shortcuts with Ctrl, Alt or Win don't reach other apps. Glidewise clicks the control instead or asks you to switch to Drive.
- Replies spoken in OpenAI's cloud voice aren't supported yet; spoken replies use the Windows voice.

## Credits

Glidewise is a fork of [Freefall](https://github.com/walidboulanouar/freefall) by Walid Boulanouar and the Freefall contributors, released under the MIT license. Almost all of the brain, the safety design and the protocol are their work. Glidewise is an independent project and isn't affiliated with or endorsed by the Freefall authors. See [NOTICE.md](NOTICE.md).

## License

[MIT](LICENSE), the same as Freefall.
