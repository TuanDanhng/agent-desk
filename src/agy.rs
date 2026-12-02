//! ACP is only a transport/UI: the installed Antigravity harness owns auth and tools.
use crate::{App, store::err};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
    time::{Duration, timeout},
};

const LIMIT: usize = 2_000_000;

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

pub fn available() -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("AGENT_DESK_AGY_BIN") {
        let path = PathBuf::from(value);
        return if executable(&path) {
            Ok(path)
        } else {
            Err("AGENT_DESK_AGY_BIN must name an absolute executable file".into())
        };
    }
    let mut paths = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        paths.push(PathBuf::from(home).join(".local/bin/agy"));
    }
    paths.extend([
        PathBuf::from("/usr/local/bin/agy"),
        PathBuf::from("/usr/bin/agy"),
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
            paths.push(dir.join("agy"));
        }
    }
    paths
        .into_iter()
        .find(|p| {
            executable(p)
                && p.canonicalize()
                    .is_ok_and(|p| !p.starts_with("/usr/lib/agent-desk"))
        })
        .ok_or_else(|| {
            "Antigravity CLI not found. Install agy and sign in in your terminal.".into()
        })
}

async fn capture(binary: &Path, args: &[&str]) -> Result<String, String> {
    let mut child = Command::new(binary)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "Could not start agy")?;
    let output = child.stdout.take().ok_or("agy stdout unavailable")?;
    let result = timeout(Duration::from_secs(10), async {
        let mut bytes = Vec::new();
        output
            .take(65_537)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "Could not read agy output")?;
        if bytes.len() > 65_536 {
            return Err("agy output exceeded size limit");
        }
        if !child
            .wait()
            .await
            .map_err(|_| "Could not wait for agy")?
            .success()
        {
            return Err("agy command failed; check login in your terminal");
        }
        String::from_utf8(bytes).map_err(|_| "agy output was not UTF-8")
    })
    .await;
    result
        .map_err(|_| "agy command timed out".to_string())?
        .map_err(str::to_owned)
}

pub async fn status() -> Value {
    let binary = match available() {
        Ok(p) => p,
        Err(e) => {
            return json!({"installed":false,"path":null,"version":null,"authenticated":null,"auth_error":e});
        }
    };
    let version = capture(&binary, &["--version"])
        .await
        .ok()
        .filter(|s| {
            s.trim().len() <= 128
                && s.trim()
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " .()-+_".contains(c))
        })
        .map(|s| s.trim().to_owned());
    json!({"installed":true,"path":binary,"version":version,"authenticated":null,"auth_error":"Authentication is managed by agy; sign in in your terminal."})
}

fn parse_models(output: &str) -> Result<Value, String> {
    let mut models = Vec::new();
    for line in output.lines().filter(|l| !l.trim().is_empty()) {
        let (id, name) = line
            .split_once('\t')
            .ok_or("Unexpected agy models output (expected tab-separated ID and name)")?;
        if id.trim().is_empty() || name.trim().is_empty() {
            return Err("Invalid agy model entry".into());
        }
        models.push(json!({"id":id.trim(),"name":name.trim()}));
    }
    Ok(json!(models))
}

pub async fn models() -> Result<Value, String> {
    parse_models(&capture(&available()?, &["models"]).await?)
}

struct Acp<'a> {
    app: &'a App,
    id: &'a str,
    send: mpsc::Sender<Value>,
    events: mpsc::Receiver<Result<Value, String>>,
    controls: mpsc::Receiver<Value>,
    session: Option<String>,
    pending: HashMap<String, (Value, Value)>,
    next: u64,
    replay: bool,
}

impl Acp<'_> {
    async fn send(&self, value: Value) -> Result<(), String> {
        timeout(Duration::from_secs(5), self.send.send(value))
            .await
            .map_err(|_| "ACP write timed out")?
            .map_err(|_| "ACP input closed".into())
    }

    async fn cancel(&mut self) -> Result<(), String> {
        let pending: Vec<_> = self.pending.drain().map(|(_, (rpc, _))| rpc).collect();
        for rpc in pending {
            self.send(
                json!({"jsonrpc":"2.0","id":rpc,"result":{"outcome":{"outcome":"cancelled"}}}),
            )
            .await?;
        }
        if let Some(sid) = &self.session {
            self.send(
                json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":sid}}),
            )
            .await?;
        }
        Ok(())
    }

    async fn control(&mut self, cmd: Option<Value>) -> Result<bool, String> {
        let Some(cmd) = cmd else {
            self.cancel().await?;
            return Ok(false);
        };
        if cmd["type"] == "interrupt" {
            self.cancel().await?;
            return Ok(false);
        }
        if cmd["type"] == "approve"
            && let Some(request) = cmd["request_id"].as_str()
            && let Some((rpc, params)) = self.pending.remove(request)
        {
            let allow = cmd["allow"].as_bool().unwrap_or(false);
            let outcome = permission_outcome(&params, allow);
            let selected = outcome["outcome"] == "selected";
            self.send(json!({"jsonrpc":"2.0","id":rpc,"result":{"outcome":outcome}}))
                .await?;
            self.app
                .store
                .event(
                    self.id.into(),
                    "approval_resolved",
                    json!({"request_id":request,"allow":allow && selected}),
                )
                .await?;
            self.app
                .store
                .status(
                    self.id.into(),
                    if self.pending.is_empty() {
                        "running"
                    } else {
                        "waiting_approval"
                    },
                )
                .await?;
        }
        Ok(true)
    }

    async fn incoming(&mut self, m: Value) -> Result<(), String> {
        if let Some(method) = m["method"].as_str() {
            if let Some(rpc) = m.get("id") {
                if method == "session/request_permission"
                    && self.session.as_deref() == m["params"]["sessionId"].as_str()
                {
                    let request = uuid::Uuid::new_v4().to_string();
                    let params = m["params"].clone();
                    self.app.store.event(self.id.into(), "permission", json!({"request_id":request,"tool":params["toolCall"]["title"].as_str().unwrap_or("Antigravity tool"),"input":params["toolCall"]})).await?;
                    self.app
                        .store
                        .status(self.id.into(), "waiting_approval")
                        .await?;
                    self.pending.insert(request, (rpc.clone(), params));
                } else {
                    self.send(json!({"jsonrpc":"2.0","id":rpc,"error":{"code":-32601,"message":"Client method not supported"}})).await?;
                }
            } else if method == "session/update"
                && !self.replay
                && self.session.as_deref() == m["params"]["sessionId"].as_str()
            {
                let update = &m["params"]["update"];
                match update["sessionUpdate"].as_str() {
                    Some("agent_message_chunk") if update["content"]["type"] == "text" => {
                        if let Some(text) = update["content"]["text"].as_str() {
                            self.app
                                .store
                                .event(self.id.into(), "text", json!({"text":text}))
                                .await?;
                        }
                    }
                    Some("tool_call" | "tool_call_update") => {
                        let kind =
                            if matches!(update["status"].as_str(), Some("completed" | "failed")) {
                                "tool_result"
                            } else {
                                "tool"
                            };
                        let payload = if kind == "tool_result" {
                            json!({"tool_call_id":update["toolCallId"],"content":update.get("rawOutput").unwrap_or(&update["content"]),"is_error":update["status"] == "failed"})
                        } else {
                            json!({"tool_call_id":update["toolCallId"],"name":update["title"],"input":update["rawInput"],"status":update["status"]})
                        };
                        self.app.store.event(self.id.into(), kind, payload).await?;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    // No prompt deadline: a turn may legitimately wait for a human permission decision.
    async fn call(&mut self, method: &str, params: Value) -> Result<Option<Value>, String> {
        self.next += 1;
        let rpc = format!("desk-{}", self.next);
        self.send(json!({"jsonrpc":"2.0","id":rpc,"method":method,"params":params}))
            .await?;
        let deadline = tokio::time::sleep(Duration::from_secs(30));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline, if method != "session/prompt" => return Err(format!("ACP {method} timed out")),
                cmd = self.controls.recv() => if !self.control(cmd).await? { return Ok(None); },
                event = self.events.recv() => {
                    let m = event.ok_or("Antigravity ACP exited before replying")??;
                    if m["jsonrpc"] != "2.0" { return Err("Invalid ACP JSON-RPC envelope".into()); }
                    if m.get("method").is_none() && m["id"] == rpc {
                        if let Some(error) = m.get("error") { return Err(format!("ACP {method} failed: {}", error["message"].as_str().unwrap_or("Unknown error"))); }
                        return m.get("result").cloned().map(Some).ok_or_else(|| "ACP response missing result".into());
                    }
                    self.incoming(m).await?;
                }
            }
        }
    }

    async fn turn(
        &mut self,
        path: &str,
        prompt: &str,
        resume: Option<String>,
        model: Option<String>,
    ) -> Result<bool, String> {
        let Some(init) = self.call("initialize", json!({"protocolVersion":1,"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false},"clientInfo":{"name":"agent-desk","version":env!("CARGO_PKG_VERSION")}})).await? else { return Ok(false); };
        if init["protocolVersion"] != 1 {
            return Err("Antigravity ACP protocol version is unsupported".into());
        }
        let (method, params) = if let Some(sid) = resume {
            if init["agentCapabilities"]["loadSession"] != true {
                return Err("This Antigravity CLI cannot resume ACP sessions; start a new session explicitly.".into());
            }
            self.session = Some(sid.clone());
            self.replay = true;
            (
                "session/load",
                json!({"sessionId":sid,"cwd":path,"mcpServers":[]}),
            )
        } else {
            ("session/new", json!({"cwd":path,"mcpServers":[]}))
        };
        let Some(session) = self.call(method, params).await? else {
            return Ok(false);
        };
        self.replay = false;
        if method == "session/new" {
            self.session = Some(
                session["sessionId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("ACP session/new omitted sessionId")?
                    .to_owned(),
            );
        }
        let sid = self.session.clone().ok_or("ACP session missing")?;
        let id = self.id.to_owned();
        let saved = sid.clone();
        self.app
            .store
            .run(move |c| {
                c.execute(
                    "UPDATE sessions SET engine_session_id=?2 WHERE id=?1",
                    rusqlite::params![id, saved],
                )
                .map_err(err)?;
                Ok(())
            })
            .await?;
        let mut actual_model = session["models"]["currentModelId"]
            .as_str()
            .map(str::to_owned);
        if let Some(model) = model {
            if !session["models"]["availableModels"]
                .as_array()
                .is_some_and(|models| models.iter().any(|m| m["modelId"] == model))
            {
                return Err("Requested model is not advertised by this ACP session".into());
            }
            if self
                .call(
                    "session/set_model",
                    json!({"sessionId":sid,"modelId":model}),
                )
                .await?
                .is_none()
            {
                return Ok(false);
            }
            actual_model = Some(model);
        }
        if let Some(model) = actual_model {
            self.app
                .store
                .event(
                    self.id.into(),
                    "system",
                    json!({"text":format!("Antigravity ACP model: {model}"),"model":model}),
                )
                .await?;
        }
        let Some(result) = self
            .call(
                "session/prompt",
                json!({"sessionId":sid,"prompt":[{"type":"text","text":prompt}]}),
            )
            .await?
        else {
            return Ok(false);
        };
        match result["stopReason"].as_str() {
            Some("end_turn") if !self.pending.is_empty() => {
                Err("Antigravity ended its turn with unresolved permission requests".into())
            }
            Some("end_turn") => Ok(true),
            Some("cancelled") => Ok(false),
            Some(reason) => Err(format!("Antigravity turn stopped: {reason}")),
            None => Err("ACP prompt response omitted stopReason".into()),
        }
    }
}

fn permission_outcome(params: &Value, allow: bool) -> Value {
    let kind = if allow { "allow_once" } else { "reject_once" };
    if let Some(option) = params["options"].as_array().and_then(|a| {
        a.iter()
            .find(|o| o["kind"] == kind && o["optionId"].is_string())
    }) {
        json!({"outcome":"selected","optionId":option["optionId"]})
    } else {
        json!({"outcome":"cancelled"})
    }
}

pub async fn run(
    app: &App,
    id: &str,
    path: &str,
    prompt: &str,
    resume: Option<String>,
    model: Option<String>,
    rx: mpsc::Receiver<Value>,
) -> Result<bool, String> {
    run_binary(app, id, path, prompt, (resume, model), rx, &available()?).await
}

async fn run_binary(
    app: &App,
    id: &str,
    path: &str,
    prompt: &str,
    selection: (Option<String>, Option<String>),
    rx: mpsc::Receiver<Value>,
    binary: &Path,
) -> Result<bool, String> {
    let (resume, model) = selection;
    let mut child = Command::new(binary)
        .arg("acp")
        .current_dir(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "Could not start agy acp")?;
    let mut input = child.stdin.take().ok_or("ACP stdin unavailable")?;
    let mut output = BufReader::new(child.stdout.take().ok_or("ACP stdout unavailable")?);
    let (send, mut outgoing) = mpsc::channel::<Value>(32);
    let (tx, events) = mpsc::channel(32);
    let writer_tx = tx.clone();
    let mut writer = tokio::spawn(async move {
        while let Some(m) = outgoing.recv().await {
            if input.write_all(format!("{m}\n").as_bytes()).await.is_err() {
                let _ = writer_tx.send(Err("ACP write failed".into())).await;
                break;
            }
        }
    });
    let reader = tokio::spawn(async move {
        loop {
            let mut bytes = Vec::new();
            let event = match (&mut output)
                .take((LIMIT + 1) as u64)
                .read_until(b'\n', &mut bytes)
                .await
            {
                Ok(0) => {
                    let _ = tx.send(Err("Antigravity ACP closed stdout".into())).await;
                    break;
                }
                Ok(n) if n > LIMIT => Err("ACP event exceeded size limit".into()),
                Ok(_) => serde_json::from_slice(&bytes).map_err(|_| "Invalid ACP JSON".into()),
                Err(_) => Err("ACP read failed".into()),
            };
            let failed = event.is_err();
            if tx.send(event).await.is_err() || failed {
                break;
            }
        }
    });
    let mut acp = Acp {
        app,
        id,
        send,
        events,
        controls: rx,
        session: None,
        pending: HashMap::new(),
        next: 0,
        replay: false,
    };
    let result = acp.turn(path, prompt, resume, model).await;
    // Flush queued cancellation/permission replies before closing stdin.
    drop(acp);
    if timeout(Duration::from_secs(1), &mut writer).await.is_err() {
        writer.abort();
    }
    reader.abort();
    if timeout(Duration::from_secs(2), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_and_permissions_are_strict() {
        assert_eq!(
            parse_models("model-a\tModel A\nmodel-b\tModel B\n").unwrap()[1]["id"],
            "model-b"
        );
        assert!(parse_models("unexpected output").is_err());
        let options = json!({"options":[{"optionId":"always","kind":"allow_always"},{"optionId":"once","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]});
        assert_eq!(permission_outcome(&options, true)["optionId"], "once");
        assert_eq!(permission_outcome(&options, false)["optionId"], "no");
        assert_eq!(
            permission_outcome(
                &json!({"options":[{"optionId":"always","kind":"allow_always"}]}),
                true
            )["outcome"],
            "cancelled"
        );
    }

    #[cfg(unix)]
    async fn exercise(
        resume: bool,
        load: bool,
        permission: &str,
        stop: &str,
    ) -> Result<bool, String> {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("agent-desk-acp-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let binary = dir.join("agy");
        let script = r##"#!/usr/bin/python3 -I
import json, sys
assert sys.argv[1:] == ['acp']
LOAD = __LOAD__
RESUME = __RESUME__
PERMISSION = '__PERMISSION__'
STOP = '__STOP__'
def send(v):
    print(json.dumps(dict(jsonrpc='2.0', **v)), flush=True)
def reply(m, result):
    send(dict(id=m['id'], result=result))
def update(u):
    send(dict(method='session/update', params=dict(sessionId='fake-session', update=u)))
for line in sys.stdin:
    m = json.loads(line)
    method = m.get('method')
    p = m.get('params', {})
    if method == 'initialize':
        assert p['protocolVersion'] == 1
        assert p['clientCapabilities'] == dict(fs=dict(readTextFile=False, writeTextFile=False), terminal=False)
        reply(m, dict(protocolVersion=1, agentCapabilities=dict(loadSession=LOAD)))
    elif method in ('session/new', 'session/load'):
        assert method == ('session/load' if RESUME else 'session/new')
        assert p['cwd'] == '/tmp' and p['mcpServers'] == []
        if RESUME:
            assert p['sessionId'] == 'fake-session'
            update(dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text='replayed text')))
        reply(m, dict(sessionId='fake-session', models=dict(currentModelId='old', availableModels=[dict(modelId='chosen', name='Chosen')])))
    elif method == 'session/set_model':
        assert p == dict(sessionId='fake-session', modelId='chosen')
        reply(m, {})
    elif method == 'session/prompt':
        assert p == dict(sessionId='fake-session', prompt=[dict(type='text', text='private prompt 世界')])
        prompt_id = m['id']
        update(dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text='hello 世界')))
        update(dict(sessionUpdate='tool_call', toolCallId='t1', title='Inspect', status='in_progress', rawInput=dict(path='example')))
        send(dict(id='unsupported', method='fs/read_text_file', params=dict(path='/not/read')))
    elif m.get('id') == 'unsupported':
        assert m['error']['code'] == -32601
        if PERMISSION:
            send(dict(id='permission-rpc', method='session/request_permission', params=dict(sessionId='fake-session', toolCall=dict(toolCallId='t1', title='Inspect'), options=[dict(optionId='always', kind='allow_always'), dict(optionId='allow', kind='allow_once'), dict(optionId='deny', kind='reject_once')])))
        else:
            send(dict(id=prompt_id, result=dict(stopReason=STOP)))
    elif m.get('id') == 'permission-rpc':
        if PERMISSION == 'interrupt':
            assert m['result']['outcome'] == dict(outcome='cancelled')
        else:
            assert m['result']['outcome'] == dict(outcome='selected', optionId=PERMISSION)
            update(dict(sessionUpdate='tool_call_update', toolCallId='t1', status='completed', rawOutput='evidence'))
            send(dict(id=prompt_id, result=dict(stopReason=STOP)))
    elif method == 'session/cancel':
        assert p['sessionId'] == 'fake-session'
        send(dict(id=prompt_id, result=dict(stopReason='cancelled')))
    else:
        raise AssertionError(m)
"##.replace("__LOAD__", if load { "True" } else { "False" })
            .replace("__RESUME__", if resume { "True" } else { "False" })
            .replace("__PERMISSION__", permission).replace("__STOP__", stop);
        std::fs::write(&binary, script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let app = App {
            store: crate::store::Store::open(Path::new(":memory:")).unwrap(),
            runs: std::sync::Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            token: std::sync::Arc::new("test".into()),
            bridge_path: PathBuf::new(),
            settings: crate::settings::Settings::load(dir.clone()).unwrap(),
            providers: crate::providers::Providers::load(dir.clone()).unwrap(),
        };
        let project = app.store.project("/tmp".into()).await.unwrap();
        let task = app.store.task(project.id, "test".into()).await.unwrap();
        let id = task["session"]["id"].as_str().unwrap().to_owned();
        let (tx, rx) = mpsc::channel(4);
        let store = app.store.clone();
        let sid = id.clone();
        let permission = permission.to_owned();
        let controller = tokio::spawn(async move {
            if permission.is_empty() {
                std::future::pending::<()>().await;
            }
            loop {
                let events = store.events(sid.clone(), 0).await.unwrap();
                if let Some(e) = events.iter().find(|e| e.kind == "permission") {
                    let cmd = if permission == "interrupt" {
                        json!({"type":"interrupt"})
                    } else {
                        json!({"type":"approve","request_id":e.payload["request_id"],"allow":permission == "allow"})
                    };
                    tx.send(cmd).await.unwrap();
                    std::future::pending::<()>().await;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let result = timeout(
            Duration::from_secs(8),
            run_binary(
                &app,
                &id,
                "/tmp",
                "private prompt 世界",
                (resume.then(|| "fake-session".into()), Some("chosen".into())),
                rx,
                &binary,
            ),
        )
        .await
        .expect("fake ACP test timed out");
        controller.abort();
        let events = app.store.events(id.clone(), 0).await.unwrap();
        assert!(
            !events
                .iter()
                .any(|e| e.kind == "text" && e.payload["text"] == "replayed text")
        );
        if result.is_ok() {
            assert!(
                events
                    .iter()
                    .any(|e| e.kind == "text" && e.payload["text"] == "hello 世界")
            );
            assert!(
                events
                    .iter()
                    .any(|e| e.kind == "tool" && e.payload["tool_call_id"] == "t1")
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
        result
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn fake_acp_new_model_stream_and_allow_deny() {
        assert_eq!(exercise(false, true, "allow", "end_turn").await, Ok(true));
        assert_eq!(exercise(false, true, "deny", "end_turn").await, Ok(true));
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn fake_acp_load_or_explicit_resume_error() {
        assert_eq!(exercise(true, true, "", "end_turn").await, Ok(true));
        assert!(
            exercise(true, false, "", "end_turn")
                .await
                .unwrap_err()
                .contains("cannot resume")
        );
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn fake_acp_cancel_and_stop_reasons() {
        assert_eq!(
            exercise(false, true, "interrupt", "end_turn").await,
            Ok(false)
        );
        assert_eq!(exercise(false, true, "", "cancelled").await, Ok(false));
        assert!(
            exercise(false, true, "", "max_tokens")
                .await
                .unwrap_err()
                .contains("max_tokens")
        );
    }
}
