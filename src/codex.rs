use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write}, path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{mpsc, Arc, Mutex}, thread,
};

pub enum Event { Ready, Delta(String), Done(String), Error(String) }

pub struct Session {
    prompts: mpsc::Sender<String>,
    pub events: mpsc::Receiver<Event>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Session {
    pub fn start(binary: String, project: PathBuf) -> Self {
        let (prompts, requests) = mpsc::channel();
        let (events, receiver) = mpsc::channel();
        let child = Arc::new(Mutex::new(None));
        let process = Arc::clone(&child);
        thread::spawn(move || {
            if let Err(error) = run(binary, project, requests, &events, &process) {
                let _ = events.send(Event::Error(error));
            }
            if let Ok(mut guard) = process.lock() {
                if let Some(mut child) = guard.take() { let _ = child.kill(); let _ = child.wait(); }
            }
        });
        Self { prompts, events: receiver, child }
    }

    pub fn send(&self, prompt: String) -> Result<(), mpsc::SendError<String>> {
        self.prompts.send(prompt)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() { let _ = child.kill(); }
        }
    }
}

fn write(input: &mut ChildStdin, value: Value) -> Result<(), String> {
    writeln!(input, "{value}").and_then(|_| input.flush()).map_err(|e| e.to_string())
}

fn read(output: &mut BufReader<ChildStdout>, input: &mut ChildStdin) -> Result<Value, String> {
    loop {
        let mut line = String::new();
        if output.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Err("Codex exited. Check the executable and login.".into());
        }
        let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
        // Never grant permissions automatically. Unsupported server requests fail closed.
        if value.get("method").is_some() && value.get("id").is_some() {
            let id = value["id"].clone();
            let method = value["method"].as_str().unwrap_or("");
            let response = match method {
                "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => json!({"id":id,"result":{"decision":"decline"}}),
                _ => json!({"id":id,"error":{"code":-32601,"message":"Unsupported request in CodeSpace 0.1"}}),
            };
            write(input, response)?;
            continue;
        }
        return Ok(value);
    }
}

fn call(input: &mut ChildStdin, output: &mut BufReader<ChildStdout>, id: u64, method: &str, params: Value) -> Result<Value, String> {
    write(input, json!({"id":id,"method":method,"params":params}))?;
    loop {
        let message = read(output, input)?;
        if message["id"].as_u64() == Some(id) {
            if let Some(error) = message.get("error") {
                return Err(format!("{method}: {}", error["message"].as_str().unwrap_or("RPC error")));
            }
            return message.get("result").cloned().ok_or_else(|| "Missing RPC result".into());
        }
    }
}

fn run(binary: String, project: PathBuf, requests: mpsc::Receiver<String>, events: &mpsc::Sender<Event>, process: &Mutex<Option<Child>>) -> Result<(), String> {
    let mut guard = process.lock().map_err(|_| "Process lock failed")?;
    let mut child = Command::new(binary).args(["app-server", "--listen", "stdio://"])
        .current_dir(&project).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("Cannot start Codex: {e}"))?;
    let mut input = child.stdin.take().expect("piped stdin");
    let mut output = BufReader::new(child.stdout.take().expect("piped stdout"));
    *guard = Some(child);
    drop(guard);
    call(&mut input, &mut output, 1, "initialize", json!({"clientInfo":{"name":"codespace","title":"CodeSpace","version":"0.1.0"}}))?;
    write(&mut input, json!({"method":"initialized"}))?;
    let result = call(&mut input, &mut output, 2, "thread/start", json!({
        "cwd":project, "sandbox":"read-only", "approvalPolicy":"never"
    }))?;
    let thread_id = result["thread"]["id"].as_str().ok_or("Missing thread id")?.to_owned();
    if events.send(Event::Ready).is_err() { return Ok(()); }
    let mut id = 3;
    while let Ok(prompt) = requests.recv() {
        let result = call(&mut input, &mut output, id, "turn/start", json!({
            "threadId":thread_id,"input":[{"type":"text","text":prompt,"text_elements":[]}]
        }))?;
        id += 1;
        let turn_id = result["turn"]["id"].as_str().ok_or("Missing turn id")?;
        loop {
            let value = read(&mut output, &mut input)?;
            let params = &value["params"];
            if params["threadId"].as_str() != Some(thread_id.as_str()) { continue; }
            match value["method"].as_str() {
                Some("item/agentMessage/delta") if params["turnId"].as_str() == Some(turn_id) => {
                    if let Some(delta) = params["delta"].as_str() {
                        if events.send(Event::Delta(delta.to_owned())).is_err() { return Ok(()); }
                    }
                }
                Some("turn/completed") if params["turn"]["id"].as_str() == Some(turn_id) => {
                    let status = params["turn"]["status"].as_str().unwrap_or("unknown");
                    let error = params["turn"]["error"]["message"].as_str().unwrap_or("");
                    if events.send(Event::Done(format!("Turn: {status} {error}"))).is_err() { return Ok(()); }
                    break;
                }
                _ => {}
            }
        }
    }
    Ok(())
}
