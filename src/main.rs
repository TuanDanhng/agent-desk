mod agy;
mod catalog;
mod cli;
mod codex;
mod engine;
mod providers;
mod settings;
mod store;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use engine::Runs;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use store::{Entity, MutationError, Store, err};
use tokio::sync::Mutex;
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

#[derive(Clone)]
pub struct App {
    store: Store,
    runs: Runs,
    token: Arc<String>,
    bridge_path: PathBuf,
    settings: settings::Settings,
    providers: providers::Providers,
}
#[derive(Debug)]
struct Error(StatusCode, String);
impl From<String> for Error {
    fn from(s: String) -> Self {
        Self(StatusCode::BAD_REQUEST, s)
    }
}
impl From<MutationError> for Error {
    fn from(error: MutationError) -> Self {
        match error {
            MutationError::NotFound(entity) => Self(
                StatusCode::NOT_FOUND,
                format!("{} not found", entity.label()),
            ),
            MutationError::Conflict(message) => Self(StatusCode::CONFLICT, message.into()),
            MutationError::Database(message) => {
                tracing::error!(%message, "Workspace database mutation failed");
                Self(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Database update failed".into(),
                )
            }
        }
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
type Result<T> = std::result::Result<T, Error>;

async fn auth(State(app): State<App>, req: Request, next: Next) -> Response {
    if let Some(origin) = req.headers().get(header::ORIGIN) {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if origin.to_str().ok() != Some(format!("http://{host}").as_str()) {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    let expected = format!("Bearer {}", app.token);
    if req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        != Some(expected.as_str())
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let method = req.method().clone();
    let route = req.uri().path().to_string();
    let started = std::time::Instant::now();
    let response = next.run(req).await;
    tracing::info!(event="http_request",%method,path=%route,status=response.status().as_u16(),elapsed_ms=started.elapsed().as_millis() as u64,"API request completed");
    response
}

fn router(app: App, ui: PathBuf) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/cli/status", get(cli_status))
        .route("/agy/status", get(agy_status))
        .route("/codex/status", get(codex_status))
        .route("/codex/quota", get(codex_quota))
        .route("/providers", get(list_providers).post(save_provider))
        .route("/providers/{id}", axum::routing::delete(remove_provider))
        .route("/models", get(models))
        .route("/state", get(state))
        .route("/settings", get(get_settings).put(save_settings))
        .route("/settings/migrate", post(migrate_settings))
        .route("/projects", post(project))
        .route(
            "/projects/{id}",
            patch(update_project).delete(delete_project),
        )
        .route("/tasks", post(task))
        .route("/tasks/{id}", patch(update_task).delete(delete_task))
        .route("/tasks/{id}/status", post(task_status))
        .route("/tasks/{id}/sessions", post(create_session))
        .route(
            "/sessions/{id}",
            patch(update_session).delete(delete_session),
        )
        .route("/sessions/{id}/events", get(events))
        .route("/sessions/{id}/send", post(send))
        .route("/sessions/{id}/stop", post(stop))
        .route("/sessions/{id}/approval", post(approval))
        .route("/sessions/{id}/draft", put(draft))
        .route("/sessions/{id}/review", get(review))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth));
    Router::new().nest("/api",api)
        .fallback_service(ServeDir::new(&ui).not_found_service(ServeFile::new(ui.join("index.html"))))
        .layer(DefaultBodyLimit::max(128*1024))
        .layer(SetResponseHeaderLayer::if_not_present(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")))
        .layer(SetResponseHeaderLayer::if_not_present(header::X_CONTENT_TYPE_OPTIONS,HeaderValue::from_static("nosniff")))
        .layer(SetResponseHeaderLayer::if_not_present(header::REFERRER_POLICY,HeaderValue::from_static("no-referrer")))
        .with_state(app)
}
async fn cli_status() -> Json<cli::Status> {
    Json(cli::status().await)
}

async fn agy_status() -> Json<Value> {
    Json(agy::status().await)
}
async fn codex_status() -> Json<Value> {
    Json(codex::status().await)
}
async fn codex_quota() -> Result<Json<Value>> {
    Ok(Json(catalog::codex_quota().await?))
}

async fn list_providers(State(a): State<App>) -> Result<Json<Value>> {
    let providers = a.providers.clone();
    let profiles = tokio::task::spawn_blocking(move || providers.list())
        .await
        .map_err(|_| "Provider worker unavailable".to_string())??;
    Ok(Json(json!({"providers":profiles,"protocol":"responses"})))
}
async fn save_provider(
    State(a): State<App>,
    Json(input): Json<providers::ProviderInput>,
) -> Result<Json<providers::Provider>> {
    let providers = a.providers.clone();
    let profile = tokio::task::spawn_blocking(move || providers.save(input))
        .await
        .map_err(|_| "Provider worker unavailable".to_string())??;
    tracing::info!(event="provider_updated",provider_id=%profile.id,"Provider profile updated; credentials omitted");
    Ok(Json(profile))
}
async fn remove_provider(State(a): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let providers = a.providers.clone();
    tokio::task::spawn_blocking(move || providers.remove(&id))
        .await
        .map_err(|_| "Provider worker unavailable".to_string())??;
    tracing::info!(
        event = "provider_removed",
        "Provider profile removed; credentials omitted"
    );
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
struct ModelsQuery {
    engine: String,
}
async fn models(Query(query): Query<ModelsQuery>) -> Result<Json<Value>> {
    if !["agy", "codex", "cli", "claude", "provider"].contains(&query.engine.as_str()) {
        return Err("Unknown engine for model discovery".to_string().into());
    }
    Ok(Json(catalog::models(&query.engine).await))
}

async fn health(State(a): State<App>) -> Json<Value> {
    Json(
        json!({"version":env!("CARGO_PKG_VERSION"),"engine_available":a.settings.key().is_some() && settings::Settings::bridge_installed(&a.bridge_path)}),
    )
}
async fn get_settings(State(a): State<App>) -> Json<Value> {
    let settings = a.settings.clone();
    let _ = tokio::task::spawn_blocking(move || settings.refresh_keyring()).await;
    Json(
        json!({"api_key_configured":a.settings.key().is_some(),"bridge_installed":settings::Settings::bridge_installed(&a.bridge_path),"log_directory":a.settings.data.join("logs").to_string_lossy(),"credential_store":a.settings.credential_store(),"keyring_available":a.settings.keyring_available(),"legacy_key_file":a.settings.legacy_key_file()}),
    )
}
#[derive(Deserialize)]
struct SettingsInput {
    api_key: String,
}
async fn save_settings(
    State(a): State<App>,
    Json(input): Json<SettingsInput>,
) -> Result<Json<Value>> {
    let settings = a.settings.clone();
    tokio::task::spawn_blocking(move || settings.save(input.api_key))
        .await
        .map_err(|e| e.to_string())??;
    tracing::info!(
        event = "settings_updated",
        "Engine credentials updated; value omitted"
    );
    Ok(Json(json!({"ok":true})))
}

async fn migrate_settings(State(a): State<App>) -> Result<Json<Value>> {
    let settings = a.settings.clone();
    tokio::task::spawn_blocking(move || settings.migrate_legacy_key())
        .await
        .map_err(|e| e.to_string())??;
    tracing::info!(
        event = "credentials_migrated",
        "Legacy key migrated to OS credential storage; value omitted"
    );
    Ok(Json(json!({"ok":true})))
}

async fn state(State(a): State<App>) -> Result<Json<Value>> {
    Ok(Json(a.store.state().await?))
}
#[derive(Deserialize)]
struct ProjectInput {
    path: String,
}
async fn project(
    State(a): State<App>,
    Json(p): Json<ProjectInput>,
) -> Result<Json<store::Project>> {
    let path = tokio::fs::canonicalize(&p.path)
        .await
        .map_err(|e| e.to_string())?;
    if !path.is_dir() {
        return Err("Project must be a directory".to_string().into());
    }
    Ok(Json(
        a.store.project(path.to_string_lossy().to_string()).await?,
    ))
}
fn label(value: &str, field: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 200 || value.chars().any(char::is_control) {
        return Err(format!("{field} must contain 1–200 bytes without control characters").into());
    }
    Ok(trimmed.to_owned())
}

#[derive(Deserialize)]
struct ProjectUpdate {
    name: String,
    path: Option<String>,
}

async fn update_project(
    State(a): State<App>,
    Path(id): Path<String>,
    Json(p): Json<ProjectUpdate>,
) -> Result<Json<store::Project>> {
    let name = label(&p.name, "Project name")?;
    let path = if let Some(path) = p.path {
        if !std::path::Path::new(&path).is_absolute() || path.chars().any(char::is_control) {
            return Err(
                "Project path must be absolute and contain no control characters"
                    .to_string()
                    .into(),
            );
        }
        let path = tokio::fs::canonicalize(&path)
            .await
            .map_err(|_| "Project path must be an existing directory".to_string())?;
        if !tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_dir()) {
            return Err("Project path must be an existing directory"
                .to_string()
                .into());
        }
        Some(
            path.into_os_string()
                .into_string()
                .map_err(|_| "Project path must be valid UTF-8".to_string())?,
        )
    } else {
        None
    };
    // Move the guard into the blocking DB job so cancellation cannot unlock it
    // while a change is still pending. Engine startup takes this same lock.
    let runs = a.runs.lock_owned().await;
    Ok(Json(
        a.store
            .mutate(move |c| {
                let running = runs.values().any(|r| r.project_id == id);
                let result = Store::update_project(c, id, name, path, running);
                drop(runs);
                result
            })
            .await?,
    ))
}

#[derive(Deserialize)]
struct TaskUpdate {
    title: String,
}

async fn update_task(
    State(a): State<App>,
    Path(id): Path<String>,
    Json(p): Json<TaskUpdate>,
) -> Result<Json<store::Task>> {
    let title = label(&p.title, "Task title")?;
    Ok(Json(a.store.update_task(id, title).await?))
}

#[derive(Deserialize)]
struct SessionCreate {}

async fn create_session(
    State(a): State<App>,
    Path(id): Path<String>,
    Json(_): Json<SessionCreate>,
) -> Result<Json<store::Session>> {
    Ok(Json(a.store.create_session(id).await?))
}

#[derive(Deserialize)]
struct SessionUpdate {
    name: String,
}

async fn update_session(
    State(a): State<App>,
    Path(id): Path<String>,
    Json(p): Json<SessionUpdate>,
) -> Result<Json<store::Session>> {
    let name = label(&p.name, "Session name")?;
    Ok(Json(a.store.update_session(id, name).await?))
}

async fn delete_entity(a: App, entity: Entity, id: String) -> Result<Json<Value>> {
    let runs = a.runs.lock_owned().await;
    a.store
        .mutate(move |c| Store::delete(c, entity, id, |sid| runs.contains_key(sid)))
        .await?;
    Ok(Json(json!({"ok":true})))
}

async fn delete_project(State(a): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    delete_entity(a, Entity::Project, id).await
}

async fn delete_task(State(a): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    delete_entity(a, Entity::Task, id).await
}

async fn delete_session(State(a): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    delete_entity(a, Entity::Session, id).await
}

#[derive(Deserialize)]
struct TaskInput {
    project_id: String,
    title: String,
}
async fn task(State(a): State<App>, Json(p): Json<TaskInput>) -> Result<Json<Value>> {
    if p.title.trim().is_empty() || p.title.len() > 200 {
        return Err("Task title must contain 1–200 bytes".to_string().into());
    }
    Ok(Json(
        a.store
            .task(p.project_id, p.title.trim().to_string())
            .await?,
    ))
}
#[derive(Deserialize)]
struct StatusInput {
    status: String,
}
async fn task_status(
    State(a): State<App>,
    Path(id): Path<String>,
    Json(p): Json<StatusInput>,
) -> Result<Json<Value>> {
    if !["todo", "in_progress", "review", "done"].contains(&p.status.as_str()) {
        return Err("Invalid task status".to_string().into());
    }
    a.store
        .run(move |c| {
            let n = c
                .execute(
                    "UPDATE tasks SET status=?2 WHERE id=?1",
                    rusqlite::params![id, p.status],
                )
                .map_err(err)?;
            if n == 0 {
                return Err("Task not found".into());
            }
            Ok(())
        })
        .await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
struct EventQuery {
    #[serde(default)]
    after: i64,
}
async fn events(
    State(a): State<App>,
    Path(id): Path<String>,
    Query(q): Query<EventQuery>,
) -> Result<Json<Vec<store::Event>>> {
    Ok(Json(a.store.events(id, q.after).await?))
}
#[derive(Deserialize)]
struct SendInput {
    prompt: String,
    engine: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    provider_id: Option<String>,
    effort: Option<String>,
}
async fn send(
    State(a): State<App>,
    Path(id): Path<String>,
    Json(p): Json<SendInput>,
) -> Result<Json<Value>> {
    if p.prompt.trim().is_empty() || p.prompt.len() > 100_000 {
        return Err("Prompt must contain 1–100000 bytes".to_string().into());
    }
    if !["demo", "claude", "cli", "agy", "codex", "provider"].contains(&p.engine.as_str()) {
        return Err("Unknown engine".to_string().into());
    }
    if let Some(model) = &p.model
        && (model.trim().is_empty() || model.len() > 128 || model.chars().any(char::is_control))
    {
        return Err(
            "Model id must contain 1–128 bytes without control characters"
                .to_string()
                .into(),
        );
    }
    if p.engine == "provider" && p.provider_id.as_deref().is_none_or(str::is_empty) {
        return Err("Select an external provider profile".to_string().into());
    }
    catalog::validate_effort(&p.engine, p.model.as_deref(), p.effort.as_deref()).await?;
    engine::start(a, id, p.prompt, p.engine, p.model, p.provider_id, p.effort).await?;
    Ok(Json(json!({"ok":true})))
}
async fn control(a: App, id: String, message: Value) -> Result<Json<Value>> {
    let runs = a.runs.lock().await;
    let run = runs
        .get(&id)
        .ok_or_else(|| "Session is not running".to_string())?;
    run.sender
        .try_send(message)
        .map_err(|_| "Session control queue is full or closed".to_string())?;
    Ok(Json(json!({"ok":true})))
}
async fn stop(State(a): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    control(a, id, json!({"type":"interrupt"})).await
}
#[derive(Deserialize)]
struct ApprovalInput {
    request_id: String,
    allow: bool,
}
async fn approval(
    State(a): State<App>,
    Path(id): Path<String>,
    Json(p): Json<ApprovalInput>,
) -> Result<Json<Value>> {
    let sid = id.clone();
    let request = p.request_id.clone();
    let pending=a.store.run(move|c| c.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE session_id=?1 AND kind='permission' AND json_extract(payload,'$.request_id')=?2) AND NOT EXISTS(SELECT 1 FROM events WHERE session_id=?1 AND kind='approval_resolved' AND json_extract(payload,'$.request_id')=?2)",rusqlite::params![sid,request],|r|r.get::<_,bool>(0)).map_err(err)).await?;
    if !pending {
        return Err("Approval request not found or already resolved"
            .to_string()
            .into());
    }
    control(
        a,
        id,
        json!({"type":"approve","request_id":p.request_id,"allow":p.allow}),
    )
    .await
}
#[derive(Deserialize)]
struct DraftInput {
    draft: String,
}
async fn draft(
    State(a): State<App>,
    Path(id): Path<String>,
    Json(p): Json<DraftInput>,
) -> Result<Json<Value>> {
    if p.draft.len() > 100_000 {
        return Err("Draft is too large".to_string().into());
    }
    a.store
        .run(move |c| {
            let n = c
                .execute(
                    "UPDATE sessions SET draft=?2 WHERE id=?1",
                    rusqlite::params![id, p.draft],
                )
                .map_err(err)?;
            if n == 0 {
                return Err("Session not found".into());
            }
            Ok(())
        })
        .await?;
    Ok(Json(json!({"ok":true})))
}
async fn review(State(a): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let (_, path, _, baseline) = a.store.context(id).await?;
    let current = engine::git(&path, &["status", "--porcelain=v1"]).await;
    let diff = engine::git(
        &path,
        &["diff", "HEAD", "--no-ext-diff", "--no-color", "--"],
    )
    .await;
    let untracked = engine::git(&path, &["ls-files", "--others", "--exclude-standard"])
        .await
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"baseline":baseline,"current":current,"diff":diff,"untracked":untracked}),
    ))
}

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let data = std::env::var_os("AGENT_DESK_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
                })
                .join("agent-desk")
        });
    std::fs::create_dir_all(data.join("logs"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))?;
        std::fs::set_permissions(data.join("logs"), std::fs::Permissions::from_mode(0o700))?;
    }
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("agent-desk")
        .filename_suffix("jsonl")
        .max_log_files(7)
        .build(data.join("logs"))?;
    let (writer, _log_guard) = tracing_appender::non_blocking(appender);
    tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .with_writer(writer)
        .with_env_filter("agent_desk=info")
        .init();
    tracing::info!(
        event = "startup",
        version = env!("CARGO_PKG_VERSION"),
        "Workspace service starting"
    );
    tokio::fs::create_dir_all(&data).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).await?;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let bridge_path = std::env::var_os("AGENT_DESK_BRIDGE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("bridge/src/index.mjs"));
    let token = uuid::Uuid::new_v4().to_string() + &uuid::Uuid::new_v4().to_string();
    let settings = settings::Settings::load(data.clone())?;
    let app = App {
        store: Store::open(&data.join("workspace.sqlite3"))?,
        runs: Arc::new(Mutex::new(HashMap::new())),
        token: Arc::new(token.clone()),
        bridge_path,
        settings,
        providers: providers::Providers::load(data.clone())?,
    };
    let port = std::env::var("AGENT_DESK_PORT")
        .unwrap_or_else(|_| "4317".into())
        .parse::<u16>()?;
    let bind = std::env::var("AGENT_DESK_BIND").unwrap_or_else(|_| "127.0.0.1".into());
    if !["127.0.0.1", "0.0.0.0"].contains(&bind.as_str()) {
        return Err("AGENT_DESK_BIND must be 127.0.0.1 or explicit container-only 0.0.0.0".into());
    }
    let listener = tokio::net::TcpListener::bind((bind.as_str(), port)).await?;
    let port = listener.local_addr()?.port();
    println!("AGENT_DESK_URL=http://127.0.0.1:{port}/#token={token}");
    let ui = std::env::var_os("AGENT_DESK_UI")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("ui/dist"));
    axum::serve(listener, router(app.clone(), ui))
        .with_graceful_shutdown(async {
            #[cfg(unix)]
            {
                let mut terminate =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                        .expect("SIGTERM handler");
                tokio::select! {_=tokio::signal::ctrl_c()=>{},_=terminate.recv()=>{}}
            }
            #[cfg(not(unix))]
            {
                let _ = tokio::signal::ctrl_c().await;
            }
        })
        .await?;
    tracing::info!(event = "shutdown", "Stopping active sessions");
    for run in app.runs.lock().await.values() {
        let _ = run.sender.try_send(json!({"type":"interrupt"}));
    }
    // ponytail: poll during shutdown only; no completion channel needed for this bounded wait.
    if tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !app.runs.lock().await.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .is_err()
    {
        tracing::warn!(
            event = "shutdown_timeout",
            "Some sessions did not finish before shutdown"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;
    #[tokio::test]
    async fn api_requires_token_and_rejects_foreign_origin() {
        let app = App {
            store: Store::open(std::path::Path::new(":memory:")).unwrap(),
            runs: Arc::new(Mutex::new(HashMap::new())),
            token: Arc::new("secret".into()),
            bridge_path: PathBuf::new(),
            settings: settings::Settings::load(std::env::temp_dir()).unwrap(),
            providers: providers::Providers::load(std::env::temp_dir()).unwrap(),
        };
        let router = router(app, PathBuf::from("ui/dist"));
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/state")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/state")
                    .header("Authorization", "Bearer secret")
                    .header("Origin", "https://evil.example")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/api/state")
                    .header("Authorization", "Bearer secret")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
}
