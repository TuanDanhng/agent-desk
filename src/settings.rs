use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const KEYRING_ERROR: &str =
    "OS keyring unavailable; unlock your Secret Service keyring and install libsecret-tools";
const ENVIRONMENT_ERROR: &str = "Credential writes are disabled in environment mode";
const KEYRING_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_KEY_BYTES: usize = 1024;

#[derive(Clone)]
pub struct Settings {
    key: Arc<RwLock<Option<String>>>,
    pub data: PathBuf,
    secret_tool: PathBuf,
    environment: bool,
    available: Arc<AtomicBool>,
}

impl Settings {
    pub fn load(data: PathBuf) -> Result<Self, String> {
        // Fixed executable: never allow a runtime environment override to run arbitrary code.
        Ok(Self::with_store(
            data,
            PathBuf::from("/usr/bin/secret-tool"),
            std::env::var("AGENT_DESK_CREDENTIAL_STORE").as_deref() == Ok("environment"),
        ))
    }

    fn with_store(data: PathBuf, secret_tool: PathBuf, environment: bool) -> Self {
        let settings = Self {
            key: Arc::new(RwLock::new(None)),
            data,
            secret_tool,
            environment,
            available: Arc::new(AtomicBool::new(false)),
        };
        if !environment {
            // A locked, missing, or unavailable keyring must not prevent startup.
            if let Ok(saved) = settings.lookup() {
                *settings.key.write().unwrap() = saved;
            }
        }
        settings
    }

    pub fn key(&self) -> Option<String> {
        self.key.read().ok().and_then(|k| k.clone()).or_else(|| {
            Self::environment_key(
                std::env::var("ANTHROPIC_API_KEY").ok(),
                std::env::var_os("ANTHROPIC_API_KEY_FILE").map(PathBuf::from),
            )
        })
    }

    fn environment_key(value: Option<String>, file: Option<PathBuf>) -> Option<String> {
        value
            .and_then(|v| validated_key(&v).ok())
            .or_else(|| file.and_then(|path| read_secret_file(&path).ok()))
    }

    /// Refresh on an explicit settings request, off the async runtime thread.
    /// Health polls should use the cached status instead.
    pub fn refresh_keyring(&self) {
        if self.environment {
            return;
        }
        match self.lookup() {
            Ok(key) => {
                if let Ok(mut cached) = self.key.write() {
                    *cached = key;
                }
            }
            Err(_) => self.available.store(false, Ordering::Relaxed),
        }
    }

    pub fn keyring_available(&self) -> bool {
        self.available.load(Ordering::Relaxed)
    }

    pub fn legacy_key_file(&self) -> bool {
        // Detect even a dangling symlink; never read or use this file implicitly.
        std::fs::symlink_metadata(self.data.join("api-key")).is_ok()
    }

    pub fn credential_store(&self) -> &'static str {
        if self.environment {
            "environment"
        } else {
            "keyring"
        }
    }

    pub fn save(&self, value: String) -> Result<(), String> {
        if self.environment {
            return Err(ENVIRONMENT_ERROR.into());
        }
        let value = value.trim();
        let key = if value.is_empty() {
            None
        } else {
            Some(validated_key(value)?)
        };
        let result = if let Some(key) = &key {
            self.run_tool("store", Some(key))
        } else {
            self.run_tool("clear", None)
        };
        match result {
            Ok(output) if output.success || (key.is_none() && output.missing()) => {
                self.available.store(true, Ordering::Relaxed);
                *self.key.write().map_err(|_| "Settings lock unavailable")? = key;
                Ok(())
            }
            _ => {
                self.available.store(false, Ordering::Relaxed);
                Err(KEYRING_ERROR.into())
            }
        }
    }

    /// Explicit opt-in only. The legacy file remains intact unless keyring storage succeeds.
    pub fn migrate_legacy_key(&self) -> Result<(), String> {
        if self.environment {
            return Err(ENVIRONMENT_ERROR.into());
        }
        let path = self.data.join("api-key");
        let value = read_secret_file(&path)
            .map_err(|_| "Could not read legacy credential file".to_string())?;
        self.save(value)?;
        std::fs::remove_file(path).map_err(|_| {
            "Credential stored in OS keyring, but legacy file could not be removed".into()
        })
    }

    fn lookup(&self) -> Result<Option<String>, String> {
        let output = self.run_tool("lookup", None)?;
        let key = if output.success {
            Some(
                validated_key(std::str::from_utf8(&output.stdout).map_err(|_| KEYRING_ERROR)?)
                    .map_err(|_| KEYRING_ERROR)?,
            )
        } else if output.missing() {
            None
        } else {
            return Err(KEYRING_ERROR.into());
        };
        self.available.store(true, Ordering::Relaxed);
        Ok(key)
    }

    #[cfg(unix)]
    fn run_tool(&self, operation: &str, key: Option<&str>) -> Result<ToolOutput, String> {
        use std::net::Shutdown;
        use std::os::unix::net::UnixStream;

        // Nonblocking socket-backed stdio avoids pipe deadlocks (including inherited
        // descriptors held open by descendants). No secret ever goes in argv/stderr.
        let (mut input, child_input) = UnixStream::pair().map_err(|_| KEYRING_ERROR)?;
        let (mut output, child_output) = UnixStream::pair().map_err(|_| KEYRING_ERROR)?;
        let (mut errors, child_errors) = UnixStream::pair().map_err(|_| KEYRING_ERROR)?;
        input.set_nonblocking(true).map_err(|_| KEYRING_ERROR)?;
        output.set_nonblocking(true).map_err(|_| KEYRING_ERROR)?;
        errors.set_nonblocking(true).map_err(|_| KEYRING_ERROR)?;
        let mut command = Command::new(&self.secret_tool);
        command.arg(operation);
        if operation == "store" {
            command.arg("--label=Agent Desk Anthropic API key");
        }
        command
            .args(["service", "agent-desk", "account", "anthropic-api-key"])
            .stdin(Stdio::from(std::os::fd::OwnedFd::from(child_input)))
            .stdout(Stdio::from(std::os::fd::OwnedFd::from(child_output)))
            .stderr(Stdio::from(std::os::fd::OwnedFd::from(child_errors)));
        let mut child = command.spawn().map_err(|_| KEYRING_ERROR)?;
        let deadline = Instant::now() + KEYRING_TIMEOUT;
        let result = (|| {
            if let Some(key) = key {
                input.write_all(key.as_bytes()).map_err(|_| KEYRING_ERROR)?;
            }
            input.shutdown(Shutdown::Write).map_err(|_| KEYRING_ERROR)?;
            let mut stdout = Vec::new();
            let mut stderr = false;
            loop {
                drain_output(&mut output, &mut stdout)?;
                let mut discarded = Vec::new();
                drain_output(&mut errors, &mut discarded)?;
                stderr |= !discarded.is_empty();
                if let Some(status) = child.try_wait().map_err(|_| KEYRING_ERROR)? {
                    drain_output(&mut output, &mut stdout)?;
                    let mut discarded = Vec::new();
                    drain_output(&mut errors, &mut discarded)?;
                    stderr |= !discarded.is_empty();
                    return Ok(ToolOutput {
                        success: status.success(),
                        code: status.code(),
                        stdout,
                        stderr,
                    });
                }
                if Instant::now() >= deadline {
                    return Err(KEYRING_ERROR.into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        })();
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }

    #[cfg(not(unix))]
    fn run_tool(&self, _: &str, _: Option<&str>) -> Result<ToolOutput, String> {
        Err(KEYRING_ERROR.into())
    }

    pub fn bridge_installed(path: &Path) -> bool {
        path.is_file()
            && path.parent().and_then(Path::parent).is_some_and(|p| {
                p.join("node_modules/@anthropic-ai/claude-agent-sdk")
                    .exists()
            })
    }
}

struct ToolOutput {
    success: bool,
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: bool,
}
impl ToolOutput {
    fn missing(&self) -> bool {
        self.code == Some(1) && self.stdout.is_empty() && !self.stderr
    }
}

fn validated_key(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_KEY_BYTES || value.chars().any(char::is_control) {
        Err("API key is empty, contains invalid characters, or exceeds 1024 bytes".into())
    } else {
        Ok(value.to_string())
    }
}

#[cfg(unix)]
fn drain_output(
    stream: &mut std::os::unix::net::UnixStream,
    value: &mut Vec<u8>,
) -> Result<(), String> {
    let mut buffer = [0; MAX_KEY_BYTES + 2];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                if value.len() + n > MAX_KEY_BYTES + 1 {
                    return Err(KEYRING_ERROR.into());
                }
                value.extend_from_slice(&buffer[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
            Err(_) => return Err(KEYRING_ERROR.into()),
        }
    }
}

fn read_secret_file(path: &Path) -> Result<String, String> {
    let invalid = || "Credential file is unavailable or insecure".to_string();
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        // O_NOFOLLOW | O_NONBLOCK: reject symlinks without a check/open race,
        // and never block opening a malicious FIFO/device.
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x20000 | 0x800)
            .open(path)
            .map_err(|_| invalid())?;
        let metadata = file.metadata().map_err(|_| invalid())?;
        let uid = std::fs::metadata("/proc/self")
            .map_err(|_| invalid())?
            .uid();
        if !metadata.is_file()
            || metadata.mode() & 0o077 != 0
            || (metadata.uid() != uid && metadata.uid() != 0)
            || metadata.len() > (MAX_KEY_BYTES + 1) as u64
        {
            return Err(invalid());
        }
        let mut value = String::new();
        file.take((MAX_KEY_BYTES + 2) as u64)
            .read_to_string(&mut value)
            .map_err(|_| invalid())?;
        validated_key(&value).map_err(|_| invalid())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        Err(invalid())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("agent-desk-settings-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            // Fake executable stores only within this test's private directory.
            let script = r#"#!/bin/sh
cd -- "$(dirname -- "$0")" || exit 2
printf '%s\n' "$@" > args
if test -e unavailable; then printf '%s' 'sensitive-error' >&2; exit 1; fi
if test -e hanging; then exec /usr/bin/sleep 60; fi
case "$1" in
lookup) if test -e credential; then cat credential; else exit 1; fi ;;
store) cat > credential ;;
clear) rm -f credential ;;
esac
"#;
            std::fs::write(path.join("secret-tool"), script).unwrap();
            std::fs::set_permissions(
                path.join("secret-tool"),
                std::fs::Permissions::from_mode(0o700),
            )
            .unwrap();
            Self(path)
        }
        fn settings(&self, environment: bool) -> Settings {
            Settings::with_store(self.0.clone(), self.0.join("secret-tool"), environment)
        }
        fn legacy(&self) {
            std::fs::write(self.0.join("api-key"), "legacy-secret\n").unwrap();
            std::fs::set_permissions(
                self.0.join("api-key"),
                std::fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn hanging_keyring_is_killed_at_deadline() {
        let f = Fixture::new();
        std::fs::write(f.0.join("hanging"), "").unwrap();
        let started = Instant::now();
        let s = f.settings(false);
        assert!(!s.keyring_available());
        assert!(started.elapsed() >= KEYRING_TIMEOUT);
        assert!(started.elapsed() < KEYRING_TIMEOUT + Duration::from_secs(3));
    }

    #[test]
    fn keyring_roundtrip_uses_stdin_and_shared_identity() {
        let f = Fixture::new();
        let s = f.settings(false);
        assert!(s.keyring_available());
        s.save("test-secret".into()).unwrap();
        let args = std::fs::read_to_string(f.0.join("args")).unwrap();
        assert!(!args.contains("test-secret"));
        assert!(args.contains("service\nagent-desk\naccount\nanthropic-api-key"));
        assert_eq!(
            f.settings(false).key.read().unwrap().as_deref(),
            Some("test-secret")
        );
        assert!(!f.0.join("api-key").exists());
        assert!(s.save("bad\nkey".into()).is_err());
        s.save(String::new()).unwrap();
        assert!(f.settings(false).key.read().unwrap().is_none());
    }

    #[test]
    fn unavailable_is_nonfatal_and_never_falls_back_to_plaintext() {
        let f = Fixture::new();
        std::fs::write(f.0.join("unavailable"), "").unwrap();
        let s = f.settings(false);
        assert!(!s.keyring_available());
        assert_eq!(s.save("new-secret".into()).unwrap_err(), KEYRING_ERROR);
        assert!(!f.0.join("api-key").exists());
        assert!(s.key.read().unwrap().is_none());
        let missing = Settings::with_store(f.0.clone(), f.0.join("missing-tool"), false);
        assert!(!missing.keyring_available());
        assert!(missing.save("new-secret".into()).is_err());
    }

    #[test]
    fn legacy_requires_explicit_migration_and_preserves_file_on_failure() {
        let f = Fixture::new();
        f.legacy();
        let s = f.settings(false);
        assert!(s.legacy_key_file());
        assert!(s.key.read().unwrap().is_none());
        std::fs::write(f.0.join("unavailable"), "").unwrap();
        assert_eq!(s.migrate_legacy_key().unwrap_err(), KEYRING_ERROR);
        assert_eq!(
            std::fs::read_to_string(f.0.join("api-key")).unwrap(),
            "legacy-secret\n"
        );
        std::fs::remove_file(f.0.join("unavailable")).unwrap();
        s.refresh_keyring();
        assert!(s.keyring_available());
        s.migrate_legacy_key().unwrap();
        assert!(!s.legacy_key_file());
        assert_eq!(
            f.settings(false).key.read().unwrap().as_deref(),
            Some("legacy-secret")
        );
    }

    #[test]
    fn environment_mode_forbids_all_persistence() {
        let f = Fixture::new();
        f.legacy();
        let s = f.settings(true);
        assert_eq!(s.credential_store(), "environment");
        assert!(!s.keyring_available());
        assert!(s.save("secret".into()).is_err());
        assert!(s.save(String::new()).is_err());
        assert!(s.migrate_legacy_key().is_err());
        assert!(s.legacy_key_file());
        assert!(!f.0.join("args").exists());
    }

    #[test]
    fn docker_secret_file_is_validated_without_exposing_value_in_errors() {
        let f = Fixture::new();
        f.legacy();
        let path = f.0.join("api-key");
        assert_eq!(
            Settings::environment_key(None, Some(path.clone())).as_deref(),
            Some("legacy-secret")
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let error = read_secret_file(&path).unwrap_err();
        assert!(!error.contains("legacy-secret"));
        assert!(Settings::environment_key(None, Some(path.clone())).is_none());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
        let symlink = f.0.join("symlink");
        std::os::unix::fs::symlink(&path, &symlink).unwrap();
        assert!(read_secret_file(&symlink).is_err());
        assert!(read_secret_file(&f.0).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&path, "x".repeat(MAX_KEY_BYTES + 2)).unwrap();
        assert!(read_secret_file(&path).is_err());
        assert_eq!(
            Settings::environment_key(Some("env-secret".into()), Some(path)).as_deref(),
            Some("env-secret")
        );
    }
}
