#!/usr/bin/env python3
"""Verify the built .deb payload and smoke-test it without a checkout or npm."""
import json
import os
from pathlib import Path
import select
import signal
import socket
import subprocess
import sys
import tempfile
import urllib.request


def main():
    package = Path(sys.argv[1]).resolve(strict=True)
    assert subprocess.check_output(
        ["dpkg-deb", "--field", str(package), "Architecture"], text=True
    ).strip() == "amd64"
    with tempfile.TemporaryDirectory(prefix="agent-desk-package-") as temp:
        root = Path(temp)
        subprocess.run(["dpkg-deb", "--extract", str(package), str(root)], check=True)
        lib = root / "usr/lib/agent-desk"
        for resource in [
            "agent-desk", "agent-desk-desktop", "node", "ui/index.html",
            "bridge/src/index.mjs", "bridge/bridge.js", "bridge/package-lock.json",
        ]:
            assert (lib / resource).is_file(), f"Missing package resource: {resource}"
        for resource in [
            "usr/bin/agent-desk", "usr/share/applications/agent-desk.desktop",
            "usr/share/icons/hicolor/scalable/apps/agent-desk.svg",
        ]:
            assert (root / resource).is_file(), f"Missing integration: {resource}"
        for executable in ["agent-desk", "agent-desk-desktop", "node"]:
            assert os.access(lib / executable, os.X_OK)
        # This also checks all dynamic runtime dependencies are available.
        subprocess.run([str(lib / "node"), "--input-type=module", "-e",
                        "await import(process.argv[1])",
                        (lib / "bridge/node_modules/@anthropic-ai/claude-agent-sdk/sdk.mjs").as_uri()],
                       cwd=root, check=True)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        env = {key: value for key, value in os.environ.items()
               if not key.startswith("AGENT_DESK_") and key != "ANTHROPIC_API_KEY"}
        env.update(AGENT_DESK_UI=str(lib / "ui"),
                   AGENT_DESK_BRIDGE=str(lib / "bridge/src/index.mjs"),
                   AGENT_DESK_NODE=str(lib / "node"),
                   AGENT_DESK_DATA=str(root / "private-data"), AGENT_DESK_PORT=str(port),
                   PATH="/usr/bin:/bin")
        child = subprocess.Popen([str(lib / "agent-desk")], env=env, cwd=root,
                                 stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        try:
            assert select.select([child.stdout], [], [], 20)[0], "Backend startup timeout"
            line = child.stdout.readline(4097).decode().strip()
            prefix = f"AGENT_DESK_URL=http://127.0.0.1:{port}/#token="
            assert line.startswith(prefix), "Invalid backend announcement"
            token = line[len(prefix):]
            assert token and len(line) <= 4096
            base = f"http://127.0.0.1:{port}"
            # No proxy or terminal API key should be needed for a first launch.
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            with opener.open(base, timeout=5) as response:
                assert b"<html" in response.read().lower(), "Prebuilt UI not served"
            request = urllib.request.Request(base + "/api/health",
                                             headers={"Authorization": "Bearer " + token})
            with opener.open(request, timeout=5) as response:
                assert "version" in json.load(response), "Invalid health response"
        finally:
            child.send_signal(signal.SIGINT)
            try:
                child.wait(timeout=12)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
                raise AssertionError("Backend did not stop gracefully") from None
        assert child.returncode == 0, "Backend shutdown failed"
    print("Package contents, vendored Node/SDK, UI, health and graceful shutdown verified.")


if __name__ == "__main__":
    main()
