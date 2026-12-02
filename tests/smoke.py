"""Exercise a real Rust server in demo mode without model calls."""
import json
import os
from pathlib import Path
import queue
import signal
import subprocess
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
BINARY = Path(os.environ.get("AGENT_DESK_TEST_BINARY", ROOT / "target/debug/agent-desk"))


class WorkspaceSmokeTest(unittest.TestCase):
    def test_workspace_lifecycle(self):
        with tempfile.TemporaryDirectory() as data, tempfile.TemporaryDirectory() as project:
            process = None
            address = token = None

            def start():
                nonlocal process, address, token
                env = dict(os.environ, AGENT_DESK_DATA=data, AGENT_DESK_PORT="0", AGENT_DESK_CREDENTIAL_STORE="environment")
                process = subprocess.Popen([str(BINARY)], env=env, stdout=subprocess.PIPE,
                                           stderr=subprocess.PIPE, text=True)
                lines = queue.Queue()
                threading.Thread(target=lambda: lines.put(process.stdout.readline()), daemon=True).start()
                line = lines.get(timeout=10).strip()
                self.assertTrue(line.startswith("AGENT_DESK_URL="), line)
                address, token = line.split("=", 1)[1].split("/#token=")

            def api(path, method="GET", body=None):
                raw = None if body is None else json.dumps(body).encode()
                request = urllib.request.Request(address + "/api" + path, data=raw, method=method,
                    headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
                with urllib.request.urlopen(request, timeout=5) as response:
                    return json.load(response)

            def wait_for(callback):
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    result = callback()
                    if result:
                        return result
                    threading.Event().wait(0.05)
                self.fail("Timed out waiting for workspace state")

            def shutdown(timeout=10):
                if process and process.poll() is None:
                    process.send_signal(signal.SIGINT)
                    try:
                        self.assertEqual(process.wait(timeout=timeout), 0)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)
                        self.fail(f"Server did not shut down within {timeout}s")
                if process:
                    process.stdout.close()
                    process.stderr.close()

            try:
                start()
                with self.assertRaises(urllib.error.HTTPError) as denied:
                    urllib.request.urlopen(address + "/api/state")
                self.assertEqual(denied.exception.code, 401)
                self.assertIn("log_directory", api("/settings"))
                self.assertEqual(api("/settings")["credential_store"], "environment")
                with self.assertRaises(urllib.error.HTTPError):
                    api("/settings", "PUT", {"api_key": "synthetic-key-do-not-log"})
                self.assertFalse(Path(data, "api-key").exists())
                self.assertNotIn("synthetic-key", json.dumps(api("/settings")))
                p = api("/projects", "POST", {"path": project})
                created = api("/tasks", "POST", {"project_id": p["id"], "title": "Kiểm tra tiếng Việt"})
                sid = created["session"]["id"]
                api(f"/sessions/{sid}/draft", "PUT", {"draft": "Bản nháp 🧪"})
                api(f"/sessions/{sid}/send", "POST", {"prompt": "Xin chào", "engine": "demo"})
                with self.assertRaises(urllib.error.HTTPError):
                    api(f"/sessions/{sid}/send", "POST", {"prompt": "second", "engine": "demo"})
                events = wait_for(lambda: (items if any(e["kind"] == "permission" for e in items) else None)
                                  if (items := api(f"/sessions/{sid}/events")) else None)
                permission = next(e for e in events if e["kind"] == "permission")
                api(f"/sessions/{sid}/approval", "POST", {"request_id": permission["payload"]["request_id"], "allow": False})
                wait_for(lambda: any(e["kind"] == "done" for e in api(f"/sessions/{sid}/events")))
                self.assertEqual(api("/state")["tasks"][0]["status"], "review")
                api(f"/sessions/{sid}/draft", "PUT", {"draft": "Giữ bản nháp"})
                api(f"/sessions/{sid}/review")
                shutdown(timeout=2)
                log_text = "".join(p.read_text() for p in Path(data, "logs").glob("*.jsonl*"))
                self.assertIn("http_request", log_text)
                self.assertNotIn("synthetic-key-do-not-log", log_text)
                self.assertNotIn("Xin chào", log_text)
                start()
                self.assertEqual(api("/state")["sessions"][0]["draft"], "Giữ bản nháp")
                self.assertTrue(any(e["kind"] == "approval_resolved" for e in api(f"/sessions/{sid}/events")))
                api(f"/sessions/{sid}/send", "POST", {"prompt": "Stop me", "engine": "demo"})
                api(f"/sessions/{sid}/stop", "POST", {})
                wait_for(lambda: api("/state")["sessions"][0]["status"] == "interrupted")
                cursor = api(f"/sessions/{sid}/events")[-1]["id"]
                api(f"/sessions/{sid}/send", "POST", {"prompt": "Stop on exit", "engine": "demo"})
                wait_for(lambda: api("/state")["sessions"][0]["status"] == "waiting_approval")
                shutdown(timeout=2)
                start()
                self.assertEqual(api("/state")["sessions"][0]["status"], "interrupted")
                events = api(f"/sessions/{sid}/events?after={cursor}")
                self.assertTrue(any(e["kind"] == "approval_resolved" and
                                    e["payload"].get("reason") == "run_ended" for e in events))
            finally:
                shutdown()


if __name__ == "__main__":
    unittest.main()
