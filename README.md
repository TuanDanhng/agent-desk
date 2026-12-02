<p align="center"><img src="assets/logo.svg" width="96" alt="Agent Desk logo"></p>

# Agent Desk

A local-first workspace for coding-agent tasks, conversations, approvals, and Git review.

**Version 0.4.0 · early alpha.** Use your locally installed Claude Code CLI, Codex CLI, or Antigravity `agy` through its official ACP interface; custom endpoint/key/model profiles use Codex's OpenAI Responses-compatible provider interface. The Claude API / SDK engine remains optional. Ubuntu 24.04 amd64 packages bundle the desktop, backend, frontend, and optional SDK runtime, but not a host CLI installation or login. Release assets are published only after package checks; see release notes for the exact verification scope. CLI and SDK lifecycle tests run offline; real-user authentication and paid model execution are not end-to-end verified.

![Agent Desk workspace in deterministic demo mode](docs/workspace.png)

<details>
<summary>Ubuntu desktop: first-run engine setup</summary>

![Installed Ubuntu app with local engine settings](docs/ubuntu-desktop.png)

</details>

## What works

- Projects and tasks with persistent SQLite sessions and per-session drafts.
- An attention inbox for pending permissions, failed sessions, and tasks awaiting review.
- Streaming text, fenced code blocks, copy controls, and tool output.
- Explicit allow/deny and interruption controls.
- Git baseline/current status, raw tracked diff, and untracked file names.
- Restart recovery: interrupted sessions are not silently replayed.
- One active run per project to prevent concurrent agents editing the same working tree.

## Install and use

End users do not need npm, Rust, or a source build.

- **APT preview channel:** [add the signed repository once](docs/apt.md), then update with `sudo apt update && sudo apt install --only-upgrade agent-desk`.
- **Ubuntu 24.04 amd64 desktop:** download the `.deb` from [Releases](https://github.com/TuanDanhng/agent-desk/releases), install it, and launch **Agent Desk** from Applications. See [Ubuntu installation](docs/ubuntu.md). A package is available only after its release build and installation checks pass.
- **Docker:** use the container distribution with a persistent data volume and an explicitly mounted project folder. See [Docker guide](docs/docker.md). Tools run inside the container, not directly on the host.

**Local Claude CLI is the primary engine.** Install the official Claude Code CLI and run `claude auth login` in a terminal outside the app once. Agent Desk detects `~/.local/bin/claude` or `PATH`; an absolute `AGENT_DESK_CLAUDE_BIN` override is available. The CLI controls authentication and account access; no API key is required by Agent Desk for local mode. See [local CLI setup and permissions](docs/local-cli.md).

**Claude API / SDK is optional.** On Ubuntu, Settings can save its API key in the OS Secret Service/GNOME Keyring, with no plaintext-file fallback. Docker uses runtime environment or mounted secret credentials instead of desktop keyring storage. API requests may incur provider charges. Demo remains available without credentials.

Application logs rotate daily, retain seven files, and omit credentials, prompts, and tool payloads. See [logging and troubleshooting](docs/logging.md).

## Build from source (developers)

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

## Engines and models

Each engine has its own model selector. Claude engines accept CLI/SDK aliases and custom model IDs; listed aliases do not guarantee your account has access. Antigravity model IDs come from the installed `agy models` command and are account-dependent. Codex and custom providers offer Default/custom IDs only; a profile's optional model is the default unless the run overrides it. A blank/default choice otherwise leaves model selection to the engine. Availability checks and model discovery are not proof that a paid request will succeed.

### Local Codex and custom providers

Install the official Codex CLI and sign in through its own CLI outside Agent Desk, then select **Local Codex CLI**. Agent Desk launches the installed executable with its normal local authentication; it does not extract OAuth tokens or promise subscription entitlement. Set `AGENT_DESK_CODEX_BIN` to an absolute executable path if automatic discovery cannot find it.

For an external or local endpoint, save a provider profile in Settings with its name, base URL, API key, and optional default model, then explicitly select that profile for a run. **This requires the installed Codex CLI and an OpenAI Responses-compatible endpoint**; generic Chat Completions and the Anthropic Messages protocol are not supported by this adapter. Remote endpoints require HTTPS; HTTP is allowed only on loopback. Profile metadata is stored in `providers.json`, while each key is stored separately in Secret Service by profile ID. Saving or selecting a profile makes no automatic provider test request. Explicit runs send prompts and relevant project/tool context to the selected destination; review the displayed endpoint first.

Codex runs use `workspace-write` sandboxing and `approval_policy="never"`: tools needing approval are denied, not auto-approved. There are no Codex GUI approval cards yet. Codex and provider model selectors offer **Default** or an exact custom model ID, not an invented catalog; a provider's default model applies unless the run overrides it. See [provider setup and boundaries](docs/providers.md).

### Local Antigravity CLI (ACP)

Install and sign in to the official Antigravity `agy` CLI outside Agent Desk, then select the Antigravity engine. Agent Desk starts `agy acp` with inherited local CLI authentication; it does not request an app API key or attach to an arbitrary terminal. The official ACP permission requests appear as allow/deny cards. See [Antigravity setup and boundaries](docs/antigravity.md), including the limited scope of [Antigravity Terms §6](https://antigravity.google/terms): use of an unchanged harness through its external interface is not blanket approval under every Google policy.

### Local Claude CLI (default)

Install the [official Claude Code CLI](https://code.claude.com/docs/en/setup), run `claude auth login` outside Agent Desk, then select **Local Claude Code CLI** in the composer. Rust launches the installed executable directly, with normal CLI configuration and authentication; it does not use `--bare` or read/copy login tokens. The CLI decides account access and billing. A claude.ai subscription does not by itself establish entitlement for third-party use.

Only sessions created by this application are managed; it does not attach to arbitrary terminal sessions. Local mode uses manual permissions with noninteractive prompts: unresolved approvals are denied, not bypassed. GUI permission cards are available for SDK callbacks and Antigravity ACP requests, not unresolved local Claude CLI prompts. See [local CLI setup](docs/local-cli.md) for discovery, permissions, and Docker limitations. `GET /api/cli/status` reports executable availability through the authenticated local API, not proof of model access.

### Claude API / SDK (optional)

```bash
npm --prefix bridge ci
export ANTHROPIC_API_KEY='your-api-key'
cargo run --locked
```

Select **API / SDK** after configuring its key in Settings or through the environment. API usage is billed by the provider. Keep credentials outside the repository.

The optional bridge uses the official Claude Agent SDK in a small Node.js process. Rust owns storage, task state, process supervision, and the local HTTP API. The bridge uses documented SDK permissions and resume support, not terminal scraping. See [bridge/README.md](bridge/README.md). Permission cards appear for requests the SDK sends to its approval callback, not necessarily every read or tool call. AskUserQuestion input editing is not supported by the boolean approval protocol yet.

## Desktop shell

See [Ubuntu installation](docs/ubuntu.md) for the packaged app and [desktop/README.md](desktop/README.md) for Tauri development. The shell loads the authenticated loopback UI; it is not an IPC-only implementation. The package includes its backend, UI, bridge, and Node runtime.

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
        ├── Installed Claude CLI ─── normal CLI config/auth + local tools
        ├── Installed Codex CLI ─── own CLI auth or explicit Responses provider profile
        ├── Installed Antigravity CLI ─── official ACP + inherited CLI auth
        └── Optional Agent SDK bridge ─── local tools + provider API
```

The server defaults to `127.0.0.1`; Docker explicitly binds inside its container and publishes only to host loopback. It is not intended for remote access. A per-launch bearer token protects API routes. HTTP responses include a restrictive content-security policy; conversation HTML is not executed. The optional desktop shell grants no custom IPC commands.

Git review is repository-wide, not attribution: existing edits can appear in the diff. Tool output is displayed as evidence, not inferred as a passing test. Git output is bounded at 150 KB; oversized bridge events are rejected. Event requests are paginated, but the UI currently retains loaded history in memory; very long conversations are not virtualized yet.

Local database data includes prompts, tool requests, and outputs in plaintext. Use only trusted projects, protect the data directory, and do not treat a worktree, UI approval, or the SDK bridge as an OS sandbox. Forced process termination may leave tool descendants; inspect unexpected background processes before retrying an interrupted operation.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `AGENT_DESK_DATA` | `$XDG_DATA_HOME/agent-desk` or `~/.local/share/agent-desk` | Local database directory |
| `AGENT_DESK_PORT` | `4317` | Loopback server port; `0` selects a free port in browser mode |
| `AGENT_DESK_UI` | Source checkout's `ui/dist` | Built frontend directory |
| `AGENT_DESK_BRIDGE` | Source checkout's `bridge/src/index.mjs` | SDK bridge entry point |
| `AGENT_DESK_NODE` | `node` | Packaged bridge runtime executable |
| `AGENT_DESK_CLAUDE_BIN` | `~/.local/bin/claude`, then `PATH` | Absolute installed CLI executable override |
| `AGENT_DESK_CODEX_BIN` | `~/.local/bin/codex`, then `PATH` | Absolute installed Codex CLI executable override |
| `AGENT_DESK_AGY_BIN` | `~/.local/bin/agy`, then `PATH` | Absolute installed Antigravity `agy` executable override |
| `AGENT_DESK_BIND` | `127.0.0.1` | Explicit `0.0.0.0` is reserved for container networking |
| `AGENT_DESK_CREDENTIAL_STORE` | `keyring` | Docker sets `environment` to disable persistent credential writes |
| `ANTHROPIC_API_KEY` | Unset | Runtime environment fallback |
| `ANTHROPIC_API_KEY_FILE` | Unset | Protected regular file containing a runtime key (0400/0600) |

Developer binaries default to paths in their build checkout. The Ubuntu package and Docker image configure installed resource paths automatically.

## Next milestones

- Authenticated live-engine integration testing with an explicit usage budget.
- Broader Ubuntu hardware, WebView, and input-method compatibility testing.
- Long-history virtualization and finer-grained tool-result presentation.
- Git worktree isolation before parallel runs within one project.

## License

MIT. Engine SDKs and dependencies retain their respective licenses and terms. Agent Desk is an independent project, not an Anthropic product.
