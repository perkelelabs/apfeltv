//! Command line client for apfeltvd.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

const USAGE: &str = "Usage:
  apfeltv devices                 List receivers
  apfeltv status                  Show active streams
  apfeltv mirror NAME|IP          Start mirroring the screen
  apfeltv stop                    Stop mirroring
  apfeltv pair NAME|IP [CODE]     Pair the remote: first without CODE, then with it
  apfeltv key NAME|IP KEY...      Press keys: up down left right select menu home
                                  play_pause volume_up volume_down sleep wake";

fn main() {
    if let Err(err) = run() {
        eprintln!("apfeltv: {err}");
        std::process::exit(1);
    }
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn send(request: Value) -> Result<Value> {
    let runtime = std::env::var("XDG_RUNTIME_DIR")?;
    let mut stream = UnixStream::connect(format!("{runtime}/apfeltv.sock"))
        .map_err(|_| "not running, try: systemctl --user start apfeltv")?;
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    let reply: Value = serde_json::from_str(&line)?;
    if reply["ok"] == true {
        Ok(reply)
    } else {
        Err(reply["error"].as_str().unwrap_or("request failed").into())
    }
}

fn devices() -> Result<Vec<Value>> {
    let reply = send(json!({"cmd": "devices"}))?;
    Ok(reply["devices"].as_array().cloned().unwrap_or_default())
}

fn resolve(name: &str) -> Result<(String, String)> {
    if name.parse::<std::net::Ipv4Addr>().is_ok() {
        return Ok((name.to_owned(), String::new()));
    }
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    devices()?
        .iter()
        .find(|d| text(&d["name"]).eq_ignore_ascii_case(name))
        .map(|d| (text(&d["ip"]), text(&d["device_id"])))
        .ok_or_else(|| format!("no receiver called {name}").into())
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["devices"] => {
            for d in devices()? {
                let kind = if d["audio_only"] == true {
                    "speaker"
                } else {
                    "display"
                };
                let text = |k: &str| d[k].as_str().unwrap_or("?").to_owned();
                println!(
                    "{}\t{}\t{}\t{kind}",
                    text("name"),
                    text("ip"),
                    text("model")
                );
            }
        }
        ["status"] => println!("{:#}", send(json!({"cmd": "status"}))?["streams"]),
        ["mirror", name] => {
            let (ip, id) = resolve(name)?;
            send(json!({"cmd": "connect", "target": ip, "device_id": id}))?;
        }
        ["stop"] => drop(send(json!({"cmd": "disconnect"}))?),
        ["pair", name] => {
            send(json!({"cmd": "remote_pair", "target": resolve(name)?.0}))?;
            println!("Now run: apfeltv pair {name} CODE");
        }
        ["pair", name, code] => {
            send(json!({"cmd": "remote_pair", "target": resolve(name)?.0, "pin": code}))?;
            println!("Paired.");
        }
        ["key", name, ref keys @ ..] if !keys.is_empty() => {
            let ip = resolve(name)?.0;
            for key in keys {
                send(json!({"cmd": "remote_key", "target": ip, "key": key}))?;
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}
