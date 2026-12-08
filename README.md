# CodeSpace

A lightweight, customizable, unofficial Codex desktop client for Linux, written in Rust using Iced.

## 0.1.0 — Foundation

Early development. Native desktop interface, Carbon Glass-inspired panels, opacity slider, project directory selection, and a JSONL connection to a local Codex App Server. Conversations are kept in a single live thread while connected. This initial version is read-only and does not grant elevated permissions.

## Run

Install a compatible official Codex CLI binary in a user-owned directory, or use an existing installation. See [Codex](https://github.com/openai/codex). Authenticate with the official `codex login` command. Launch CodeSpace, enter the executable path and a local project directory, then connect. CodeSpace does not collect or store login tokens itself.

Download a successful Linux build from the [Actions tab](https://github.com/kkdslou/CodeSpace/actions), extract the archive, and run `./codespace`. The build runner installs its own dependencies, not those on your PC. Compatibility with your local Linux graphics stack must still be tested.

For developers: `cargo run`.

## Roadmap

- Native folder picker, settings persistence, true compositor transparency and blur.
- In-app sign-in, model and reasoning selection, multiple project threads and history.
- Workspace edits with safe approval prompts, diffs and cancellation.
- AppImage packaging and verified releases.

Not affiliated with OpenAI or GitHub. Codex access is subject to the user's account and applicable limits. No system upgrade or sudo is performed by CodeSpace.
