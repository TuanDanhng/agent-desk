#!/usr/bin/env python3
"""Installed provider API + real Secret Service; isolated test bus/HOME only."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile


def main():
    assert os.environ.get("AGENT_DESK_TEST_SECRET_SERVICE") == "1", (
        "Use a disposable HOME and unlocked test keyring under dbus-run-session")
    assert os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "Missing isolated test bus"
    backend = runpy.run_path(str(Path(__file__).resolve().parents[1]
                                / "desktop/verify-package.py"))["backend"]
    lib = Path("/usr/lib/agent-desk")
    version = subprocess.check_output(
        ["dpkg-query", "-W", "-f=${Version}", "agent-desk"], text=True).strip()
    key = "provider-package-test-not-a-real-key"
    replacement = "provider-package-replacement-not-a-real-key"
    with tempfile.TemporaryDirectory(prefix="agent-desk-provider-test-") as temp:
        root = Path(temp)
        with backend(lib, root, True, version) as api:
            assert api("providers") == {"providers": [], "protocol": "responses"}
            profile = api("providers", "POST", {
                "name": "Package test", "endpoint": "https://provider.example/v1",
                "model": "test-model", "api_key": key})
            ident = profile["id"]
            assert profile["key_configured"] and "api_key" not in profile
            lookup = ["/usr/bin/secret-tool", "lookup", "service",
                      "agent-desk-provider", "account", ident]
            assert subprocess.check_output(lookup, text=True, timeout=10).strip() == key
            metadata = root / "private-data/providers.json"
            saved = json.loads(metadata.read_text())
            assert saved == [{"id": ident, "name": "Package test",
                              "endpoint": "https://provider.example/v1", "model": "test-model", "runtime": "codex",
                              "subagent_model": None, "context_tokens": None}]
            update = {"id": ident, "name": "Renamed", "endpoint": profile["endpoint"],
                      "model": "other-test-model", "api_key": ""}
            assert api("providers", "POST", update)["key_configured"]
            assert subprocess.check_output(lookup, text=True, timeout=10).strip() == key
            update["api_key"] = replacement
            api("providers", "POST", update)
            assert subprocess.check_output(lookup, text=True, timeout=10).strip() == replacement
            assert key not in metadata.read_text() and replacement not in metadata.read_text()
            assert key not in json.dumps(api("providers"))
            assert replacement not in json.dumps(api("providers"))
        with backend(lib, root, True, version) as api:
            profiles = api("providers")["providers"]
            assert len(profiles) == 1 and profiles[0]["id"] == ident
            assert profiles[0]["name"] == "Renamed" and profiles[0]["key_configured"]
            api("providers/" + ident, "DELETE")
            assert not api("providers")["providers"]
            assert json.loads(metadata.read_text()) == []
            missing = subprocess.run(lookup, text=True, capture_output=True, timeout=10)
            assert missing.returncode == 1 and not missing.stdout
    print("Installed provider API save/edit/restart/delete and real keyring isolation passed; no inference requests.")


if __name__ == "__main__":
    main()
