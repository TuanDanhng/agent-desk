# Ubuntu desktop

The first supported package target is **Ubuntu 24.04 LTS, amd64 (x86-64)** with a graphical desktop. Other Ubuntu versions and architectures are not yet supported. Agent Desk remains a Tauri application using the system WebKitGTK webview.

## Install a release

Download `agent-desk_VERSION_amd64.deb` and its matching `.deb.sha256` from this repository's GitHub Releases. In the download directory:

```sh
sha256sum --check agent-desk_VERSION_amd64.deb.sha256
sudo apt install ./agent-desk_VERSION_amd64.deb
```

Replace `VERSION` with the downloaded version. Use `apt install`, not just `dpkg -i`, so Ubuntu installs required GTK/WebKit and other shared libraries. SHA-256 detects a damaged download; it is not a separate package signature or proof of publisher identity.

Open **Agent Desk** from the applications menu, or run `agent-desk`. No npm commands, separately installed Node, source checkout, or terminal API-key export are required.

### Local CLI setup (recommended)

Install the [official Claude Code CLI](https://code.claude.com/docs/en/setup), then run `claude auth login` once in a terminal outside Agent Desk. Select **Local Claude Code CLI** in the app. Agent Desk checks `~/.local/bin/claude` and `PATH`; if necessary, launch with `AGENT_DESK_CLAUDE_BIN=/absolute/path/to/claude agent-desk`. The package does not install or log in to this CLI for you. Settings and the authenticated `GET /api/cli/status` endpoint report executable availability, not proof that authentication or a model request will succeed.

Agent Desk launches its own CLI sessions directly from Rust, with the CLI's normal configuration/authentication and without `--bare`. It does not attach to an arbitrary terminal session or read/copy login tokens. The CLI decides account access, models, and billing; do not assume a claude.ai subscription grants third-party application entitlement. Local runs use manual permissions with noninteractive prompts: unresolved approvals are denied, never bypassed. GUI permission cards are available for SDK callbacks and Antigravity ACP requests, not unresolved local Claude CLI prompts. See [local CLI setup and permissions](local-cli.md). Native Ubuntu is recommended for an existing host CLI login; Docker runs its own CLI and must not mount host login directories.

### Antigravity CLI (ACP)

Version 0.3.0 also supports your installed official Antigravity `agy` CLI through `agy acp`. Install and sign in through the CLI outside Agent Desk, then select Antigravity in the composer. No app API key is needed: the unchanged harness inherits its normal local authentication. Agent Desk checks `~/.local/bin/agy` and `PATH`; use `AGENT_DESK_AGY_BIN=/absolute/path/to/agy agent-desk` if a desktop launcher cannot find it. The package does not install `agy` or attach to arbitrary terminal sessions.

Each engine has a separate model selector. Antigravity IDs are discovered from `agy models` and depend on your account; Claude aliases and custom model IDs do not guarantee availability. Antigravity ACP permission requests support app allow/deny cards. See [Antigravity setup and terms](antigravity.md): Terms §6's external-interface permission is not blanket approval under all Google policies. No credential extraction, private auth proxying, or quota pooling is involved.

### Codex CLI and custom provider profiles

Version 0.4.0 adds **Local Codex CLI** and saved endpoint/key/model profiles. Install the official Codex CLI and sign in outside Agent Desk. Local mode uses the CLI's own authentication/configuration, without OAuth extraction; the package does not install Codex or establish subscription entitlement. Discovery checks `~/.local/bin/codex` and `PATH`; use `AGENT_DESK_CODEX_BIN=/absolute/path/to/codex agent-desk` if necessary.

In Settings, add a provider's base URL, API key, and optional default model, then explicitly select it for a run. Custom profiles require the installed Codex CLI and an **OpenAI Responses-compatible** endpoint, not generic Chat Completions or the Anthropic Messages protocol. Remote URLs require HTTPS; HTTP is allowed only on loopback. Saving/selecting profiles makes no automatic provider test request. An explicit run sends prompts and relevant project/tool context to the displayed endpoint. Review that destination first.

Profile metadata lives in `providers.json`; each API key lives separately in Secret Service under `service=agent-desk-provider`, `account=<profile-id>`, never in that JSON. Keyring failure has no plaintext fallback. Blank keys while editing preserve the existing key. Delete profiles in Settings to remove their keyring items. Environment-credential mode disables provider persistence.

Codex uses `workspace-write` sandboxing with `approval_policy="never"`; unresolved tool approvals are denied, and Codex has no GUI approval cards yet. Models offer **Default** or an exact custom ID, not a fabricated catalog. A profile's optional default model applies unless a run overrides it. See [Codex and provider setup](providers.md) for compatibility, destination disclosure, credential cleanup, and verification limits.

### Optional API / SDK engine

Choose **API / SDK** if you want the existing API-key engine. Saved keys use Ubuntu's Secret Service desktop keyring, **not** the application data directory. The package installs `libsecret-tools`, `gnome-keyring`, and `dbus-user-session`; GNOME Ubuntu normally provides an unlocked login keyring. Minimal/custom desktops must provide a running session bus and unlock their keyring before saving a key. If unavailable or locked, saving fails without a plaintext fallback. Local CLI and demo mode do not require this keyring setup. An explicitly exported `ANTHROPIC_API_KEY` remains an optional process-only API credential when no saved key is configured. API usage requires your own credentials and may incur provider charges.

Upgrades do not silently load or migrate an old `api-key` file in the application data directory. Settings reports a detected legacy file and offers an **explicit migration**: it first saves the value in the keyring, then removes the old file only after success. A failed migration preserves the file. Do not include application data or credential files in bug reports.

The backend binds only to `127.0.0.1:4317`. Quit another Agent Desk instance if the port is occupied. An intentional alternative can be launched with `AGENT_DESK_PORT=4318 agent-desk`. Closing the last window stops the application's backend, first sending SIGINT and waiting up to ten seconds for shutdown/log flushing before a forced kill. Forced OS termination and process-tree supervision are not guaranteed.

### Updates and removal

Install a newer downloaded `.deb` with the same `sudo apt install ./...deb` command. Remove the application with:

```sh
sudo apt remove agent-desk
```

Removal preserves workspace data and provider metadata under `${XDG_DATA_HOME:-$HOME/.local/share}/agent-desk` (or an explicitly configured `AGENT_DESK_DATA`) **and** separately stored keyring credentials. Delete custom provider profiles in Settings before uninstalling, or remove their `service=agent-desk-provider`, `account=<profile-id>` items through Passwords and Keys; deleting metadata alone does not erase keys. Remove the saved key in Settings before uninstalling, or use your desktop's Passwords and Keys application to remove the Agent Desk item (Secret Service attributes: `service=agent-desk`, `account=anthropic-api-key`). Deleting the application data directory erases local state and any unmigrated legacy file, but does **not** erase the keyring item.

## What the package contains

- `/usr/bin/agent-desk`: the menu/terminal launcher.
- `/usr/lib/agent-desk/agent-desk-desktop`: the Tauri shell.
- `/usr/lib/agent-desk/agent-desk`: the Rust backend.
- `/usr/lib/agent-desk/ui`: production, prebuilt web UI.
- `/usr/lib/agent-desk/bridge`: bridge source, lockfile and production dependencies, including the Linux SDK executable.
- `/usr/lib/agent-desk/node`: the actual Node executable copied from the build environment, not a version-manager wrapper or symlink.
- `/usr/share/applications/dev.agentdesk.desktop` and `/usr/share/icons/hicolor/scalable/apps/agent-desk.svg`: desktop integration.

The launcher sets `AGENT_DESK_SERVER_BINARY`, `AGENT_DESK_UI`, `AGENT_DESK_BRIDGE`, and `AGENT_DESK_NODE` to absolute installed paths, and prepends the private runtime directory to `PATH`. Launching from a menu or unrelated working directory therefore works without a developer shell environment. The private Node does not replace `/usr/bin/node`. Distro shared libraries are **not** bundled: `dpkg-shlibdeps` computes Ubuntu package dependencies for all executable ELF payloads, including Node and SDK executables.

## Build from source

Build natively on Ubuntu 24.04 amd64, with Rust and Node 22+ available. These are **builder** requirements, not end-user setup instructions. Native dependencies can be installed by a machine administrator:

```sh
sudo apt update
sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf dpkg-dev desktop-file-utils ca-certificates git
bash scripts/build-ubuntu.sh
```

The script does not invoke sudo. It installs locked UI dependencies, builds/checks/tests the UI, installs locked production bridge dependencies into a temporary staging directory, builds the backend and tests/builds the Tauri crate with Cargo lockfiles, and constructs a real Debian package with root-owned files. It then extracts the package into a clean temporary directory, imports the SDK using the bundled Node, starts the packaged backend away from the checkout with no accessible session keyring, verifies UI serving, authenticated health and Settings, checks that credential saving fails without plaintext fallback and failed migration preserves legacy data, and tests graceful shutdown. Only after successful verification does it write the `.sha256` file. Output defaults to `dist/`; override the output directory with `AGENT_DESK_PACKAGE_DIR` or the Debian version with `AGENT_DESK_VERSION`.

The builder's Node must be a real amd64 ELF executable, with the official distribution `LICENSE` beside its `bin` directory (the official tarball and setup-node layout). CI pins Node **22.16.0** via `actions/setup-node` and uses Ubuntu 24.04; it does not fetch a floating Node tarball inside the package script. Local builders choose their own Node, so use the same CI version when reproducing a release. Node version information is included in `/usr/share/doc/agent-desk/node-version`.

## Release pipeline and verification status

`.github/workflows/release.yml` runs on `v*` tags and can be manually dispatched to validate a package without publishing. Release tags must equal `v` plus the backend Cargo version. The Ubuntu build job has read-only repository permissions. It builds and verifies the `.deb`, installs it with apt, creates a disposable HOME and `dbus-run-session`, and unlocks a real `gnome-keyring-daemon` using a test-only password through stdin. The packaged backend's actual authenticated Settings API must save a key without creating `data/api-key`; `secret-tool lookup` verifies its value, a backend restart verifies persistence, and API removal must remove the keyring item. A separate legacy-file case verifies no silent import, explicit migration, plaintext deletion only after successful storage, and preservation of unrelated workspace data. No host/login keyring is used. CI then opens the installed Tauri window under an isolated D-Bus session and Xvfb/Openbox in credential-environment mode with no terminal credentials (so no keyring is required), closes it through the window manager, checks that the backend was reaped, and uninstalls the package. The separate default backend verification covers an unavailable Secret Service and fail-closed writes. No sandbox or webview security controls are disabled. Only a successful build/install/smoke job unlocks the separate release job with `contents: write`; that job checks SHA-256 before uploading the `.deb` and checksum to a GitHub release. It publishes no Docker or tar distributions.

Version 0.4.0 was built in an isolated Ubuntu 24.04 amd64 container using the existing Ubuntu builder image and Node 22.16.0. Verification passed for the Tauri crate's two unit tests, packaged Node/SDK import, UI serving, authenticated health/Settings, no-key launch with unavailable Secret Service, fail-closed credential writes, legacy-data preservation, and graceful backend shutdown. After apt installation, the real Tauri window opened under Xvfb/Openbox, closed through the window manager, and reaped its backend with no remaining listening port. A separate disposable HOME and real Secret Service passed API-key save, restart persistence, removal, and explicit migration checks. The installed provider API also passed synthetic-key save, blank-key edit preservation, replacement, restart persistence, deletion, and actual distinct Secret Service item lookups, with no keys in profile metadata/API responses and no provider inference requests. Apt removal then removed the launcher. No host installation was performed and no WebView security controls were disabled. Container desktop-portal/graphics warnings did not fail the window lifecycle test.

Offline fake-CLI integration covers streaming and app-managed session resume without an API key or paid model request. This does not establish real-user login, subscription entitlement, or live model execution. Final CI release validation remains a separate gate; these local checks do not publish a release.

For the localhost token contract and webview security boundary, see [desktop/README.md](../desktop/README.md). This shell has no custom shell/API privileges, Tauri invoke commands, or filesystem permissions exposed to the web UI.
