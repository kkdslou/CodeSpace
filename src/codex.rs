use serde_json::{json, Value};
use std::{io::{BufRead, BufReader, Read, Write}, process::{Command, Stdio}, sync::mpsc, thread, time::Duration};

#[derive(Debug)]
pub enum Event { Frame(Value), Closed(String) }
const MAX_FRAME:usize=4*1024*1024;

pub struct Session {
    tx: mpsc::SyncSender<Value>,
    pub events: mpsc::Receiver<Event>,
}

impl Session {
    pub fn start(binary: String, home:Option<std::path::PathBuf>, file_auth:bool) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Value>(128);
        let (events, receiver) = mpsc::sync_channel(256);
        thread::spawn(move || {
            let mut command=Command::new(binary);
            command.args(["app-server","--listen","stdio://"]);
            // Explicit independent runtime roots, rather than inherited credentials or state paths.
            for (key,_) in std::env::vars_os(){let name=key.to_string_lossy();if name.starts_with("OPENAI_")||name.starts_with("CODEX_")||name.starts_with("CHATGPT_"){command.env_remove(&key);}}
            if let Some(home)=home{
                command.env("CODEX_HOME",&home).env("CODEX_SQLITE_HOME",&home);
                let sqlite=serde_json::to_string(&home.to_string_lossy()).unwrap_or_default();
                let log=serde_json::to_string(&home.join("log").to_string_lossy()).unwrap_or_default();
                command.arg("-c").arg(format!("sqlite_home={sqlite}")).arg("-c").arg(format!("log_dir={log}"));
                if file_auth{command.args(["-c","cli_auth_credentials_store=\"file\""]);}
            }else{let _=events.send(Event::Closed("No isolated Codex home.".into()));return;}
            let result=command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
            let mut child = match result {
                Ok(child) => child,
                Err(e) => { let _ = events.send(Event::Closed(format!("Cannot launch Codex: {e}"))); return; }
            };
            let mut input = child.stdin.take().expect("piped stdin");
            let output = child.stdout.take().expect("piped stdout");
            let reader_events = events.clone();
            let reader = thread::spawn(move || {
                let mut output = BufReader::new(output);
                loop {
                    let mut line = Vec::new();
                    match (&mut output).take(MAX_FRAME as u64+1).read_until(b'\n',&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) if line.len()>MAX_FRAME => {let _=reader_events.send(Event::Closed("Engine frame exceeded size limit.".into()));return;}
                        Ok(_) => {
                            if let Ok(frame) = serde_json::from_slice::<Value>(&line) {
                                if reader_events.send(Event::Frame(frame)).is_err() { return; }
                            }
                        }
                    }
                }
                let _ = reader_events.send(Event::Closed("Codex stream closed.".into()));
            });
            loop {
                match rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(frame) => {
                        if writeln!(input, "{frame}").and_then(|_| input.flush()).is_err() { break; }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if !matches!(child.try_wait(), Ok(None)) { break; }
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            drop(input);
            let _ = reader.join();
        });
        Self { tx, events: receiver }
    }

    #[cfg(test)]pub fn mock()->(Self,mpsc::Receiver<Value>){let (tx,rx)=mpsc::sync_channel(128);let (_event_tx,events)=mpsc::sync_channel(1);(Self{tx,events},rx)}
    pub fn send(&self, frame: Value) -> Result<(), String> {
        if frame.to_string().len()>MAX_FRAME{return Err("Request exceeds size limit.".into());}
        self.tx.try_send(frame).map_err(|_| "Codex connection is busy or closed.".to_owned())
    }
}

pub fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"id":id,"method":method,"params":params})
}
pub fn decision(id: Value, accept: bool) -> Value {
    json!({"id":id,"result":{"decision":if accept {"accept"} else {"decline"}}})
}
pub fn deny_unknown(id: Value) -> Value {
    json!({"id":id,"error":{"code":-32601,"message":"Unsupported server request"}})
}
pub fn valid_login_url(url: &str) -> bool {
    if url.len()>8192||url.chars().any(|c|c.is_control()||c=='\\'){return false;}
    let Ok(u)=url::Url::parse(url)else{return false;};
    u.scheme()=="https"&&matches!(u.host_str(),Some("auth.openai.com"|"chatgpt.com"))&&u.username().is_empty()&&u.password().is_none()&&u.port().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn exact_request_identity() {
        assert_eq!(decision(json!("abc"),false),json!({"id":"abc","result":{"decision":"decline"}}));
    }
    #[test] fn login_origin_is_restricted() {
        assert!(valid_login_url("https://auth.openai.com/authorize?x=1"));
        assert!(!valid_login_url("https://auth.openai.com.evil.invalid/"));
        assert!(!valid_login_url("https://chatgpt.com@evil.invalid/"));
        assert!(!valid_login_url("file:///tmp/foo"));
    }
}
