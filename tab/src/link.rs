//! The link to the recorder (app/main.mjs), which runs on its own in the background: starts it,
//! asks it for its state and passes the user's commands on. Nothing here blocks the window.

use reelnotes_plugin_api::egui;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Shared {
    /// What the recorder last said (null: no contact).
    pub state: Value,
    pub recordings: Vec<Value>,
    /// The user has closed the recorder: it is not started again until asked.
    pub stopped: bool,
    /// The recorder couldn't be started.
    pub start_failed: bool,
    pub command_failed: bool,
    /// Commands on their way.
    pub busy: usize,
}

#[derive(Clone)]
pub struct Link {
    shared: Arc<Mutex<Shared>>,
    data_dir: PathBuf,
    ctx: egui::Context,
}

/// One request to the recorder. HTTP/1.0: the answer ends when the connection closes.
pub fn request(data_dir: &Path, name: &str, body: Option<&Value>, limit: Duration) -> Result<Value, String> {
    let inst: Value = serde_json::from_str(&std::fs::read_to_string(data_dir.join("instance.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let port = inst["port"].as_u64().and_then(|p| u16::try_from(p).ok()).ok_or("port")?;
    let key = inst["key"].as_str().filter(|k| k.chars().all(|c| c.is_ascii_hexdigit())).ok_or("key")?;
    let err = |e: std::io::Error| e.to_string();
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).map_err(err)?;
    s.set_read_timeout(Some(limit)).map_err(err)?;
    s.set_write_timeout(Some(Duration::from_secs(5))).map_err(err)?;
    let (method, text) = match body {
        Some(b) => ("POST", b.to_string()),
        None => ("GET", String::new()),
    };
    // in one piece: the answer may come before the last of many small ones
    let message = format!("{method} /api/{name} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Ring-Key: {key}\r\nContent-Length: {}\r\n\r\n{text}", text.len());
    s.write_all(message.as_bytes()).map_err(err)?;
    let mut answer = Vec::new();
    s.read_to_end(&mut answer).map_err(err)?;
    let answer = String::from_utf8_lossy(&answer);
    let (head, text) = answer.split_once("\r\n\r\n").ok_or("no answer")?;
    if head.split_whitespace().nth(1) != Some("200") {
        return Err(head.lines().next().unwrap_or("").to_string());
    }
    serde_json::from_str(text).map_err(|e| e.to_string())
}

fn spawn_recorder(plugin_dir: &Path, data_dir: &Path) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    std::fs::create_dir_all(data_dir)?;
    let mut c = Command::new(plugin_dir.join("node").join("node.exe"));
    c.arg(plugin_dir.join("app").join("main.mjs")).current_dir(data_dir).env("RING_DATA_DIR", data_dir);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c.spawn().map(|_| ())
}

impl Link {
    pub fn start(ctx: &egui::Context, plugin_dir: PathBuf, data_dir: PathBuf) -> Link {
        let link = Link { shared: Default::default(), data_dir, ctx: ctx.clone() };
        let l = link.clone();
        std::thread::spawn(move || l.watch(&plugin_dir));
        link
    }

    pub fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn watch(&self, plugin_dir: &Path) {
        let mut started: Option<Instant> = None;
        loop {
            match request(&self.data_dir, "state", None, Duration::from_secs(5)) {
                Ok(state) => {
                    let changed = {
                        let mut s = self.lock();
                        s.start_failed = false;
                        let changed = s.state["version"] != state["version"] || s.state.is_null();
                        s.state = state;
                        changed
                    };
                    if changed {
                        if let Ok(Value::Array(v)) = request(&self.data_dir, "recordings", None, Duration::from_secs(10)) {
                            self.lock().recordings = v;
                        }
                        self.ctx.request_repaint();
                    }
                }
                Err(_) => {
                    let stopped = {
                        let mut s = self.lock();
                        if !s.state.is_null() {
                            s.state = Value::Null;
                            self.ctx.request_repaint();
                        }
                        s.stopped
                    };
                    // it gets a while to answer before it is started again
                    if !stopped && started.map_or(true, |t| t.elapsed() > Duration::from_secs(40)) {
                        let again = started.is_some();
                        started = Some(Instant::now());
                        let failed = spawn_recorder(plugin_dir, &self.data_dir).is_err();
                        self.lock().start_failed = failed || again;
                        self.ctx.request_repaint();
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
    }

    /// Sends a command; what comes of it shows in the state.
    pub fn send(&self, name: &'static str, body: Value) {
        {
            let mut s = self.lock();
            s.busy += 1;
            s.command_failed = false;
        }
        let l = self.clone();
        std::thread::spawn(move || {
            // signing in waits for Ring
            let r = request(&l.data_dir, name, Some(&body), Duration::from_secs(90));
            let state = request(&l.data_dir, "state", None, Duration::from_secs(5));
            let mut s = l.lock();
            s.busy -= 1;
            s.command_failed = r.is_err();
            if let Ok(mut v) = state {
                v["version"] = json!(-1); // the watcher reads the list of recordings again
                s.state = v;
            }
            drop(s);
            l.ctx.request_repaint();
        });
    }

    pub fn quit(&self) {
        self.lock().stopped = true;
        self.send("quit", json!({}));
    }

    pub fn resume(&self) {
        self.lock().stopped = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn answer_once(reply: &'static str) -> (PathBuf, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!("rn-ring-link-{}-{port}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("instance.json"), json!({"port": port, "key": "abc123"}).to_string()).unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = vec![0; 4096];
            let n = s.read(&mut got).unwrap();
            s.write_all(reply.as_bytes()).unwrap();
            String::from_utf8_lossy(&got[..n]).to_string()
        });
        (dir, t)
    }

    #[test]
    fn sends_key_and_body_and_reads_the_answer() {
        let (dir, t) = answer_once("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"a\":\"þ\"}");
        let v = request(&dir, "settings", Some(&json!({"folder": "C:\\Ræma"})), Duration::from_secs(5)).unwrap();
        assert_eq!(v["a"], "þ");
        let got = t.join().unwrap();
        assert!(got.starts_with("POST /api/settings HTTP/1.0\r\n") && got.contains("X-Ring-Key: abc123\r\n") && got.contains("Ræma"), "{got}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_refusal_is_an_error() {
        let (dir, t) = answer_once("HTTP/1.1 403 Forbidden\r\n\r\n{}");
        assert!(request(&dir, "state", None, Duration::from_secs(5)).is_err());
        t.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(request(&dir, "state", None, Duration::from_secs(5)).is_err(), "no recorder");
    }
}
