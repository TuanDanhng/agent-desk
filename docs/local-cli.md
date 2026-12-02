# Local Claude CLI

Agent Desk 0.2.0 uses your installed Claude Code CLI as its primary engine. The application launches its own CLI sessions directly from Rust, streams their output, and resumes only sessions it created. It does not attach to an arbitrary running terminal session.

## Setup on Ubuntu

1. Install the official CLI using the [Claude Code installation instructions](https://code.claude.com/docs/en/setup).
2. In a terminal outside Agent Desk, run `claude auth login` once and complete the CLI's login flow.
3. Open Agent Desk, choose **Local Claude Code CLI**, select a project, and create a task. Settings reports CLI availability; the authenticated local API exposes the same check at `GET /api/cli/status`.

No API key is required by Agent Desk for this mode. The CLI decides which authentication, account access, models, and billing apply. A claude.ai subscription is not a guarantee of entitlement for third-party application use; follow the CLI's current terms and account requirements. Agent Desk does not read, copy, export, or manage CLI login tokens and does not perform login inside the GUI. Existing CLI environment credentials may affect the CLI's own authentication choice.

## Finding the executable

The application checks `~/.local/bin/claude` and `PATH`. If a desktop launcher cannot find your installation, start Agent Desk with an absolute executable override:

```sh
AGENT_DESK_CLAUDE_BIN=/absolute/path/to/claude agent-desk
```

The executable must be installed and runnable by your desktop user. Restart the app after changing its launch environment. Status checks run `claude --version` and `claude auth status --json`, exposing only the version and signed-in state, not credentials. Neither executable availability nor a signed-in result proves entitlement or that a paid model request will succeed.

## Configuration and permissions

Local mode inherits the CLI's normal user and project configuration and authentication; it does not use `--bare`. Use only trusted projects and review their CLI settings. This is not an OS sandbox.

Runs use `--permission-mode manual` and `--permission-prompts none`: operations already permitted by the CLI configuration can run, while unresolved approval requests are denied rather than bypassed. Local mode does not offer GUI permission cards. If a task requires an approval that cannot be resolved, review the request in a terminal and configure narrowly scoped permissions before retrying; do not disable permission checks to make the task proceed.

**API / SDK** remains an optional engine. Its GUI permission cards handle only requests sent to the SDK approval callback. Its API key can be stored in the Ubuntu desktop keyring or supplied through the supported runtime environment/secret-file options. Those API credentials are separate from CLI login.

## Docker and verification

For an existing host CLI installation and login, use the native Ubuntu application. A Docker deployment runs its own CLI inside the container and does not inherit the host installation or login. Do not mount host login/token directories into the container. See the [Docker guide](docker.md) for container setup.

Offline tests use a fake CLI to check process arguments, streaming, session resume, cancellation, and failures without a paid model request. They do not validate a real user's authentication, subscription access, or model execution.
