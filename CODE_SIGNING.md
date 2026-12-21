# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

> Status: ManaTray has applied for the free SignPath Foundation code signing program for open-source projects. Until the application is approved, release installers are **not signed**; each release lists its SHA-256 checksum so you can verify the download.

## What is signed

- The Windows installer `ManaTray_<version>_x64-setup.exe` attached to [GitHub Releases](https://github.com/flAMeDev96/ManaTray/releases).
- Only binaries built from this repository's source by the [release workflow](.github/workflows/release.yml) on GitHub-hosted runners are submitted for signing. Nothing built elsewhere is signed.
- Product name and version in the signed files match the project ("ManaTray") and the release version.

## Team roles

ManaTray is maintained by a single person.

| Role | Members |
|---|---|
| Committers and reviewers | [flAMeDev96](https://github.com/flAMeDev96) |
| Approvers | [flAMeDev96](https://github.com/flAMeDev96) |

- Changes from anyone else (pull requests) are reviewed by a committer before they are merged.
- Every signing request is approved manually by an approver; there is no automatic signing.
- All team members use multi-factor authentication for GitHub and SignPath.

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
