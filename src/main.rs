mod codex;
mod settings;
mod appearance;
mod updates;

use iced::{widget::{button, checkbox, column, container, pick_list, row, scrollable, slider, text, text_input, image, stack}, Color, Element, Length, Subscription, Task};
use serde_json::{json, Value};
use std::{collections::{HashMap, VecDeque}, process::Command, sync::mpsc, time::{Duration, Instant}};
use settings::Settings;

const MAX_TEXT: usize = 180_000;
const MAX_LOG: usize = 100_000;

fn append(dst: &mut String, value: &str, limit: usize) {
    dst.push_str(value);
    if dst.len() > limit {
        let mut cut=dst.len()-limit;
        while !dst.is_char_boundary(cut) { cut+=1; }
        dst.drain(..cut);
    }
}
fn field<'a>(value: &'a Value, key: &str) -> &'a str { value[key].as_str().unwrap_or("") }
fn history(thread: &Value) -> String {
    let mut out=String::new();
    if let Some(turns)=thread["turns"].as_array() {
        for turn in turns {
            if let Some(items)=turn["items"].as_array() {
                for item in items { append(&mut out,&item_text(item),MAX_TEXT); }
            }
        }
    }
    out
}
fn item_text(item: &Value) -> String {
    match field(item,"type") {
        "agentMessage" => format!("\nCodex\n{}\n",field(item,"text")),
        "userMessage" => {
            let parts=item["content"].as_array().map(|a|a.iter().filter_map(|v|v["text"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
            format!("\nYou\n{parts}\n")
        }
        _ => String::new()
    }
}
fn open_external(path:&str,status:&mut String){match Command::new("xdg-open").arg(path).spawn(){Ok(mut child)=>{std::thread::spawn(move||{let _=child.wait();});},Err(e)=>*status=format!("Cannot open: {e}")}}
impl Drop for Space {fn drop(&mut self){if self.dirty.is_some(){let _=self.settings.save();}}}
fn main() -> iced::Result {
    iced::application("CodeSpace", Space::update, Space::view)
        .theme(|s: &Space| appearance::theme(&s.settings))
        .subscription(Space::subscription)
        .window_size((1220.0, 800.0))
        .transparent(true)
        .style(|s: &Space, _| iced::application::Appearance {
            background_color: appearance::base(&s.settings.background),
            text_color: if s.settings.background=="Graphite" {Color::WHITE}else{Color::from_rgb8(29,33,41)},
        })
        .run_with(|| (Space::default(), Task::done(Message::Startup)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Model { id: String, label: String, efforts: Vec<String>, default: String }
impl std::fmt::Display for Model {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.write_str(&self.label) }
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Chat { id:String, label:String }
impl std::fmt::Display for Chat {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.write_str(&self.label) }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab { Chat, Changes, Terminal, Settings }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section { Appearance, Account, Workspace, Updates }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending { Init, Account, Login, CancelLogin, Logout, Models, Limits, List, New, Resume, History, Turn, Stop, Command }
struct Approval { id:Value, description:String, allow:bool }
struct Space {
    settings:Settings, project:String, cwd:Option<String>, session:Option<codex::Session>,
    next:u64, pending:HashMap<u64,(Pending,Instant)>, ready:bool, status:String,
    account:String, auth_url:Option<String>, login_id:Option<String>, limits:String,
    models:Vec<Model>, model:Option<Model>, effort:Option<String>,
    chats:Vec<Chat>, thread:Option<String>, turn:Option<String>, busy:bool,
    approvals:VecDeque<Approval>, proposed:HashMap<String,String>,
    prompt:String, transcript:String, output:String, diff:String, streamed:bool,
    workspace_write:bool, tab:Tab, command:String, command_busy:bool, dirty:Option<Instant>,
    section:Section, search:String, photo_path:String, photo_handle:Option<image::Handle>, photo_busy:bool, photo_dirty:bool, photo_changed:Option<Instant>, picker_busy:bool, update_busy:bool, update_status:String,
}
impl Default for Space {
    fn default()->Self {
        let settings=Settings::load();
        let project=settings.recent.first().cloned().unwrap_or_default();
        Self {settings, project, cwd:None, session:None, next:1, pending:HashMap::new(), ready:false,
            status:"Start the local Codex engine.".into(), account:"Not connected".into(), auth_url:None, login_id:None, limits:"Unavailable".into(),
            models:vec![],model:None,effort:None,chats:vec![],thread:None,turn:None,busy:false,
            approvals:VecDeque::new(),proposed:HashMap::new(),prompt:String::new(),transcript:String::new(),output:String::new(),diff:String::new(),streamed:false,
            workspace_write:false,tab:Tab::Chat,command:String::new(),command_busy:false,dirty:None,
            section:Section::Appearance,search:String::new(),photo_path:String::new(),photo_handle:None,photo_busy:false,photo_dirty:false,photo_changed:None,picker_busy:false,update_busy:false,update_status:"Check manually for new releases.".into() }
    }
}
#[derive(Debug, Clone)]
enum Message {
    Binary(String), Project(String), Connect, Disconnect, Tick, Refresh, Login, OpenLogin, CancelLogin, Logout,
    UseProject, Recent(String), NewChat, SelectChat(Chat), Model(Model), Effort(String), Write(bool),
    Prompt(String), Send, Stop, Approve(Value,bool), Tab(Tab), Command(String), RunCommand,
    Opacity(f32), Radius(f32), Accent(String), LowPower(bool), Save,
    Startup, Section(Section), Search(String), Background(String), PhotoPath(String), Pick(bool), Picked(bool,Result<Option<String>,String>), ImportPhoto, Imported(Result<(),String>), PhotoRendered(Result<image::Handle,String>), Blur(f32), Dim(f32), RemovePhoto, AutoConnect(bool), ResetAppearance, CopyChat, OpenFolder, CheckUpdates, UpdateResult(Result<String,String>), OpenReleases,
}
impl Space {
    fn subscription(&self)->Subscription<Message> {
        if self.session.is_some() || self.dirty.is_some() || self.photo_dirty {
            iced::time::every(Duration::from_millis(if self.busy {60} else {250})).map(|_|Message::Tick)
        } else { Subscription::none() }
    }
    fn send_raw(&mut self,value:Value)->bool {
        match self.session.as_ref().map(|s|s.send(value)) {
            Some(Ok(()))=>true,
            Some(Err(e))=>{self.status=e;false},
            None=>false
        }
    }
    fn rpc(&mut self,p:Pending,method:&str,params:Value)->bool {
        if self.pending.len()>=64 { self.status="Too many pending requests.".into();return false; }
        let id=self.next; self.next+=1;
        if self.send_raw(codex::request(id,method,params)) {
            self.pending.insert(id,(p,Instant::now()));true
        } else {false}
    }
    fn refresh(&mut self) {
        self.rpc(Pending::Account,"account/read",json!({"refreshToken":false}));
        self.rpc(Pending::Models,"model/list",json!({"limit":100,"includeHidden":false}));
        self.rpc(Pending::Limits,"account/rateLimits/read",json!({}));
    }
    fn list(&mut self) {
        if let Some(cwd)=self.cwd.clone() {
            self.rpc(Pending::List,"thread/list",json!({"limit":60,"cwd":cwd,"sourceKinds":["cli","vscode","appServer"]}));
        }
    }
    fn reset_chat(&mut self) {
        self.thread=None;self.turn=None;self.transcript.clear();self.output.clear();self.diff.clear();
        self.approvals.clear();self.proposed.clear();self.streamed=false;self.busy=false;
    }
    fn disconnect(&mut self) {
        self.session=None;self.ready=false;self.pending.clear();self.auth_url=None;self.login_id=None;
        self.busy=false;self.command_busy=false;self.turn=None;self.thread=None;self.approvals.clear();
        self.account="Disconnected".into();self.limits="Unavailable".into();self.models.clear();self.model=None;self.effort=None;
    }
    fn sandbox(&self)->Value {
        if self.workspace_write {
            json!({"type":"workspaceWrite","writableRoots":[self.cwd.clone().unwrap_or_default()],"networkAccess":false})
        } else {json!({"type":"readOnly"})}
    }
    fn project_ready(&self)->bool { self.ready && self.cwd.is_some() && !self.busy && !self.command_busy }
    fn save(&mut self) {
        self.dirty=None;
        if let Err(e)=self.settings.save() {self.status=format!("Settings save failed: {e}");}
    }
    fn render_photo(&mut self)->Task<Message>{
        self.photo_dirty=false;self.photo_changed=None;
        if self.photo_busy || !self.settings.photo || self.settings.low_power {return Task::none();}
        self.photo_busy=true;let blur=self.settings.blur;let dim=self.settings.dim;
        Task::perform(async move {tokio::task::spawn_blocking(move||appearance::render(blur,dim)).await.map_err(|e|e.to_string()).and_then(|r|r)},Message::PhotoRendered)
    }
    fn update(&mut self,message:Message)->Task<Message> {
        match message {
            Message::Startup=>{let mut tasks=vec![];if self.settings.auto_connect{tasks.push(Task::done(Message::Connect));}if self.settings.photo&&!self.settings.low_power{tasks.push(self.render_photo());}return Task::batch(tasks);}
            Message::Section(s)=>{self.section=s;self.tab=Tab::Settings;},
            Message::Search(s)=>self.search=s,
            Message::Background(s)=>{self.settings.background=s;self.save();}
            Message::PhotoPath(s)=>self.photo_path=s,
            Message::Pick(folder) if !self.picker_busy=>{self.picker_busy=true;return Task::perform(async move{tokio::task::spawn_blocking(move||appearance::choose(folder)).await.map_err(|e|e.to_string()).and_then(|r|r)},move |r|Message::Picked(folder,r));}
            Message::Picked(folder,r)=>{self.picker_busy=false;match r{Ok(Some(path)) if folder=>{self.project=path;return Task::done(Message::UseProject);},Ok(Some(path))=>{self.photo_path=path;return Task::done(Message::ImportPhoto);},Ok(None)=>{},Err(e)=>self.status=e}}
            Message::ImportPhoto if !self.photo_busy && !self.photo_path.trim().is_empty()=>{self.photo_busy=true;let path=std::path::PathBuf::from(self.photo_path.trim());return Task::perform(async move{tokio::task::spawn_blocking(move||appearance::import(&path)).await.map_err(|e|e.to_string()).and_then(|r|r)},Message::Imported);}
            Message::Imported(r)=>{self.photo_busy=false;match r{Ok(())=>{self.settings.photo=true;self.save();self.status="Background saved locally.".into();return self.render_photo();},Err(e)=>self.status=e}}
            Message::PhotoRendered(r)=>{self.photo_busy=false;match r{Ok(h) if self.settings.photo&&!self.settings.low_power=>self.photo_handle=Some(h),Ok(_)=>{},Err(e)=>self.status=e}}
            Message::Blur(v)=>{self.settings.blur=v;self.dirty=Some(Instant::now());self.photo_dirty=true;self.photo_changed=Some(Instant::now());}
            Message::Dim(v)=>{self.settings.dim=v;self.dirty=Some(Instant::now());self.photo_dirty=true;self.photo_changed=Some(Instant::now());}
            Message::RemovePhoto if !self.photo_busy=>{match appearance::remove(){Ok(())=>{self.settings.photo=false;self.photo_handle=None;self.save();},Err(e)=>self.status=e}}
            Message::AutoConnect(v)=>{self.settings.auto_connect=v;self.save();}
            Message::ResetAppearance if !self.photo_busy=>{if let Err(e)=appearance::remove(){self.status=e;return Task::none();}self.settings.background="White".into();self.settings.accent="Red".into();self.settings.opacity=0.96;self.settings.radius=14.0;self.settings.blur=0.0;self.settings.dim=0.0;self.settings.low_power=false;self.settings.photo=false;self.photo_handle=None;self.save();}
            Message::CopyChat=>return iced::clipboard::write(self.transcript.clone()),
            Message::OpenFolder=>{if let Some(p)=&self.cwd{open_external(p,&mut self.status);}}
            Message::CheckUpdates if !self.update_busy=>{self.update_busy=true;self.update_status="Checking…".into();return Task::perform(async{tokio::task::spawn_blocking(updates::check).await.map_err(|e|e.to_string()).and_then(|r|r)},Message::UpdateResult);}
            Message::UpdateResult(r)=>{self.update_busy=false;self.update_status=r.unwrap_or_else(|e|e);}
            Message::OpenReleases=>open_external(updates::RELEASES,&mut self.status),
            Message::Binary(v) if self.session.is_none()=>{self.settings.binary=v;self.dirty=Some(Instant::now());}
            Message::Project(v)=>self.project=v,
            Message::Recent(v)=>self.project=v,
            Message::Connect if self.session.is_none()=>{
                self.session=Some(codex::Session::start(self.settings.binary.clone()));
                self.status="Connecting…".into();
                self.rpc(Pending::Init,"initialize",json!({"clientInfo":{"name":"codespace","title":"CodeSpace","version":"0.7.0"}}));
            }
            Message::Disconnect=>{self.disconnect();self.status="Disconnected.".into();}
            Message::Refresh if self.ready && !self.busy=>{self.refresh();self.list();}
            Message::Login if self.ready && !self.busy && !self.command_busy && self.login_id.is_none() && !self.pending.values().any(|(p,_)|*p==Pending::Login)=>{
                self.rpc(Pending::Login,"account/login/start",json!({"type":"chatgpt"}));
            }
            Message::OpenLogin=>{
                if let Some(url)=self.auth_url.as_ref().filter(|u|codex::valid_login_url(u)) {
                    match Command::new("xdg-open").arg(url).spawn() {
                        Ok(mut child)=>{std::thread::spawn(move||{let _=child.wait();});}
                        Err(e)=>self.status=format!("Browser launch failed: {e}")
                    }
                }
            }
            Message::CancelLogin=>{
                if let Some(id)=self.login_id.clone() {self.rpc(Pending::CancelLogin,"account/login/cancel",json!({"loginId":id}));}
            }
            Message::Logout if self.ready && !self.busy && !self.command_busy && self.login_id.is_none() && !self.pending.values().any(|(p,_)|*p==Pending::Login)=>{
                self.rpc(Pending::Logout,"account/logout",json!({}));
            }
            Message::UseProject if self.ready && !self.busy && !self.command_busy=>{
                match std::fs::canonicalize(&self.project) {
                    Ok(p) if p.is_dir()=>{
                        let path=p.to_string_lossy().into_owned();
                        if self.cwd.as_ref()!=Some(&path) {
                            self.reset_chat();self.chats.clear();self.pending.retain(|_,(p,_)| *p!=Pending::List);self.cwd=Some(path.clone());
                            self.workspace_write=false;
                        }
                        self.project=path.clone();self.settings.remember(path);self.dirty=Some(Instant::now());self.list();
                        self.status="Project selected. Start or resume a chat.".into();
                    }
                    _=>self.status="Select an existing directory.".into()
                }
            }
            Message::NewChat if self.project_ready()=>{
                self.reset_chat();
                let params=json!({"cwd":self.cwd,"sandbox":"read-only","approvalPolicy":"never"});
                self.busy=self.rpc(Pending::New,"thread/start",params);
            }
            Message::SelectChat(chat) if self.project_ready()=>{
                self.reset_chat();
                self.busy=self.rpc(Pending::Resume,"thread/resume",json!({"threadId":chat.id,"cwd":self.cwd,"sandbox":"read-only","approvalPolicy":"never"}));
            }
            Message::Model(v) if !self.busy=>{self.effort=Some(v.default.clone()).filter(|s|!s.is_empty());self.settings.model_id=Some(v.id.clone());self.settings.effort=self.effort.clone();self.model=Some(v);self.save();}
            Message::Effort(v) if !self.busy=>{self.effort=Some(v);self.settings.effort=self.effort.clone();self.save();},
            Message::Write(v) if !self.busy && !self.command_busy=>self.workspace_write=v,
            Message::Prompt(v)=>self.prompt=v,
            Message::Send if self.project_ready() && self.thread.is_some() && !self.prompt.trim().is_empty()=>{
                let prompt=self.prompt.trim().to_owned();
                let mut params=json!({"threadId":self.thread,"cwd":self.cwd,"input":[{"type":"text","text":prompt}],
                    "approvalPolicy":if self.workspace_write {"on-request"} else {"never"},"sandboxPolicy":self.sandbox()});
                if let Some(model)=&self.model {params["model"]=json!(model.id);}
                if let Some(effort)=&self.effort {if !effort.is_empty(){params["effort"]=json!(effort);}}
                if self.rpc(Pending::Turn,"turn/start",params) {
                    append(&mut self.transcript,&format!("\nYou\n{prompt}\n\nCodex\n"),MAX_TEXT);
                    self.prompt.clear();self.busy=true;self.streamed=false;self.status="Working…".into();self.diff.clear();self.output.clear();
                }
            }
            Message::Stop=>{
                if let (Some(thread),Some(turn))=(self.thread.clone(),self.turn.clone()) {
                    self.rpc(Pending::Stop,"turn/interrupt",json!({"threadId":thread,"turnId":turn}));
                }
            }
            Message::Approve(id,accept)=>{
                if let Some(a)=self.approvals.front() {
                    if a.id==id {
                        let allowed=accept && a.allow && self.workspace_write;
                        if self.send_raw(codex::decision(id,allowed)) {self.approvals.pop_front();}
                    }
                }
            }
            Message::Tab(v)=>self.tab=v,
            Message::Command(v)=>self.command=v,
            Message::RunCommand if self.project_ready() && !self.command.trim().is_empty()=>{
                // No implicit shell, no elevation, no network, no writable roots.
                let argv=self.command.split_whitespace().collect::<Vec<_>>();
                let params=json!({"command":argv,"cwd":self.cwd,"sandboxPolicy":{"type":"readOnly"},"timeoutMs":15000});
                if self.rpc(Pending::Command,"command/exec",params) {
                    self.command_busy=true;self.output.clear();self.status="Running read-only command…".into();
                }
            }
            Message::Opacity(v)=>{self.settings.opacity=v;self.dirty=Some(Instant::now());}
            Message::Radius(v)=>{self.settings.radius=v;self.dirty=Some(Instant::now());}
            Message::Accent(v)=>{self.settings.accent=v;self.dirty=Some(Instant::now());}
            Message::LowPower(v)=>{self.settings.low_power=v;self.save();if v{self.photo_handle=None;}else if self.settings.photo {self.photo_dirty=true;self.photo_changed=Some(Instant::now());}}
            Message::Save=>self.save(),
            Message::Tick=>{
                if self.dirty.is_some_and(|t|t.elapsed()>Duration::from_millis(350)){self.save();}
                if self.photo_dirty && !self.photo_busy && self.photo_changed.is_some_and(|t|t.elapsed()>Duration::from_millis(300)){return self.render_photo();}
                for _ in 0..128 {
                    let event=match &self.session {Some(s)=>s.events.try_recv(),None=>break};
                    match event {
                        Ok(codex::Event::Frame(v))=>self.frame(v),
                        Ok(codex::Event::Closed(e))=>{self.disconnect();self.status=e;break;}
                        Err(mpsc::TryRecvError::Empty)=>break,
                        Err(mpsc::TryRecvError::Disconnected)=>{self.disconnect();self.status="Engine disconnected.".into();break;}
                    }
                }
                if self.pending.values().any(|(_,t)|t.elapsed()>Duration::from_secs(75)) {
                    self.disconnect();self.status="RPC timed out; reconnect to recover.".into();
                }
            }
            _=>{}
        }
        Task::none()
    }
    fn frame(&mut self,v:Value) {
        if let Some(method)=v["method"].as_str() {
            if let Some(id)=v.get("id") {self.server_request(method,id.clone(),&v["params"]); }
            else {self.notify(method,&v["params"]);}
            return;
        }
        let Some(id)=v["id"].as_u64() else{return};
        let Some((pending,_))=self.pending.remove(&id) else{return};
        if let Some(e)=v.get("error") {
            match pending {
                Pending::Init=>self.disconnect(),
                Pending::New|Pending::Resume|Pending::History|Pending::Turn=>{self.busy=false;self.turn=None;},
                Pending::Command=>self.command_busy=false,
                Pending::Limits=>self.limits="Not available for this account or engine.".into(),
                _=>{}
            }
            self.status=format!("Request failed: {}",field(e,"message"));return;
        }
        let r=&v["result"];
        match pending {
            Pending::Init=>{
                self.send_raw(json!({"method":"initialized"}));self.ready=true;self.status="Engine connected.".into();self.refresh();
                if self.cwd.is_some(){self.list();}else if !self.project.is_empty(){let _=self.update(Message::UseProject);}
            }
            Pending::Account=>{
                let a=&r["account"];
                self.account=if a.is_null() {"Signed out".into()} else {format!("{} · {}",field(a,"type"),field(a,"planType"))};
            }
            Pending::Login=>{
                let url=field(r,"authUrl");
                self.login_id=r["loginId"].as_str().map(str::to_owned);
                if codex::valid_login_url(url) {self.auth_url=Some(url.to_owned());self.status="Open the official sign-in page.".into();}
                else {self.status="No trusted browser URL returned.".into();}
            }
            Pending::CancelLogin=>{self.login_id=None;self.auth_url=None;}
            Pending::Logout=>{self.reset_chat();self.chats.clear();self.pending.retain(|_,(p,_)| *p!=Pending::List);self.auth_url=None;self.login_id=None;self.models.clear();self.model=None;self.effort=None;self.refresh();}
            Pending::Models=>{
                self.models=r["data"].as_array().map(|a|a.iter().filter_map(|m|{
                    let id=m["model"].as_str().or_else(||m["id"].as_str())?;
                    if m["hidden"].as_bool()==Some(true){return None;}
                    let efforts=m["supportedReasoningEfforts"].as_array().map(|a|a.iter().filter_map(|e|e["reasoningEffort"].as_str().map(str::to_owned)).collect()).unwrap_or_default();
                    Some(Model{id:id.into(),label:m["displayName"].as_str().unwrap_or(id).into(),efforts,default:field(m,"defaultReasoningEffort").into()})
                }).collect()).unwrap_or_default();
                let previous=self.model.as_ref().map(|m|m.id.clone()).or_else(||self.settings.model_id.clone());
                self.model=self.models.iter().find(|m|Some(&m.id)==previous.as_ref()).cloned()
                    .or_else(||self.models.iter().find(|m|r["data"].as_array().is_some_and(|a|a.iter().any(|v|v["model"].as_str()==Some(m.id.as_str()) && v["isDefault"].as_bool()==Some(true)))).cloned());
                self.effort=self.model.as_ref().and_then(|m|self.settings.effort.clone().filter(|e|m.efforts.contains(e)).or_else(||Some(m.default.clone()).filter(|s|!s.is_empty())));
            }
            Pending::Limits=>self.show_limits(&r["rateLimits"]),
            Pending::List=>{
                self.chats=r["data"].as_array().map(|a|a.iter().filter_map(|t|{
                    let id=t["id"].as_str()?;
                    let name=t["name"].as_str().filter(|s|!s.is_empty()).or_else(||t["preview"].as_str().filter(|s|!s.is_empty())).unwrap_or(id);
                    Some(Chat{id:id.into(),label:name.chars().take(45).collect()})
                }).collect()).unwrap_or_default();
            }
            Pending::New|Pending::Resume=>{
                self.thread=r["thread"]["id"].as_str().map(str::to_owned);self.busy=false;
                self.transcript=history(&r["thread"]);
                self.status=if self.thread.is_some() {"Chat ready.".into()} else {"No thread ID returned.".into()};
                if pending==Pending::Resume && self.transcript.is_empty() {
                    if let Some(id)=self.thread.clone(){self.busy=self.rpc(Pending::History,"thread/turns/list",json!({"threadId":id,"limit":50,"sortDirection":"desc","itemsView":"full"}));}
                }
                self.list();
            }
            Pending::History=>{
                self.busy=false;
                if let Some(turns)=r["data"].as_array(){ for turn in turns.iter().rev(){if let Some(items)=turn["items"].as_array(){for item in items {append(&mut self.transcript,&item_text(item),MAX_TEXT);}}}}
            }
            Pending::Turn=>{if self.busy {self.turn=r["turn"]["id"].as_str().map(str::to_owned);}}
            Pending::Stop=>self.status="Interrupt requested.".into(),
            Pending::Command=>{
                self.command_busy=false;
                self.output.clear();append(&mut self.output,&format!("Exit: {}\n\n",r["exitCode"]),MAX_LOG);
                append(&mut self.output,field(r,"stdout"),MAX_LOG);append(&mut self.output,field(r,"stderr"),MAX_LOG);
                self.status="Command finished.".into();
            }
        }
    }
    fn show_limits(&mut self,r:&Value) {
        let mut parts=vec![];
        for k in ["primary","secondary"] {
            if let Some(p)=r[k]["usedPercent"].as_f64() {
                parts.push(format!("{}: {:.0}% remaining",k,(100.0-p).clamp(0.0,100.0)));
            }
        }
        self.limits=if parts.is_empty() {"No quota data returned".into()} else {parts.join(" · ")};
    }
    fn server_request(&mut self,method:&str,id:Value,p:&Value) {
        match method {
            "item/commandExecution/requestApproval"|"item/fileChange/requestApproval"=>{
                let same=p["threadId"].as_str()==self.thread.as_deref() && self.thread.is_some() && p["turnId"].as_str()==self.turn.as_deref() && self.turn.is_some();
                let command=field(p,"command");
                let proposed=self.proposed.get(field(p,"itemId")).map(String::as_str).unwrap_or("");
                let preview=if method.contains("commandExecution") {command} else {proposed};
                // Refuse network requests, filesystem grants, unknown commands and other threads.
                // Sandbox escalation is never approved automatically or from a truncated preview.
                let allow=same && self.workspace_write && !preview.is_empty() && preview.len()<=12_000
                    && p["networkApprovalContext"].is_null() && p["grantRoot"].is_null()
                    && p["proposedExecpolicyAmendment"].is_null() && p["proposedNetworkPolicyAmendments"].is_null()
                    && method.contains("fileChange");
                if !allow || self.approvals.len()>=8 {self.send_raw(codex::decision(id,false));return;}
                self.approvals.push_back(Approval{id,description:format!("{}\n{}\n{}",method,field(p,"reason"),preview),allow});
            }
            _=>{self.send_raw(codex::deny_unknown(id));}
        }
    }
    fn notify(&mut self,method:&str,p:&Value) {
        match method {
            "account/login/completed"=>{
                self.auth_url=None;self.login_id=None;
                self.status=if p["success"].as_bool()==Some(true) {"Signed in.".into()} else {"Sign-in did not complete.".into()};
                self.refresh();return;
            }
            "account/updated"=>{self.refresh();return;}
            "account/rateLimits/updated"=>{self.show_limits(&p["rateLimits"]);return;}
            "serverRequest/resolved"=>{
                self.approvals.retain(|a|a.id!=p["requestId"]);return;
            }
            _=>{}
        }
        if self.thread.is_none() || p["threadId"].as_str()!=self.thread.as_deref(){return;}
        match method {
            "turn/started"=>{self.turn=p["turn"]["id"].as_str().map(str::to_owned);self.busy=true;}
            "item/agentMessage/delta"=>{append(&mut self.transcript,field(p,"delta"),MAX_TEXT);self.streamed=true;}
            "item/commandExecution/outputDelta"=>append(&mut self.output,field(p,"delta"),MAX_LOG),
            "turn/diff/updated"=>{self.diff.clear();append(&mut self.diff,field(p,"diff"),MAX_LOG);}
            "item/started"=>{
                let item=&p["item"];
                if field(item,"type")=="agentMessage" { self.streamed=false; }
                if field(item,"type")=="fileChange" {
                    let changes=item["changes"].to_string();
                    if changes.len()<=12_000 && self.proposed.len()<64 {self.proposed.insert(field(item,"id").into(),changes);}
                }
                if field(item,"type")=="commandExecution" {
                    append(&mut self.output,&format!("\n$ {}\n",field(item,"command")),MAX_LOG);
                }
            }
            "item/completed"=>{
                let item=&p["item"];
                match field(item,"type") {
                    "agentMessage" if !self.streamed=>append(&mut self.transcript,field(item,"text"),MAX_TEXT),
                    "agentMessage"=>append(&mut self.transcript,"\n",MAX_TEXT),
                    "fileChange"=>{
                        self.proposed.remove(field(item,"id"));
                        if self.diff.is_empty(){append(&mut self.diff,&item["changes"].to_string(),MAX_LOG);}
                    }
                    _=>{}
                }
            }
            "turn/completed"=>{
                self.turn=None;self.busy=false;self.approvals.clear();self.proposed.clear();
                self.status=format!("Turn: {}",field(&p["turn"],"status"));
                if let Some(e)=p["turn"]["error"]["message"].as_str(){self.status=format!("{} — {e}",self.status);}
                self.list();
            }
            _=>{}
        }
    }
    fn panel<'a>(&self,content:impl Into<Element<'a,Message>>,width:Length)->iced::widget::Container<'a,Message> {
        let radius=self.settings.radius;
        let dark=self.settings.background=="Graphite";
        let alpha=if self.settings.low_power {1.0}else{self.settings.opacity};
        container(content).padding(18).width(width).style(move |_|container::Style{
            background:Some(if dark {Color::from_rgba(0.14,0.15,0.18,alpha)}else{Color::from_rgba(1.0,1.0,1.0,alpha)}.into()),
            border:iced::Border{radius:radius.into(),width:1.0,color:if dark{Color::from_rgb8(61,65,72)}else{Color::from_rgb8(226,229,235)}},
            ..Default::default()
        })
    }
    fn nav<'a>(&self,label:&'a str,tab:Tab)->iced::widget::Button<'a,Message>{
        button(text(label).size(14)).padding([10,16]).style(if self.tab==tab{button::primary}else{button::secondary}).on_press(Message::Tab(tab))
    }
    fn section_button<'a>(&self,label:&'a str,section:Section)->iced::widget::Button<'a,Message>{
        button(text(label).size(14)).padding([9,14]).style(if self.section==section{button::primary}else{button::secondary}).on_press(Message::Section(section))
    }
    fn account_view(&self)->Element<'_,Message>{
        let mut engine=text_input("Codex executable",&self.settings.binary).padding(11);
        if self.session.is_none(){engine=engine.on_input(Message::Binary);}
        let connect=if self.session.is_some(){button("Disconnect").style(button::secondary).on_press(Message::Disconnect)}else{button("Connect").on_press(Message::Connect)};
        let mut content=column![text("Account").size(26),text(&self.account).size(18),text(&self.limits).size(14),
            text("Your session is stored by the official Codex engine. CodeSpace does not store passwords or tokens.").size(13),
            text("Engine").size(17),row![engine,connect].spacing(8),
            checkbox("Connect automatically on launch",self.settings.auto_connect).on_toggle(Message::AutoConnect)].spacing(16);
        if self.ready {
            let mut login=button("Sign in");let mut logout=button("Sign out").style(button::secondary);let mut refresh=button("Refresh").style(button::secondary);
            if !self.busy&&!self.command_busy{login=login.on_press(Message::Login);logout=logout.on_press(Message::Logout);refresh=refresh.on_press(Message::Refresh);}
            content=content.push(row![login,logout,refresh].spacing(8));
        }
        if self.auth_url.is_some(){content=content.push(row![button("Continue in browser").on_press(Message::OpenLogin),button("Cancel").style(button::secondary).on_press(Message::CancelLogin)].spacing(8));}
        content.into()
    }
    fn settings_view(&self)->Element<'_,Message>{
        let options=row![self.section_button("Appearance",Section::Appearance),self.section_button("Account",Section::Account),self.section_button("Workspace",Section::Workspace),self.section_button("Updates",Section::Updates)].spacing(8);
        let body:Element<'_,Message>=match self.section{
            Section::Account=>self.account_view(),
            Section::Appearance=>{
                let mut choose=button("Browse…").style(button::secondary);if !self.picker_busy&&!self.photo_busy{choose=choose.on_press(Message::Pick(false));}
                let mut import=button("Apply photo");if !self.photo_busy&&!self.photo_path.trim().is_empty(){import=import.on_press(Message::ImportPhoto);}
                let mut remove=button("Remove photo").style(button::secondary);if !self.photo_busy{remove=remove.on_press(Message::RemovePhoto);}
                column![text("Appearance").size(26),text("Theme").size(17),
                    row![column![text("Accent").size(13),pick_list(["Red","Blue","Purple","Green","Orange","Silver"].map(str::to_owned).to_vec(),Some(self.settings.accent.clone()),Message::Accent).width(Length::Fill)].spacing(6).width(Length::Fill),
                        column![text("Base background").size(13),pick_list(["White","Mist","Ivory","Graphite"].map(str::to_owned).to_vec(),Some(self.settings.background.clone()),Message::Background).width(Length::Fill)].spacing(6).width(Length::Fill)].spacing(14),
                    text(format!("Panel opacity · {:.0}%",self.settings.opacity*100.0)),slider(0.65..=1.0,self.settings.opacity,Message::Opacity).step(0.01),
                    text(format!("Corner radius · {:.0} px",self.settings.radius)),slider(0.0..=24.0,self.settings.radius,Message::Radius).step(1.0),
                    text("Wallpaper").size(17),text(if self.settings.photo{"A local wallpaper is saved."}else{"PNG, JPEG or WebP · up to 32 MB"}).size(13),
                    row![text_input("Image path",&self.photo_path).on_input(Message::PhotoPath).padding(10).width(Length::Fill),choose].spacing(8),
                    row![import,remove].spacing(8),
                    text(format!("Photo blur · {:.0} px",self.settings.blur)),slider(0.0..=30.0,self.settings.blur,Message::Blur).step(1.0),
                    text(format!("Photo dimming · {:.0}%",self.settings.dim*100.0)),slider(0.0..=0.8,self.settings.dim,Message::Dim).step(0.01),
                    checkbox("Low-power mode (no photo or translucent panels)",self.settings.low_power).on_toggle(Message::LowPower),
                    row![button("Save").on_press(Message::Save),button("Reset appearance").style(button::secondary).on_press(Message::ResetAppearance)].spacing(8)
                ].spacing(12).into()
            }
            Section::Workspace=>column![text("Workspace").size(26),text("Project folder").size(16),
                text(self.cwd.as_deref().unwrap_or("No project selected")).size(14),
                row![button("Choose folder").on_press(Message::Pick(true)),button("Open folder").style(button::secondary).on_press(Message::OpenFolder)].spacing(8),
                checkbox("Allow changes inside selected project (network off)",self.workspace_write).on_toggle(Message::Write),
                text("Read-only by default. Workspace write access must be enabled for each session. Unsupported escalation requests are declined.").size(13)].spacing(14).into(),
            Section::Updates=>{
                let mut check=button("Check for updates");if !self.update_busy{check=check.on_press(Message::CheckUpdates);}
                column![text("Updates").size(26),text(concat!("CodeSpace ",env!("CARGO_PKG_VERSION"))).size(19),text("Preview channel").size(13),
                    text(&self.update_status).size(15),row![check,button("Open releases").style(button::secondary).on_press(Message::OpenReleases)].spacing(8),
                    text("Update discovery is ready. Automatic download, signature verification and replacement are not enabled yet.").size(13)].spacing(16).into()
            }
        };
        column![options,self.panel(scrollable(body).height(Length::Fill),Length::Fill).height(Length::Fill)].spacing(12).height(Length::Fill).into()
    }
    fn view(&self)->Element<'_,Message> {
        let mut choose=button("…").style(button::secondary).padding(10);
        if !self.picker_busy&&!self.busy&&!self.command_busy{choose=choose.on_press(Message::Pick(true));}
        let mut use_project=button("Open project").width(Length::Fill).style(button::secondary);
        if self.ready&&!self.busy&&!self.command_busy{use_project=use_project.on_press(Message::UseProject);}
        let mut new_chat=button("+  New chat").padding(12).width(Length::Fill);if self.project_ready(){new_chat=new_chat.on_press(Message::NewChat);}
        let mut sidebar=column![text("CodeSpace").size(28).color(appearance::accent(&self.settings.accent)),
            text("WORKSPACE").size(11),new_chat,
            row![text_input("Project folder",&self.project).padding(10).on_input(Message::Project).width(Length::Fill),choose].spacing(5),use_project].spacing(10);
        if !self.settings.recent.is_empty(){sidebar=sidebar.push(pick_list(self.settings.recent.clone(),None::<String>,Message::Recent).placeholder("Recent projects").width(Length::Fill));}
        sidebar=sidebar.push(text("CONVERSATIONS").size(11)).push(text_input("Search chats",&self.search).padding(10).on_input(Message::Search));
        let mut chats=column![].spacing(4);
        let search=self.search.to_lowercase();
        for c in &self.chats {
            if !search.is_empty()&&!c.label.to_lowercase().contains(&search){continue;}
            let active=self.thread.as_deref()==Some(c.id.as_str());
            let mut b=button(text(&c.label).size(13)).padding(10).width(Length::Fill).style(if active{button::primary}else{button::text});
            if self.project_ready(){b=b.on_press(Message::SelectChat(c.clone()));}chats=chats.push(b);
        }
        sidebar=sidebar.push(scrollable(chats).height(Length::Fill))
            .push(button(text(&self.account).size(13)).style(button::secondary).padding(10).width(Length::Fill).on_press(Message::Section(Section::Account)))
            .push(button("Account & settings").style(button::secondary).width(Length::Fill).on_press(Message::Tab(Tab::Settings)))
            .push(text(concat!("v",env!("CARGO_PKG_VERSION"),"  ·  Preview")).size(11));
        let sidebar=self.panel(sidebar,Length::Fixed(265.0)).height(Length::Fill);
        let tabs=row![self.nav("Chat",Tab::Chat),self.nav("Changes",Tab::Changes),self.nav("Console",Tab::Terminal),self.nav("Settings",Tab::Settings)].spacing(8);
        let mut center=column![self.panel(tabs,Length::Fill),text(&self.status).size(13)].spacing(12).width(Length::Fill).height(Length::Fill);
        if let Some(a)=self.approvals.front(){
            let mut yes=button("Approve once");if a.allow{yes=yes.on_press(Message::Approve(a.id.clone(),true));}
            center=center.push(self.panel(column![text("Review requested file change").size(17),scrollable(text(&a.description).size(12)).height(Length::Fixed(150.0)),row![yes,button("Decline").style(button::secondary).on_press(Message::Approve(a.id.clone(),false))].spacing(8)].spacing(8),Length::Fill));
        }
        match self.tab{
            Tab::Chat=>{
                if self.transcript.is_empty(){
                    let mut start=column![text("What shall we build?").size(34),text("Select a project and create a conversation.").size(15)].spacing(13);
                    if !self.ready{start=start.push(button("Connect to Codex").on_press(Message::Connect));}
                    center=center.push(self.panel(container(start).center_x(Length::Fill).center_y(Length::Fill),Length::Fill).height(Length::Fill));
                }else{
                    center=center.push(self.panel(column![row![text("Conversation").size(19),iced::widget::Space::with_width(Length::Fill),button("Copy").style(button::secondary).on_press(Message::CopyChat)].spacing(8),scrollable(text(&self.transcript).size(15)).height(Length::Fill)].spacing(12),Length::Fill).height(Length::Fill));
                }
                let efforts=self.model.as_ref().map(|m|m.efforts.clone()).unwrap_or_default();
                let model=pick_list(self.models.clone(),self.model.clone(),Message::Model).placeholder("Default model").width(Length::Fill);
                let effort=pick_list(efforts,self.effort.clone(),Message::Effort).placeholder("Default effort").width(Length::Fill);
                let mut send=button("Send").padding(13);if self.project_ready()&&self.thread.is_some()&&!self.prompt.trim().is_empty(){send=send.on_press(Message::Send);}
                let mut stop=button("Stop").style(button::secondary).padding(13);if self.turn.is_some(){stop=stop.on_press(Message::Stop);}
                center=center.push(self.panel(column![
                    row![model,effort].spacing(8),
                    row![text_input("Describe your task…",&self.prompt).on_input(Message::Prompt).on_submit(Message::Send).padding(13).width(Length::Fill),send,stop].spacing(8),
                    checkbox("Allow workspace changes (network off)",self.workspace_write).on_toggle(Message::Write)
                ].spacing(10),Length::Fill));
            }
            Tab::Changes=>{
                let body=if self.diff.is_empty(){"No changes reported for this turn."}else{&self.diff};
                center=center.push(self.panel(column![text("File changes").size(24),scrollable(text(body).font(iced::Font::MONOSPACE).size(13)).height(Length::Fill)].spacing(12),Length::Fill).height(Length::Fill));
            }
            Tab::Terminal=>{
                let body=if self.output.is_empty(){"Command output appears here."}else{&self.output};
                let mut run=button("Run");if self.project_ready()&&!self.command.trim().is_empty(){run=run.on_press(Message::RunCommand);}
                center=center.push(self.panel(column![text("Command console").size(24),text("Read-only sandbox · no interactive shell · 15 s timeout").size(13),scrollable(text(body).font(iced::Font::MONOSPACE).size(13)).height(Length::Fill),row![text_input("Command and arguments",&self.command).on_input(Message::Command).on_submit(Message::RunCommand).padding(10).width(Length::Fill),run].spacing(8)].spacing(12),Length::Fill).height(Length::Fill));
            }
            Tab::Settings=>center=center.push(self.settings_view()),
        }
        let foreground=container(row![sidebar,center].spacing(14)).padding(14).width(Length::Fill).height(Length::Fill);
        if let Some(handle)=self.photo_handle.as_ref().filter(|_|self.settings.photo&&!self.settings.low_power){
            stack![image(handle.clone()).width(Length::Fill).height(Length::Fill).content_fit(iced::ContentFit::Cover),foreground].width(Length::Fill).height(Length::Fill).into()
        }else{foreground.into()}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn text_limit_preserves_utf8(){let mut s=String::new();append(&mut s,"абвгд",5);assert!(s.len()<=5);assert!(s.ends_with('д'));}
    #[test] fn default_is_read_only(){let s=Space::default();assert_eq!(s.sandbox()["type"],"readOnly");}
    #[test] fn history_formats_messages(){let t=json!({"turns":[{"items":[{"type":"userMessage","content":[{"type":"text","text":"Hello"}]},{"type":"agentMessage","text":"World"}]}]});let h=history(&t);assert!(h.contains("Hello")&&h.contains("World"));}
}
