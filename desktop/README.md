# Agent Desk desktop shell

For the installable Ubuntu 24.04 amd64 `.deb`, build/release instructions and
verification status, see [docs/ubuntu.md](../docs/ubuntu.md). End users do not
need npm or a source checkout. The remainder documents the shell's development
and security contract.

This is a standalone Tauri 2 Rust crate, not part of the backend build. It embeds
**the existing localhost web UI**, not an IPC-native frontend. No UI assets are
copied here and no backend, UI or bridge changes are required by this crate.

## Prerequisites and run

Install Rust and the [Tauri system prerequisites](https://v2.tauri.app/start/prerequisites/).
On Debian/Ubuntu with the relevant packages available:

```sh
sudo apt update
sudo apt install build-essential pkg-config libglib2.0-dev libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf
```

Linux uses the system WebKitGTK webview and requires a graphical desktop session.
Windows needs the MSVC toolchain and WebView2; macOS needs Xcode command-line tools.
This shell has not been compiled or run on those platforms.

From the repository root, once the backend executable is available:

```sh
cargo build --release
AGENT_DESK_SERVER_BINARY="$PWD/target/release/agent-desk" \
  cargo run --manifest-path desktop/Cargo.toml
```

Alternatively, build the shell and put `agent-desk` (`agent-desk.exe` on Windows)
in the same directory as `agent-desk-desktop`:

```sh
cargo build --release --manifest-path desktop/Cargo.toml
cp target/release/agent-desk desktop/target/release/
./desktop/target/release/agent-desk-desktop
```

`AGENT_DESK_SERVER_BINARY` is an executable path, **not a command line**; arguments
and shell interpolation are not supported. Prefer an absolute path. The shell
inherits the current directory and other environment variables for backend data
configuration. Do not run another backend on the same port.

## Backend startup contract

The backend must bind **127.0.0.1 only**, respect `AGENT_DESK_PORT` (default `4317`),
and after it is ready print and flush exactly one stdout line of this form:

```text
AGENT_DESK_URL=http://127.0.0.1:4317/#token=TOKEN
```

`TOKEN` must be nonempty ASCII letters/digits or `-._~` (e.g. hex or unpadded
base64url). The shell validates the exact host, port, root path and token fragment
before opening the webview. A different port can be selected by setting
`AGENT_DESK_PORT` to `1..65535` before launching the shell; that exact value is
passed to the child. There is no port probing or fallback to an existing server.
The backend must fail on a bind conflict, not announce another server's URL.

Startup is limited to 20 seconds, 256 stdout lines and 4096 bytes per line.
On Unix, the shell sends SIGINT to its direct backend child and waits up to ten
seconds for graceful shutdown before killing and reaping it, on startup failure
or normal Tauri exit. Other platforms still kill and reap the direct child.
It is not a process-tree supervisor; forced termination,
SIGKILL, OS crashes and backend-spawned descendants are not covered. Backend
stdout is consumed privately (and drained after startup), stderr is discarded,
and shell errors are generic: the token/URL is never deliberately printed to the
terminal or included in shell diagnostics. This trades backend diagnostics for
not leaking credentials; diagnose the backend separately with appropriate care.
The fragment is still visible to the local webview/frontend and backend process,
not encrypted secret storage; the backend/UI must avoid logging it themselves.

## Security boundary

Only navigation to `http://127.0.0.1:<selected-port>` is allowed; remote origins,
other localhost ports, file URLs, and new windows/popups are blocked. There are no
custom invoke commands, plugins, remote capabilities, or capability files, and
`withGlobalTauri` is false. Do not add broad shell/filesystem permissions.

**Navigation filtering is not a network firewall.** Tauri's navigation hooks do
not filter fetch/WebSocket/subresource traffic from an externally served page.
The trusted backend must send a restrictive Content-Security-Policy for the UI
(including `connect-src`, frame, form and resource restrictions) and must enforce
its token/origin policy. Tauri's asset CSP configuration does not secure these
HTTP responses. Do not load untrusted content or treat this shell as a sandbox
for arbitrary pages. The localhost HTTP/token architecture is temporary, not
native Tauri IPC or a claim of stronger backend isolation.

## Validation and packaging status

```sh
cargo fmt --check --manifest-path desktop/Cargo.toml
cargo check --manifest-path desktop/Cargo.toml
cargo test --manifest-path desktop/Cargo.toml
```

In the implementation environment, `cargo fmt` succeeded. `cargo check` stopped
in `glib-sys` because `pkg-config` could not find `glib-2.0 >= 2.70`; independent
checks also could not find `gtk+-3.0` or `webkit2gtk-4.1`. Thus the complete Tauri
crate, its integrated tests and a real webview launch could **not** be verified
on the host. A subsequent isolated Ubuntu 24.04 container build installed the
native dependencies, compiled the complete Tauri crate, passed both unit tests,
and built/installed a `.deb`; see docs/ubuntu.md for the package verification
scope. Tauri v2 API signatures and context generation behavior were checked
against upstream docs and downloaded crate sources.

Tauri's own installer bundling remains disabled (`bundle.active = false`).
`scripts/build-ubuntu.sh` creates the Debian package directly, including a launcher
that selects the installed sibling backend and absolute resource paths. This is
not a Tauri sidecar bundle and does not add webview shell permissions. The package
installs `assets/logo.svg` into the system icon theme. The Rust build script still
supplies a transparent window-icon fallback because Tauri context generation
requires a raster icon; this does not replace the installed menu icon.
