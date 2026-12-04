# Security Policy

## Supported versions

Security fixes ship in the latest CresoEdit release. Installed copies receive them through the built-in updater (**CresoEdit → Check for Updates…**).

## Reporting a vulnerability

Please **do not** open a public issue for security problems.

Report vulnerabilities privately through GitHub: open the repository's **Security** tab and choose **Report a vulnerability**. Include the CresoEdit version, steps to reproduce, and the impact you observed.

Areas of particular interest:

- **Remote Companion** — pairing, device tokens, and the HTTP/WebSocket API
- **Extensions** — catalog signature checks, package installation, and the WebAssembly host API
- **Updates** — Sparkle feed and signature verification
- **Agent integrations** — how CresoEdit launches agent CLIs and forwards permission requests

We will confirm receipt, keep you informed while we investigate, and credit you in the release notes if you wish.

## Security design notes

- The [Remote Companion](docs/remote-companion.md#security-model) is off by default and opens no port until you enable it.
- The online extension catalog is signed. Native extensions run with your user permissions, so install only extensions you trust.
- Release builds are signed with an Apple Developer ID certificate, notarized by Apple, and updated through signed Sparkle feeds.
