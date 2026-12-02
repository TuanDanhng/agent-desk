#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    env,
    io::{self, BufRead, BufReader, Read},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tauri::{WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_LINE: usize = 4096;
const MAX_STARTUP_LINES: usize = 256;

// Covers startup failures as well as ordinary app exit. Never detach the server.
struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(Some(_))) {
            return;
        }
        #[cfg(unix)]
        {
            // The child is still owned (and unreaped), so its PID cannot be reused.
            // SIGINT invokes the backend's graceful shutdown and log flush path.
            unsafe { libc::kill(self.0.id() as libc::pid_t, libc::SIGINT) };
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if matches!(self.0.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn backend_binary() -> io::Result<PathBuf> {
    if let Some(path) = env::var_os("AGENT_DESK_SERVER_BINARY") {
        if path.is_empty() {
            return Err(io::Error::other("AGENT_DESK_SERVER_BINARY is empty"));
        }
        return Ok(PathBuf::from(path));
    }
    Ok(env::current_exe()?.with_file_name(if cfg!(windows) {
        "agent-desk.exe"
    } else {
        "agent-desk"
    }))
}

fn port() -> io::Result<u16> {
    match env::var("AGENT_DESK_PORT") {
        Ok(value) => value
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| io::Error::other("AGENT_DESK_PORT must be 1..65535")),
        Err(env::VarError::NotPresent) => Ok(4317),
        Err(_) => Err(io::Error::other("AGENT_DESK_PORT is not valid Unicode")),
    }
}

fn advertised_url(line: &str, port: u16) -> io::Result<Option<tauri::Url>> {
    let Some(value) = line.strip_prefix("AGENT_DESK_URL=") else {
        return Ok(None);
    };
    // Exact host, port, path and fragment; never accept credentials, remote hosts,
    // redirects, query strings or a second fragment from backend output.
    let prefix = format!("http://127.0.0.1:{port}/#token=");
    let token = value.strip_prefix(&prefix).unwrap_or("");
    if token.is_empty()
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    {
        return Err(io::Error::other("invalid backend URL announcement"));
    }
    value
        .parse()
        .map(Some)
        .map_err(|_| io::Error::other("invalid backend URL announcement"))
}

fn start_server(port: u16) -> io::Result<(Server, tauri::Url)> {
    let mut server = Server(
        Command::new(backend_binary()?)
            .env("AGENT_DESK_PORT", port.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            // Do not forward backend diagnostics: they might contain the token.
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| {
                io::Error::other("cannot launch backend; check AGENT_DESK_SERVER_BINARY")
            })?,
    );
    let stdout = server.0.stdout.take().expect("piped backend stdout");
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let result = (|| {
            for _ in 0..MAX_STARTUP_LINES {
                // Read at most MAX_LINE+1 bytes even if the child never sends '\n'.
                let mut line = Vec::new();
                let count = reader
                    .by_ref()
                    .take((MAX_LINE + 1) as u64)
                    .read_until(b'\n', &mut line)?;
                if count == 0 || count > MAX_LINE {
                    break;
                }
                let line = std::str::from_utf8(&line)
                    .map_err(|_| io::Error::other("backend stdout is not UTF-8"))?;
                if let Some(url) = advertised_url(line.trim_end_matches(['\r', '\n']), port)? {
                    return Ok(url);
                }
            }
            Err(io::Error::other(
                "backend did not announce a URL within stdout limits",
            ))
        })();
        let ready = result.is_ok();
        let _ = tx.send(result);
        if ready {
            // Continue draining privately so a chatty backend cannot block on stdout.
            let _ = io::copy(&mut reader, &mut io::sink());
        }
    });
    let url = rx
        .recv_timeout(STARTUP_TIMEOUT)
        .map_err(|_| io::Error::other("backend URL startup timed out or reader stopped"))??;
    if server.0.try_wait()?.is_some() {
        return Err(io::Error::other("backend exited during startup"));
    }
    Ok((server, url))
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let port = port()?;
    let (server, url) = start_server(port)?;
    let app = tauri::Builder::default()
        .setup(move |app| {
            let icon = app.default_window_icon().expect("bundled app icon").clone();
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .icon(icon)?
                .title("Agent Desk")
                .inner_size(1200.0, 800.0)
                .on_navigation(move |url| {
                    url.scheme() == "http"
                        && url.host_str() == Some("127.0.0.1")
                        && url.port_or_known_default() == Some(port)
                        && url.username().is_empty()
                        && url.password().is_none()
                })
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())?;
    let mut server = Some(server);
    app.run(move |_, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            // App::run may terminate the process without dropping captured values.
            drop(server.take());
        }
    });
    Ok(())
}

fn main() {
    if run().is_err() {
        // No URL, child stdout, token, or potentially URL-bearing webview error.
        eprintln!(
            "Agent Desk desktop could not start. Check the backend path, port and desktop/README.md."
        );
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn shutdown_interrupts_and_reaps_child() {
        let child = Command::new("sh")
            .args([
                "-c",
                "trap 'printf flushed; exit 0' INT; printf 'ready\\n'; while :; do sleep 0.1; done",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Server(child);
        let mut output = BufReader::new(server.0.stdout.take().unwrap());
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        assert_eq!(line, "ready\n");
        let start = Instant::now();
        drop(server);
        let mut remaining = String::new();
        output.read_to_string(&mut remaining).unwrap();
        assert_eq!(remaining, "flushed");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn only_accepts_exact_local_announcement() {
        assert!(
            advertised_url("unrelated startup message", 4317)
                .unwrap()
                .is_none()
        );
        assert!(
            advertised_url("AGENT_DESK_URL=http://127.0.0.1:4317/#token=aB09-._~", 4317)
                .unwrap()
                .is_some()
        );
        for url in [
            "http://evil.example:4317/#token=abc",
            "http://127.0.0.1:4318/#token=abc",
            "http://localhost:4317/#token=abc",
            "https://127.0.0.1:4317/#token=abc",
            "http://127.0.0.1:4317/?x=1#token=abc",
            "http://127.0.0.1:4317/#token=",
            "http://127.0.0.1:4317/#token=abc#other",
            "http://127.0.0.1:4317/#token=abc\n",
        ] {
            assert!(advertised_url(&format!("AGENT_DESK_URL={url}"), 4317).is_err());
        }
    }
}
