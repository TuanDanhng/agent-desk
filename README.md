# Agent Desk

A local-first workspace for coding-agent tasks, conversations, approvals, and Git review.

**Status: early alpha.** The Rust backend and browser workflow are tested in deterministic demo mode. The Claude bridge has offline lifecycle tests; authenticated model execution is not yet end-to-end verified. The optional Tauri shell is experimental and has not been built on this machine because Linux desktop development libraries are missing.

![Agent Desk workspace in deterministic demo mode](docs/workspace.png)

## What works

- Projects and tasks with persistent SQLite sessions and per-session drafts.
- An attention inbox for pending permissions, failed sessions, and tasks awaiting review.
- Streaming text, fenced code blocks, copy controls, and tool output.
- Explicit allow/deny and interruption controls.
- Git baseline/current status, raw tracked diff, and untracked file names.
- Restart recovery: interrupted sessions are not silently replayed.
- One active run per project to prevent concurrent agents editing the same working tree.

## Quick start

Requires Rust 1.93+, Node.js 22+, npm, and Git. No model key is needed for demo mode.

```bash
npm --prefix ui ci
npm --prefix ui run build
cargo run --locked
```

Open the `AGENT_DESK_URL` printed at startup. It contains a local access token: do not share it or publish terminal output containing it.

1. Add an existing project directory.
2. Create a task.
3. Keep **Demo · no AI** selected and send a message.
4. Allow or deny the simulated inspection, then review the task.

The demo makes no network model calls, runs no inspection commands, and modifies no project files. It exercises the application's event and approval flow.

## Claude engine

```bash
npm --prefix bridge ci
export ANTHROPIC_API_KEY='your-api-key'
cargo run --locked
```

Select **Claude** in the composer. API usage is billed by the provider. Keep credentials outside the repository; no API keys are collected through the UI. Subscription login reuse is not provided.

The bridge uses the official Claude Agent SDK in a small Node.js process. Rust owns storage, task state, process supervision, and the local HTTP API. The bridge uses documented SDK permissions and resume support, not terminal scraping. See [bridge/README.md](bridge/README.md).

Only sessions created by this application are managed. It does not attach to arbitrary running terminal sessions. Permission cards appear for requests the SDK sends to its approval callback; they are not a promise that every read or tool call requires approval. AskUserQuestion input editing is not supported by the boolean approval protocol yet.

## Desktop shell

See [desktop/README.md](desktop/README.md) for Tauri prerequisites and development commands. The shell currently loads the same authenticated loopback UI; it is not an IPC-only implementation and is not yet a distributable installer. The browser mode is the verified launch path.

## Checks

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
python3 -I tests/smoke.py
npm --prefix ui run check
npm --prefix ui test
npm --prefix ui run build
npm --prefix bridge run check
npm --prefix bridge test
```

Optional browser check, using an already installed Playwright module and Chrome:

```bash
PLAYWRIGHT_MODULE=/absolute/path/to/playwright/index.mjs \
CHROME_PATH=/usr/bin/google-chrome node tests/browser.mjs
```

Browser checks cover project/task creation, a demo denial, review, draft persistence, console errors, and a narrow viewport. Real Vietnamese input-method testing with IBus/Fcitx5 remains a manual release gate; composition-aware keyboard handling is unit-tested, but this is not a guarantee for every WebView or IME.

## Architecture

```text
Svelte / TypeScript UI
        │ authenticated loopback HTTP
Rust / Tokio / Axum ─── SQLite
        │ JSONL child process
Official Agent SDK bridge ─── local tools + provider API
```

The server binds only to `127.0.0.1`; it is not intended for remote access. A per-launch bearer token protects API routes. HTTP responses include a restrictive content-security policy; conversation HTML is not executed. The optional desktop shell grants no custom IPC commands.

Git review is repository-wide, not attribution: existing edits can appear in the diff. Tool output is displayed as evidence, not inferred as a passing test. Git output is bounded at 150 KB; oversized bridge events are rejected. Event requests are paginated, but the UI currently retains loaded history in memory; very long conversations are not virtualized yet.

Local database data includes prompts, tool requests, and outputs in plaintext. Use only trusted projects, protect the data directory, and do not treat a worktree, UI approval, or the SDK bridge as an OS sandbox. Forced process termination may leave tool descendants; inspect unexpected background processes before retrying an interrupted operation.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `AGENT_DESK_DATA` | `$XDG_DATA_HOME/agent-desk` or `~/.local/share/agent-desk` | Local database directory |
| `AGENT_DESK_PORT` | `4317` | Loopback server port; `0` selects a free port in browser mode |
| `AGENT_DESK_UI` | Source checkout's `ui/dist` | Built frontend directory |
| `AGENT_DESK_BRIDGE` | Source checkout's `bridge/src/index.mjs` | SDK bridge entry point |
| `ANTHROPIC_API_KEY` | Unset | Enables live engine when bridge dependencies are installed |

The binary defaults to paths in its build checkout. Set the UI/bridge paths explicitly when moving it; packaging these resources is future work.

## Next milestones

- Authenticated live-engine integration testing with an explicit usage budget.
- Verified Tauri build, native lifecycle cleanup, and installable Linux package.
- Long-history virtualization and finer-grained tool-result presentation.
- Git worktree isolation before parallel runs within one project.

## License

MIT. Engine SDKs and dependencies retain their respective licenses and terms. Agent Desk is an independent project, not an Anthropic product.
