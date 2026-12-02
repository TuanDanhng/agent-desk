use crate::{App, store::err};
use serde_json::{Value, json};
use std::{collections::HashMap, process::Stdio, sync::Arc};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{Mutex, mpsc},
    time::{Duration, timeout},
};

pub type Runs = Arc<Mutex<HashMap<String, Run>>>;
pub struct Run {
    pub project_id: String,
    pub sender: mpsc::Sender<Value>,
}

pub async fn git(path: &str, args: &[&str]) -> String {
    let mut child = match Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return format!("Git unavailable: {e}"),
    };
    let Some(stdout) = child.stdout.take() else {
        return "Git output unavailable".into();
    };
    let mut bytes = Vec::new();
    let result = timeout(Duration::from_secs(10), async {
        use tokio::io::AsyncReadExt;
        stdout.take(150_001).read_to_end(&mut bytes).await?;
        if bytes.len() > 150_000 {
            let _ = child.kill().await;
        }
        child.wait().await
    })
    .await;
    match result {
        Ok(Ok(status)) if status.success() || bytes.len() > 150_000 => {
            let truncated = bytes.len() > 150_000;
            bytes.truncate(150_000);
            let mut text = String::from_utf8_lossy(&bytes).into_owned();
            if truncated {
                text.push_str("\n[Output truncated at 150 KB]");
            }
            text
        }
        Ok(Ok(_)) => "Git unavailable: not a supported Git working tree or revision".into(),
        Ok(Err(e)) => format!("Git unavailable: {e}"),
        Err(_) => "Git command timed out".into(),
    }
}

fn resume_for_mode(resume: Option<String>, saved: Option<&str>, requested: &str) -> Option<String> {
    if saved.unwrap_or("claude") == requested {
        resume
    } else {
        None
    }
}

pub async fn start(
    app: App,
    id: String,
    prompt: String,
    engine: String,
    model: Option<String>,
    provider_id: Option<String>,
    effort: Option<String>,
) -> Result<(), String> {
    if !["demo", "claude", "cli", "agy", "codex", "provider"].contains(&engine.as_str()) {
        return Err("Unknown engine".into());
    }
    let provider_id = if engine == "provider" {
        Some(provider_id.ok_or("Select a custom provider")?)
    } else {
        None
    };
    let provider = if let Some(provider_id) = provider_id.clone() {
        let providers = app.providers.clone();
        Some(
            tokio::task::spawn_blocking(move || providers.resolve(&provider_id))
                .await
                .map_err(|_| "Could not resolve provider credentials")??,
        )
    } else {
        None
    };
    let gateway = provider.as_ref().is_some_and(|(profile, _)| {
        profile.options.runtime == crate::providers::Runtime::ClaudeCli
    });
    let mut runs = app.runs.lock().await;
    let (project, path, mut resume, _) = app.store.context(id.clone()).await?;
    if runs.values().any(|r| r.project_id == project) {
        return Err("A session is already running in this project".into());
    }
    if engine == "claude"
        && (app.settings.key().is_none()
            || !crate::settings::Settings::bridge_installed(&app.bridge_path))
    {
        return Err(
            "Install the bridge dependencies and configure ANTHROPIC_API_KEY before using Claude"
                .into(),
        );
    }
    if engine == "cli" {
        crate::cli::available()?;
    }
    if engine == "agy" {
        crate::agy::available()?;
    }
    if gateway {
        crate::cli::discover()?;
    }
    if engine == "codex" || (engine == "provider" && !gateway) {
        crate::codex::available()?;
    }
    let sid = id.clone();
    let (mode, saved_provider): (Option<String>, Option<String>) = app
        .store
        .run(move |c| {
            c.query_row(
                "SELECT engine_mode,provider_id FROM sessions WHERE id=?1",
                [sid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)
        })
        .await?;
    // Legacy engine ids came from the SDK bridge, never the installed CLI.
    resume = resume_for_mode(resume, mode.as_deref(), &engine);
    if engine == "provider" && saved_provider != provider_id {
        resume = None;
    }
    let sid = id.clone();
    let mode = engine.clone();
    let saved_resume = resume.clone();
    let saved_model = model.clone();
    let saved_effort = effort.clone();
    app.store
        .run(move |c| {
            c.execute(
                "UPDATE sessions SET engine_mode=?2,engine_session_id=?3,model=?4,provider_id=?5,effort=?6 WHERE id=?1",
                rusqlite::params![sid, mode, saved_resume, saved_model, provider_id, saved_effort],
            )
            .map_err(err)?;
            Ok(())
        })
        .await?;
    let (sender, receiver) = mpsc::channel(32);
    let baseline = git(&path, &["status", "--porcelain=v1"]).await;
    let sid = id.clone();
    let inspection =
        engine == "cli" && resume.is_some() && matches!(prompt.as_str(), "/usage" | "/context");
    app.store.run(move|c| {
        if inspection {
            c.execute("UPDATE sessions SET status='running' WHERE id=?1",[sid]).map_err(err)?;
        } else {
            c.execute("UPDATE sessions SET status='running',baseline=?2,draft='' WHERE id=?1",rusqlite::params![sid,baseline]).map_err(err)?;
            c.execute("UPDATE tasks SET status='in_progress' WHERE id=(SELECT task_id FROM sessions WHERE id=?1)",[sid]).map_err(err)?;
        }
        Ok(())
    }).await?;
    app.store
        .event(id.clone(), "user", json!({"text":prompt}))
        .await?;
    runs.insert(
        id.clone(),
        Run {
            project_id: project,
            sender,
        },
    );
    drop(runs);
    tokio::spawn(async move {
        let result = if engine == "demo" {
            demo(&app, &id, receiver).await
        } else if engine == "cli" || gateway {
            crate::cli::run(
                &app,
                &id,
                &path,
                &prompt,
                (resume, model, effort, provider),
                receiver,
            )
            .await
        } else if engine == "agy" {
            crate::agy::run(
                &app,
                &id,
                &path,
                &prompt,
                resume,
                model.map(|id| match effort {
                    Some(level) => format!("{id}-{level}"),
                    None => id,
                }),
                receiver,
            )
            .await
        } else if engine == "codex" || engine == "provider" {
            crate::codex::run(
                &app,
                &id,
                &path,
                &prompt,
                (resume, model, provider, effort),
                receiver,
            )
            .await
        } else {
            bridge(&app, &id, &path, &prompt, (resume, model, effort), receiver).await
        };
        let sid = id.clone();
        let _=app.store.run(move|c| {
            c.execute("INSERT INTO events(session_id,kind,payload) SELECT p.session_id,'approval_resolved',json_object('request_id',json_extract(p.payload,'$.request_id'),'allow',json('false'),'reason','run_ended') FROM events p WHERE p.session_id=?1 AND p.kind='permission' AND NOT EXISTS(SELECT 1 FROM events r WHERE r.session_id=p.session_id AND r.kind='approval_resolved' AND json_extract(r.payload,'$.request_id')=json_extract(p.payload,'$.request_id'))",[sid]).map_err(err)?;
            Ok(())
        }).await;
        match result {
            Ok(true) => {
                let _ = app.store.status(id.clone(), "idle").await;
                let _ = app.store.event(id.clone(), "done", json!({})).await;
                if !inspection {
                    let sid = id.clone();
                    let _=app.store.run(move|c|{c.execute("UPDATE tasks SET status='review' WHERE id=(SELECT task_id FROM sessions WHERE id=?1)",[sid]).map_err(err)?;Ok(())}).await;
                }
            }
            Ok(false) => {
                let _ = app.store.status(id.clone(), "interrupted").await;
                let _=app.store.event(id.clone(),"system",json!({"text":"Run interrupted. No operation will be replayed automatically."})).await;
            }
            Err(e) => {
                let _ = app.store.status(id.clone(), "failed").await;
                let _ = app
                    .store
                    .event(id.clone(), "error", json!({"message":e}))
                    .await;
            }
        }
        app.runs.lock().await.remove(&id);
    });
    Ok(())
}

async fn demo(app: &App, id: &str, mut rx: mpsc::Receiver<Value>) -> Result<bool, String> {
    app.store.event(id.into(),"system",json!({"text":"DEMO: deterministic local simulation. No model calls or files modified."})).await?;
    for word in [
        "Xin chào! ",
        "This is a local demo. ",
        "Permissions, history, and interruption work without an API call.\n",
    ] {
        tokio::select! {
            _=tokio::time::sleep(Duration::from_millis(180))=>app.store.event(id.into(),"text",json!({"text":word})).await?,
            _=rx.recv()=>return Ok(false),
        }
    }
    let request = uuid::Uuid::new_v4().to_string();
    app.store.status(id.into(), "waiting_approval").await?;
    app.store.event(id.into(),"permission",json!({"request_id":request,"tool":"Demo inspection","input":{"action":"Simulate a read-only inspection; no command will run"}})).await?;
    while let Some(cmd) = rx.recv().await {
        if cmd["type"] == "interrupt" {
            return Ok(false);
        }
        if cmd["type"] == "approve" && cmd["request_id"] == request {
            let allow = cmd["allow"].as_bool().unwrap_or(false);
            app.store.status(id.into(), "running").await?;
            app.store
                .event(
                    id.into(),
                    "approval_resolved",
                    json!({"request_id":request,"allow":allow}),
                )
                .await?;
            app.store.event(id.into(),"text",json!({"text":if allow {"\nDemo inspection approved. No real tools executed. Ready for your review."} else {"\nDemo inspection denied. No action executed. Ready for your review."}})).await?;
            return Ok(true);
        }
    }
    Ok(false)
}

async fn read_event(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    buffer: &mut Vec<u8>,
) -> std::io::Result<usize> {
    reader.take(2_000_001).read_until(b'\n', buffer).await
}

async fn bridge(
    app: &App,
    id: &str,
    path: &str,
    prompt: &str,
    (resume, model, effort): (Option<String>, Option<String>, Option<String>),
    mut rx: mpsc::Receiver<Value>,
) -> Result<bool, String> {
    let key = app
        .settings
        .key()
        .ok_or("Configure an API key in Settings")?;
    let node = std::env::var_os("AGENT_DESK_NODE").unwrap_or_else(|| "node".into());
    let mut child = Command::new(node)
        .arg(&app.bridge_path)
        .current_dir(path)
        .env_remove("CLAUDECODE")
        .env("ANTHROPIC_API_KEY", key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().ok_or("Bridge stdin unavailable")?;
    let output = child.stdout.take().ok_or("Bridge stdout unavailable")?;
    let mut start = json!({"type":"start","cwd":path,"prompt":prompt});
    if let Some(resume) = resume {
        start["resume"] = json!(resume);
    }
    if let Some(model) = model {
        start["model"] = json!(model);
    }
    if let Some(effort) = effort {
        start["effort"] = json!(effort);
    }
    input
        .write_all(format!("{start}\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let (event_tx, mut event_rx) = mpsc::channel(32);
    let reader = tokio::spawn(async move {
        let mut output = BufReader::new(output);
        loop {
            let mut bytes = Vec::new();
            let event = match read_event(&mut output, &mut bytes).await {
                Ok(0) => break,
                Ok(n) if n > 2_000_000 => Err("Engine event exceeded size limit".to_string()),
                Ok(_) => serde_json::from_slice::<Value>(&bytes)
                    .map_err(|e| format!("Invalid engine event: {e}")),
                Err(e) => Err(e.to_string()),
            };
            let failed = event.is_err();
            if event_tx.send(event).await.is_err() || failed {
                break;
            }
        }
    });
    let mut complete = false;
    let mut streamed = false;
    let mut failure = None;
    let mut stopped = false;
    let stop_deadline = tokio::time::sleep(Duration::from_secs(86_400));
    tokio::pin!(stop_deadline);
    loop {
        tokio::select! {
            _=&mut stop_deadline, if stopped=>break,
            cmd=rx.recv(), if !stopped=> {
                let Some(cmd)=cmd else {break};
                input.write_all(format!("{cmd}\n").as_bytes()).await.map_err(|e|e.to_string())?;
                if cmd["type"]=="interrupt" {
                    stopped=true;
                    stop_deadline.as_mut().reset(tokio::time::Instant::now()+Duration::from_secs(5));
                }
            }
            event=event_rx.recv()=> {
                let Some(event)=event else {break};
                let value=match event {Ok(value)=>value,Err(e)=>{failure=Some(e);break}};
                match value["type"].as_str() {
                    Some("approval_resolved")=> {
                        app.store.status(id.into(),"running").await?;
                        app.store.event(id.into(),"approval_resolved",json!({"request_id":value["request_id"],"allow":value["allow"],"reason":value["reason"]})).await?;
                    }
                    Some("permission")=>{app.store.status(id.into(),"waiting_approval").await?;app.store.event(id.into(),"permission",json!({"request_id":value["request_id"],"tool":value["tool"],"input":value["input"]})).await?;}
                    Some("message")=> {
                        let m=&value["message"];
                        if let Some(windows) = crate::catalog::claude_quota(m) {
                            app.store.event(id.into(), "quota", json!({"windows":windows})).await?;
                        }
                        if let Some(context) = crate::catalog::claude_context(m) {
                            app.store.event(id.into(), "context_usage", context).await?;
                        }
                        if m["type"] == "system" && m["subtype"] == "init"
                            && let Some(model) = m["model"].as_str().filter(|model| !model.trim().is_empty() && model.len() <= 128 && !model.chars().any(char::is_control))
                        {
                            app.store.event(id.into(), "system", json!({"text":format!("Model: {model}"),"model":model})).await?;
                        }
                        if let Some(sid)=m["session_id"].as_str() {let sid=sid.to_string();let id=id.to_string();app.store.run(move|c|{c.execute("UPDATE sessions SET engine_session_id=?2 WHERE id=?1",rusqlite::params![id,sid]).map_err(err)?;Ok(())}).await?;}
                        if m["type"]=="stream_event" && m["event"]["type"]=="content_block_delta" && m["event"]["delta"]["type"]=="text_delta" {
                            streamed=true;app.store.event(id.into(),"text",json!({"text":m["event"]["delta"]["text"]})).await?;
                        }
                        if m["type"]=="assistant" {
                            if let Some(blocks)=m["message"]["content"].as_array() {for block in blocks {match block["type"].as_str() {
                                Some("text") if !streamed=>app.store.event(id.into(),"text",json!({"text":block["text"]})).await?,
                                Some("tool_use")=>app.store.event(id.into(),"tool",json!({"name":block["name"],"input":block["input"]})).await?,_=>{}
                            }}}
                            streamed=false;
                        }
                        if m["type"]=="user" && let Some(blocks)=m["message"]["content"].as_array() {
                            for b in blocks {
                                if b["type"]=="tool_result" {
                                    app.store.event(id.into(),"tool_result",json!({"content":b["content"],"is_error":b["is_error"]})).await?;
                                }
                            }
                        }
                        if m["type"]=="result" && m["is_error"]==true {failure=Some(m["errors"].to_string());}
                    }
                    Some("done")=>{complete=true;break}
                    Some("error")=>{failure=Some(value["message"].as_str().unwrap_or("Engine failed").into());break}
                    _=>{}
                }
            }
        }
    }
    reader.abort();
    drop(input);
    if timeout(Duration::from_secs(4), child.wait()).await.is_err() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    if stopped {
        return Ok(false);
    }
    if let Some(e) = failure {
        return Err(e);
    }
    if !complete {
        return Err("Engine exited without a completion event".into());
    }
    Ok(true)
}

#[cfg(test)]
mod cli_resume_tests {
    use super::resume_for_mode;
    #[test]
    fn switching_engine_never_resumes_another_engine() {
        for (saved, requested) in [
            (Some("demo"), "cli"),
            (Some("cli"), "claude"),
            (Some("claude"), "cli"),
            (None, "cli"),
        ] {
            assert_eq!(resume_for_mode(Some("old".into()), saved, requested), None);
        }
        assert_eq!(
            resume_for_mode(Some("cli".into()), Some("cli"), "cli"),
            Some("cli".into())
        );
        assert_eq!(
            resume_for_mode(Some("sdk".into()), None, "claude"),
            Some("sdk".into())
        );
    }
}
