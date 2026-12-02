use rusqlite::{Connection, OptionalExtension, Row, params};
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
    pub name: Option<String>,
    pub status: String,
    pub engine_session_id: Option<String>,
    pub engine_mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub provider_id: Option<String>,
    pub draft: String,
    pub created_at: String,
}
const SESSION_FIELDS: &str = "id,task_id,name,status,engine_session_id,draft,created_at,engine_mode,model,provider_id,effort";

impl Session {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            task_id: r.get(1)?,
            name: r.get(2)?,
            status: r.get(3)?,
            engine_session_id: r.get(4)?,
            draft: r.get(5)?,
            created_at: r.get(6)?,
            engine_mode: r.get(7)?,
            model: r.get(8)?,
            provider_id: r.get(9)?,
            effort: r.get(10)?,
        })
    }

    fn insert(c: &Connection, task: &str) -> Result<Self, String> {
        let id = Uuid::new_v4().to_string();
        c.query_row(
            &format!("INSERT INTO sessions(id,task_id) VALUES(?1,?2) RETURNING {SESSION_FIELDS}"),
            params![id, task],
            Self::from_row,
        )
        .map_err(err)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Entity {
    Project,
    Task,
    Session,
}

#[derive(Debug)]
pub enum MutationError {
    NotFound(Entity),
    Conflict(&'static str),
    Database(String),
}

impl From<String> for MutationError {
    fn from(message: String) -> Self {
        Self::Database(message)
    }
}

impl From<rusqlite::Error> for MutationError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(err(error))
    }
}

impl Entity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Task => "Task",
            Self::Session => "Session",
        }
    }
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
        let columns = c
            .prepare("PRAGMA table_info(sessions)")
            .map_err(err)?
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        for column in ["engine_mode", "model", "provider_id", "effort", "name"] {
            if !columns.iter().any(|name| name == column) {
                c.execute(
                    &format!("ALTER TABLE sessions ADD COLUMN {column} TEXT"),
                    [],
                )
                .map_err(err)?;
            }
        }
        Ok(Self(Arc::new(Mutex::new(c))))
    }

    pub async fn run<T, F>(&self, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
    {
        self.call(f).await
    }

    pub async fn mutate<T, F>(&self, f: F) -> Result<T, MutationError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, MutationError> + Send + 'static,
    {
        self.call(f).await
    }

    async fn call<T, E, F>(&self, f: F) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<String> + Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, E> + Send + 'static,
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
            let projects = c
                .prepare("SELECT id,name,path FROM projects ORDER BY name")
                .map_err(err)?
                .query_map([], |r| {
                    Ok(Project {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        path: r.get(2)?,
                    })
                })
                .map_err(err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?;
            let tasks = c
                .prepare("SELECT id,project_id,title,status FROM tasks ORDER BY rowid DESC")
                .map_err(err)?
                .query_map([], |r| {
                    Ok(Task {
                        id: r.get(0)?,
                        project_id: r.get(1)?,
                        title: r.get(2)?,
                        status: r.get(3)?,
                    })
                })
                .map_err(err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?;
            let sessions = c
                .prepare(&format!(
                    "SELECT {SESSION_FIELDS} FROM sessions ORDER BY rowid DESC"
                ))
                .map_err(err)?
                .query_map([], Session::from_row)
                .map_err(err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?;
            Ok(json!({"projects":projects,"tasks":tasks,"sessions":sessions}))
        })
        .await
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
            let task = Task {
                id: Uuid::new_v4().to_string(),
                project_id: project,
                title,
                status: "todo".into(),
            };
            tx.execute(
                "INSERT INTO tasks(id,project_id,title) VALUES(?1,?2,?3)",
                params![task.id, task.project_id, task.title],
            )
            .map_err(err)?;
            let session = Session::insert(&tx, &task.id)?;
            tx.commit().map_err(err)?;
            Ok(json!({"task":task,"session":session}))
        })
        .await
    }

    pub async fn create_session(&self, task: String) -> Result<Session, MutationError> {
        self.mutate(move |c| {
            if !c.query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1)",
                [&task],
                |r| r.get::<_, bool>(0),
            )? {
                return Err(MutationError::NotFound(Entity::Task));
            }
            Ok(Session::insert(c, &task)?)
        })
        .await
    }

    pub fn update_project(
        c: &mut Connection,
        id: String,
        name: String,
        new_path: Option<String>,
        running: bool,
    ) -> Result<Project, MutationError> {
        let tx = c.transaction()?;
        let old_path: String = tx
            .query_row("SELECT path FROM projects WHERE id=?1", [&id], |r| r.get(0))
            .optional()?
            .ok_or(MutationError::NotFound(Entity::Project))?;
        let path = new_path.unwrap_or_else(|| old_path.clone());
        if path != old_path {
            if running {
                return Err(MutationError::Conflict(
                    "Stop the active run before changing the project path",
                ));
            }
            let has_history: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions s JOIN tasks t ON s.task_id=t.id
                 WHERE t.project_id=?1 AND (s.engine_mode IS NOT NULL OR s.engine_session_id IS NOT NULL
                   OR s.status<>'idle' OR s.baseline<>''
                   OR EXISTS(SELECT 1 FROM events e WHERE e.session_id=s.id)))",
                [&id], |r| r.get(0),
            )?;
            if has_history {
                return Err(MutationError::Conflict(
                    "Cannot change the path of a project with session history",
                ));
            }
            let duplicate: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE path=?1)",
                [&path],
                |r| r.get(0),
            )?;
            if duplicate {
                return Err(MutationError::Conflict(
                    "That directory is already registered as a project",
                ));
            }
        }
        tx.execute(
            "UPDATE projects SET name=?2,path=?3 WHERE id=?1",
            params![id, name, path],
        )?;
        tx.commit()?;
        Ok(Project { id, name, path })
    }

    pub async fn update_task(&self, id: String, title: String) -> Result<Task, MutationError> {
        self.mutate(move |c| {
            c.query_row(
                "UPDATE tasks SET title=?2 WHERE id=?1 RETURNING id,project_id,title,status",
                params![id, title],
                |r| {
                    Ok(Task {
                        id: r.get(0)?,
                        project_id: r.get(1)?,
                        title: r.get(2)?,
                        status: r.get(3)?,
                    })
                },
            )
            .optional()?
            .ok_or(MutationError::NotFound(Entity::Task))
        })
        .await
    }

    pub async fn update_session(&self, id: String, name: String) -> Result<Session, MutationError> {
        self.mutate(move |c| {
            c.query_row(
                &format!("UPDATE sessions SET name=?2 WHERE id=?1 RETURNING {SESSION_FIELDS}"),
                params![id, name],
                Session::from_row,
            )
            .optional()?
            .ok_or(MutationError::NotFound(Entity::Session))
        })
        .await
    }

    pub fn delete(
        c: &mut Connection,
        entity: Entity,
        id: String,
        is_running: impl Fn(&str) -> bool,
    ) -> Result<(), MutationError> {
        let tx = c.transaction()?;
        let (table, selector) = match entity {
            Entity::Project => (
                "projects",
                "SELECT s.id FROM sessions s JOIN tasks t ON s.task_id=t.id WHERE t.project_id=?1",
            ),
            Entity::Task => ("tasks", "SELECT id FROM sessions WHERE task_id=?1"),
            Entity::Session => ("sessions", "SELECT id FROM sessions WHERE id=?1"),
        };
        {
            let mut stmt = tx.prepare(selector)?;
            let mut sessions = stmt.query([&id])?;
            while let Some(row) = sessions.next()? {
                let session: String = row.get(0)?;
                if is_running(&session) {
                    return Err(MutationError::Conflict(
                        "Stop the active run before deleting",
                    ));
                }
            }
        }
        tx.execute(
            &format!("DELETE FROM events WHERE session_id IN ({selector})"),
            [&id],
        )?;
        if !matches!(entity, Entity::Session) {
            tx.execute(
                &format!("DELETE FROM sessions WHERE id IN ({selector})"),
                [&id],
            )?;
        }
        if matches!(entity, Entity::Project) {
            tx.execute("DELETE FROM tasks WHERE project_id=?1", [&id])?;
        }
        let deleted = tx.execute(&format!("DELETE FROM {table} WHERE id=?1"), [&id])?;
        if deleted == 0 {
            return Err(MutationError::NotFound(entity));
        }
        tx.commit()?;
        Ok(())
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
        connection.execute_batch("CREATE TABLE sessions(id TEXT PRIMARY KEY,task_id TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'idle',engine_session_id TEXT,draft TEXT NOT NULL DEFAULT '',baseline TEXT NOT NULL DEFAULT '',created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
            INSERT INTO sessions(id,task_id,engine_session_id,draft) VALUES('legacy','task','native-id','kept draft');").unwrap();
        drop(connection);
        for _ in 0..2 {
            drop(Store::open(&path).unwrap());
        }
        let connection = Connection::open(&path).unwrap();
        let saved: (Option<String>, String, String) = connection
            .query_row(
                "SELECT name,engine_session_id,draft FROM sessions WHERE id='legacy'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(saved, (None, "native-id".into(), "kept draft".into()));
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
