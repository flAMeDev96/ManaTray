# Privacy policy

*Last updated: 1 January 2027. Applies to ManaTray on Windows, macOS and Linux.*

ManaTray is a free open-source app that shows how much of your AI subscriptions' quota is left. It runs on your computer. There is no ManaTray server and no ManaTray account, and the developer receives no data from the app.

## In short

- No telemetry, no analytics, no advertising, no update checks.
- Logins and keys are only used to ask the matching provider for your usage.
- Your prompts, chats and files are never read.

## What ManaTray reads on your computer

- **Existing logins**, to query the usage of these services: Claude Code (`~/.claude` or `CLAUDE_CONFIG_DIR`, on macOS the Keychain), Codex (`~/.codex` or `CODEX_HOME`) and OpenCode (`auth.json`). ManaTray finds them by itself. They are only read, never changed or copied.
- **Codex's `config.toml`**, only if no Codex login file is found, to see where Codex stores its login.
- **The quota output** of the command line tools `agy`, `grok` and `muse`, if they are installed. ManaTray starts them for this and does not see their logins.
- **Appearance settings** of your system, such as the accent color and light or dark mode.

## What ManaTray stores

Everything stays on your computer:

| Data | Where |
|---|---|
| Keys and tokens you enter in ManaTray | the key store of your system: Windows Credential Manager, macOS Keychain or Secret Service on Linux (GNOME Keyring, KWallet) |
| Settings, position and size of the panel | `%APPDATA%\ManaTray` (Windows), `~/Library/Application Support/ManaTray` (macOS), `~/.config/ManaTray` (Linux) |
| Color scheme and order of the cards | the local storage of the panel |

The usage figures themselves are only kept in memory and are gone when you quit ManaTray.

## What ManaTray sends, and to whom

ManaTray asks each provider you are signed in to, or whose key you entered, for your current usage: right after the start, then at the configured interval (5 minutes by default), and when you refresh by hand.

- **Recipients** are only the providers themselves: Anthropic (Claude), OpenAI (ChatGPT), Hugging Face, GitHub, Magnific, Z.ai or BigModel, MiniMax, Moonshot AI (Kimi), Mistral, ElevenLabs, DeepL, OpenCode, OpenRouter and DeepSeek. Google Antigravity, Grok and Muse Code are queried by their own command line tools.
- **Content:** the login token or key for that provider, if needed the identifier of your account or workspace, and technically necessary details such as the name and version of the app. As with every internet connection, the provider sees your IP address.
- **Protection:** requests use HTTPS and do not follow redirects, so a key only goes to the provider it belongs to.
- **Answers** contain your usage and, depending on the provider, details such as the name of your plan, workspace names or a credit balance. They are only used for the display.

What a provider does with these requests is described in that provider's own privacy policy.

*Sign in* and *Open key page* open the provider's sign-in or website in your browser. ManaTray does not see what you enter there.

## Your choices

- **Turn off a provider:** set `enabled = false` in its section of the configuration. Its login is then not read and nothing is sent.
- **Delete a key:** use *Remove* in the settings.
- **Delete everything:** quit ManaTray and run `manatray --remove-all-data`, or tick *Also delete settings and saved keys* in the Windows uninstaller. Without this step, settings and keys are kept when you uninstall. The command leaves only the color scheme and the order of the cards behind; the Windows uninstaller removes those, too.
- Keys can also be revoked at the provider at any time.

## Downloads, updates and issues

Releases are hosted on GitHub, and you may also install ManaTray through the Windows Package Manager. What you post in issues on GitHub is public, so never include keys, tokens or login files. For these services, the privacy policies of GitHub and Microsoft apply.

## Changes and contact

Changes to this policy appear in this file, and its [history](https://github.com/flAMeDev96/ManaTray/commits/main/PRIVACY.md) shows every earlier version.

Questions are welcome as an [issue](https://github.com/flAMeDev96/ManaTray/issues/new/choose) or confidentially through the [private report form](https://github.com/flAMeDev96/ManaTray/security/advisories/new). ManaTray is maintained by [flAMeDev96](https://github.com/flAMeDev96).
