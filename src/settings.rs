use std::{
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

#[derive(Clone)]
pub struct Settings {
    key: Arc<RwLock<Option<String>>>,
    pub data: PathBuf,
}
impl Settings {
    pub fn load(data: PathBuf) -> Result<Self, String> {
        let path = data.join("api-key");
        let saved = match std::fs::read_to_string(path) {
            Ok(value) => Some(value.trim().to_string()).filter(|v| !v.is_empty()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            key: Arc::new(RwLock::new(saved)),
            data,
        })
    }
    pub fn key(&self) -> Option<String> {
        self.key.read().ok().and_then(|k| k.clone()).or_else(|| {
            std::env::var("ANTHROPIC_API_KEY")
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
    }
    pub fn save(&self, value: String) -> Result<(), String> {
        let value = value.trim().to_string();
        if value.len() > 1024 || value.chars().any(char::is_control) {
            return Err("API key contains invalid characters or exceeds 1024 bytes".into());
        }
        let path = self.data.join("api-key");
        if value.is_empty() {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        } else {
            use std::io::Write;
            let temp = self
                .data
                .join(format!("api-key-{}.tmp", uuid::Uuid::new_v4()));
            let mut options = std::fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temp).map_err(|e| e.to_string())?;
            file.write_all(value.as_bytes())
                .and_then(|_| file.sync_all())
                .map_err(|e| e.to_string())?;
            std::fs::rename(temp, path).map_err(|e| e.to_string())?;
        }
        *self.key.write().map_err(|_| "Settings lock unavailable")? =
            Some(value).filter(|v| !v.is_empty());
        Ok(())
    }
    pub fn bridge_installed(path: &Path) -> bool {
        path.is_file()
            && path.parent().and_then(Path::parent).is_some_and(|p| {
                p.join("node_modules/@anthropic-ai/claude-agent-sdk")
                    .exists()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_is_private_and_persistent() {
        let path =
            std::env::temp_dir().join(format!("agent-desk-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        let settings = Settings::load(path.clone()).unwrap();
        settings.save("test-secret".into()).unwrap();
        assert_eq!(
            Settings::load(path.clone()).unwrap().key().as_deref(),
            Some("test-secret")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path.join("api-key"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        assert!(settings.save("bad\nkey".into()).is_err());
        settings.save(String::new()).unwrap();
        assert!(!path.join("api-key").exists());
        std::fs::remove_dir(path).unwrap();
    }
}
