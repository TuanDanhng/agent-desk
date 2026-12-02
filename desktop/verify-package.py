#!/usr/bin/env python3
"""Verify a .deb; --secret-service requires an explicitly isolated test session."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import select
import signal
import socket
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request


@contextmanager
def backend(lib, root, secret_service, version):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = {key: value for key, value in os.environ.items()
           if not key.startswith("AGENT_DESK_")
           and key not in {"ANTHROPIC_API_KEY", "ANTHROPIC_API_KEY_FILE"}}
    env.update(AGENT_DESK_UI=str(lib / "ui"),
               AGENT_DESK_BRIDGE=str(lib / "bridge/src/index.mjs"),
               AGENT_DESK_NODE=str(lib / "node"),
               AGENT_DESK_DATA=str(root / "private-data"), AGENT_DESK_PORT=str(port),
               PATH="/usr/bin:/bin")
    if not secret_service:
        # Never probe or mutate the builder's actual login keyring.
        env.update(DBUS_SESSION_BUS_ADDRESS="unix:path=" + str(root / "no-session-bus"),
                   HOME=str(root / "home"), XDG_DATA_HOME=str(root / "home/data"),
                   XDG_CONFIG_HOME=str(root / "home/config"),
                   XDG_RUNTIME_DIR=str(root / "runtime"))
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
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

        def api(path, method="GET", body=None):
            request = urllib.request.Request(
                base + "/api/" + path, method=method,
                data=None if body is None else json.dumps(body).encode(),
                headers={"Authorization": "Bearer " + token,
                         "Content-Type": "application/json"})
            with opener.open(request, timeout=15) as response:
                return json.load(response)

        with opener.open(base, timeout=5) as response:
            assert b"<html" in response.read().lower(), "Prebuilt UI not served"
        assert api("health")["version"] == version, "Backend/package version mismatch"
        yield api
    finally:
        child.send_signal(signal.SIGINT)
        try:
            child.wait(timeout=12)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
            raise AssertionError("Backend did not stop gracefully") from None
    assert child.returncode == 0, "Backend shutdown failed"


def credentials(lib, root, secret_service, version):
    data = root / "private-data"
    data.mkdir(exist_ok=True)
    legacy = data / "api-key"
    sentinel = data / "keep-workspace"
    sentinel.write_text("workspace must survive credential changes")
    with backend(lib, root, secret_service, version) as api:
        settings = api("settings")
        assert not settings["api_key_configured"], "Unexpected inherited credentials"
        assert settings["credential_store"] == "keyring"
        assert not settings["legacy_key_file"]
        if not secret_service:
            assert not settings["keyring_available"], "Unavailable keyring reported available"
            try:
                api("settings", "PUT", {"api_key": "package-test-not-a-real-key"})
            except urllib.error.HTTPError as error:
                assert 400 <= error.code < 600
            else:
                raise AssertionError("Saving without Secret Service unexpectedly succeeded")
            assert not legacy.exists(), "Unavailable keyring fell back to plaintext"
            # Legacy content is never silently read/deleted when secure storage fails.
            legacy.write_text("legacy-test-not-a-real-key")
            legacy.chmod(0o600)
            try:
                api("settings/migrate", "POST", {})
            except urllib.error.HTTPError:
                pass
            else:
                raise AssertionError("Migration without Secret Service unexpectedly succeeded")
            assert legacy.read_text() == "legacy-test-not-a-real-key"
            return
        assert settings["keyring_available"], "Secret Service not available"
        key = "package-test-not-a-real-key"
        api("settings", "PUT", {"api_key": key})
        assert api("settings")["api_key_configured"]
        assert not legacy.exists(), "Saving created a plaintext credential"
        lookup = ["/usr/bin/secret-tool", "lookup", "service", "agent-desk",
                  "account", "anthropic-api-key"]
        assert subprocess.check_output(lookup, text=True, timeout=10).strip() == key
    # The credential must survive a backend restart, not merely stay in memory.
    with backend(lib, root, True, version) as api:
        assert api("settings")["api_key_configured"]
        api("settings", "PUT", {"api_key": ""})
        assert not api("settings")["api_key_configured"]
        missing = subprocess.run(lookup, text=True, capture_output=True, timeout=10)
        assert missing.returncode == 1 and not missing.stdout, "Keyring item not removed"
    legacy.write_text("legacy-test-not-a-real-key")
    legacy.chmod(0o600)
    with backend(lib, root, True, version) as api:
        settings = api("settings")
        assert settings["legacy_key_file"] and not settings["api_key_configured"]
        assert legacy.read_text() == "legacy-test-not-a-real-key", "Startup changed legacy key"
        api("settings/migrate", "POST", {})
        assert not legacy.exists(), "Successful migration retained plaintext"
        assert api("settings")["api_key_configured"]
        assert subprocess.check_output(lookup, text=True, timeout=10).strip() == "legacy-test-not-a-real-key"
        api("settings", "PUT", {"api_key": ""})
        assert not api("settings")["api_key_configured"]
        assert subprocess.run(lookup, capture_output=True, timeout=10).returncode == 1
    assert sentinel.read_text() == "workspace must survive credential changes"


def main():
    package = Path(sys.argv[1]).resolve(strict=True)
    secret_service = sys.argv[2:] == ["--secret-service"]
    assert not sys.argv[2:] or secret_service, "Unknown option"
    if secret_service:
        assert os.environ.get("AGENT_DESK_TEST_SECRET_SERVICE") == "1", (
            "Use an isolated dbus-run-session and test HOME; never a login keyring")
        assert os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "Missing isolated D-Bus session"
    assert subprocess.check_output(
        ["dpkg-deb", "--field", str(package), "Architecture"], text=True
    ).strip() == "amd64"
    version = subprocess.check_output(
        ["dpkg-deb", "--field", str(package), "Version"], text=True).strip()
    dependencies = subprocess.check_output(
        ["dpkg-deb", "--field", str(package), "Depends"], text=True)
    for dependency in ["libsecret-tools", "gnome-keyring", "dbus-user-session"]:
        assert dependency in dependencies, f"Missing credential runtime dependency: {dependency}"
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
            "usr/bin/agent-desk", "usr/share/applications/dev.agentdesk.desktop",
            "usr/share/icons/hicolor/scalable/apps/agent-desk.svg",
        ]:
            assert (root / resource).is_file(), f"Missing integration: {resource}"
        for executable in ["agent-desk", "agent-desk-desktop", "node"]:
            assert os.access(lib / executable, os.X_OK)
        subprocess.run([str(lib / "node"), "--input-type=module", "-e",
                        "await import(process.argv[1])",
                        (lib / "bridge/node_modules/@anthropic-ai/claude-agent-sdk/sdk.mjs").as_uri()],
                       cwd=root, check=True)
        credentials(lib, root, secret_service, version)
    print("Package, Node/SDK, UI, settings, credential storage and graceful shutdown verified."
          + (" Real Secret Service roundtrip/removal/migration passed." if secret_service
             else " No-key/unavailable-keyring launch and legacy preservation passed."))


if __name__ == "__main__":
    main()
