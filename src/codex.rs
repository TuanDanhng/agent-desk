//! Installed Codex exec transport. Local auth belongs to Codex; custom Responses
//! providers use process-only configuration and a dedicated credential environment.
//! See https://developers.openai.com/codex/{noninteractive,config-advanced}.
//! Stop targets the direct child; detached hook/MCP descendants may survive.
use crate::{App, providers::Provider, store::err};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
    time::{Duration, timeout},
};

const LIMIT: u64 = 2_000_000;
pub type Selection = (
    Option<String>,
    Option<String>,
    Option<(Provider, String)>,
    Option<String>,
);

fn executable(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn discover() -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("AGENT_DESK_CODEX_BIN") {
        let path = PathBuf::from(value);
        return if executable(&path) {
            Ok(path)
        } else {
            Err("AGENT_DESK_CODEX_BIN must name an absolute executable file".into())
        };
    }
    let mut paths = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        paths.push(PathBuf::from(&home).join(".local/bin/codex"));
        paths.push(PathBuf::from(home).join(".npm-global/bin/codex"));
    }
    paths.extend([
        PathBuf::from("/usr/local/bin/codex"),
        PathBuf::from("/usr/bin/codex"),
    ]);
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| p.canonicalize().ok());
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if !dir.is_absolute() {
                continue;
            }
            let Ok(real) = dir.canonicalize() else {
                continue;
            };
            if Some(&real) != cwd.as_ref() && !real.starts_with("/usr/lib/agent-desk") {
                paths.push(dir.join("codex"));
            }
        }
    }
    paths
        .into_iter()
        .find(|p| {
            executable(p)
                && p.canonicalize()
                    .is_ok_and(|p| !p.starts_with("/usr/lib/agent-desk"))
        })
        .ok_or_else(|| "Codex CLI not found. Install Codex and sign in in your terminal.".into())
}

pub fn available() -> Result<PathBuf, String> {
    discover()
}

async fn probe(binary: &Path, args: &[&str], version: bool) -> Option<(bool, Vec<u8>)> {
    let mut child = Command::new(binary)
        .args(args)
        .stdin(Stdio::null())
        .stdout(if version {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        // Login status may print credentials or identifying information to stderr.
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    timeout(Duration::from_secs(5), async {
        let mut bytes = Vec::new();
        if let Some(out) = child.stdout.take() {
            out.take(65_537).read_to_end(&mut bytes).await.ok()?;
            if bytes.len() > 65_536 {
                return None;
            }
        }
        Some((child.wait().await.ok()?.success(), bytes))
    })
    .await
    .ok()
    .flatten()
}

pub async fn status() -> Value {
    let Ok(path) = discover() else {
        return json!({"installed":false,"path":null,"version":null,"authenticated":null,"auth_error":"Codex CLI not found or configured executable is invalid"});
    };
    let version = probe(&path, &["--version"], true)
        .await
        .filter(|(ok, _)| *ok)
        .and_then(|(_, b)| String::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| {
            s.starts_with("codex-cli ")
                && s.len() <= 128
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || " .()-+_".contains(c))
        });
    let authenticated = probe(&path, &["login", "status"], false)
        .await
        .map(|(ok, _)| ok);
    json!({"installed":true,"path":path,"version":version,"authenticated":authenticated,"auth_error":if authenticated.is_none() { Some("Codex login status unavailable; check in your terminal") } else { None }})
}

fn command(binary: &Path, path: &str, selection: &Selection) -> Command {
    let (resume, model, provider, effort) = selection;
    let mut cmd = Command::new(binary);
    cmd.arg("exec");
    if resume.is_some() {
        cmd.arg("resume");
    }
    cmd.args([
        "--json",
        "--skip-git-repo-check",
        "-c",
        "sandbox_mode=\"workspace-write\"",
        "-c",
        "approval_policy=\"never\"",
    ]);
    if let Some((config, key)) = provider {
        // JSON string escaping is also valid TOML basic-string escaping. Passing
        // individual argv values avoids shell interpolation and config injection.
        let string = |s: &str| serde_json::to_string(s).expect("string serialization");
        cmd.args(["--ignore-user-config", "-c", "model_provider=\"agent_desk\"", "-c"])
            .arg(format!("model_providers.agent_desk={{name={},base_url={},env_key=\"AGENT_DESK_PROVIDER_KEY\",wire_api=\"responses\",requires_openai_auth=false}}", string(&config.name), string(&config.endpoint)))
            .env_remove("OPENAI_API_KEY")
            .env_remove("OPENAI_BASE_URL")
            .env_remove("OPENAI_ORG_ID")
            .env_remove("OPENAI_PROJECT_ID")
            .env("AGENT_DESK_PROVIDER_KEY", key)
            .args(["-c", "shell_environment_policy.exclude=[\"AGENT_DESK_PROVIDER_KEY\",\"OPENAI_API_KEY\"]"]);
    }
    if let Some(model) = model
        .as_deref()
        .or_else(|| provider.as_ref().map(|(p, _)| p.model.as_str()))
    {
        cmd.arg("--model").arg(model);
    }
    if let Some(effort) = effort {
        cmd.arg("-c")
            .arg(format!("model_reasoning_effort={}", json!(effort)));
    }
    // `--` keeps even an untrusted stored thread name from becoming a flag.
    cmd.arg("--");
    if let Some(resume) = resume {
        cmd.arg(resume);
    }
    cmd.arg("-")
        .current_dir(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}

#[derive(Default)]
struct Stream {
    complete: bool,
    failed: bool,
}
impl Stream {
    fn event(&mut self, m: &Value) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        match m["type"].as_str() {
            Some("turn.completed") => self.complete = true,
            Some("turn.failed") => self.failed = true,
            // `error` can describe a retry; only turn.failed is terminal.
            Some("error") => out.push(("system", json!({"text":"Codex reported a transport error; it may retry. Check CLI/provider configuration if the turn fails."}))),
            Some("item.completed") => {
                let item = &m["item"];
                match item["type"].as_str() {
                    Some("agent_message") => {
                        if let Some(text) = item["text"].as_str() { out.push(("text", json!({"text":text}))); }
                    }
                    Some("command_execution") => {
                        out.push(("tool", json!({"tool_call_id":item["id"],"name":"Shell","input":{"command":item["command"]}})));
                        out.push(("tool_result", json!({"tool_call_id":item["id"],"content":item["aggregated_output"],"is_error":item["status"]=="failed" || item["exit_code"].as_i64().is_some_and(|n| n != 0)})));
                    }
                    Some("file_change" | "mcp_tool_call" | "web_search") => {
                        out.push(("tool", json!({"tool_call_id":item["id"],"name":item["type"],"input":item})));
                        out.push(("tool_result", json!({"tool_call_id":item["id"],"content":item,"is_error":item["status"]=="failed"})));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        out
    }
}

pub(crate) fn redact(value: &mut Value, secret: Option<&str>) {
    let Some(secret) = secret.filter(|s| !s.is_empty()) else {
        return;
    };
    match value {
        Value::String(s) => *s = s.replace(secret, "[REDACTED]"),
        Value::Array(a) => {
            for v in a {
                redact(v, Some(secret));
            }
        }
        Value::Object(o) => {
            for v in o.values_mut() {
                redact(v, Some(secret));
            }
        }
        _ => {}
    }
}

pub async fn run(
    app: &App,
    id: &str,
    path: &str,
    prompt: &str,
    selection: Selection,
    rx: mpsc::Receiver<Value>,
) -> Result<bool, String> {
    run_binary(app, id, path, prompt, selection, rx, &available()?).await
}

async fn run_binary(
    app: &App,
    id: &str,
    path: &str,
    prompt: &str,
    selection: Selection,
    mut rx: mpsc::Receiver<Value>,
    binary: &Path,
) -> Result<bool, String> {
    let mut child = command(binary, path, &selection)
        .spawn()
        .map_err(|_| "Could not start Codex CLI")?;
    let mut input = child.stdin.take().ok_or("Codex stdin unavailable")?;
    let prompt = prompt.to_owned();
    let writer = tokio::spawn(async move {
        input.write_all(prompt.as_bytes()).await?;
        input.shutdown().await
    });
    let output = child.stdout.take().ok_or("Codex stdout unavailable")?;
    let (tx, mut events) = mpsc::channel(32);
    let reader = tokio::spawn(async move {
        let mut output = BufReader::new(output);
        loop {
            let mut bytes = Vec::new();
            let event = match (&mut output)
                .take(LIMIT + 1)
                .read_until(b'\n', &mut bytes)
                .await
            {
                Ok(0) => break,
                Ok(n) if n as u64 > LIMIT => Err("Codex event exceeded size limit".to_string()),
                Ok(_) => serde_json::from_slice::<Value>(&bytes)
                    .map_err(|_| "Invalid Codex JSON event".to_string()),
                Err(_) => Err("Could not read Codex stream".to_string()),
            };
            let failed = event.is_err();
            if tx.send(event).await.is_err() || failed {
                break;
            }
        }
    });
    let mut state = Stream::default();
    let result = async {
        app.store.event(id.into(), "system", json!({"text":if selection.2.is_some() { "Using Codex with a custom Responses provider. Workspace-write sandbox; tools requiring approval are denied. No GUI approval prompts." } else { "Using your installed Codex CLI with its own authentication/configuration. Workspace-write sandbox; tools requiring approval are denied. No GUI approval prompts." }})).await?;
        loop {
            tokio::select! {
                cmd = rx.recv() => {
                    if cmd.is_none() || cmd.as_ref().is_some_and(|c| c["type"] == "interrupt") { return Ok(false); }
                }
                event = events.recv() => {
                    let Some(event) = event else { break; };
                    let mut m = event?;
                    redact(&mut m, selection.2.as_ref().map(|(_, key)| key.as_str()));
                    if m["type"] == "thread.started" && let Some(thread) = m["thread_id"].as_str().filter(|s| !s.is_empty()) {
                        let thread = thread.to_owned(); let id = id.to_owned();
                        app.store.run(move |c| { c.execute("UPDATE sessions SET engine_session_id=?2 WHERE id=?1", rusqlite::params![id,thread]).map_err(err)?; Ok(()) }).await?;
                    }
                    for (kind, payload) in state.event(&m) { app.store.event(id.into(), kind, payload).await?; }
                    if state.failed { return Err("Codex turn failed. Check CLI login, model, and Responses provider compatibility in your terminal.".into()); }
                }
            }
        }
        if !state.complete { return Err("Codex exited without a completed turn. Check CLI login and compatibility in your terminal.".into()); }
        Ok(true)
    }.await;
    writer.abort();
    reader.abort();
    if !matches!(result, Ok(true)) {
        let _ = child.kill().await;
    }
    let exit = timeout(Duration::from_secs(3), child.wait()).await;
    if exit.is_err() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    if matches!(result, Ok(true)) && !matches!(exit, Ok(Ok(s)) if s.success()) {
        return Err("Codex CLI exited unsuccessfully".into());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn events_are_completed_once_and_errors_are_terminal_only_on_failed_turn() {
        let mut state = Stream::default();
        assert!(
            state
                .event(
                    &json!({"type":"item.started","item":{"type":"agent_message","text":"partial"}})
                )
                .is_empty()
        );
        assert_eq!(state.event(&json!({"type":"item.completed","item":{"type":"agent_message","text":"Xin chào 世界"}}))[0].1["text"], "Xin chào 世界");
        let events = state.event(&json!({"type":"item.completed","item":{"id":"1","type":"command_execution","command":"ls","exit_code":1,"aggregated_output":"denied","status":"failed"}}));
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].1["is_error"], true);
        state.event(&json!({"type":"error","message":"retrying"}));
        assert!(!state.failed);
        state.event(&json!({"type":"turn.completed"}));
        assert!(state.complete);
        state.event(&json!({"type":"turn.failed"}));
        assert!(state.failed);
        let mut secret = json!({"nested":["my-secret"]});
        redact(&mut secret, Some("my-secret"));
        assert_eq!(secret["nested"][0], "[REDACTED]");
    }

    #[test]
    fn custom_provider_is_process_only_and_secret_is_not_in_argv() {
        let provider = Provider {
            id: "p".into(),
            name: "Quoted \"name\"\nnext".into(),
            endpoint: "https://example.invalid/v1".into(),
            model: "chosen".into(),
            key_configured: true,
            options: Default::default(),
        };
        let selection = (
            Some("thread".into()),
            None,
            Some((provider, "private-key".into())),
            None,
        );
        let cmd = command(Path::new("/usr/bin/codex"), "/tmp", &selection);
        let args: Vec<_> = cmd
            .as_std()
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&args[..2], &["exec", "resume"]);
        assert!(args.contains(&"--ignore-user-config".into()));
        assert!(
            args.iter().any(|s| s.contains("wire_api=\"responses\"")
                && s.contains("requires_openai_auth=false"))
        );
        assert!(
            !args
                .iter()
                .any(|s| s.contains("private-key") || s.contains('\n'))
        );
        let env: Vec<_> = cmd.as_std().get_envs().collect();
        assert!(env.contains(&(std::ffi::OsStr::new("OPENAI_API_KEY"), None)));
        assert!(env.contains(&(
            std::ffi::OsStr::new("AGENT_DESK_PROVIDER_KEY"),
            Some(std::ffi::OsStr::new("private-key"))
        )));
        let local = command(
            Path::new("/usr/bin/codex"),
            "/tmp",
            &(None, None, None, None),
        );
        assert_eq!(local.as_std().get_envs().count(), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn fake_child_stdin_resume_and_sandbox_flags() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("agent-desk-codex-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let binary = dir.join("codex");
        std::fs::write(&binary, "#!/bin/sh\n[ \"$(cat)\" = 'private 世界' ] || exit 4\nprintf '%s\\n' '{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"hello 世界\"}}' '{\"type\":\"turn.completed\"}'\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        for resume in [None, Some("thread-id".into())] {
            let selection = (resume, Some("custom;not shell".into()), None, None);
            let cmd = command(&binary, "/tmp", &selection);
            let args: Vec<_> = cmd
                .as_std()
                .get_args()
                .map(|s| s.to_string_lossy().into_owned())
                .collect();
            assert!(args.contains(&"sandbox_mode=\"workspace-write\"".into()));
            assert!(args.contains(&"approval_policy=\"never\"".into()));
            assert!(!args.iter().any(|s| s.contains("bypass")));
            assert_eq!(args.last().unwrap(), "-");
            assert!(!args.contains(&"private 世界".into()));
            let mut child = command(&binary, "/tmp", &selection).spawn().unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all("private 世界".as_bytes())
                .await
                .unwrap();
            let output = child.wait_with_output().await.unwrap();
            assert!(output.status.success());
            let mut state = Stream::default();
            for line in String::from_utf8(output.stdout).unwrap().lines() {
                state.event(&serde_json::from_str(line).unwrap());
            }
            assert!(state.complete);
        }
        let app = App {
            store: crate::store::Store::open(Path::new(":memory:")).unwrap(),
            runs: std::sync::Arc::new(tokio::sync::Mutex::new(std::collections::HashMap::new())),
            token: std::sync::Arc::new("test".into()),
            bridge_path: PathBuf::new(),
            settings: crate::settings::Settings::load(dir.clone()).unwrap(),
            providers: crate::providers::Providers::load(dir.clone()).unwrap(),
        };
        let project = app.store.project("/tmp".into()).await.unwrap();
        let task = app.store.task(project.id, "test".into()).await.unwrap();
        let id = task["session"]["id"].as_str().unwrap();
        let (_tx, rx) = mpsc::channel(2);
        assert_eq!(
            run_binary(
                &app,
                id,
                "/tmp",
                "private 世界",
                (None, None, None, None),
                rx,
                &binary
            )
            .await,
            Ok(true)
        );
        assert!(
            app.store
                .events(id.into(), 0)
                .await
                .unwrap()
                .iter()
                .any(|e| e.kind == "text" && e.payload["text"] == "hello 世界")
        );
        for output in [
            "not-json",
            "{\"type\":\"turn.failed\",\"error\":{\"message\":\"private-key\"}}",
            "{\"type\":\"turn.started\"}",
        ] {
            std::fs::write(
                &binary,
                format!("#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{output}'\n"),
            )
            .unwrap();
            let (_tx, rx) = mpsc::channel(2);
            let error = run_binary(
                &app,
                id,
                "/tmp",
                "test",
                (None, None, None, None),
                rx,
                &binary,
            )
            .await
            .unwrap_err();
            assert!(!error.contains("private-key"));
        }
        std::fs::write(&binary, "#!/bin/sh\nwhile :; do :; done\n").unwrap();
        let (tx, rx) = mpsc::channel(2);
        tx.send(json!({"type":"interrupt"})).await.unwrap();
        assert_eq!(
            timeout(
                Duration::from_secs(4),
                run_binary(
                    &app,
                    id,
                    "/tmp",
                    "test",
                    (None, None, None, None),
                    rx,
                    &binary
                )
            )
            .await
            .unwrap(),
            Ok(false)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
