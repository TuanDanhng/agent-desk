//! Provider metadata lives on disk; credentials live exclusively in Secret Service.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const KEYRING_ERROR: &str =
    "Provider keyring unavailable; unlock your Secret Service keyring and install libsecret-tools";
const FILE_ERROR: &str = "Provider metadata is unavailable or invalid";
const ENVIRONMENT_ERROR: &str = "Provider persistence is disabled in environment mode";
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_METADATA: u64 = 1024 * 1024;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    #[default]
    Codex,
    ClaudeCli,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RuntimeOptions {
    #[serde(default)]
    pub runtime: Runtime,
    pub subagent_model: Option<String>,
    pub context_tokens: Option<u32>,
}

#[derive(Clone, Serialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub model: String,
    pub key_configured: bool,
    #[serde(flatten)]
    pub options: RuntimeOptions,
}

// Deliberately separate from the public response: no credential or cached status on disk.
#[derive(Clone, Serialize, Deserialize)]
struct Profile {
    id: String,
    name: String,
    endpoint: String,
    model: String,
    #[serde(flatten)]
    options: RuntimeOptions,
}

#[derive(Deserialize)]
pub struct ProviderInput {
    pub id: Option<String>,
    pub name: String,
    pub endpoint: String,
    pub model: String,
    pub api_key: Option<String>,
    #[serde(flatten)]
    pub options: RuntimeOptions,
}

#[derive(Clone)]
pub struct Providers {
    data: PathBuf,
    state: Arc<Mutex<Vec<Provider>>>,
    secret_tool: PathBuf,
    environment: bool,
}

impl Providers {
    pub fn load(data: PathBuf) -> Result<Self, String> {
        Self::with_store(
            data,
            PathBuf::from("/usr/bin/secret-tool"),
            std::env::var("AGENT_DESK_CREDENTIAL_STORE").as_deref() == Ok("environment"),
        )
    }

    fn with_store(data: PathBuf, secret_tool: PathBuf, environment: bool) -> Result<Self, String> {
        let path = data.join("providers.json");
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // O_NOFOLLOW | O_NONBLOCK: reject symlinks and never block on FIFOs.
            options.custom_flags(0x20000 | 0x800);
        }
        #[cfg(not(target_os = "linux"))]
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(FILE_ERROR.into());
        }
        let profiles: Vec<Profile> = match options.open(&path) {
            Ok(file) => {
                let metadata = file.metadata().map_err(|_| FILE_ERROR)?;
                if !metadata.is_file() || metadata.len() > MAX_METADATA {
                    return Err(FILE_ERROR.into());
                }
                let mut bytes = Vec::new();
                file.take(MAX_METADATA + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| FILE_ERROR)?;
                if bytes.len() as u64 > MAX_METADATA {
                    return Err(FILE_ERROR.into());
                }
                serde_json::from_slice(&bytes).map_err(|_| FILE_ERROR)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if fs::symlink_metadata(&path).is_ok() {
                    return Err(FILE_ERROR.into());
                }
                Vec::new()
            }
            Err(_) => return Err(FILE_ERROR.into()),
        };
        let mut ids = HashSet::new();
        let mut providers = Vec::new();
        for profile in profiles {
            valid_id(&profile.id).map_err(|_| FILE_ERROR)?;
            if !ids.insert(profile.id.clone()) {
                return Err(FILE_ERROR.into());
            }
            validate_fields(&profile.name, &profile.endpoint, &profile.model)
                .map_err(|_| FILE_ERROR)?;
            validate_options(&profile.options).map_err(|_| FILE_ERROR)?;
            providers.push(Provider {
                id: profile.id,
                name: profile.name,
                endpoint: profile.endpoint,
                model: profile.model,
                key_configured: false,
                options: profile.options,
            });
        }
        let store = Self {
            data,
            state: Arc::new(Mutex::new(Vec::new())),
            secret_tool,
            environment,
        };
        // One global startup budget, not five seconds for every saved profile.
        let deadline = Instant::now() + TIMEOUT;
        if !environment {
            for provider in &mut providers {
                if Instant::now() >= deadline {
                    break;
                }
                provider.key_configured = store
                    .lookup(&provider.id, deadline)
                    .ok()
                    .flatten()
                    .is_some();
            }
        }
        *store.state.lock().map_err(|_| FILE_ERROR)? = providers;
        Ok(store)
    }

    /// Cached status only; polling this endpoint never launches a subprocess.
    pub fn list(&self) -> Result<Vec<Provider>, String> {
        Ok(self.state.lock().map_err(|_| FILE_ERROR)?.clone())
    }

    /// An absent or empty key preserves the existing key, never clears it.
    pub fn save(&self, input: ProviderInput) -> Result<Provider, String> {
        self.writable()?;
        validate_fields(&input.name, &input.endpoint, &input.model)?;
        validate_options(&input.options)?;
        if input
            .api_key
            .as_deref()
            .is_some_and(|value| value.len() > 1024 || value.chars().any(char::is_control))
        {
            return Err(
                "Provider API key contains invalid characters or exceeds 1024 bytes".into(),
            );
        }
        let key = input
            .api_key
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .map(validate_key)
            .transpose()?;
        let mut state = self.state.lock().map_err(|_| FILE_ERROR)?;
        let index = if let Some(id) = &input.id {
            valid_id(id)?;
            Some(
                state
                    .iter()
                    .position(|p| &p.id == id)
                    .ok_or("Provider not found")?,
            )
        } else {
            None
        };
        if index.is_none() && key.is_none() {
            return Err("A new provider requires an API key".into());
        }
        if let Some(i) = index
            && (state[i].endpoint != input.endpoint.trim()
                || state[i].options.runtime != input.options.runtime)
        {
            return Err("Create a new profile to change the endpoint or runtime".into());
        }
        let mut provider = Provider {
            id: input.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            name: input.name.trim().to_string(),
            endpoint: input.endpoint.trim().to_string(),
            model: input.model.trim().to_string(),
            key_configured: index.is_some_and(|i| state[i].key_configured) || key.is_some(),
            options: input.options,
        };
        let mut next = state.clone();
        if let Some(i) = index {
            next[i] = provider.clone();
        } else {
            next.push(provider.clone());
        }
        let staged = self.stage(&next)?;
        // Read the previous secret before replacing it, so a failed metadata commit can roll back.
        let previous = if key.is_some() && index.is_some() {
            match self.lookup(&provider.id, Instant::now() + TIMEOUT) {
                Ok(old) => old,
                Err(e) => {
                    let _ = fs::remove_file(&staged);
                    return Err(e);
                }
            }
        } else {
            None
        };
        if let Some(key) = &key
            && let Err(e) = self.change_key("store", &provider.id, Some(key))
        {
            let _ = fs::remove_file(&staged);
            return Err(e);
        }
        if fs::rename(&staged, self.data.join("providers.json")).is_err() {
            let _ = fs::remove_file(&staged);
            if key.is_some() {
                self.restore(&provider.id, previous.as_deref())?;
            }
            return Err(FILE_ERROR.into());
        }
        if key.is_none() {
            provider.key_configured = index.is_some_and(|i| state[i].key_configured);
        }
        *state = next;
        Ok(provider)
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.writable()?;
        valid_id(id)?;
        let mut state = self.state.lock().map_err(|_| FILE_ERROR)?;
        let index = state
            .iter()
            .position(|p| p.id == id)
            .ok_or("Provider not found")?;
        let mut next = state.clone();
        next.remove(index);
        let staged = self.stage(&next)?;
        let previous = match self.lookup(id, Instant::now() + TIMEOUT) {
            Ok(key) => key,
            Err(e) => {
                let _ = fs::remove_file(&staged);
                return Err(e);
            }
        };
        if let Err(e) = self.change_key("clear", id, None) {
            let _ = fs::remove_file(&staged);
            return Err(e);
        }
        if fs::rename(&staged, self.data.join("providers.json")).is_err() {
            let _ = fs::remove_file(&staged);
            self.restore(id, previous.as_deref())?;
            return Err(FILE_ERROR.into());
        }
        *state = next;
        Ok(())
    }

    /// Call only for a user-selected profile, off the async runtime thread.
    pub fn resolve(&self, id: &str) -> Result<(Provider, String), String> {
        if self.environment {
            return Err("Provider credentials are unavailable in environment mode".into());
        }
        valid_id(id)?;
        let mut state = self.state.lock().map_err(|_| FILE_ERROR)?;
        let provider = state
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("Provider not found")?;
        let key = match self.lookup(id, Instant::now() + TIMEOUT) {
            Ok(key) => key,
            Err(e) => {
                provider.key_configured = false;
                return Err(e);
            }
        };
        provider.key_configured = key.is_some();
        Ok((
            provider.clone(),
            key.ok_or("Provider API key is not configured")?,
        ))
    }

    fn writable(&self) -> Result<(), String> {
        if self.environment {
            Err(ENVIRONMENT_ERROR.into())
        } else {
            Ok(())
        }
    }

    fn stage(&self, providers: &[Provider]) -> Result<PathBuf, String> {
        let profiles: Vec<_> = providers
            .iter()
            .map(|p| Profile {
                id: p.id.clone(),
                name: p.name.clone(),
                endpoint: p.endpoint.clone(),
                model: p.model.clone(),
                options: p.options.clone(),
            })
            .collect();
        let bytes = serde_json::to_vec(&profiles).map_err(|_| FILE_ERROR)?;
        if bytes.len() as u64 > MAX_METADATA {
            return Err(FILE_ERROR.into());
        }
        fs::create_dir_all(&self.data).map_err(|_| FILE_ERROR)?;
        let path = self
            .data
            .join(format!(".providers-{}.tmp", uuid::Uuid::new_v4()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let result = (|| {
            let mut file = options.open(&path).map_err(|_| FILE_ERROR)?;
            file.write_all(&bytes).map_err(|_| FILE_ERROR)?;
            file.sync_all().map_err(|_| FILE_ERROR)
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&path);
            return Err(error.into());
        }
        Ok(path)
    }

    fn restore(&self, id: &str, previous: Option<&str>) -> Result<(), String> {
        self.change_key(
            if previous.is_some() { "store" } else { "clear" },
            id,
            previous,
        )
        .map_err(|_| {
            "Provider metadata was not saved; keyring rollback failed, reconfigure the provider key"
                .into()
        })
    }

    fn lookup(&self, id: &str, deadline: Instant) -> Result<Option<String>, String> {
        let output = self.run_tool("lookup", id, None, deadline)?;
        if output.success {
            let value = std::str::from_utf8(&output.stdout).map_err(|_| KEYRING_ERROR)?;
            // secret-tool appends a newline to lookup output.
            Ok(Some(
                validate_key(value.trim_end_matches('\n')).map_err(|_| KEYRING_ERROR)?,
            ))
        } else if output.missing() {
            Ok(None)
        } else {
            Err(KEYRING_ERROR.into())
        }
    }

    fn change_key(&self, operation: &str, id: &str, key: Option<&str>) -> Result<(), String> {
        let output = self.run_tool(operation, id, key, Instant::now() + TIMEOUT)?;
        if output.success || (operation == "clear" && output.missing()) {
            Ok(())
        } else {
            Err(KEYRING_ERROR.into())
        }
    }

    #[cfg(unix)]
    fn run_tool(
        &self,
        operation: &str,
        id: &str,
        key: Option<&str>,
        deadline: Instant,
    ) -> Result<ToolOutput, String> {
        use std::{
            net::Shutdown,
            os::{fd::OwnedFd, unix::net::UnixStream},
        };
        valid_id(id)?;
        if Instant::now() >= deadline {
            return Err(KEYRING_ERROR.into());
        }
        let (mut input, child_input) = UnixStream::pair().map_err(|_| KEYRING_ERROR)?;
        let (mut output, child_output) = UnixStream::pair().map_err(|_| KEYRING_ERROR)?;
        let (mut errors, child_errors) = UnixStream::pair().map_err(|_| KEYRING_ERROR)?;
        for stream in [&input, &output, &errors] {
            stream.set_nonblocking(true).map_err(|_| KEYRING_ERROR)?;
        }
        let mut command = Command::new(&self.secret_tool);
        command.arg(operation);
        if operation == "store" {
            command.arg("--label=Agent Desk provider API key");
        }
        command
            .args(["service", "agent-desk-provider", "account", id])
            .stdin(Stdio::from(OwnedFd::from(child_input)))
            .stdout(Stdio::from(OwnedFd::from(child_output)))
            .stderr(Stdio::from(OwnedFd::from(child_errors)));
        let mut child = command.spawn().map_err(|_| KEYRING_ERROR)?;
        let result = (|| {
            if let Some(key) = key {
                input.write_all(key.as_bytes()).map_err(|_| KEYRING_ERROR)?;
            }
            input.shutdown(Shutdown::Write).map_err(|_| KEYRING_ERROR)?;
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            loop {
                drain(&mut output, &mut stdout)?;
                drain(&mut errors, &mut stderr)?;
                if let Some(status) = child.try_wait().map_err(|_| KEYRING_ERROR)? {
                    drain(&mut output, &mut stdout)?;
                    drain(&mut errors, &mut stderr)?;
                    return Ok(ToolOutput {
                        success: status.success(),
                        code: status.code(),
                        stdout,
                        stderr: !stderr.is_empty(),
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
    fn run_tool(
        &self,
        _: &str,
        _: &str,
        _: Option<&str>,
        _: Instant,
    ) -> Result<ToolOutput, String> {
        Err(KEYRING_ERROR.into())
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

#[cfg(unix)]
fn drain(stream: &mut std::os::unix::net::UnixStream, bytes: &mut Vec<u8>) -> Result<(), String> {
    let mut buffer = [0; 1026];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                if bytes.len() + n > 1025 {
                    return Err(KEYRING_ERROR.into());
                }
                bytes.extend_from_slice(&buffer[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
            Err(_) => return Err(KEYRING_ERROR.into()),
        }
    }
}

fn valid_id(id: &str) -> Result<(), String> {
    if uuid::Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id) {
        Ok(())
    } else {
        Err("Invalid provider ID".into())
    }
}

fn validate_key(value: &str) -> Result<String, String> {
    if value.len() > 1024 || value.chars().any(char::is_control) || value.trim().is_empty() {
        Err("Provider API key is empty, contains invalid characters, or exceeds 1024 bytes".into())
    } else {
        Ok(value.trim().to_string())
    }
}

fn validate_options(options: &RuntimeOptions) -> Result<(), String> {
    if options.runtime == Runtime::Codex
        && (options.subagent_model.is_some() || options.context_tokens.is_some())
    {
        return Err(
            "Subagent model and context overrides are only supported by Claude CLI profiles".into(),
        );
    }
    if options.subagent_model.as_ref().is_some_and(|model| {
        model.is_empty()
            || model.len() > 128
            || model.chars().any(|c| c.is_control() || c.is_whitespace())
    }) {
        return Err("Invalid subagent model ID".into());
    }
    if options
        .context_tokens
        .is_some_and(|n| n == 0 || n > 2_000_000)
    {
        return Err("Agent Desk accepts context overrides from 1 to 2000000 tokens".into());
    }
    Ok(())
}

fn validate_fields(name: &str, endpoint: &str, model: &str) -> Result<(), String> {
    for (value, limit, label) in [(name, 100, "name"), (model, 128, "model")] {
        if value.trim().is_empty()
            || value.chars().count() > limit
            || value.chars().any(char::is_control)
        {
            return Err(format!(
                "Provider {label} is empty, too long, or contains invalid characters"
            ));
        }
    }
    if endpoint.len() > 2048 || endpoint.chars().any(char::is_control) {
        return Err("Invalid provider endpoint".into());
    }
    let url = url::Url::parse(endpoint.trim()).map_err(|_| "Invalid provider endpoint")?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let has_userinfo = endpoint.trim().split_once("://").is_some_and(|(_, rest)| {
        rest.split(['/', '?', '#'])
            .next()
            .is_some_and(|authority| authority.contains('@'))
    });
    if url.host_str().is_none()
        || has_userinfo
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
    {
        return Err("Provider endpoint requires HTTPS (HTTP only for loopback), without credentials, query, or fragment".into());
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("agent-desk-providers-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            let script = r#"#!/bin/sh
cd -- "$(dirname -- "$0")" || exit 2
printf '%s\n' "$@" > args
if test -e unavailable; then printf sensitive-error >&2; exit 1; fi
if test -e hanging; then exec /usr/bin/sleep 60; fi
operation="$1"
for id; do :; done
case "$operation" in
lookup) if test -f "key-$id"; then cat "key-$id"; else exit 1; fi ;;
store) cat > "key-$id" ;;
clear) rm -f "key-$id" ;;
esac
"#;
            fs::write(path.join("secret-tool"), script).unwrap();
            fs::set_permissions(path.join("secret-tool"), fs::Permissions::from_mode(0o700))
                .unwrap();
            Self(path)
        }
        fn store(&self, environment: bool) -> Result<Providers, String> {
            Providers::with_store(self.0.clone(), self.0.join("secret-tool"), environment)
        }
        fn input(&self) -> ProviderInput {
            ProviderInput {
                id: None,
                name: "Test".into(),
                endpoint: "https://example.com/v1".into(),
                model: "model".into(),
                api_key: Some("test-secret".into()),
                options: RuntimeOptions::default(),
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn roundtrip_metadata_has_no_secret_and_empty_update_preserves_key() {
        let f = Fixture::new();
        let store = f.store(false).unwrap();
        let provider = store.save(f.input()).unwrap();
        let metadata = fs::read_to_string(f.0.join("providers.json")).unwrap();
        assert!(!metadata.contains("test-secret"));
        assert!(!metadata.contains("api_key"));
        assert!(!metadata.contains("key_configured"));
        assert_eq!(
            fs::metadata(f.0.join("providers.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let args = fs::read_to_string(f.0.join("args")).unwrap();
        assert!(args.contains(&format!(
            "service\nagent-desk-provider\naccount\n{}",
            provider.id
        )));
        assert!(!args.contains("test-secret"));
        let mut update = f.input();
        update.id = Some(provider.id.clone());
        update.api_key = Some(String::new());
        update.name = "Updated".into();
        store.save(update).unwrap();
        let loaded = f.store(false).unwrap();
        assert!(loaded.list().unwrap()[0].key_configured);
        assert_eq!(loaded.resolve(&provider.id).unwrap().1, "test-secret");
        loaded.remove(&provider.id).unwrap();
        assert!(loaded.list().unwrap().is_empty());
        assert!(!f.0.join(format!("key-{}", provider.id)).exists());
    }

    #[test]
    fn endpoints_and_inputs_reject_unsafe_values() {
        for endpoint in [
            "https://example.com/v1",
            "http://localhost:8080/v1",
            "http://127.0.0.1/v1",
            "http://[::1]:8080",
        ] {
            assert!(
                validate_fields("name", endpoint, "model").is_ok(),
                "{endpoint}"
            );
        }
        for endpoint in [
            "http://example.com",
            "http://127.0.0.2",
            "http://localhost.example.com",
            "ftp://localhost",
            "https://user:pass@example.com",
            "https://example.com?key=secret",
            "https://example.com/#fragment",
            "https://example.com\n",
        ] {
            assert!(
                validate_fields("name", endpoint, "model").is_err(),
                "{endpoint}"
            );
        }
        assert!(validate_fields(&"n".repeat(101), "https://example.com", "model").is_err());
        assert!(validate_fields("name", "https://example.com", &"m".repeat(129)).is_err());
        assert!(validate_key("bad\nkey").is_err());
        assert!(validate_key(&"k".repeat(1025)).is_err());
        assert!(valid_id("../../secret").is_err());
        let f = Fixture::new();
        let mut input = f.input();
        input.api_key = None;
        assert!(f.store(false).unwrap().save(input).is_err());
    }

    #[test]
    fn failures_preserve_metadata_and_profile_and_never_echo_secrets() {
        let f = Fixture::new();
        let store = f.store(false).unwrap();
        let p = store.save(f.input()).unwrap();
        let before = fs::read(f.0.join("providers.json")).unwrap();
        fs::write(f.0.join("unavailable"), "").unwrap();
        let mut input = f.input();
        input.id = Some(p.id.clone());
        let error = match store.save(input) {
            Err(e) => e,
            Ok(_) => panic!("unexpected success"),
        };
        assert!(!error.contains("test-secret"));
        assert!(!error.contains("sensitive-error"));
        assert!(store.remove(&p.id).is_err());
        assert_eq!(fs::read(f.0.join("providers.json")).unwrap(), before);
        assert_eq!(store.list().unwrap().len(), 1);
        assert!(f.store(false).is_ok()); // Missing/unavailable keyring is nonfatal.
    }

    #[test]
    fn failed_metadata_commit_cleans_new_secret_and_restores_old_secret() {
        let f = Fixture::new();
        let store = f.store(false).unwrap();
        let p = store.save(f.input()).unwrap();
        fs::remove_file(f.0.join("providers.json")).unwrap();
        fs::create_dir(f.0.join("providers.json")).unwrap(); // Rename must fail, after keyring writes.
        let mut input = f.input();
        input.id = Some(p.id.clone());
        input.api_key = Some("replacement".into());
        assert!(store.save(input).is_err());
        assert_eq!(store.resolve(&p.id).unwrap().1, "test-secret");
        assert!(store.remove(&p.id).is_err());
        assert_eq!(store.resolve(&p.id).unwrap().1, "test-secret");
        assert!(store.save(f.input()).is_err());
        let keys = fs::read_dir(&f.0)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with("key-"))
            .count();
        assert_eq!(keys, 1);
        assert_eq!(store.list().unwrap().len(), 1);
    }

    #[test]
    fn environment_mode_and_symlinks_are_rejected() {
        let f = Fixture::new();
        let store = f.store(true).unwrap();
        assert!(store.save(f.input()).is_err());
        assert!(store.remove(&uuid::Uuid::new_v4().to_string()).is_err());
        assert!(!f.0.join("args").exists());
        assert!(!f.0.join("providers.json").exists());
        fs::write(f.0.join("target"), "[]").unwrap();
        std::os::unix::fs::symlink(f.0.join("target"), f.0.join("providers.json")).unwrap();
        assert!(f.store(false).is_err());
        fs::remove_file(f.0.join("target")).unwrap();
        assert!(f.store(false).is_err()); // Dangling symlinks are not missing metadata.
    }

    #[test]
    fn hanging_keyring_is_bounded_and_list_uses_cache() {
        let f = Fixture::new();
        let store = f.store(false).unwrap();
        let p = store.save(f.input()).unwrap();
        fs::write(f.0.join("hanging"), "").unwrap();
        let started = Instant::now();
        assert!(store.resolve(&p.id).is_err());
        assert!(started.elapsed() < TIMEOUT + Duration::from_secs(3));
        let started = Instant::now();
        assert!(!store.list().unwrap()[0].key_configured);
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
