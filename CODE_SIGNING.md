# Code signing policy

ManaTray's release installers are currently **not code-signed**. Edge and Windows SmartScreen may therefore warn you about the download.

## How to verify a download

- Download the installer `ManaTray_<version>_x64-setup.exe` only from [GitHub Releases](https://github.com/flAMeDev96/ManaTray/releases). It is built from this repository's source by the [release workflow](.github/workflows/release.yml) on GitHub-hosted runners, not on a private computer.
- Each release lists the SHA-256 checksum of its installer. Compare it in PowerShell:

  ```powershell
  Get-FileHash .\ManaTray_<version>_x64-setup.exe -Algorithm SHA256
  ```

If installers are signed in the future, this page will say who signs them and how.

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

- ManaTray only contacts the providers whose usage you choose to display: the services you are signed in to (Claude, ChatGPT, Antigravity, Grok, Muse Code, OpenCode) or whose key you enter (all others). It sends read-only requests to their usage, account and subscription endpoints and transmits only the credentials needed for that request.
- Every provider can be turned off in the configuration (`enabled = false`).
- No telemetry, no analytics, no update checks, no other servers.
- Keys you enter are stored in the Windows Credential Manager of your user account (never in a file). Login files of other tools are only read, never changed.
- The data you send to a provider is subject to that provider's own privacy policy.

## Uninstalling

The installer registers a normal Windows uninstaller (*Settings → Apps*). It can also delete the settings and stored keys; see the [README](README.md#-privacy-and-security).
