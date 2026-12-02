"""Exercise a real Rust server in demo mode without model calls."""
import json
import os
from pathlib import Path
import queue
import signal
import sqlite3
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

            def rejects(status, path, method, body=None):
                with self.assertRaises(urllib.error.HTTPError) as denied:
                    api(path, method, body)
                self.assertEqual(denied.exception.code, status)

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
                pid = p["id"]
                project_route = f"/projects/{pid}"
                destination = Path(project, "new-location")
                destination.mkdir()
                unrelated_dir = Path(project, "unrelated")
                unrelated_dir.mkdir()
                unrelated = api("/projects", "POST", {"path": str(unrelated_dir)})
                sentinel = destination / "keep.txt"
                sentinel.write_text("untouched", encoding="utf-8")
                rejects(400, project_route, "PATCH", {"name": "Work", "path": "relative"})
                rejects(400, project_route, "PATCH", {"name": "Work", "path": str(sentinel)})
                rejects(400, project_route, "PATCH", {"name": "Work", "path": str(destination / "missing")})
                rejects(409, project_route, "PATCH", {"name": "Work", "path": str(unrelated_dir)})
                created = api("/tasks", "POST", {"project_id": pid, "title": "Kiểm tra tiếng Việt"})
                sid = created["session"]["id"]
                self.assertIsNone(created["session"]["name"])
                tid = created["task"]["id"]
                task_route = f"/tasks/{tid}"
                updated = api(project_route, "PATCH", {"name": " Work ", "path": str(destination)})
                self.assertEqual(updated, {"id": pid, "name": "Work", "path": str(destination.resolve())})
                rejects(404, "/projects/unknown", "PATCH", {"name": "Work"})
                rejects(400, task_route, "PATCH", {"title": " "})
                self.assertEqual(api(task_route, "PATCH", {"title": " Updated task "})["title"], "Updated task")
                rejects(404, "/tasks/unknown/sessions", "POST", {})
                extra = api(f"{task_route}/sessions", "POST", {})
                extra_route = f"/sessions/{extra['id']}"
                self.assertNotEqual(extra["id"], sid)
                self.assertEqual(extra["task_id"], tid)
                self.assertEqual(extra["status"], "idle")
                self.assertIsNone(extra["name"])
                rejects(400, extra_route, "PATCH", {"name": "bad\u0000name"})
                self.assertEqual(api(extra_route, "PATCH", {"name": " Research "})["name"], "Research")
                api(f"/sessions/{sid}/draft", "PUT", {"draft": "Bản nháp 🧪"})
                api(f"/sessions/{sid}/send", "POST", {"prompt": "Xin chào", "engine": "demo"})
                with self.assertRaises(urllib.error.HTTPError):
                    api(f"/sessions/{sid}/send", "POST", {"prompt": "second", "engine": "demo"})
                events = wait_for(lambda: (items if any(e["kind"] == "permission" for e in items) else None)
                                  if (items := api(f"/sessions/{sid}/events")) else None)
                permission = next(e for e in events if e["kind"] == "permission")
                for route in (project_route, task_route, f"/sessions/{sid}"):
                    rejects(409, route, "DELETE")
                rejects(409, project_route, "PATCH", {"name": "Rejected", "path": project})
                self.assertEqual(api(project_route, "PATCH", {"name": "Renamed while active"})["path"], str(destination.resolve()))
                self.assertEqual(api(f"/sessions/{sid}/events"), events)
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
                def session_state():
                    return next(s for s in api("/state")["sessions"] if s["id"] == sid)

                self.assertEqual(session_state()["draft"], "Giữ bản nháp")
                self.assertTrue(any(e["kind"] == "approval_resolved" for e in api(f"/sessions/{sid}/events")))
                api(f"/sessions/{sid}/send", "POST", {"prompt": "Stop me", "engine": "demo"})
                api(f"/sessions/{sid}/stop", "POST", {})
                wait_for(lambda: session_state()["status"] == "interrupted")
                cursor = api(f"/sessions/{sid}/events")[-1]["id"]
                api(f"/sessions/{sid}/send", "POST", {"prompt": "Stop on exit", "engine": "demo"})
                wait_for(lambda: session_state()["status"] == "waiting_approval")
                shutdown(timeout=2)
                start()
                self.assertEqual(session_state()["status"], "interrupted")
                events = api(f"/sessions/{sid}/events?after={cursor}")
                self.assertTrue(any(e["kind"] == "approval_resolved" and
                                    e["payload"].get("reason") == "run_ended" for e in events))
                state = api("/state")
                self.assertEqual(next(s for s in state["sessions"] if s["id"] == extra["id"])["name"], "Research")
                self.assertEqual(next(t for t in state["tasks"] if t["id"] == tid)["title"], "Updated task")
                rejects(409, project_route, "PATCH", {"name": "Rejected", "path": project})
                self.assertEqual(api(project_route, "PATCH", {"name": "Work"})["path"], str(destination.resolve()))

                # Seed app-owned history so each deletion can demonstrate that it
                # removes its own events while preserving siblings and disk files.
                project_task = api("/tasks", "POST", {"project_id": pid, "title": "Project cleanup"})
                outside_task = api("/tasks", "POST", {"project_id": unrelated["id"], "title": "Keep me"})
                project_sid = project_task["session"]["id"]
                outside_sid = outside_task["session"]["id"]
                with sqlite3.connect(Path(data, "workspace.sqlite3")) as db:
                    db.executemany("INSERT INTO events(session_id,kind,payload) VALUES (?,'text','{}')",
                                   ((item,) for item in (extra["id"], project_sid, outside_sid)))
                self.assertEqual(api(extra_route, "DELETE"), {"ok": True})
                self.assertEqual(api(f"{extra_route}/events"), [])
                self.assertTrue(api(f"/sessions/{sid}/events"))
                rejects(404, extra_route, "DELETE")
                self.assertEqual(api(task_route, "DELETE"), {"ok": True})
                self.assertEqual(api(f"/sessions/{sid}/events"), [])
                self.assertTrue(api(f"/sessions/{project_sid}/events"))
                self.assertEqual(api(project_route, "DELETE"), {"ok": True})
                self.assertEqual(api(f"/sessions/{project_sid}/events"), [])
                self.assertTrue(api(f"/sessions/{outside_sid}/events"))
                self.assertEqual(api("/state"), {"projects": [unrelated], "tasks": [outside_task["task"]],
                                                "sessions": [outside_task["session"]]})
                self.assertEqual(sentinel.read_text(encoding="utf-8"), "untouched")
            finally:
                shutdown()


if __name__ == "__main__":
    unittest.main()
