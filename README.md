# CodeSpace 0.14.0 — development preview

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

Download a successful Linux build from [Actions](https://github.com/kkdslou/CodeSpace/actions), extract ZIP and tar.gz, and run ./codespace. The tarball requires an existing compatible official [Codex CLI](https://github.com/openai/codex). The AppImage includes a pinned official Codex engine; its executable is available through the default `codex` setting. Enter its path, connect, sign in through the browser, select a directory and start a new chat.

No system upgrades or sudo are performed by CodeSpace. Runtime library and compositor compatibility, real sign-in, and live agent behavior still need testing on the target machine. API support depends on the installed CLI version. History shows the most recent 60 threads and up to 50 resumed turns when pagination is supported; older entries are not yet browsable. Only one active turn is supported by the UI. The command console does not support shell quoting or interactive stdin.

## Development

cargo test
cargo run

MIT license. Not affiliated with OpenAI or GitHub. Account access and rate limits are enforced by the official engine. Fully interactive terminal, native folder picker, broader history pagination and compositor-specific blur remain planned.

## AppImage (Linux x86_64)

Download the CodeSpace-AppImage-x86_64 artifact from a successful [Linux build](https://github.com/kkdslou/CodeSpace/actions). Extract the ZIP, then:

```sh
sha256sum -c CodeSpace-0.14.0-x86_64.AppImage.sha256
chmod +x CodeSpace-0.14.0-x86_64.AppImage
./CodeSpace-0.14.0-x86_64.AppImage
```

If FUSE is unavailable, use `./CodeSpace-0.14.0-x86_64.AppImage --appimage-extract-and-run`. No sudo or system upgrade is required by the application. The AppImage includes the unmodified official Codex 0.175.0 Linux package (Apache-2.0; upstream license and notice included). Select the default `codex` executable to use it, or enter an absolute path to your own compatible installation. Credentials stay with the official engine. GPU drivers, desktop integration, sign-in and real workspace operations still require target-system testing.

## Appearance and updates

White/red default with selectable accent and base colors, local PNG/JPEG/WebP backgrounds, debounced blur and dimming, and opaque low-power mode. Wallpaper is copied to the local config directory; preferences survive restarts. Account credentials remain managed by Codex. Automatic connection restores the most recent project. Update discovery reads public GitHub releases; installation stays manual. Native file picker uses installed kdialog or zenity with manual path fallback.

## Interface refinement

All buttons, inputs and menus use adjustable rounded corners. Settings live in the sidebar; the main navigation only contains Chat, Changes and Console. Additional preferences: custom hexadecimal colors, interface scale, conversation font and size, sidebar width and visibility, layout spacing, panel borders, wallpaper fit, and optional persistent connection status. Changes are saved locally; account tokens remain managed by Codex. No automatic replacement of the running AppImage is enabled.

## Responsive themes

White, Gray and Black presets; visual swatches, HSV sliders, preview and HEX entry. The theme is cached instead of reconstructed on every update. Compact windows use a full-width sidebar drawer; wallpaper decoding and effects do not run on resize. Idle polling is slower, event batches have a time budget, and long transcripts initially render the latest 24 KB with an explicit Show earlier control (Copy retains the full buffered transcript). Desktop resize performance still requires measurement on the target GPU and compositor.

## Settings center

Thirteen grouped pages: account/login, usage, models, general, appearance, workspace, performance, archived chats, local data/privacy, installed plugins, MCP inventory, updates and diagnostics. Account and quota information are server-provided. Archive/restore and rename use official Codex RPCs. Integration pages are read-only inventories. Clearing recents does not remove project files. Official account controls, billing, voice and cloud computer are not implemented in this unofficial client. Local settings are independent of the AppImage.

## Customization and hardening

Layout presets, panel colors, border thickness, control padding, wallpaper saturation and optional chat controls. Recent-project storage can be disabled. Local settings and wallpapers use bounded reads, private atomic writes and regular-file validation. Engine frames have size limits; login links use parsed HTTPS origins; update checks restrict protocols. These changes are not a complete security audit; upstream sandbox, dependencies and live UI behavior require further testing.

## Model and application updates

The model catalog refreshes on connection, account changes and every five minutes when idle, including pagination (up to ten pages). The catalog is supplied by the bundled Codex engine and may be cached; it is not proof of account entitlement. New engine builds can be distributed with CodeSpace releases. AppImage update checks run at launch and hourly while the app is open, with an opt-in automatic installation toggle. Downloads are restricted to HTTPS and matched against GitHub's asset SHA-256 digest, size and AppImage header. Installation replaces the original user-owned AppImage atomically, keeps one private non-executable rollback copy and restarts the application. Checksums are not independent cryptographic publisher signatures. No sudo, no system package upgrades, no background service. Update checks require curl on the host. Rollback copies are stored in the CodeSpace configuration directory under updates/previous.AppImage, not next to the launcher. Updates cannot be installed from extracted directories without a valid APPIMAGE path.

## Profiles and modes

Choose Codex or GPT · Web. GPT · Web opens the official ChatGPT in the system browser; it is not a native ChatGPT integration and the browser's accounts are independent. Three Codex profiles can retain their own credentials and history using Codex home directories. Profile 1 preserves the existing Codex home; profiles 2 and 3 use separate private local directories and the official file credential store. Only one profile is active, switching is manual and blocked during active turns or sign-in. No automatic account rotation or pooling of quotas. Model preferences and recent project lists follow the selected profile; UI preferences are global. No credentials are copied into CodeSpace settings. Live sign-in and profile isolation require testing with real accounts. Native GPT integration would require the documented Sign in with ChatGPT OAuth flow and separate authorization for inference.

## Updater restart fix

Version 0.14.0 is the bootstrap for automatic restart: download and launch it manually once if coming from 0.12/0.13. For future versions, the updater preserves the original AppImage path (including its filename), verifies the download, replaces the file atomically and saves one private rollback copy. The AppRun supervisor waits for the old UI to exit and launches the updated file with the original host PATH and library environment. No new visible desktop file is created. You may name the launcher CodeSpace.AppImage to avoid stale version labels. Active tasks, login, photo processing and unsent prompts block installation. CI exercises file replacement and a simulated restart; real FUSE/desktop restart must still be tested on the target machine.

## Account selector (0.15.0)

Only ChatGPT identities returned by the official Codex account/read RPC are listed. The protocol reports email, workspace, plan and optionally user ID, not a personal display name; labels use the email local part (full email when enabled), or reported workspace. Existing inactive homes are discovered through read-only account queries. Saved labels indicate previously observed identities, not a guarantee that the session is still valid; switching restarts the engine for that home and rechecks the account before chats can be used. Sign out removes the saved entry. No token copying or account rotation, and ChatGPT Web remains separate. Active profile and local preferences persist; the first profile preserves the existing Codex home. Real multi-account sign-in needs desktop testing.

## Account isolation (0.16.0)

The sidebar shows only the currently selected account label; account switching, adding and sign-out remain under Settings > Account. Codex processes use explicit separate state and SQLite directories and do not inherit OpenAI or Codex credential/environment overrides. The first slot keeps the normal ~/.codex directory for compatibility; slots 2 and 3 use their own private directories and file credential storage. If a slot's owner changes or signs out, its active project/model preferences and in-memory context are cleared, without touching other slots. Discovery is explicit, not performed automatically on startup. The application does not copy tokens or share chat history between accounts. Same operating-system users are not separate security principals, and these changes do not isolate the app from malicious code running under the same Unix user. The official service still knows the device and enforces account and plan policies. Users with a custom CODEX_HOME will need to choose their account again; existing files are not removed.

## Native GPT preview (0.17.0)

GPT mode now offers native text conversation using the documented Sign in with ChatGPT open-source OAuth flow, the public Responses API, and account-specific model discovery. It opens the official browser authorization page, validates state, PKCE, signed identity token, nonce and the granted ChatGPT plan scopes. GPT and Codex have independent account registries (up to three saved registrations each; no automatic association, switching or quota pooling). GPT uses no Codex tokens, API keys, workspace access or shell tools. The current implementation keeps OAuth credentials and conversations only in memory; the nonsecret client registration and display identity persist, allowing reconnecting after restart or expiry. No automatic token refresh or server-side ChatGPT history synchronization is implemented. Sign-out clears that GPT slot and attempts session revocation; remote revocation is reported separately. Text responses are consumed as SSE and displayed on completion. Eligibility and permission are controlled by OpenAI. CI tests protocol parsing and slot separation with synthetic data; real OAuth and inference require an eligible account and explicit consent. Official docs: https://developers.openai.com/siwc/token-sharing-open-source .

## Chat history (0.18.0)

Codex shows local threads visible to the current account across projects, with refresh on connection and periodic idle refresh, pagination and read-only resume using the thread's original local folder. Cloud tasks remain on the official website. GPT conversations in CodeSpace now persist locally in private account-bound files, and reload after verified sign-in. In GPT mode choose Import browser chats, select a conversations JSON file from the official ChatGPT data export, confirm it belongs to the active account and import. The chosen text branch is imported as a read-only snapshot; reimport updates matching IDs. Continue as local copy creates an independent local conversation, never changes the original browser chat. Import excludes tools, hidden messages and attachments; size limits apply. The export file is not itself cryptographic proof of ownership. OAuth does not grant website conversation-history access, so this is not live browser or cloud synchronization. No browser cookies or internal endpoints are used. Local history is not encrypted against other software running as the same OS user. GPT credentials remain memory-only. See https://help.openai.com/en/articles/7260999-exporting-your-chatgpt-history-and-data and https://developers.openai.com/siwc/quickstart.

## Account connection recovery (0.19.0)

Codex account/read is rechecked while sign-in is pending; browser completion invalidates older pending account reads. The sign-in page opens automatically, and Check login retries verification. The official device-code flow is available only when enabled by OpenAI/account policy. Temporary signed-out responses no longer erase saved profile metadata or recent-project preferences. Unverifiable identities remain locked rather than exposing another account's history. Sign-in controls remain visible in the chat area; disconnected composer is hidden. Real browser callback and multi-account authorization require testing on the target device.

AppImage packaging derives its output name and smoke-test version from Cargo.toml, preventing obsolete version checks. Regression tests cover pending sign-in and stale account responses.

## Codex-only mode (0.20.0)

The separate GPT integration is no longer compiled or displayed. Existing GPT history files are not deleted. General chat uses the official Codex engine with a private empty working directory per slot, read-only sandbox and no automatic workspace write permission. The first message starts a thread and sends the prompt after the engine returns a thread ID. Named projects are stored separately for each account; add multiple folders, create a subfolder, edit a project, or remove its list entry without deleting files. The first folder is the working directory and selected roots are used for explicitly enabled workspace writes, without network access. Whole disks and broad or protected directories are intended for read-only work. This is not an OS-level isolation guarantee. The previous recent folders remain available in the project form. A verified Codex account is still required.

## Context actions (0.21.0)

Right-click a chat or project to expand its contextual actions beneath the row. Rename, Archive/Restore and Delete are available when idle, with confirmation before deletion. Chat actions use the official Codex thread RPC for the selected ID; deleting or archiving a different thread does not close the active chat. Project archives are local per account and keep their folders and chats unchanged; removal deletes only the project list entry. Restore via Settings > Archive. Actual desktop interactions require testing.

## Composer and quota indicators (0.22.0)

The multiline editor supports paste, selection and newlines, with Ctrl+Enter or Send to submit. The client draft limit is 512 KiB (previously 64 KiB); larger pastes are rejected visibly without replacing the existing draft. The model's context and service limits still apply. Sidebar meters show remaining percentage only for actual 300-minute and 10080-minute quota windows returned by Codex, with unavailable values shown as a dash. Refresh on account verification, idle minute ticks and usage notifications. No quota values are invented.

## Reliable long-prompt input (0.23.0)

Paste via Ctrl+V or the Paste button, including a fallback to installed wl-paste/xclip if the native clipboard returns no text. No clipboard polling. Load text imports a user-selected UTF-8 text/Markdown file without sending it automatically. Enter sends; Shift+Enter inserts a newline. Draft editing is independent of a running Codex turn after the request is acknowledged. A draft is preserved when the engine disconnects or the first turn request is rejected; account changes still clear the previous account context. The 512 KiB local size limit remains separate from model context limits. Regression tests exercise multiline Unicode paste, thread creation, turn/start payload and rejection recovery with a mock transport; the real desktop clipboard and authenticated network request require target-machine testing.

## Chat layout and plugin controls (0.24.0)

Messages are rendered from structured Codex items. User messages appear on the right, Codex on the left; each has Copy. Open/send jumps to the newest message. Toolbar +/- and percentage reset provide 50–200% UI zoom. Plugin catalog uses official RPCs with explicit confirmation, honors server availability and installation-interstitial requirements, and supports install/uninstall and user-config enable/disable for supported IDs. External auth/custom marketplaces are not automated. Permission requests are shown; scoped file-change approvals are grantable, command escalation and extra network/filesystem grants remain blocked. Desktop and authenticated catalog operations require testing.

Permission review can grant explicit project-scoped filesystem paths for the current turn, with canonical path checks and no network/session-wide grants. File change approvals are revalidated on confirmation; paths escaping the selected project or targeting protected metadata remain denied.

## Scoped network permissions (0.25.0)

Workspace writes remain opt-in and limited to validated project roots. The Network access for next request control requires a second explicit confirmation and applies to the next submitted turn only. Subsequent turns explicitly specify networkAccess=false unless newly confirmed. Switching accounts or projects and disabling writes clears the option. No OS elevation, unrestricted filesystem access, permanent network grant, or platform policy override is introduced. Network access can transmit readable data, so use trusted projects and sources. System package installation remains a separate user-controlled action.

## Live activity (0.26.0)

Activity is derived from actual app-server item and plan notifications: commands, file paths, tools, search, plan statuses, elapsed time and exit codes. The compact activity panel has expandable details; no private reasoning text is displayed. Console opens at the latest output, follows new output until manually scrolled up, and has Latest and Copy log actions. Existing thread command output is reconstructed when the engine returns historical items. Output remains bounded and is cleared on account/chat changes, not each turn. Manual console execution remains read-only. Desktop scrolling and authenticated event delivery need target-machine testing.

## Activity details scrolling (0.27.0)

The activity list is chronological, with the newest entries at the bottom. Opening Details or returning to Chat with Details expanded requests scrolling to the bottom. New activity follows the bottom unless the user scrolls up; Latest resumes following. Chat and activity scrolling are independent. Desktop verification is still required.

## Development mode (0.28.0)

After selecting a scoped project and enabling workspace writes, the user can explicitly enable Development mode for the current chat. This keeps sandboxed network access available across turns until disabled or the chat/project/account changes. External command escalation requests are declined automatically in this mode (not approved); other supported scoped approvals remain explicit. Blocked actions in normal mode offer Continue without escalation rather than a disabled approval button. New and resumed project threads receive instructions to use supported in-workspace managed commands, local caches, incremental builds and checkpoints instead of detached system services. Timed-out metadata requests no longer disconnect active work. System package installation and system configuration remain separately user-controlled; builds requiring access beyond the workspace may still need user assistance. Tests exercise consent and denial with mock RPCs, not real Gecko compilation.

## Compact chat and navigation (0.29.0)

Assistant text items belonging to the same turn are displayed together in one growing bubble; raw item IDs and content are retained for streaming reconciliation and history replay. The composer grows from one to five lines and uses compact actions. Permission controls are collapsed by default, with the active permission mode visible and pending consent always expanded. No permissions or approval policy are changed. The navigation uses separate Projects and Chats headings, shortened titles and a suffix for identical previews; distinct chat IDs are never deleted or merged. Cloud and Archive remain accessible at the bottom. Activity collapses to a compact status row. Desktop layout and real streaming still need testing on the target system.
