use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[derive(Clone)]
pub struct Store(Arc<Mutex<Connection>>);

#[derive(Serialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
}
#[derive(Serialize)]
pub struct Task {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub status: String,
}
#[derive(Serialize)]
pub struct Session {
    pub id: String,
    pub task_id: String,
    pub status: String,
    pub engine_session_id: Option<String>,
    pub engine_mode: Option<String>,
    pub model: Option<String>,
    pub provider_id: Option<String>,
    pub draft: String,
    pub created_at: String,
}
#[derive(Serialize)]
pub struct Event {
    pub id: i64,
    pub session_id: String,
    pub kind: String,
    pub payload: Value,
    pub created_at: String,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        let c = Connection::open(path).map_err(|e| e.to_string())?;
        c.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS projects(id TEXT PRIMARY KEY,name TEXT NOT NULL,path TEXT NOT NULL UNIQUE);
            CREATE TABLE IF NOT EXISTS tasks(id TEXT PRIMARY KEY,project_id TEXT NOT NULL REFERENCES projects(id),title TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'todo');
            CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY,task_id TEXT NOT NULL REFERENCES tasks(id),status TEXT NOT NULL DEFAULT 'idle',engine_session_id TEXT,draft TEXT NOT NULL DEFAULT '',baseline TEXT NOT NULL DEFAULT '',created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
            CREATE TABLE IF NOT EXISTS events(id INTEGER PRIMARY KEY AUTOINCREMENT,session_id TEXT NOT NULL REFERENCES sessions(id),kind TEXT NOT NULL,payload TEXT NOT NULL,created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
            CREATE INDEX IF NOT EXISTS session_events ON events(session_id,id);
            UPDATE sessions SET status='interrupted' WHERE status IN ('running','waiting_approval');").map_err(|e| e.to_string())?;
        let has_engine_mode = {
            let mut columns = c.prepare("PRAGMA table_info(sessions)").map_err(err)?;
            columns
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?
                .iter()
                .any(|name| name == "engine_mode")
        };
        if !has_engine_mode {
            c.execute("ALTER TABLE sessions ADD COLUMN engine_mode TEXT", [])
                .map_err(err)?;
        }
        let has_model = {
            let mut columns = c.prepare("PRAGMA table_info(sessions)").map_err(err)?;
            columns
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?
                .iter()
                .any(|name| name == "model")
        };
        if !has_model {
            c.execute("ALTER TABLE sessions ADD COLUMN model TEXT", [])
                .map_err(err)?;
        }
        let has_provider = {
            let mut columns = c.prepare("PRAGMA table_info(sessions)").map_err(err)?;
            columns
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?
                .iter()
                .any(|name| name == "provider_id")
        };
        if !has_provider {
            c.execute("ALTER TABLE sessions ADD COLUMN provider_id TEXT", [])
                .map_err(err)?;
        }
        Ok(Self(Arc::new(Mutex::new(c))))
    }

    pub async fn run<T, F>(&self, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
    {
        let c = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = c
                .lock()
                .map_err(|_| "Database lock unavailable".to_string())?;
            f(&mut conn)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub async fn state(&self) -> Result<Value, String> {
        self.run(|c| {
            let projects = c.prepare("SELECT id,name,path FROM projects ORDER BY name").map_err(err)?
                .query_map([], |r| Ok(Project{id:r.get(0)?,name:r.get(1)?,path:r.get(2)?})).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
            let tasks = c.prepare("SELECT id,project_id,title,status FROM tasks ORDER BY rowid DESC").map_err(err)?
                .query_map([], |r| Ok(Task{id:r.get(0)?,project_id:r.get(1)?,title:r.get(2)?,status:r.get(3)?})).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
            let sessions = c.prepare("SELECT id,task_id,status,engine_session_id,draft,created_at,engine_mode,model,provider_id FROM sessions ORDER BY rowid DESC").map_err(err)?
                .query_map([], |r| Ok(Session{id:r.get(0)?,task_id:r.get(1)?,status:r.get(2)?,engine_session_id:r.get(3)?,draft:r.get(4)?,created_at:r.get(5)?,engine_mode:r.get(6)?,model:r.get(7)?,provider_id:r.get(8)?})).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
            Ok(json!({"projects":projects,"tasks":tasks,"sessions":sessions}))
        }).await
    }

    pub async fn project(&self, path: String) -> Result<Project, String> {
        self.run(move |c| {
            let name = Path::new(&path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let p = Project {
                id: Uuid::new_v4().to_string(),
                name,
                path,
            };
            c.execute(
                "INSERT INTO projects VALUES(?1,?2,?3)",
                params![p.id, p.name, p.path],
            )
            .map_err(err)?;
            Ok(p)
        })
        .await
    }

    pub async fn task(&self, project: String, title: String) -> Result<Value, String> {
        self.run(move |c| {
            let tx = c.transaction().map_err(err)?;
            let task = Task{id:Uuid::new_v4().to_string(),project_id:project,title,status:"todo".into()};
            let id = Uuid::new_v4().to_string();
            tx.execute("INSERT INTO tasks(id,project_id,title) VALUES(?1,?2,?3)",params![task.id,task.project_id,task.title]).map_err(err)?;
            tx.execute("INSERT INTO sessions(id,task_id) VALUES(?1,?2)",params![id,task.id]).map_err(err)?;
            let created: String = tx.query_row("SELECT created_at FROM sessions WHERE id=?1",[&id],|r|r.get(0)).map_err(err)?;
            tx.commit().map_err(err)?;
            Ok(json!({"task":task,"session":Session{id,task_id:task.id,status:"idle".into(),engine_session_id:None,engine_mode:None,model:None,provider_id:None,draft:String::new(),created_at:created}}))
        }).await
    }

    pub async fn context(
        &self,
        id: String,
    ) -> Result<(String, String, Option<String>, String), String> {
        self.run(move |c| c.query_row("SELECT p.id,p.path,s.engine_session_id,s.baseline FROM sessions s JOIN tasks t ON s.task_id=t.id JOIN projects p ON t.project_id=p.id WHERE s.id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(err)).await
    }

    pub async fn event(&self, id: String, kind: &str, payload: Value) -> Result<(), String> {
        if kind != "text" {
            tracing::info!(event="session_event",session_id=%id,event_kind=kind,"Session activity recorded; payload omitted");
        }
        let kind = kind.to_string();
        self.run(move |c| {
            c.execute(
                "INSERT INTO events(session_id,kind,payload) VALUES(?1,?2,?3)",
                params![id, kind, payload.to_string()],
            )
            .map_err(err)?;
            Ok(())
        })
        .await
    }

    pub async fn events(&self, id: String, after: i64) -> Result<Vec<Event>, String> {
        self.run(move |c| {
            let mut stmt=c.prepare("SELECT id,session_id,kind,payload,created_at FROM events WHERE session_id=?1 AND id>?2 ORDER BY id LIMIT 300").map_err(err)?;
            let rows=stmt.query_map(params![id,after],|r|{let p:String=r.get(3)?;Ok(Event{id:r.get(0)?,session_id:r.get(1)?,kind:r.get(2)?,payload:serde_json::from_str(&p).unwrap_or(Value::Null),created_at:r.get(4)?})}).map_err(err)?;
            rows.collect::<Result<Vec<_>,_>>().map_err(err)
        }).await
    }

    pub async fn status(&self, id: String, status: &str) -> Result<(), String> {
        tracing::info!(event="session_status",session_id=%id,status,"Session status changed");
        let status = status.to_string();
        self.run(move |c| {
            c.execute(
                "UPDATE sessions SET status=?2 WHERE id=?1",
                params![id, status],
            )
            .map_err(err)?;
            Ok(())
        })
        .await
    }
}
pub fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_session_schema_migrates_idempotently() {
        let path = std::env::temp_dir().join(format!("agent-desk-schema-{}", Uuid::new_v4()));
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch("CREATE TABLE sessions(id TEXT PRIMARY KEY,task_id TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'idle',engine_session_id TEXT,draft TEXT NOT NULL DEFAULT '',baseline TEXT NOT NULL DEFAULT '',created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);").unwrap();
        drop(connection);
        for _ in 0..2 {
            drop(Store::open(&path).unwrap());
        }
        let connection = Connection::open(&path).unwrap();
        let count: i64 = connection
            .query_row(
                "SELECT count(*) FROM pragma_table_info('sessions') WHERE name='engine_mode'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
        drop(connection);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn persistence_and_recovery() {
        let path = std::env::temp_dir().join(format!("agent-desk-{}.sqlite", Uuid::new_v4()));
        let store = Store::open(&path).unwrap();
        let project = store.project("/tmp".into()).await.unwrap();
        let task = store.task(project.id, "Example".into()).await.unwrap();
        let id = task["session"]["id"].as_str().unwrap().to_string();
        store.status(id.clone(), "running").await.unwrap();
        store
            .event(id.clone(), "text", json!({"text":"Tiếng Việt 🧪"}))
            .await
            .unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.state().await.unwrap()["sessions"][0]["status"],
            "interrupted"
        );
        assert_eq!(
            store.events(id, 0).await.unwrap()[0].payload["text"],
            "Tiếng Việt 🧪"
        );
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
