# CodeSpace 0.6.0 — development preview

Lightweight, customizable, unofficial Codex desktop client for Linux. Native Rust/Iced interface, no embedded browser engine.

## Features in this preview

- Local Codex App Server connection using JSONL with bounded queues, asynchronous subprocess I/O, request tracking and timeouts.
- Managed ChatGPT browser sign-in, cancellation, sign-out and account refresh. Credentials are handled by the official Codex engine; CodeSpace does not copy tokens or passwords.
- Recent local projects, new/resumed chats, recent thread history using the server's own storage.
- Model and reasoning-effort discovery from the engine, account quota display when supported.
- Read-only by default. Explicit workspace-write mode disables sandbox network access. Supported file-change approval previews require a one-time decision; command escalation, network grants and unknown requests are declined. Normal in-sandbox writes do not necessarily require approval.
- Turn interruption, diff viewer, command output and a read-only noninteractive command console with a 15-second timeout. Not a full PTY terminal.
- Carbon Glass window transparency, panel radius, accents and opaque low-power mode; compositor blur depends on the desktop and is not implemented by the app.
- Preferences in XDG_CONFIG_HOME/codespace/settings.json (or ~/.config/codespace/settings.json); no duplicate local transcript database.
- CI unit tests, release build, cache, SHA-256 archive checksum.

## Run

Download a successful Linux build from [Actions](https://github.com/kkdslou/CodeSpace/actions), extract ZIP and tar.gz, and run ./codespace. Install a compatible official [Codex CLI](https://github.com/openai/codex) separately in a user-owned directory or use an existing binary. Enter its path, connect, sign in through the browser, select a directory and start a new chat.

No system upgrades or sudo are performed by CodeSpace. Runtime library and compositor compatibility, real sign-in, and live agent behavior still need testing on the target machine. API support depends on the installed CLI version. History shows the most recent 60 threads and up to 50 resumed turns when pagination is supported; older entries are not yet browsable. Only one active turn is supported by the UI. The command console does not support shell quoting or interactive stdin.

## Development

cargo test
cargo run

MIT license. Not affiliated with OpenAI or GitHub. Account access and rate limits are enforced by the official engine. AppImage, fully interactive terminal, native folder picker, broader history pagination and compositor-specific blur remain planned.
