# Code signing policy

- **Windows:** The installer is unsigned. Edge and Windows SmartScreen may warn you about the download.
- **macOS:** The universal app in both the `.dmg` and the `.app.tar.gz` is ad-hoc signed and not notarized. The signature does not identify a developer. See the [installation instructions](README.md#-installation) for the first launch.
- **Linux:** The `.deb`, `.rpm` and `.AppImage` files are unsigned.

## How to verify a download

Download your file and `SHA256SUMS` from the same [GitHub release](https://github.com/flAMeDev96/ManaTray/releases). The [release workflow](.github/workflows/release.yml) builds the files on GitHub-hosted runners and lists each file's SHA-256 checksum in both `SHA256SUMS` and the release notes.

In the download folder, replace `FILENAME` with the exact name of your download.

| System | Command |
|---|---|
| Windows (PowerShell) | `Get-FileHash -Algorithm SHA256 -LiteralPath '.\FILENAME'` |
| macOS | `shasum -a 256 "FILENAME"` |
| Linux | `sha256sum "FILENAME"` |

Compare the full hash with the line for that filename in `SHA256SUMS`. Uppercase and lowercase letters are equivalent. If the hashes differ, do not open or install the file.

## Team roles

ManaTray is maintained by a single person.

| Role | Members |
|---|---|
| Committers, reviewers and releases | [flAMeDev96](https://github.com/flAMeDev96) |

- Changes from anyone else (pull requests) are reviewed by a committer before they are merged.
- Releases are created as drafts and published manually.

## Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

In detail:

- ManaTray only contacts the providers whose usage it displays: the services you are signed in to on this computer (Claude, ChatGPT, Antigravity, Grok, Muse Code, OpenCode) or whose key you enter (all others). It finds existing logins by itself and asks these providers right after the start and then at the configured interval (5 minutes by default). It sends read-only requests to their usage, account and subscription endpoints and transmits only the credentials needed for that request.
- Every provider can be turned off in the configuration (`enabled = false`).
- No telemetry, no analytics, no update checks, no other servers.
- Keys you enter are stored in Windows Credential Manager, macOS Keychain or Linux Secret Service (GNOME Keyring or KWallet). Logins of other tools are only read, never changed.
- The data you send to a provider is subject to that provider's own privacy policy.

## Uninstalling

The installer registers a normal Windows uninstaller (*Settings → Apps*). It can also delete the settings and stored keys; see the [README](README.md#-privacy-and-security).
