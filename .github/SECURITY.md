# Security policy

ManaTray reads logins of other tools and stores API keys, so security problems are taken seriously.

## Supported versions

Only the [latest release](https://github.com/flAMeDev96/ManaTray/releases/latest) receives fixes. Please check first whether the problem still exists there.

## Reporting a vulnerability

Please **do not open a public issue**. Use the [private report form](https://github.com/flAMeDev96/ManaTray/security/advisories/new) instead (*Security* tab → *Report a vulnerability*). Only the maintainer can read it.

Helpful information:

- version of ManaTray and operating system,
- what an attacker could do, and what they need for it,
- steps to reproduce it, **without real keys, tokens or login files**.

ManaTray is maintained by one person in their spare time. You can usually expect a first answer within a week. Once a fix is released, the problem is described publicly, with credit to you if you like.

## What is especially interesting

- keys or tokens that end up in logs, error messages, files or at the wrong server,
- ways to make ManaTray start a foreign program or read logins from a network drive,
- problems in the installer or in the release workflow.

Problems in the providers' own services or CLIs belong to the respective provider.

How to verify a download is described in the [code signing policy](../CODE_SIGNING.md).
