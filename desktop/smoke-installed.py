#!/usr/bin/env python3
"""CI-only Xvfb test: launch the installed app and close its real window."""
import os
from pathlib import Path
import signal
import socket
import subprocess
import tempfile
import time

with tempfile.TemporaryDirectory(prefix="agent-desk-desktop-") as temp:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = {key: value for key, value in os.environ.items()
           if not key.startswith("AGENT_DESK_")
           and key not in {"ANTHROPIC_API_KEY", "ANTHROPIC_API_KEY_FILE"}}
    # A legitimate isolated session bus is needed by WebKit. Environment mode
    # with no credentials proves the no-key desktop works without a keyring.
    # Real Secret Service storage is tested separately by verify-package.py.
    env.update(AGENT_DESK_DATA=temp, AGENT_DESK_PORT=str(port), PATH="/usr/bin:/bin",
               AGENT_DESK_CREDENTIAL_STORE="environment",
               HOME=temp, XDG_DATA_HOME=temp + "/data",
               XDG_CONFIG_HOME=temp + "/config", XDG_RUNTIME_DIR=temp + "/runtime")
    Path(env["XDG_RUNTIME_DIR"]).mkdir(mode=0o700)
    wm = subprocess.Popen(["openbox"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    # Wait for the WM to claim the display before Tauri maps its first window.
    # Mapping concurrently races under Xvfb and can leave the window unmanaged.
    wm_deadline = time.monotonic() + 10
    while subprocess.run(["wmctrl", "-m"], capture_output=True).returncode != 0:
        assert wm.poll() is None and time.monotonic() < wm_deadline, "Window manager startup failed"
        time.sleep(0.1)
    app = subprocess.Popen(["/usr/bin/agent-desk"], env=env, cwd="/tmp",
                           stdout=subprocess.DEVNULL)
    backend_pid = None
    try:
        deadline = time.monotonic() + 40
        while time.monotonic() < deadline:
            assert app.poll() is None, "Installed desktop exited before opening a window"
            children = Path(f"/proc/{app.pid}/task/{app.pid}/children").read_text().split()
            for child in children:
                if Path(f"/proc/{child}/comm").read_text().strip() == "agent-desk":
                    backend_pid = int(child)
            windows = subprocess.run(["wmctrl", "-l"], text=True, capture_output=True).stdout
            if backend_pid and "Agent Desk" in windows:
                break
            time.sleep(0.2)
        else:
            print("Window manager listing:", windows, flush=True)
            print("Backend detected:", backend_pid, flush=True)
            subprocess.run(["ps", "-eo", "pid,ppid,comm"], check=False)
            raise AssertionError("Installed desktop never opened its Agent Desk window")
        subprocess.run(["wmctrl", "-c", "Agent Desk"], check=True)
        assert app.wait(timeout=20) == 0, "Desktop exited unsuccessfully"
        assert not Path(f"/proc/{backend_pid}").exists(), "Desktop left its backend running"
        # A live backend would still hold the port after closing the last window.
        with socket.socket() as sock:
            assert sock.connect_ex(("127.0.0.1", port)) != 0, "Backend port is still open"
    finally:
        if app.poll() is None:
            app.kill()
            app.wait()
        if backend_pid and Path(f"/proc/{backend_pid}").exists():
            try:
                os.kill(backend_pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        wm.terminate()
        wm.wait(timeout=5)
print("Installed desktop opened and closed cleanly; backend was reaped.")
