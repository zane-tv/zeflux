# Security Policy

## Supported Versions

| Version | Supported |
|---|---|
| `0.6.x` (`main`) | Yes |
| `< 0.6.0` | No |

## Security Architecture

Zeflux is designed as a local-first desktop instrument with strict credential isolation:

- **Encrypted Credential Storage:** On macOS, YouTube session cookies, `SAPISID` hashes, and OAuth tokens are stored exclusively inside **macOS Login Keychain** (`com.zeflux.auth`) — never in plaintext SQLite tables, preferences, or log files. On Linux and Windows, credentials are stored strictly in a private user-only (`0o600` on Unix) local auth file inside the OS application data directory.
- **Strict TLS & Bounded Network Reads:** All InnerTube, LRCLIB, SponsorBlock, and thumbnail HTTP requests enforce `https_only(true)` with TLS 1.2+ (`rustls`), explicit connect (`8s`) and request (`18s`) timeouts, and streaming `10 MiB` response body caps.
- **Incognito Isolation:** When Incognito mode is active, Zeflux strips all authentication cookies and `Authorization` headers from every InnerTube and `yt-dlp` request, suspends local playback history writes, and strictly refuses mutating actions (liking, subscribing, playlist edits, and comment posting).
- **Subprocess & External Link Hardening:** All `yt-dlp` and `ffmpeg` invocations validate target IDs/URLs, pass `--` argument separators to prevent flag injection, enforce hard execution timeouts with deterministic child reaping, and write ephemeral `0o600` cookie files that are deleted immediately on drop. External browser launches strictly allow `http://` and `https://` schemes only.
- **SHA-256 Verified Auto-Updates & Optional `yt-dlp` Fallback:** In-app updates and the optional `yt-dlp` fallback installer query GitHub Releases over strict HTTPS (`github.com` / `*.githubusercontent.com` only), reject draft and prerelease builds, require a matching `SHA256SUMS.txt` / `SHA2-256SUMS` digest verified via streaming pure-Rust FIPS 180-4 SHA-256 (immediately deleting `.part` files on mismatch), and stage platform upgrades using injection-free, environment-only `0o700` helper scripts.
- **Read-Only Isolated Native Browser Cookie Reads:** Pure-Rust browser cookie import copies SQLite cookie stores into a private RAII-cleaned `0o700` temp directory (`PRAGMA query_only = ON`) so live browsers are never locked or modified, and deletes temp copies immediately on drop.
- **Local Storage Permissions & Sanitized Crash Logs:** App data directories enforce `0o700` permissions and local SQLite WAL databases enforce `0o600` permissions on Unix. Production release logs default to `warn` and the crash handler strips credentials before writing to the local `crash.log` (capped and rotated at `1 MiB`).

## Reporting a Vulnerability

Please **do not** open a public GitHub Issue for security vulnerabilities.

Instead, report security concerns privately using [GitHub Security Advisories](https://github.com/zane-tv/zeflux/security/advisories/new) on `zane-tv/zeflux`. Include:

1. A clear description of the vulnerability and potential impact.
2. Minimal reproduction steps (OS, Zeflux version, and affected component).
3. Any suggested remediation or patch if you have one.

We aim to acknowledge reports within **72 hours** and publish fixes promptly once verified.
