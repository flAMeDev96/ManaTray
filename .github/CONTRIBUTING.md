# Contributing to ManaTray

Thanks for your interest! ManaTray is a spare-time project by one person, so answers may take a few days. Bug reports, experiences on macOS and Linux, and pull requests are all welcome.

> [!CAUTION]
> Never post API keys, tokens, cookies or login files (`auth.json`, `.credentials.json` …) in issues, pull requests or screenshots. If it happened anyway, revoke the key at the provider right away: deleting the post is not enough.

## Reporting problems and ideas

- Use the [issue forms](https://github.com/flAMeDev96/ManaTray/issues/new/choose). English and German are both fine.
- Security problems go through the [security policy](SECURITY.md), not through a public issue.
- `manatray --once` prints all values and error messages once, which is often the most helpful information. Read through it before you post it.

## Rules for every change

These keep ManaTray trustworthy, so a pull request has to follow them:

1. **Read only.** No request may use up quota, call a model or change anything at a provider.
2. **Secrets stay local.** Keys go into the system's key store. They never appear in logs, error messages or files, and are only sent to the provider they belong to.
3. **Other tools' files are only read.** This includes the logins of Claude Code, Codex and the other CLIs.
4. **No telemetry** and no requests to servers that are not needed for the display.

## Development

[Building from source](../README.md#-building-from-source) lists what each system needs. Then:

```sh
cargo run -- --show          # development build with the panel open
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Quit an installed ManaTray first, because only one can run at a time. Set the environment variable `MANATRAY_DEV_CONFIG_DIR` to an empty folder, so that a development build does not touch your real settings.

### Where things are

| Path | Content |
|---|---|
| `src/providers/` | one file per provider, all implementing the `Provider` trait in `mod.rs` |
| `src/platform/` | everything that differs between Windows, macOS and Linux |
| `src/app.rs`, `src/tray.rs` | window, tray icon and background refresh |
| `ui/` | the panel in plain HTML, CSS and JavaScript, without a framework |

### Style

- Code, comments and commit messages are in English. The project is also meant for learning Rust, so please prefer simple code and explain unusual constructs briefly.
- Texts for users exist in English and German: `tr!`/`trs!` in Rust (`src/i18n.rs`), `ui/i18n.js` in the panel. If you do not speak German, write the English text twice and say so.
- A new provider needs tests with sample responses (without real account data) and counts as experimental until someone has tried it with a real account.

## Pull requests

- For larger changes, please open an issue first, so nobody works for nothing.
- Keep a pull request to one topic and say on which system you tried it.
- The automatic checks run on Windows, macOS and Linux and have to pass.
- Contributions are published under the project's license, [GPL-3.0-or-later](../LICENSE).
