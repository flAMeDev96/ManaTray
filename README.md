<p align="center">
  <img src="docs/banner.svg" alt="ManaTray – your AI quota at a glance, right in your system tray" width="100%">
</p>

<p align="center">
  <a href="https://github.com/flAMeDev96/ManaTray/releases"><img alt="Release" src="https://img.shields.io/github/v/release/flAMeDev96/ManaTray?label=release&color=35d6ee"></a>
  <a href="https://github.com/flAMeDev96/ManaTray/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/flAMeDev96/ManaTray/ci.yml?branch=main&label=CI"></a>
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4">
  <img alt="macOS 13.1 or newer, experimental" src="https://img.shields.io/badge/macOS-experimental-555?logo=apple&logoColor=white">
  <img alt="Linux x86-64, experimental" src="https://img.shields.io/badge/Linux-experimental-555?logo=linux&logoColor=white">
  <img alt="Built with Tauri and Rust" src="https://img.shields.io/badge/Tauri%20%2B%20Rust-b7410e?logo=rust&logoColor=white">
  <img alt="English and German" src="https://img.shields.io/badge/UI-English%20%7C%20Deutsch-555">
  <a href="LICENSE"><img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-6e57d2"></a>
</p>

<h3 align="center">How much is left of your Claude, ChatGPT, Gemini … quota – and when does it reset?</h3>
<p align="center">ManaTray answers that with one glance at the system tray or macOS menu bar.</p>

<table align="center">
  <tr><th>System</th><th>Download</th><th>Status</th></tr>
  <tr><td>Windows 10/11 (x64)</td><td><a href="https://github.com/flAMeDev96/ManaTray/releases/latest">Installer (.exe)</a></td><td>✅ stable</td></tr>
  <tr><td>macOS 13.1 or newer (Apple silicon, Intel)</td><td><a href="https://github.com/flAMeDev96/ManaTray/releases/latest">Disk image (.dmg)</a></td><td>🧪 experimental</td></tr>
  <tr><td>Linux (x86-64)</td><td><a href="https://github.com/flAMeDev96/ManaTray/releases/latest">.deb, .rpm, .AppImage</a></td><td>🧪 experimental</td></tr>
</table>

The macOS and Linux versions are new in 0.3.0. Automated tests start the built app on both systems, but nobody has used them day to day yet. If you try one, please [tell me how it went](https://github.com/flAMeDev96/ManaTray/issues/new/choose) (never post keys, tokens or login files).

> [!IMPORTANT]
> ### 💧 Checking your quota costs no tokens
> ManaTray only **reads** the usage figures your providers already keep. It never sends a prompt, never calls a model and never uses up your quota – no matter how often it refreshes.

<p align="center">
  <a href="#-features">Features</a> ·
  <a href="#-supported-providers">Providers</a> ·
  <a href="#-installation">Installation</a> ·
  <a href="#-setup">Setup</a> ·
  <a href="#-privacy-and-security">Privacy</a> ·
  <a href="#-building-from-source">Build</a>
</p>

<p align="center">
  <img src="docs/screenshots/panel-tour.gif" alt="ManaTray panel: dark, taskbar color, light and settings" width="320">
</p>

## ✨ Features

<table>
  <tr>
    <td width="50%" valign="top">
      <h4>🧪 Tray icon at a glance</h4>
      A ring of ten segments for the card at the top of your list – green, yellow below 20&nbsp;%, red below 10&nbsp;%. A cyan ring with a plus means: quota used up, extra usage is active. Drawn sharply for every display scale, on light and dark taskbars.
    </td>
    <td width="50%" valign="top">
      <h4>📊 One card per provider</h4>
      Bars, remaining percent, reset countdown and last update for every window (5 hours, week, month …). Reorder by drag and drop. Bought credits and extra usage beyond the quota get their own line.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h4>📏 Compact view, any size</h4>
      One line per quota: a dozen providers fit into a small window. Drag the edges to resize; each view remembers its own size.
    </td>
    <td valign="top">
      <h4>🚀 Start at login</h4>
      Off by default. Turn it on in the settings, in the tray menu or in the Windows installer.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h4>📌 Flyout or widget</h4>
      Open the panel from the tray or pin it to keep it visible.
    </td>
    <td valign="top">
      <h4>🎨 Looks like Windows 11</h4>
      On Windows, the panel uses your taskbar color, acrylic background and accent color. You can also choose light or dark mode.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h4>🔑 One-click sign-in</h4>
      Starts the provider's official CLI login, or opens the page where you create the key – GitHub and Hugging Face even pre-filled.
    </td>
    <td valign="top">
      <h4>🔒 Read-only and local</h4>
      Only queries usage information. No prompts, no telemetry; keys are saved in your system's key store. English and German UI.
    </td>
  </tr>
</table>

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/panel-dark-de.png" width="230" alt="Dark theme, German UI"><br><sub>Dark · German UI</sub></td>
    <td align="center"><img src="docs/screenshots/panel-taskbar-de.png" width="230" alt="Taskbar color"><br><sub>Taskbar color</sub></td>
    <td align="center"><img src="docs/screenshots/panel-light-en.png" width="230" alt="Light theme, English UI"><br><sub>Light · English UI</sub></td>
    <td align="center"><img src="docs/screenshots/compact-dark-en.png" width="230" alt="Compact view"><br><sub>Compact view</sub></td>
  </tr>
</table>

<p align="center"><sub>Screenshots show the Windows panel with sample data.</sub></p>

> [!NOTE]
> ManaTray is an unofficial open-source project and is not affiliated with Anthropic, Google, OpenAI, GitHub, Hugging Face or any other provider shown. Names and trademarks belong to their owners. Several of the interfaces used are unofficial and may change or stop working at any time.

## 🧩 Supported providers

<p align="center">
  <img src="docs/providers.svg" alt="Claude, ChatGPT, Antigravity, Hugging Face, Copilot, Magnific, z.ai, MiniMax, Kimi Code, Mistral, ElevenLabs, DeepL, Grok, Muse Code, OpenCode Go, OpenRouter, DeepSeek" width="100%">
</p>

| Provider | What is shown | Sign-in | Status |
|---|---|---|:---:|
| **Google Antigravity** (AI Pro) | 5-hour and weekly windows per model group | `agy` CLI (1.1.11+; *Sign in* needs 1.5.28+) | ✅ |
| **Claude** (Pro/Max) | 5 hours, week (and Opus/Sonnet weeks), extra usage | Claude Code login; optional: claude.ai `sessionKey` | ✅ |
| **ChatGPT** (Plus/Pro, several workspaces) | 5 hours, week (as reported), credits | Codex CLI login (`codex login`) | ✅ |
| **Hugging Face** | ZeroGPU daily quota | fine-grained token with billing read access | ✅ |
| **Magnific** | credits (no reset date) | API key | 🧪 |
| **GitHub Copilot** (personally paid plans) | monthly AI credits or premium requests, usage beyond them | fine-grained token with "Plan: read" | 🧪 |
| **z.ai** GLM Coding Plan (personal) | 5 hours, week, MCP tools | API key | 🧪 |
| **MiniMax** M Plan (international) | 5 hours, week | M Plan key | 🧪 |
| **Kimi Code** | 5 hours, week, month, booster credit | Kimi Code API key | 🧪 |
| **Mistral** (Vibe / API budget) | budget windows | API key | 🧪 |
| **ElevenLabs** | credits per period | API key | 🧪 |
| **DeepL API** (Free/Pro) | characters per period | API key | 🧪 |
| **Grok** (subscription) | week, pay-as-you-go | Grok CLI login (`grok login`, 1.0.14+) | 🧪 |
| **Muse Code** | 5 hours, week | Muse CLI login (`muse login`, 1.4.13+) | 🧪 |
| **OpenCode Go** | 5 hours, week, month | API key or OpenCode CLI login | 🧪 |
| **OpenRouter** | key limit, free requests per day; balance with a management key | API key | 🧪 |
| **DeepSeek API** | balance | API key | 🧪 |

✅ tested with a real account · 🧪 experimental: built from the provider's documentation (Kimi Code: from the vendor's own open-source CLI; Grok and Muse Code: from the output described by other open-source tools) and tested with sample responses, not yet with a real account. [Feedback is welcome](.github/CONTRIBUTING.md) – but **never post API keys, tokens or login files in issues.**

## 🔄 How it works

```mermaid
flowchart LR
    subgraph PC["Your PC"]
        CLI["Official CLIs and their logins<br/>Claude Code · Codex · agy · Grok · Muse"]
        CM["System key store<br/>API keys you entered"]
        MT(["ManaTray"])
        CLI -- read only --> MT
        CM --> MT
    end
    MT -- "HTTPS, read-only usage requests" --> P["Provider usage endpoints"]
    MT --> Tray["Tray icon (segmented ring)"]
    MT --> Panel["Panel (cards, countdowns)"]
```

Every provider is queried independently: if one fails, the others keep showing their values. Values refresh every 5 minutes (configurable) or on demand.

## 📦 Installation

### Windows 10/11 (x64)

Requires WebView2 (preinstalled on current Windows).

1. Download `ManaTray_<version>_x64-setup.exe` from the [Releases](https://github.com/flAMeDev96/ManaTray/releases) page.
2. Run it. ManaTray installs per user, no administrator rights needed. On the last page you can choose to start it with Windows.
3. ManaTray starts in the tray. Left-click the icon for the panel; the slider button opens the settings. Right-click for the menu (refresh, open configuration, start with Windows, quit).

> [!TIP]
> Once the package is available in the Windows Package Manager, this installs it without any browser download warning:
> ```powershell
> winget install flAMeDev96.ManaTray
> ```

> [!IMPORTANT]
> The installer is not code-signed (see the [Code signing policy](CODE_SIGNING.md)), so Edge and Windows SmartScreen may warn you: *More info → Run anyway*. Each release lists the SHA-256 checksum of the installer.

### macOS 13.1 or newer (experimental)

1. Download the universal `.dmg` (Apple silicon and Intel) from [Releases](https://github.com/flAMeDev96/ManaTray/releases). Open it and drag ManaTray to *Applications*.
2. Open ManaTray from *Applications*. The app is ad-hoc signed and not notarized, so macOS blocks the first launch. Go to *System Settings → Privacy & Security → Open Anyway*.
3. Look for the ring in the menu bar.

### Linux (x86-64, experimental)

Install the `.deb` or `.rpm` from [Releases](https://github.com/flAMeDev96/ManaTray/releases) with your package manager, or make the `.AppImage` executable and run it directly.

- **GNOME** needs the AppIndicator extension for tray icons. If ManaTray detects no tray support, the panel opens as a normal window. Closing it quits ManaTray.
- **Wayland** leaves window placement to the desktop. The panel may open away from the tray or its last position.

## 🔧 Setup

Open **Settings → Sign-ins**.

- **Claude, ChatGPT, Antigravity** use the sign-in of their official CLI (Claude Code, Codex CLI, `agy`). If you are not signed in, the *Sign in* button in the provider's row (or in its error message) starts the CLI's own login in a console window and your browser opens.
  Claude Code's access token is short-lived (a few hours) and is renewed by Claude Code whenever you use it. ManaTray never renews it itself, so after a longer break you may need to click *Sign in again*.
  - **Claude Code on macOS** keeps its login in the Keychain. macOS may ask for permission to read it and may ask again after updates.
  - **Codex** needs file-based credential storage. If Codex uses a different store, set `cli_auth_credentials_store = "file"` in Codex's `config.toml` (normally `~/.codex/config.toml`) and run `codex login` again.
- **Grok, Muse Code** work the same way with their CLIs. ManaTray asks the CLI for the quota (`grok usage --json`, `muse usage --json`) and never sees the login itself.
- **All other providers:** click the provider's row, then *Open key page* (GitHub and Hugging Face: *Create token (pre-filled)*), create a key there and paste it into the field.

**Flyout and widget.** Open the panel from the tray or menu bar. Click elsewhere to hide it. Drag it by its title bar to turn it into a widget: it stays open, and ManaTray remembers its position across restarts, even on another monitor. The pin button switches back and forth. On Linux with Wayland, only the pin button keeps the panel open, and its position is not remembered. If that monitor is gone later (e.g. laptop without dock), the panel opens at the tray again.

**Size and view.** Drag any edge of the panel to resize it. The button with the four lines (or *Settings → View*) switches to the compact view with one line per quota; hover over a line for the details. ManaTray remembers one size for each view.

**Extra usage.** If you bought credits or switched on pay-as-you-go, the card shows it on its own line. Once the included quota is used up and extra usage takes over, the tray icon turns cyan with a plus instead of red.

<details>
<summary><b>Configuration file</b></summary>

Open `config.toml` from the tray menu (*Open configuration*). Changes apply after a restart. The language can also be switched in the panel.

| System | Settings folder |
|---|---|
| Windows | `%APPDATA%\ManaTray` |
| macOS | `~/Library/Application Support/ManaTray` |
| Linux | `$XDG_CONFIG_HOME/ManaTray` (default `~/.config/ManaTray`) |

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
codex_home = ".codex-work"                 # a second Codex login, folder in your home directory
# workspace_id = "…"                       # see: manatray --list-chatgpt-workspaces
```

Position, size and view of the panel are stored in `panel.json` in the same folder.
</details>

<details>
<summary><b>Command line</b></summary>

The Windows installer does not add ManaTray to `PATH`; call it as `%LOCALAPPDATA%\ManaTray\manatray.exe`.

```
manatray --once                      prints all values once and exits (exit code 1 on errors)
manatray --list-chatgpt-workspaces   lists the workspaces of your configured Codex logins
manatray --show                      starts with the panel open (it stays open on focus loss)
manatray --remove-all-data           deletes ManaTray's settings and saved keys
manatray --version / --help
```
</details>

## 🔒 Privacy and security

The full [privacy policy](PRIVACY.md) lists what ManaTray reads, stores and sends. In short:

- Logins of other tools (`~/.claude` or `CLAUDE_CONFIG_DIR`, `~/.codex` or `CODEX_HOME`, OpenCode's `auth.json`) are only **read**, never changed. The *Sign in* buttons start the official CLIs, which manage their own credentials.
- ManaTray saves keys you enter in **Windows Credential Manager**, **macOS Keychain** or **Secret Service** on Linux (GNOME Keyring or KWallet). It sends each key only to its provider over HTTPS, without following redirects.
- ManaTray only sends **read requests** to the providers' usage, account and subscription endpoints it needs for the display. It sends no prompts, collects no telemetry and talks to no other servers. Whether a usage query is free of charge is documented by most providers; for ElevenLabs it is not explicitly documented.

> [!WARNING]
> **About Claude:** ManaTray reads the existing Claude Code login (or a `sessionKey` you paste yourself) to query your usage. Anthropic's terms restrict how third-party software may use claude.ai logins. ManaTray never offers its own Claude login and never sends requests to Claude models, but please decide for yourself whether you want to use this provider.

<details>
<summary><b>Uninstalling completely</b></summary>

**Windows:** Uninstall via *Settings → Apps*. The program, its shortcuts and the autostart entry are always removed.

Tick **"Also delete settings and saved keys"** in the uninstaller to remove everything else, too: `%APPDATA%\ManaTray` (configuration, panel position), `%LOCALAPPDATA%\io.github.flamedev96.manatray` (panel data) and ManaTray's entries in the Windows Credential Manager. Without the tick they are kept, e.g. for reinstalling. The logins of Claude Code, Codex and the other CLIs are never touched.

Silent uninstall (e.g. winget) keeps the data as well; `uninstall.exe /S /DELETEAPPDATA` removes it.
</details>

## ✍️ Code signing policy

GitHub Actions builds the release files and lists their checksums in `SHA256SUMS`. See the [Code signing policy](CODE_SIGNING.md) for signing details and download verification.

## 🧱 Building from source

Use Rust 1.92 or newer. After installing the dependencies for your system, run `cargo run -- --show` for a development build with the panel open.

**Windows** needs the Microsoft C++ Build Tools with the Windows SDK and WebView2.

```powershell
cargo install tauri-cli --version "^2" --locked
.\tools\build-release.ps1            # installer in target\release\bundle\nsis
```

`build-release.ps1` removes local file paths (which contain your Windows user name) from the built program and stops if any remain.

**macOS** needs the Xcode Command Line Tools and both Rust targets for the universal app and disk image.

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo install tauri-cli --version "=2.13.1" --locked
bash tools/build-release.sh
```

**Linux** builds all three packages. On Ubuntu 22.04, the release workflow uses these dependencies.

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config curl wget file \
  libwebkit2gtk-4.1-dev libgtk-3-dev libdbus-1-dev libssl-dev \
  librsvg2-dev libxdo-dev patchelf rpm
cargo install tauri-cli --version "=2.13.1" --locked
bash tools/build-release.sh
```

From **Windows** (PowerShell 7), [tools/cross-check](tools/cross-check/) runs Clippy for macOS and Linux without linking or running the app.

```powershell
rustup target add aarch64-apple-darwin x86_64-unknown-linux-gnu
.\tools\cross-check\cross-check.ps1
```

Checks: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. GitHub Actions runs them on every push to `main` and every pull request, and builds the packages for version tags (`v*`) as a draft release.

<details>
<summary><b>Regenerating the images</b></summary>

- `tools/readme/make-readme-images.ps1` – screenshots of the real panel with sample data (headless Edge)
- `tools/readme/make-tour-gif.py` – the animated tour (needs Pillow)
- `tools/readme/make-svgs.ps1` – animated banner and provider overview
- `tools/make-installer-images.ps1` – installer sidebar and header
- `tools/make-icon.ps1` – app icon
</details>

## 🙏 Credits

- Built with [Tauri](https://tauri.app/) and Rust.
- Several usage endpoints were first documented by [CodexBar](https://github.com/steipete/CodexBar) (MIT); no code was copied.
- Illustrations generated with Google Gemini; developed with the help of AI coding assistants.

## 📄 License

GPL-3.0-or-later – see [LICENSE](LICENSE).
