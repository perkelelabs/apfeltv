//! Daemon behind the GNOME extension. Answers `remote_*` requests itself and passes every other
//! request to the mirroring backend, which speaks the same one-line JSON protocol.

use apfeltv::remote::Remote;
use apfeltv::store::Store;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_REQUEST: u64 = 64 * 1024;
/// Receivers send timing packets back to these UDP ports, so the firewall must allow them.
const PORT_RANGE: &str = "60000-60010";

fn main() {
    if let Err(err) = run() {
        eprintln!("apfeltvd: {err}");
        std::process::exit(1);
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = env_path("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let home = env_path("HOME").ok_or("HOME is not set")?;
    let config = env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    let socket = runtime.join("apfeltv.sock");
    let backend_socket = runtime.join("apfeltv-mirror.sock");

    // Only take over the socket path when nobody is listening on it.
    if UnixStream::connect(&socket).is_ok() {
        return Err("already running".into());
    }
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;

    let mut backend = Command::new(home.join(".local/bin/doubletake"))
        .arg("-daemonize")
        .arg("-socket")
        .arg(&backend_socket)
        .args(["-port-range", PORT_RANGE])
        .spawn()
        .map_err(|err| format!("cannot start doubletake: {err}"))?;
    // Without the backend we are half dead: exit and let systemd restart both.
    std::thread::spawn(move || {
        let status = backend.wait();
        eprintln!("apfeltvd: mirroring backend exited: {status:?}");
        std::process::exit(1);
    });

    let remote = Arc::new(Mutex::new(Remote::new(Store::new(
        config.join("apfeltv/remote.json"),
    ))));
    for stream in listener.incoming() {
        let stream = stream?;
        let remote = Arc::clone(&remote);
        let backend_socket = backend_socket.clone();
        std::thread::spawn(move || {
            if let Err(err) = serve(stream, &remote, &backend_socket) {
                eprintln!("apfeltvd: client: {err}");
            }
        });
    }
    Ok(())
}

fn serve(mut stream: UnixStream, remote: &Mutex<Remote>, backend: &Path) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_REQUEST)).read_line(&mut line)?;
    let request: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
    let is_remote = request["cmd"]
        .as_str()
        .is_some_and(|cmd| cmd.starts_with("remote_"));

    let reply = if is_remote {
        // A panic while handling one request must not disable the remote for good.
        let mut remote = remote.lock().unwrap_or_else(|p| p.into_inner());
        remote.handle(&request).to_string() + "\n"
    } else {
        forward(&line, backend)
            .unwrap_or_else(|err| json!({"ok": false, "error": err.to_string()}).to_string() + "\n")
    };
    stream.write_all(reply.as_bytes())
}

fn forward(line: &str, backend: &Path) -> std::io::Result<String> {
    let mut stream = UnixStream::connect(backend)?;
    stream.set_read_timeout(Some(Duration::from_secs(35)))?;
    stream.write_all(line.as_bytes())?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    Ok(reply)
}
