<p align="center">
  <img src="docs/banner.svg" alt="ManaTray – your AI quota at a glance, right in the Windows tray" width="100%">
</p>

<p align="center">
  <a href="https://github.com/flAMeDev96/ManaTray/releases"><img alt="Release" src="https://img.shields.io/github/v/release/flAMeDev96/ManaTray?include_prereleases&label=release&color=35d6ee"></a>
  <a href="https://github.com/flAMeDev96/ManaTray/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/flAMeDev96/ManaTray/ci.yml?branch=main&label=CI"></a>
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4">
  <img alt="Built with Tauri and Rust" src="https://img.shields.io/badge/built%20with-Tauri%20%2B%20Rust-b7410e">
  <a href="LICENSE"><img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-6e57d2"></a>
</p>

<p align="center">
  <b>How much is left of your Claude, ChatGPT, Gemini … quota – and when does it reset?</b><br>
  ManaTray answers that with one glance at the tray. <i>Deutsch weiter unten.</i>
</p>

<p align="center">
  <img src="docs/screenshots/panel-tour.gif" alt="ManaTray panel: dark, taskbar color, light and settings" width="320">
</p>

## Features

- 🧪 **Tray icon** – a pie chart of the card at the top of your list: green, yellow below 20 %, red below 10 %, gray if unknown.
- 📊 **Panel** – one card per provider: bars, remaining percent, reset countdown, last update. Reorder by drag and drop.
- 📌 **Flyout or widget** – opens at the tray like a Windows flyout. Drag it by its title bar anywhere – even onto another monitor – and it stays open there and comes back to the same spot on the next start.
- 🎨 **Looks like Windows 11** – takes the color of your taskbar (or forced light/dark), translucent acrylic background, your accent color for highlights.
- 🌍 **German and English**, following Windows or chosen in the settings.
- 🔑 **One-click sign-in** – starts the provider's official CLI login, or opens the page where you create the key (GitHub and Hugging Face pre-filled).
- 🔒 **Read-only** – only queries usage information. No prompts, no telemetry, keys stay in the Windows Credential Manager.

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/panel-dark-de.png" width="230" alt="Dark"><br><sub>Dark (German)</sub></td>
    <td align="center"><img src="docs/screenshots/panel-taskbar-de.png" width="230" alt="Taskbar color"><br><sub>Taskbar color</sub></td>
    <td align="center"><img src="docs/screenshots/panel-light-en.png" width="230" alt="Light"><br><sub>Light (English)</sub></td>
  </tr>
</table>

<sub>Screenshots show sample data.</sub>

> ManaTray is an unofficial open-source project and is not affiliated with Anthropic, Google, OpenAI, GitHub, Hugging Face or any other provider shown. Names and trademarks belong to their owners. Several of the interfaces used are unofficial and may change or stop working at any time.

## Supported providers

<p align="center">
  <img src="docs/providers.svg" alt="Claude, ChatGPT, Antigravity, Hugging Face, Copilot, Magnific, z.ai, MiniMax, Kimi Code, Mistral, ElevenLabs, DeepL" width="100%">
</p>

| Provider | What is shown | Sign-in | Status |
|---|---|---|---|
| Google Antigravity (AI Pro) | 5-hour and weekly windows per model group | `agy` CLI (1.1.11 or newer; *Sign in* needs 1.5.28) | tested |
| Claude (Pro/Max) | 5 hours, week (and Opus/Sonnet weeks) | Claude Code login; optional fallback: claude.ai `sessionKey` cookie | tested |
| ChatGPT (Plus/Pro, also several workspaces) | 5 hours, week (as reported) | Codex CLI login (`codex login`) | tested |
| Hugging Face | ZeroGPU daily quota | fine-grained token with billing read access | tested |
| Magnific | credits (no reset date) | API key | experimental |
| GitHub Copilot (personally paid plans) | monthly AI credits or premium requests | fine-grained token with "Plan: read" | experimental |
| z.ai GLM Coding Plan (personal) | 5 hours, week, MCP tools | API key | experimental |
| MiniMax M Plan (international) | 5 hours, week | M Plan key | experimental |
| Kimi Code | 5 hours, week, month | Kimi Code API key | experimental |
| Mistral (Vibe / API budget) | budget windows | API key | experimental |
| ElevenLabs | credits per period | API key | experimental |
| DeepL API (Free/Pro) | characters per period | API key | experimental |

*Experimental* means: built from the provider's documentation (or, for Kimi Code, the vendor's own open-source CLI) and tested with sample responses, but not yet with a real account. Feedback is welcome – but **never post API keys, tokens or login files in issues.**

## Installation

1. Download `ManaTray_<version>_x64-setup.exe` from the [Releases](https://github.com/flAMeDev96/ManaTray/releases) page.
2. Run it. ManaTray installs per user, no administrator rights needed.
   The installer is not code-signed, so Windows SmartScreen may warn you: *More info → Run anyway*. The SHA-256 checksum is listed with each release.
3. ManaTray starts in the tray. Left-click the icon for the panel; the slider button opens the settings. Right-click for the menu (refresh, open configuration, start with Windows, quit).

Alternatively, once the package is available in the Windows package manager (no browser download warning):

```powershell
winget install flAMeDev96.ManaTray
```

Requirements: Windows 10 or 11 with WebView2 (preinstalled on current Windows).

## Setup

Open **Settings → Sign-ins**.

- **Claude, ChatGPT, Antigravity:** ManaTray uses the sign-in of the official CLI (Claude Code, Codex CLI, `agy`). If you are not signed in, the *Sign in* button in the provider's row (or in its error message) starts the CLI's own login in a console window and your browser opens.
  Claude Code's access token is short-lived (a few hours) and is renewed by Claude Code whenever you use it. ManaTray never renews it itself, so after a longer break you may need to click *Sign in again*.
- **All other providers:** click the provider's row, then *Open key page* (GitHub and Hugging Face: *Create token (pre-filled)*), create a key there and paste it into the field. Keys are stored in the Windows Credential Manager, never in a file.

### Flyout and widget

By default the panel opens at the tray and closes when you click elsewhere. **Drag it by its title bar** to turn it into a widget: it stays open where you put it – also on another monitor – and reappears there after a restart. The **pin** button switches back and forth. If the monitor is gone later (e.g. laptop without dock), the panel opens at the tray again. The position is stored in `%APPDATA%\ManaTray\panel.json`.

### Configuration

`%APPDATA%\ManaTray\config.toml` (tray menu → *Open configuration*). Changes apply after a restart; the language can also be switched in the panel.

```toml
language = "auto"        # "auto", "de" or "en"
refresh_minutes = 5      # 1 … 1440

[providers.claude]
enabled = false          # turns a provider off

[providers.copilot]
plan = "pro"             # "free", "pro", "pro+", "max", "pro-legacy", "pro+-legacy"
# monthly_limit = 1500   # overrides the plan's allowance; without plan/limit there is no bar

[providers.zai]
# region = "china"       # BigModel instead of z.ai

[providers.kimi]
# region = "global"      # api.kimi.ai instead of api.kimi.com

# Several ChatGPT accounts/workspaces, one card each:
[[providers.chatgpt.accounts]]
name = "Personal"

[[providers.chatgpt.accounts]]
name = "Work"
codex_home = 'C:\Users\NAME\.codex-work'   # a second Codex login
# workspace_id = "…"                       # see: manatray --list-chatgpt-workspaces
```

### Command line

The installer does not add ManaTray to `PATH`; call it as `%LOCALAPPDATA%\ManaTray\manatray.exe`.

```
manatray --once                      prints all values once and exits (exit code 1 on errors)
manatray --list-chatgpt-workspaces   lists the workspaces of your configured Codex logins
manatray --show                      starts with the panel open (it stays open on focus loss)
manatray --version / --help
```

## Privacy and security

- Login files of other tools (`~/.claude` or `CLAUDE_CONFIG_DIR`, `~/.codex` or `CODEX_HOME`) are only **read**, never changed. The *Sign in* buttons start the official CLIs, which write their own login files.
- Keys you enter are stored in the **Windows Credential Manager** and are only sent to the provider they belong to, over HTTPS, without following redirects.
- ManaTray only sends **read requests** to the providers' usage, account and subscription endpoints it needs for the display. It sends no prompts, collects no telemetry and talks to no other servers. Whether a usage query is free of charge is documented by most providers; for ElevenLabs it is not explicitly documented.
- Uninstalling keeps some data. To remove everything:
  - turn off *Start with Windows* in the tray menu **before** uninstalling (otherwise remove the `ManaTray` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`),
  - delete `%APPDATA%\ManaTray` (configuration, panel position) and `%LOCALAPPDATA%\io.github.flamedev96.manatray` (panel data),
  - in *Credential Manager → Windows Credentials → Generic Credentials* remove the entries ending in `.ManaTray`.

**Note on Claude:** ManaTray reads the existing Claude Code login (or a `sessionKey` you paste yourself) to query your usage. Anthropic's terms restrict how third-party software may use claude.ai logins. ManaTray never offers its own Claude login and never sends requests to Claude models, but please decide for yourself whether you want to use this provider.

## Code signing policy

Release installers are going to be signed via SignPath. See the [Code signing policy](CODE_SIGNING.md) for what is signed, the team roles and the privacy policy. Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org) (application pending).

## Building from source

Requirements: Rust 1.85 or newer (edition 2024), the Microsoft C++ Build Tools with the Windows SDK, WebView2, and the Tauri CLI:

```powershell
cargo install tauri-cli --version "^2" --locked
cargo run -- --show                  # development build with the panel open
.\tools\build-release.ps1            # installer in target\release\bundle\nsis
```

`build-release.ps1` removes local file paths (which contain your Windows user name) from the built program and stops if any remain.

Checks: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. GitHub Actions runs them on every push and builds the installer for version tags (`v*`) as a draft release.

The README images are generated: `tools/readme/make-readme-images.ps1` (screenshots of the real panel with sample data), `tools/readme/make-tour-gif.py` (animation, needs Pillow), `tools/readme/make-svgs.ps1` (banner and provider overview). Installer images: `tools/make-installer-images.ps1`.

## Credits

- Built with [Tauri](https://tauri.app/) and Rust.
- Several usage endpoints were first documented by [CodexBar](https://github.com/steipete/CodexBar) (MIT); no code was copied.
- Illustrations generated with Google Gemini; developed with the help of AI coding assistants.

## License

GPL-3.0-or-later, see [LICENSE](LICENSE).

---

## Deutsch

ManaTray zeigt im Windows-Infobereich, wie viel Kontingent deiner KI-Abos noch übrig ist: Restprozent und Countdown bis zum Reset je Fenster (5 Stunden, Woche, Monat …), soweit der Anbieter sie meldet. Das Tray-Icon ist ein Kreisdiagramm der obersten Karte, das Panel zeigt alle Anbieter. Oberfläche auf Deutsch oder Englisch, Optik passend zu Windows 11 (Farbe der Taskleiste, Akzentfarbe, durchscheinender Hintergrund).

**Flyout oder Widget:** Das Panel öffnet sich am Tray. Zieht man es an der Titelzeile woanders hin – auch auf einen anderen Bildschirm –, bleibt es dort offen und erscheint beim nächsten Start wieder an derselben Stelle. Die Stecknadel schaltet zurück.

**Installation:** Installer von der [Releases](https://github.com/flAMeDev96/ManaTray/releases)-Seite herunterladen und ausführen (pro Benutzer, ohne Adminrechte). Der Installer ist nicht signiert; warnt Windows SmartScreen, auf *Weitere Informationen → Trotzdem ausführen* klicken.

**Einrichten:** *Einstellungen → Anmeldungen*. Claude, ChatGPT und Antigravity nutzen die Anmeldung der jeweiligen offiziellen CLI (Knopf *Anmelden* in der Zeile startet sie). Bei allen anderen Anbietern öffnet ein Knopf die Seite zum Erstellen des Keys; den Key fügst du im Panel ein, er landet in der Windows-Anmeldeinformationsverwaltung.

**Datenschutz:** ManaTray stellt nur lesende Abfragen, schickt Keys nur an den jeweiligen Anbieter und sendet keine Telemetrie. Mit *experimentell* markierte Anbieter sind nach der Doku gebaut, aber noch nicht mit echten Konten getestet. Bitte niemals Keys oder Anmeldedateien in Issues posten.

**Deinstallieren:** vorher im Tray-Menü *Mit Windows starten* ausschalten; danach `%APPDATA%\ManaTray`, `%LOCALAPPDATA%\io.github.flamedev96.manatray` und in der Anmeldeinformationsverwaltung die Einträge auf `.ManaTray` löschen.

ManaTray ist ein inoffizielles Projekt und mit keinem der Anbieter verbunden. Lizenz: GPL-3.0-or-later.
