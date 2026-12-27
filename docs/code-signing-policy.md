# Code signing policy

**Status: the Windows packages are not signed with a publisher certificate yet.** CresoEdit plans to sign them through the SignPath Foundation's program for open source projects, which has not accepted the project so far. This page describes the rules that apply to signed releases; the attribution below takes effect with the first one.

> Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

## What is signed

- Only programs built from the source code in [`cresohq/cresoedit`](https://github.com/cresohq/cresoedit): the app, its setup program and uninstaller, and the bundled first-party extensions.
- Only release builds that GitHub Actions makes from a version tag with the workflows in this repository. Local builds and builds of pull requests are never signed.
- Programs of other projects are not signed with this certificate.

macOS releases are signed with an Apple Developer ID and notarized by Apple, independently of this policy. In-app updates on Windows also check a separate [minisign signature](releasing.md#signed-windows-updates).

## Team roles

| Role | Members |
| --- | --- |
| Committers and reviewers | [@bwfront](https://github.com/bwfront) |
| Approvers | [@bwfront](https://github.com/bwfront) |

Changes from anyone else come in as pull requests and are reviewed by a committer before they are merged. An approver approves every signing request by hand. Multi-factor authentication is required for GitHub and SignPath.

## Privacy policy

CresoEdit has no telemetry or analytics. The [privacy section of the README](../README.md#privacy) lists every connection the app makes, when it makes it, and how to turn it off. Agent CLIs, extensions, and Git remotes you set up follow the privacy policies of their providers.

## Report a problem

Report a signed file that looks wrong or harmful privately, as described in the [security policy](../SECURITY.md). You can also write to SignPath at support@signpath.io.
