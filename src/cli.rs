//! Installed Claude CLI integration. Authentication/configuration belongs to the CLI.
//! Interrupt targets the direct child only; detached hook/MCP descendants may survive.
use crate::{App, store::err};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Mutex, OnceLock},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::mpsc,
    time::{Duration, timeout},
};

const LIMIT: usize = 2_000_000;
static AUTH: OnceLock<Mutex<Option<(PathBuf, bool)>>> = OnceLock::new();

#[derive(Serialize)]
pub struct Status {
    installed: bool,
    path: Option<String>,
    version: Option<String>,
    authenticated: Option<bool>,
    auth_error: Option<&'static str>,
}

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

/// An explicit override never silently falls back to another executable.
pub fn discover() -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("AGENT_DESK_CLAUDE_BIN") {
        let path = PathBuf::from(value);
        return if executable(&path) {
            Ok(path)
        } else {
            Err("AGENT_DESK_CLAUDE_BIN must name an absolute executable file".into())
        };
    }
    let mut paths = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        paths.push(PathBuf::from(&home).join(".local/bin/claude"));
        paths.push(PathBuf::from(home).join(".npm-global/bin/claude"));
    }
    paths.extend([
        PathBuf::from("/usr/local/bin/claude"),
        PathBuf::from("/usr/bin/claude"),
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
            if Some(&real) == cwd.as_ref() || real.starts_with("/usr/lib/agent-desk") {
                continue;
            }
            paths.push(dir.join("claude"));
        }
    }
    paths
        .into_iter()
        .find(|p| {
            executable(p)
                && p.canonicalize()
                    .is_ok_and(|p| !p.starts_with("/usr/lib/agent-desk"))
        })
        .ok_or_else(|| "Claude CLI not found. Install it and sign in using the terminal.".into())
}

pub fn available() -> Result<PathBuf, String> {
    let path = discover()?;
    if AUTH
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .is_some_and(|s| s.as_ref().is_some_and(|(p, auth)| p == &path && !auth))
    {
        return Err("Claude CLI is signed out. Run `claude auth login` in your terminal, then refresh CLI status.".into());
    }
    Ok(path)
}

async fn capture(path: &Path, args: &[&str]) -> Result<Vec<u8>, ()> {
    let mut child = Command::new(path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| ())?;
    let output = child.stdout.take().ok_or(())?;
    let result = timeout(Duration::from_secs(5), async {
        let mut bytes = Vec::new();
        output
            .take(65_537)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| ())?;
        if bytes.len() > 65_536 {
            return Err(());
        }
        // auth status may exit nonzero when signed out; JSON remains authoritative.
        child.wait().await.map_err(|_| ())?;
        Ok(bytes)
    })
    .await;
    if !matches!(result, Ok(Ok(_))) {
        let _ = child.kill().await;
    }
    result.map_err(|_| ())?
}

fn authenticated(bytes: &[u8]) -> Option<bool> {
    serde_json::from_slice::<Value>(bytes)
        .ok()?
        .get("loggedIn")?
        .as_bool()
}

pub async fn status() -> Status {
    let Ok(path) = discover() else {
        return Status {
            installed: false,
            path: None,
            version: None,
            authenticated: None,
            auth_error: Some("Claude CLI not found or configured executable is invalid"),
        };
    };
    let version = capture(&path, &["--version"]).await.ok().and_then(|b| {
        let s = String::from_utf8(b).ok()?;
        let s = s.trim();
        // Only expose an expected version line, never arbitrary subprocess output.
        (s.len() <= 128
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || " .()-+_".contains(c))
            && s.starts_with(|c: char| c.is_ascii_digit()))
        .then(|| s.to_string())
    });
    let auth = capture(&path, &["auth", "status", "--json"])
        .await
        .ok()
        .and_then(|b| authenticated(&b));
    if let Ok(mut cached) = AUTH.get_or_init(|| Mutex::new(None)).lock() {
        *cached = auth.map(|a| (path.clone(), a));
    }
    Status {
        installed: true,
        path: Some(path.to_string_lossy().into()),
        version,
        authenticated: auth,
        auth_error: if auth.is_none() {
            Some("CLI authentication status unavailable or unsupported")
        } else {
            None
        },
    }
}

fn command(binary: &Path, path: &str, resume: Option<&str>, model: Option<&str>) -> Command {
    let mut cmd = Command::new(binary);
    cmd.args([
        "-p",
        "--input-format",
        "text",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-mode",
        "manual",
        "--permission-prompts",
        "none",
    ]);
    if let Some(sid) = resume {
        cmd.arg("--resume").arg(sid);
    }
    if let Some(model) = model {
        cmd.arg("--model").arg(model);
    }
    cmd.current_dir(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}

async fn interrupt(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // `kill` is an OS utility, not a shell; pid is obtained from our live child.
        let _ = timeout(
            Duration::from_secs(1),
            Command::new("/bin/kill")
                .args(["-INT", &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .status(),
        )
        .await;
    }
    if timeout(Duration::from_secs(3), child.wait()).await.is_err() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

#[derive(Default)]
struct Stream {
    streamed: bool,
    complete: bool,
    failure: Option<String>,
}
impl Stream {
    fn event(&mut self, m: &Value) -> Vec<(&'static str, Value)> {
        let mut events = Vec::new();
        if m["type"] == "system"
            && m["subtype"] == "init"
            && let Some(model) = m["model"].as_str().filter(|s| {
                !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)
            })
        {
            events.push((
                "system",
                json!({"text":format!("Model: {model}"),"model":model}),
            ));
        }
        if m["type"] == "stream_event"
            && m["event"]["type"] == "content_block_delta"
            && m["event"]["delta"]["type"] == "text_delta"
        {
            self.streamed = true;
            events.push(("text", json!({"text":m["event"]["delta"]["text"]})));
        }
        if m["type"] == "assistant" {
            if let Some(blocks) = m["message"]["content"].as_array() {
                for b in blocks {
                    match b["type"].as_str() {
                        Some("text") if !self.streamed => {
                            events.push(("text", json!({"text":b["text"]})))
                        }
                        Some("tool_use") => {
                            events.push(("tool", json!({"name":b["name"],"input":b["input"]})))
                        }
                        _ => {}
                    }
                }
            }
            self.streamed = false;
        }
        if m["type"] == "user"
            && let Some(blocks) = m["message"]["content"].as_array()
        {
            for b in blocks {
                if b["type"] == "tool_result" {
                    events.push((
                        "tool_result",
                        json!({"content":b["content"],"is_error":b["is_error"]}),
                    ));
                }
            }
        }
        let denials = m["permission_denials"]
            .as_array()
            .is_some_and(|a| !a.is_empty());
        if denials
            || matches!(
                m["type"].as_str(),
                Some("permission_denied" | "permission" | "permission_request")
            )
            || m["subtype"] == "permission_denied"
        {
            events.push(("system", json!({"text":"Claude CLI denied a tool permission. This mode cannot approve prompts in the GUI; review permissions in your terminal and retry. Existing CLI permission rules still apply."})));
            tracing::warn!(
                event = "cli_permission_denied",
                "CLI denied a permission; no GUI approval is available"
            );
        }
        if m["type"] == "result" {
            self.complete = true;
            if m["is_error"] == true
                || m["subtype"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("error"))
            {
                self.failure = Some(
                    m["errors"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .filter(|s| !s.is_empty())
                        .or_else(|| m["result"].as_str().map(str::to_owned))
                        .unwrap_or_else(|| "Claude CLI reported an error".into()),
                );
            }
        }
        events
    }
}

pub type Selection = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<(crate::providers::Provider, String)>,
);

pub async fn run(
    app: &App,
    id: &str,
    path: &str,
    prompt: &str,
    selection: Selection,
    rx: mpsc::Receiver<Value>,
) -> Result<bool, String> {
    let binary = if selection.3.is_some() {
        discover()?
    } else {
        available()?
    };
    run_binary(app, id, path, prompt, selection, rx, &binary).await
}

fn configure(
    cmd: &mut Command,
    effort: Option<&str>,
    gateway: Option<&(crate::providers::Provider, String)>,
) {
    if let Some(effort) = effort {
        cmd.arg("--effort")
            .arg(effort)
            .env("CLAUDE_CODE_EFFORT_LEVEL", effort);
    }
    if let Some((profile, token)) = gateway {
        cmd.args([
            "--safe-mode",
            "--setting-sources",
            "",
            "--strict-mcp-config",
            "--tools",
            "",
            "--disable-slash-commands",
        ]);
        for name in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_API_KEY_FILE",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
            "CLAUDE_CODE_SUBAGENT_MODEL",
            "CLAUDE_CODE_MAX_CONTEXT_TOKENS",
        ] {
            cmd.env_remove(name);
        }
        cmd.env("ANTHROPIC_BASE_URL", &profile.endpoint)
            .env("ANTHROPIC_AUTH_TOKEN", token)
            .env("ANTHROPIC_MODEL", &profile.model);
        if let Some(value) = &profile.options.subagent_model {
            cmd.env("CLAUDE_CODE_SUBAGENT_MODEL", value);
        }
        if let Some(value) = profile.options.context_tokens {
            cmd.env("CLAUDE_CODE_MAX_CONTEXT_TOKENS", value.to_string());
        }
    }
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
    let (resume, model, effort, gateway) = selection;
    let effective_model = model
        .as_deref()
        .or_else(|| gateway.as_ref().map(|(p, _)| p.model.as_str()));
    let mut cmd = command(binary, path, resume.as_deref(), effective_model);
    configure(&mut cmd, effort.as_deref(), gateway.as_ref());
    let mut child = cmd.spawn().map_err(|_| "Could not start Claude CLI")?;
    let mut input = child.stdin.take().ok_or("CLI stdin unavailable")?;
    let prompt = prompt.to_owned();
    // Write concurrently so large prompts cannot block stream consumption or Stop.
    let writer = tokio::spawn(async move {
        input.write_all(prompt.as_bytes()).await?;
        input.shutdown().await
    });
    let output = child.stdout.take().ok_or("CLI stdout unavailable")?;
    let (tx, mut events) = mpsc::channel(32);
    let reader = tokio::spawn(async move {
        let mut output = BufReader::new(output);
        loop {
            let mut bytes = Vec::new();
            let value = match (&mut output)
                .take((LIMIT + 1) as u64)
                .read_until(b'\n', &mut bytes)
                .await
            {
                Ok(0) => break,
                Ok(n) if n > LIMIT => Err("CLI event exceeded size limit".into()),
                Ok(_) => serde_json::from_slice::<Value>(&bytes)
                    .map_err(|_| "Invalid CLI stream event".to_string()),
                Err(_) => Err("Could not read CLI stream".into()),
            };
            let failed = value.is_err();
            if tx.send(value).await.is_err() || failed {
                break;
            }
        }
    });
    let mut state = Stream::default();
    let result = async {
        let notice = if gateway.is_some() {
            "Using the selected gateway through Claude CLI. Project tools and slash commands are unavailable in gateway mode."
        } else {
            "Using your installed Claude CLI and its normal authentication/configuration. Tools needing a permission prompt are denied automatically; GUI approvals are unavailable in CLI mode."
        };
        app.store.event(id.into(), "system", json!({"text":notice})).await?;
        loop {
            tokio::select! {
                cmd = rx.recv() => {
                    if cmd.is_none() || cmd.as_ref().is_some_and(|c| c["type"] == "interrupt") {
                        interrupt(&mut child).await;
                        return Ok(false);
                    }
                }
                event = events.recv() => {
                    let Some(event) = event else { break; };
                    let mut m = event?;
                    crate::codex::redact(&mut m, gateway.as_ref().map(|(_, key)| key.as_str()));
                    if let Some(sid) = m["session_id"].as_str() {
                        let sid = sid.to_owned(); let id = id.to_owned();
                        app.store.run(move |c| { c.execute("UPDATE sessions SET engine_session_id=?2 WHERE id=?1", rusqlite::params![id,sid]).map_err(err)?; Ok(()) }).await?;
                    }
                    if gateway.is_none() {
                        if let Some(windows) = crate::catalog::claude_quota(&m) {
                            app.store.event(id.into(), "quota", json!({"windows":windows})).await?;
                        }
                        if let Some(context) = crate::catalog::claude_context(&m) {
                            app.store.event(id.into(), "context_usage", context).await?;
                        }
                    }
                    for (kind, payload) in state.event(&m) { app.store.event(id.into(), kind, payload).await?; }
                }
            }
        }
        if let Some(e) = state.failure.take() { return Err(e); }
        if !state.complete { return Err("Claude CLI exited without a result. Check CLI login and compatibility in your terminal.".into()); }
        Ok(true)
    }.await;
    writer.abort();
    reader.abort();
    let exit = timeout(Duration::from_secs(3), child.wait()).await;
    if exit.is_err() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    if matches!(result, Ok(true)) && !matches!(exit, Ok(Ok(s)) if s.success()) {
        return Err("Claude CLI exited unsuccessfully".into());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gateway_options_are_child_only_and_do_not_put_token_in_arguments() {
        let mut cmd = command(
            Path::new("/usr/bin/claude"),
            "/tmp",
            None,
            Some("gateway-model"),
        );
        let profile = crate::providers::Provider {
            id: "profile".into(),
            name: "Example".into(),
            endpoint: "https://example.invalid".into(),
            model: "gateway-model".into(),
            key_configured: true,
            options: crate::providers::RuntimeOptions {
                runtime: crate::providers::Runtime::ClaudeCli,
                subagent_model: Some("helper-model".into()),
                context_tokens: Some(1_000_000),
            },
        };
        configure(&mut cmd, None, Some(&(profile, "synthetic-token".into())));
        let args: Vec<_> = cmd.as_std().get_args().collect();
        assert!(
            !args
                .iter()
                .any(|arg| arg.to_string_lossy().contains("synthetic-token"))
        );
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--tools" && pair[1].is_empty())
        );
        let env: std::collections::HashMap<_, _> = cmd.as_std().get_envs().collect();
        for (name, expected) in [
            ("ANTHROPIC_BASE_URL", "https://example.invalid"),
            ("ANTHROPIC_AUTH_TOKEN", "synthetic-token"),
            ("ANTHROPIC_MODEL", "gateway-model"),
            ("CLAUDE_CODE_SUBAGENT_MODEL", "helper-model"),
            ("CLAUDE_CODE_MAX_CONTEXT_TOKENS", "1000000"),
        ] {
            assert_eq!(
                env.get(std::ffi::OsStr::new(name)).copied().flatten(),
                Some(std::ffi::OsStr::new(expected))
            );
        }
        assert_eq!(
            env.get(std::ffi::OsStr::new("ANTHROPIC_API_KEY")),
            Some(&None)
        );
        assert!(!env.contains_key(std::ffi::OsStr::new("CLAUDECODE")));
    }

    #[test]
    fn auth_is_tristate_and_ignores_private_fields() {
        assert_eq!(
            authenticated(br#"{"loggedIn":true,"token":"secret"}"#),
            Some(true)
        );
        assert_eq!(authenticated(br#"{"loggedIn":false}"#), Some(false));
        for b in [b"invalid".as_slice(), b"{}", br#"{"loggedIn":"false"}"#] {
            assert_eq!(authenticated(b), None);
        }
    }
    #[test]
    fn stream_unicode_no_duplicates_error_and_denial() {
        let mut s = Stream::default();
        assert_eq!(s.event(&json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Xin chào 世界"}}}))[0].1["text"], "Xin chào 世界");
        assert!(s.event(&json!({"type":"assistant","message":{"content":[{"type":"text","text":"Xin chào 世界"}]}})).is_empty());
        let e = s.event(
            &json!({"type":"result","is_error":true,"errors":["failed"],"permission_denials":[{}]}),
        );
        assert_eq!(e[0].0, "system");
        assert!(s.complete);
        assert_eq!(s.failure.as_deref(), Some("failed"));
    }
    #[test]
    fn init_reports_only_safe_actual_model() {
        let mut s = Stream::default();
        assert_eq!(
            s.event(&json!({"type":"system","subtype":"init","model":"claude-custom"})),
            vec![(
                "system",
                json!({"text":"Model: claude-custom","model":"claude-custom"})
            )]
        );
        for model in [
            json!(null),
            json!(42),
            json!(""),
            json!(" \t"),
            json!("bad\u{1b}[0m"),
            json!("x".repeat(129)),
        ] {
            assert!(
                s.event(&json!({"type":"system","subtype":"init","model":model}))
                    .is_empty()
            );
        }
    }
    #[cfg(unix)]
    fn fake(body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("agent-desk-cli-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("claude");
        std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        file
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn fake_cli_prompt_stdin_not_argv_and_unicode_chunks() {
        let file = fake(
            "for arg do [ \"$arg\" != 'private prompt 世界' ] || exit 4; done\n[ \"$(cat)\" = 'private prompt 世界' ] || exit 5\nprintf '\\342'\nprintf '\\230\\203\\n'",
        );
        let mut child = command(&file, "/tmp", Some("session-id"), None)
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all("private prompt 世界".as_bytes())
            .await
            .unwrap();
        drop(stdin);
        let out = child.wait_with_output().await.unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8(out.stdout).unwrap(), "☃\n");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn fake_cli_model_is_separate_argv_and_default_omits_flag() {
        let file = fake(
            r#"found=0
for arg do
  [ "$arg" != 'private prompt 世界' ] || exit 4
  if [ "$found" = 1 ]; then
    [ "$arg" = 'custom model;not-a-shell' ] || exit 5
    found=2
  elif [ "$arg" = '--model' ]; then found=1; fi
done
[ "$found" = 2 ] || exit 6
[ "$(cat)" = 'private prompt 世界' ] || exit 7
"#,
        );
        let mut child = command(&file, "/tmp", None, Some("custom model;not-a-shell"))
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all("private prompt 世界".as_bytes())
            .await
            .unwrap();
        assert!(child.wait().await.unwrap().success());
        assert!(
            !command(&file, "/tmp", None, None)
                .as_std()
                .get_args()
                .any(|arg| arg == "--model")
        );
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn fake_cli_stream_result_error_and_utf8_split() {
        let file = fake(
            r#"cat >/dev/null
printf '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"'
printf '\342'
printf '\230\203'
printf '"}}}\n'
printf '%s\n' '{"type":"result","is_error":true,"errors":["fake failure"]}'
"#,
        );
        let app = App {
            store: crate::store::Store::open(Path::new(":memory:")).unwrap(),
            runs: std::sync::Arc::new(tokio::sync::Mutex::new(std::collections::HashMap::new())),
            token: std::sync::Arc::new("test".into()),
            bridge_path: PathBuf::new(),
            settings: crate::settings::Settings::load(file.parent().unwrap().to_path_buf())
                .unwrap(),
            providers: crate::providers::Providers::load(file.parent().unwrap().to_path_buf())
                .unwrap(),
        };
        let p = app.store.project("/tmp".into()).await.unwrap();
        let task = app.store.task(p.id, "test".into()).await.unwrap();
        let id = task["session"]["id"].as_str().unwrap();
        let (_tx, rx) = mpsc::channel(2);
        let result = run_binary(
            &app,
            id,
            "/tmp",
            "test",
            (None, None, None, None),
            rx,
            &file,
        )
        .await;
        assert_eq!(result.unwrap_err(), "fake failure");
        let events = app.store.events(id.into(), 0).await.unwrap();
        assert!(
            events
                .iter()
                .any(|e| e.kind == "text" && e.payload["text"] == "☃")
        );
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn fake_cli_auth_malformed_and_interrupt() {
        let file = fake("printf 'not-json'");
        assert_eq!(
            authenticated(&capture(&file, &["auth", "status", "--json"]).await.unwrap()),
            None
        );
        std::fs::write(
            &file,
            "#!/bin/sh\ntrap 'exit 0' INT\nprintf 'ready\\n'\nwhile :; do :; done\n",
        )
        .unwrap();
        let mut child = command(&file, "/tmp", None, None).spawn().unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .await
            .unwrap();
        timeout(Duration::from_secs(5), interrupt(&mut child))
            .await
            .unwrap();
        assert!(child.try_wait().unwrap().is_some());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
