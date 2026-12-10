mod codex;
mod settings;
mod storage;
mod profiles;
mod gpt;
mod library;
mod appearance;
mod updates;

use iced::{widget::{button, checkbox, column, container, pick_list, row, scrollable, slider, text, text_input, image, stack}, Color, Element, Length, Subscription, Task, Theme};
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
impl Drop for Space {fn drop(&mut self){if let Some(c)=&self.gpt_cancel{c.store(true,std::sync::atomic::Ordering::Release);}if self.dirty.is_some(){let _=self.settings.save();}}}
static RESTART:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
fn main() -> iced::Result {
    if std::env::args_os().nth(1).as_deref()==Some(std::ffi::OsStr::new("--version")){
        println!("CodeSpace {}",env!("CARGO_PKG_VERSION"));return Ok(());
    }
    let result=iced::application("CodeSpace", Space::update, Space::view)
        .theme(|s: &Space| s.ui_theme.clone())
        .subscription(Space::subscription)
        .scale_factor(|s:&Space|f64::from(s.settings.ui_scale))
        .window(iced::window::Settings{size:iced::Size::new(1220.0,800.0),min_size:Some(iced::Size::new(420.0,340.0)),..Default::default()})
        .style(|s: &Space, _| iced::application::Appearance {
            background_color: appearance::base(&s.settings.background),
            text_color: if appearance::dark(&s.settings.background) {Color::WHITE}else{Color::from_rgb8(29,33,41)},
        })
        .run_with(|| (Space::default(), Task::done(Message::Startup)));
    if result.is_ok()&&RESTART.load(std::sync::atomic::Ordering::Acquire){std::process::exit(75);}
    result
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Model { id: String, label: String, efforts: Vec<String>, default: String }
impl std::fmt::Display for Model {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.write_str(&self.label) }
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Chat { id:String, label:String, cwd:Option<String> }
impl std::fmt::Display for Chat {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.write_str(&self.label) }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab { Chat, Changes, Terminal, Settings }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section { Account, Usage, Models, General, Appearance, Workspace, Performance, Archive, Data, Plugins, Mcp, Updates, About }
impl std::fmt::Display for Section {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str(match self{Self::Account=>"Account & login",Self::Usage=>"Usage",Self::Models=>"Models & reasoning",Self::General=>"General",Self::Appearance=>"Appearance",Self::Workspace=>"Workspace",Self::Performance=>"Performance",Self::Archive=>"Archived chats",Self::Data=>"Local data & privacy",Self::Plugins=>"Installed plugins",Self::Mcp=>"MCP servers",Self::Updates=>"Updates",Self::About=>"About & diagnostics"})}
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending { Init, Account, Login, CancelLogin, Logout, Models, Limits, List, New, Resume, History, Turn, Stop, Command, Archived, ArchiveChat, RestoreChat, RenameChat, Plugins, Mcp }
struct Approval { id:Value, description:String, allow:bool }
struct Space {
    account_verified:bool, discovering_accounts:bool, adding_account:bool,
    auth_check_at:Instant,login_started:Option<Instant>,device_code:Option<String>,auth_notice:String,
    gpt_slots:[gpt::Slot;3],gpt_busy:bool,gpt_cancel:Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,gpt_refresh_at:Instant,
    settings:Settings, project:String, cwd:Option<String>, session:Option<codex::Session>,
    next:u64, pending:HashMap<u64,(Pending,Instant)>, ready:bool, status:String,
    account:String, auth_url:Option<String>, login_id:Option<String>, limits:String,
    models:Vec<Model>, model:Option<Model>, effort:Option<String>,
    chats:Vec<Chat>, chat_cursor:Option<String>, chat_append:bool, thread:Option<String>, turn:Option<String>, busy:bool,
    approvals:VecDeque<Approval>, proposed:HashMap<String,String>,
    prompt:String, transcript:String, output:String, diff:String, streamed:bool,
    workspace_write:bool, tab:Tab, command:String, command_busy:bool, dirty:Option<Instant>,
    email:String, workspace_name:String, quota_windows:Vec<(String,f32,String)>, archived:Vec<Chat>, archive_cursor:Option<String>, archive_append:bool, archive_loaded:bool, rename_draft:String, plugins:Vec<String>, mcp_servers:Vec<String>, integration_status:String,
    accent_draft:String, base_draft:String,
    ui_theme:Theme, color_target:bool, picker_hsv:[f32;3], window_width:f32, compact_drawer:bool, transcript_limit:usize,
    section:Section, search:String, photo_path:String, photo_handle:Option<image::Handle>, photo_busy:bool, photo_dirty:bool, photo_changed:Option<Instant>, picker_busy:bool, update_busy:bool, update_status:String,
    available_update:Option<updates::Release>, update_installed:bool, update_installing:bool, model_refresh_at:Instant, model_pages:Vec<Model>, model_default:Option<String>, model_cursor:Option<String>, model_page_count:usize,
}
impl Default for Space {
    fn default()->Self {
        let settings=Settings::load();
        let project=if settings.restore_project{settings.recent.first().cloned().unwrap_or_default()}else{String::new()};
        let accent_draft=appearance::hex_string(appearance::accent(&settings.accent));
        let base_draft=appearance::hex_string(appearance::base(&settings.background));
        let ui_theme=appearance::theme(&settings);
        let picker_hsv=appearance::hsv(appearance::accent(&settings.accent));
        let history_chunk=settings.history_chunk;
        Self {account_verified:false,discovering_accounts:false,adding_account:false,auth_check_at:Instant::now(),login_started:None,device_code:None,auth_notice:String::new(),gpt_slots:std::array::from_fn(|_|gpt::Slot::default()),gpt_busy:false,gpt_cancel:None,gpt_refresh_at:Instant::now(),settings, project, cwd:None, session:None, next:1, pending:HashMap::new(), ready:false,
            status:"Start the local Codex engine.".into(), account:"Not connected".into(), auth_url:None, login_id:None, limits:"Unavailable".into(),
            models:vec![],model:None,effort:None,chats:vec![],chat_cursor:None,chat_append:false,thread:None,turn:None,busy:false,
            approvals:VecDeque::new(),proposed:HashMap::new(),prompt:String::new(),transcript:String::new(),output:String::new(),diff:String::new(),streamed:false,
            workspace_write:false,tab:Tab::Chat,command:String::new(),command_busy:false,dirty:None,
            email:String::new(),workspace_name:String::new(),quota_windows:vec![],archived:vec![],archive_cursor:None,archive_append:false,archive_loaded:false,rename_draft:String::new(),plugins:vec![],mcp_servers:vec![],integration_status:"Not loaded".into(),
            accent_draft,base_draft,ui_theme,color_target:false,picker_hsv,window_width:1220.0,compact_drawer:false,transcript_limit:history_chunk,section:Section::Appearance,search:String::new(),photo_path:String::new(),photo_handle:None,photo_busy:false,photo_dirty:false,photo_changed:None,picker_busy:false,update_busy:false,update_status:"Checking is enabled by default.".into(),available_update:None,update_installed:false,update_installing:false,model_refresh_at:Instant::now(),model_pages:vec![],model_default:None,model_cursor:None,model_page_count:0 }
    }
}
#[derive(Debug, Clone)]
enum Message {
    Binary(String), Project(String), Connect, Disconnect, Tick, Refresh, Login, DeviceLogin, CheckLogin, OpenLogin, CancelLogin, Logout,
    UseProject, Recent(String), NewChat, SelectChat(Chat), Model(Model), Effort(String), Write(bool),
    Prompt(String), Send, Stop, Approve(Value,bool), Tab(Tab), Command(String), RunCommand,
    Opacity(f32), Radius(f32), Accent(String), LowPower(bool), Save,
    ButtonRadius(f32), InputRadius(f32), SidebarWidth(f32), UiScale(f32), ChatSize(f32), Spacing(f32), Borders(bool), SidebarVisible(bool), PhotoFit(String), FontFamily(String), ShowStatus(bool), AccentDraft(String), BaseDraft(String), ApplyAccent, ApplyBase,
    RestoreProject(bool), ShowEmail(bool), HistoryChunk(String), IdlePoll(String), LoadArchive(bool), ArchiveCurrent, RestoreChat(String), RenameDraft(String), RenameCurrent, RefreshPlugins, RefreshMcp, OpenConfig, ClearRecent, CopyDiagnostics,
    PanelColor(String), ButtonPadding(f32), BorderWidth(f32), PhotoSaturation(f32), RememberProjects(bool), ShowCopy(bool), ShowModelPicker(bool), ShowConsole(bool), Preset(String),
    RefreshChats, MoreChats, OpenCloudCodex, GptSearch(String), GptOpen(String), GptCopyImported, GptImportPath(String), GptImportConfirm(bool), GptChooseImport, GptImportChosen(usize,Result<Option<String>,String>), GptImport, GptImported(usize,Result<(Vec<library::Chat>,String),String>), GptLibraryLoaded(usize,Result<Vec<library::Chat>,String>), GptDeleteLocal, GptExportHelp,
    GptLogin(usize), GptSignedIn(usize,Result<gpt::Session,String>), GptCancel, GptSelect(usize), GptRefresh, GptModels(usize,Result<Vec<gpt::Model>,String>), GptModel(gpt::Model), GptPrompt(String), GptSend, GptAnswer(usize,String,Result<String,String>), GptNew, GptSignOut, GptSignedOut(usize,Result<(),String>), GptForget, GptUsage,
    SelectProfile(usize), AddAccount, DiscoverAccounts, AccountsDiscovered(Vec<(usize,Result<Option<profiles::Identity>,String>)>), SwitchMode(bool), OpenChatGPT,
    Resize(f32), ToggleSidebar, ColorTarget(bool), ColorChannel(usize,f32), MoreHistory,
    Startup, Section(Section), Search(String), Background(String), PhotoPath(String), Pick(bool), Picked(bool,Result<Option<String>,String>), ImportPhoto, Imported(Result<(),String>), PhotoRendered(Result<image::Handle,String>), Blur(f32), Dim(f32), RemovePhoto, AutoConnect(bool), ResetAppearance, CopyChat, OpenFolder, CheckUpdates, UpdateResult(Result<Option<updates::Release>,String>), InstallUpdate, InstalledUpdate(Result<String,String>), RestartUpdated, AutoCheckUpdates(bool), AutoInstallUpdates(bool), PreviewUpdates(bool), AutoRefreshModels(bool), ModelRefresh, UpdateTimer, OpenReleases,
}
impl Space {
    fn subscription(&self)->Subscription<Message> {
        let tick=if self.session.is_some() || self.dirty.is_some() || self.photo_dirty {
            iced::time::every(Duration::from_millis(if self.busy||self.command_busy {60} else if self.login_started.is_some(){200} else if self.dirty.is_some()||self.photo_dirty||!self.pending.is_empty(){200}else{self.settings.idle_poll_ms})).map(|_|Message::Tick)
        } else { Subscription::none() };
        Subscription::batch([tick,iced::window::resize_events().map(|(_,size)|Message::Resize(size.width)),iced::time::every(Duration::from_secs(60)).map(|_|Message::ModelRefresh),if self.settings.auto_check_updates&&!self.update_installed{iced::time::every(Duration::from_secs(3600)).map(|_|Message::UpdateTimer)}else{Subscription::none()}])
    }
    fn compact(&self)->bool { self.window_width / self.settings.ui_scale < 880.0 }
    fn sync_color(&mut self){
        self.accent_draft=appearance::hex_string(appearance::accent(&self.settings.accent));
        self.base_draft=appearance::hex_string(appearance::base(&self.settings.background));
        self.picker_hsv=appearance::hsv(if self.color_target{appearance::base(&self.settings.background)}else{appearance::accent(&self.settings.accent)});
        self.ui_theme=appearance::theme(&self.settings);
        self.dirty=Some(Instant::now());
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
    fn refresh_models(&mut self){
        if !self.ready||!self.account_verified||self.pending.values().any(|(p,_)|*p==Pending::Models){return;}
        self.model_pages.clear();self.model_default=None;self.model_cursor=None;self.model_page_count=0;
        self.model_refresh_at=Instant::now();
        self.rpc(Pending::Models,"model/list",json!({"limit":100,"includeHidden":false}));
    }
    fn read_account(&mut self,proactive:bool){
        if !self.ready||self.pending.values().any(|(p,_)|*p==Pending::Account){return;}
        self.auth_check_at=Instant::now();
        self.rpc(Pending::Account,"account/read",json!({"refreshToken":proactive}));
    }
    fn refresh(&mut self){self.read_account(false);}
    fn finish_login(&mut self){
        self.auth_url=None;self.login_id=None;self.login_started=None;self.device_code=None;
        self.pending.retain(|_,(p,_)|!matches!(p,Pending::Login|Pending::CancelLogin));
    }
    fn begin_login(&mut self,device:bool){
        if !self.ready||self.account_verified||self.discovering_accounts||self.busy||self.command_busy||self.login_started.is_some()||self.pending.values().any(|(p,_)|*p==Pending::Login){return;}
        if self.rpc(Pending::Login,"account/login/start",json!({"type":if device{"chatgptDeviceCode"}else{"chatgpt"}})){
            self.login_started=Some(Instant::now());self.device_code=None;
            self.auth_notice="Starting official sign-in…".into();self.status=self.auth_notice.clone();
        }
    }
    fn restore_project_selection(&mut self){
        if self.cwd.is_none()&&self.project.is_empty()&&self.settings.restore_project{self.project=self.settings.recent.first().cloned().unwrap_or_default();}
    }
    fn list(&mut self) {
        if !self.account_verified||self.pending.values().any(|(p,_)|*p==Pending::List){return;}
        self.chat_append=false;
        self.rpc(Pending::List,"thread/list",json!({"limit":100,"currentAccountOnly":true,"sortKey":"updated_at","sortDirection":"desc"}));
    }
    fn can_open_chat(&self)->bool{self.ready&&self.account_verified&&!self.settings.web_mode&&!self.busy&&!self.command_busy&&!self.chat_mutation_pending()&&!self.update_installing&&self.prompt.trim().is_empty()}
    fn save_gpt_library(&mut self,i:usize){
        let slot=&mut self.gpt_slots[i];
        if !slot.library_ok{slot.status="Local library unavailable; not overwriting saved data.".into();return;}
        if let Some(session)=&slot.session{if let Err(e)=library::save(&session.registration,&slot.library){slot.status=format!("Chat not saved to disk: {e}");}}
    }
    fn reset_chat(&mut self) {
        self.thread=None;self.turn=None;self.transcript_limit=self.settings.history_chunk;self.rename_draft.clear();self.transcript.clear();self.output.clear();self.diff.clear();
        self.approvals.clear();self.proposed.clear();self.streamed=false;self.busy=false;
    }
    fn clear_account_context(&mut self){self.reset_chat();self.chats.clear();self.chat_cursor=None;self.chat_append=false;self.archived.clear();self.archive_cursor=None;self.archive_loaded=false;self.archive_append=false;self.plugins.clear();self.mcp_servers.clear();self.integration_status="Not loaded".into();self.quota_windows.clear();self.limits="Unavailable".into();self.models.clear();self.model_pages.clear();self.model_default=None;self.model_cursor=None;self.model_page_count=0;self.model=None;self.effort=None;self.workspace_write=false;self.prompt.clear();self.command.clear();self.search.clear();self.cwd=None;self.project.clear();self.pending.retain(|_,(p,_)|!matches!(p,Pending::List|Pending::Archived|Pending::Plugins|Pending::Mcp|Pending::Models|Pending::Limits));}
    fn disconnect(&mut self) {
        self.account_verified=false;self.clear_account_context();self.session=None;self.ready=false;self.pending.clear();self.finish_login();self.auth_notice.clear();
        self.busy=false;self.command_busy=false;self.turn=None;self.thread=None;self.approvals.clear();
        self.adding_account=false;self.account="Disconnected".into();self.email.clear();self.workspace_name.clear();self.quota_windows.clear();self.archived.clear();self.archive_cursor=None;self.archive_loaded=false;self.plugins.clear();self.mcp_servers.clear();self.integration_status="Not loaded".into();self.limits="Unavailable".into();self.models.clear();self.model=None;self.effort=None;
    }
    fn sandbox(&self)->Value {
        if self.workspace_write {
            json!({"type":"workspaceWrite","writableRoots":[self.cwd.clone().unwrap_or_default()],"networkAccess":false})
        } else {json!({"type":"readOnly"})}
    }
    fn chat_mutation_pending(&self)->bool{self.pending.values().any(|(p,_)|matches!(p,Pending::ArchiveChat|Pending::RestoreChat|Pending::RenameChat|Pending::Logout))}
    fn switch_allowed(&self)->bool{!self.gpt_busy&&!self.discovering_accounts&&!self.busy&&!self.command_busy&&!self.update_installing&&!self.picker_busy&&self.login_started.is_none()&&!self.pending.values().any(|(p,_)|matches!(p,Pending::Login|Pending::CancelLogin|Pending::Logout|Pending::ArchiveChat|Pending::RestoreChat|Pending::RenameChat))}
    fn can_install(&self)->bool{self.switch_allowed()&&self.gpt_slots.iter().all(|slot|slot.draft.trim().is_empty())&&!self.photo_busy&&!self.update_busy&&!self.update_installed&&self.prompt.trim().is_empty()&&self.auth_url.is_none()&&self.approvals.is_empty()}
    fn project_ready(&self)->bool { self.ready && self.account_verified && !self.settings.web_mode && !self.update_installing && self.cwd.is_some() && !self.busy && !self.command_busy && !self.chat_mutation_pending() }
    fn save(&mut self) {
        self.dirty=None;
        if let Err(e)=self.settings.save() {self.status=format!("Settings save failed: {e}");}
    }
    fn render_photo(&mut self)->Task<Message>{
        self.photo_dirty=false;self.photo_changed=None;
        if self.photo_busy || !self.settings.photo || self.settings.low_power {return Task::none();}
        self.photo_busy=true;let blur=self.settings.blur;let dim=self.settings.dim;let saturation=self.settings.photo_saturation;
        Task::perform(async move {tokio::task::spawn_blocking(move||appearance::render(blur,dim,saturation)).await.map_err(|e|e.to_string()).and_then(|r|r)},Message::PhotoRendered)
    }
    fn update(&mut self,message:Message)->Task<Message> {
        match message {
            Message::PanelColor(v)=>{self.settings.panel_color=v;self.dirty=Some(Instant::now());}
            Message::ButtonPadding(v)=>{self.settings.button_padding=v;self.dirty=Some(Instant::now());}
            Message::BorderWidth(v)=>{self.settings.border_width=v;self.dirty=Some(Instant::now());}
            Message::PhotoSaturation(v)=>{self.settings.photo_saturation=v;self.dirty=Some(Instant::now());self.photo_dirty=true;self.photo_changed=Some(Instant::now());}
            Message::RememberProjects(v)=>{self.settings.remember_projects=v;if !v{self.settings.recent.clear();for p in &mut self.settings.profile_prefs{p.recent.clear();}}self.save();}
            Message::ShowCopy(v)=>{self.settings.show_copy=v;self.save();}
            Message::ShowModelPicker(v)=>{self.settings.show_model_picker=v;self.save();}
            Message::ShowConsole(v)=>{self.settings.show_console=v;if !v&&self.tab==Tab::Terminal{self.tab=Tab::Chat;}self.save();}
            Message::Preset(v)=>{match v.as_str(){
                "Compact"=>{self.settings.spacing=6.0;self.settings.button_padding=6.0;self.settings.sidebar_width=210.0;self.settings.chat_size=13.0;self.settings.radius=8.0;self.settings.button_radius=8.0;self.settings.input_radius=8.0;}
                "Spacious"=>{self.settings.spacing=20.0;self.settings.button_padding=14.0;self.settings.sidebar_width=290.0;self.settings.chat_size=17.0;self.settings.radius=20.0;self.settings.button_radius=18.0;self.settings.input_radius=18.0;}
                _=>{self.settings.spacing=12.0;self.settings.button_padding=9.0;self.settings.sidebar_width=248.0;self.settings.chat_size=15.0;self.settings.radius=14.0;self.settings.button_radius=12.0;self.settings.input_radius=12.0;}
            }self.dirty=Some(Instant::now());}
            Message::Resize(width)=>{let was=self.compact();self.window_width=width;if was!=self.compact(){self.compact_drawer=false;}}
            Message::ToggleSidebar=>{if self.compact(){self.compact_drawer=!self.compact_drawer;}else{self.settings.sidebar_visible=!self.settings.sidebar_visible;self.dirty=Some(Instant::now());}}
            Message::ColorTarget(v)=>{self.color_target=v;self.picker_hsv=appearance::hsv(if v{appearance::base(&self.settings.background)}else{appearance::accent(&self.settings.accent)});}
            Message::ColorChannel(i,v)=>{if i<3{self.picker_hsv[i]=v;let hex=appearance::hex_string(appearance::from_hsv(self.picker_hsv));if self.color_target{self.base_draft=hex;}else{self.accent_draft=hex;}}}
            Message::MoreHistory=>self.transcript_limit=(self.transcript_limit+self.settings.history_chunk).min(MAX_TEXT),
            Message::RestoreProject(v)=>{self.settings.restore_project=v;self.save();}
            Message::ShowEmail(v)=>{self.settings.show_email=v;self.save();}
            Message::HistoryChunk(v)=>{if let Ok(n)=v.parse::<usize>(){self.settings.history_chunk=n.clamp(8000,64000);self.transcript_limit=self.settings.history_chunk;self.save();}}
            Message::IdlePoll(v)=>{if let Ok(n)=v.parse::<u64>(){self.settings.idle_poll_ms=n.clamp(250,1500);self.save();}}
            Message::LoadArchive(more) if self.ready&&self.account_verified&&!self.pending.values().any(|(p,_)|*p==Pending::Archived)=>{
                if !more||self.archive_cursor.is_some(){
                    let cursor=if more{self.archive_cursor.clone()}else{None};
                    self.archive_append=more;
                    self.rpc(Pending::Archived,"thread/list",json!({"archived":true,"limit":40,"cursor":cursor,"currentAccountOnly":true}));
                }
            }
            Message::ArchiveCurrent if self.project_ready()&&!self.pending.values().any(|(p,_)|*p==Pending::ArchiveChat)=>{
                if let Some(id)=self.thread.clone(){self.rpc(Pending::ArchiveChat,"thread/archive",json!({"threadId":id}));}
            }
            Message::RestoreChat(id) if self.ready&&self.account_verified&&!self.busy&&!self.command_busy&&!self.chat_mutation_pending()=>{
                if self.archived.iter().any(|t|t.id==id){self.rpc(Pending::RestoreChat,"thread/unarchive",json!({"threadId":id}));}
            }
            Message::RenameDraft(v)=>self.rename_draft=v,
            Message::RenameCurrent if self.project_ready()&&!self.pending.values().any(|(p,_)|*p==Pending::RenameChat)=>{
                if let Some(id)=self.thread.clone(){let name=self.rename_draft.trim().chars().take(120).collect::<String>();if !name.is_empty(){self.rpc(Pending::RenameChat,"thread/name/set",json!({"threadId":id,"name":name}));}}
            }
            Message::RefreshPlugins if self.ready&&self.account_verified&&!self.busy&&!self.pending.values().any(|(p,_)|*p==Pending::Plugins)=>{
                self.integration_status="Loading installed plugins…".into();
                self.rpc(Pending::Plugins,"plugin/installed",json!({"cwds":self.cwd.as_ref().map(|p|vec![p])}));
            }
            Message::RefreshMcp if self.ready&&self.account_verified&&!self.busy&&!self.pending.values().any(|(p,_)|*p==Pending::Mcp)=>{
                self.integration_status="Loading MCP servers…".into();
                self.rpc(Pending::Mcp,"mcpServerStatus/list",json!({"limit":40,"detail":"toolsAndAuthOnly","threadId":self.thread}));
            }
            Message::OpenConfig=>{if let Some(path)=settings::file().and_then(|p|p.parent().map(|p|p.to_path_buf())){if let Err(e)=std::fs::create_dir_all(&path){self.status=e.to_string();}else{open_external(&path.to_string_lossy(),&mut self.status);}}}
            Message::ClearRecent=>{self.settings.recent.clear();self.save();self.status="Recent project list cleared.".into();}
            Message::CopyDiagnostics=>return iced::clipboard::write(format!("CodeSpace {}\nOS: {}\nArchitecture: {}\nEngine: {}\nTheme: {}\nModels available: {}\nLow power: {}\nWindow width: {:.0}",env!("CARGO_PKG_VERSION"),std::env::consts::OS,std::env::consts::ARCH,if self.ready{"connected"}else{"disconnected"},self.settings.background,self.models.len(),self.settings.low_power,self.window_width)),
            Message::RefreshChats if self.can_open_chat()=>self.list(),
            Message::MoreChats if self.can_open_chat()&&!self.pending.values().any(|(p,_)|*p==Pending::List)=>{
                if let Some(cursor)=self.chat_cursor.clone(){self.chat_append=true;self.rpc(Pending::List,"thread/list",json!({"limit":100,"cursor":cursor,"currentAccountOnly":true,"sortKey":"updated_at","sortDirection":"desc"}));}
            }
            Message::OpenCloudCodex=>open_external("https://chatgpt.com/codex",&mut self.status),
            Message::GptSearch(v) if self.settings.web_mode=>self.gpt_slots[self.settings.gpt_active].search=v.chars().take(200).collect(),
            Message::GptOpen(id) if self.settings.web_mode&&!self.gpt_busy=>{
                let slot=&mut self.gpt_slots[self.settings.gpt_active];
                if slot.draft.trim().is_empty(){if let Some(chat)=slot.library.iter().find(|c|c.id==id){
                    slot.history=chat.messages.clone();slot.selected=Some(id);slot.status=if chat.imported{"Browser snapshot · read-only".into()}else{"Local conversation".into()};self.tab=Tab::Chat;self.compact_drawer=false;
                }}
            }
            Message::GptCopyImported if self.settings.web_mode&&!self.gpt_busy=>{
                let slot=&mut self.gpt_slots[self.settings.gpt_active];
                if slot.selected.as_ref().is_some_and(|id|slot.library.iter().any(|c|c.id==*id&&c.imported)){
                    slot.selected=None;gpt::trim_history(&mut slot.history);slot.status="Local copy. Sending a message will include this copied context.".into();
                }
            }
            Message::GptImportPath(v) if self.settings.web_mode&&!self.gpt_busy=>{let slot=&mut self.gpt_slots[self.settings.gpt_active];slot.import_path=v.chars().take(4096).collect();slot.import_confirm=false;}
            Message::GptImportConfirm(v) if self.settings.web_mode&&!self.gpt_busy=>self.gpt_slots[self.settings.gpt_active].import_confirm=v,
            Message::GptChooseImport if self.settings.web_mode&&!self.gpt_busy=>{
                let i=self.settings.gpt_active;self.gpt_busy=true;
                return Task::perform(async{tokio::task::spawn_blocking(library::choose).await.map_err(|_|"File picker failed.".to_owned()).and_then(|r|r)},move|r|Message::GptImportChosen(i,r));
            }
            Message::GptImportChosen(i,r)=>{self.gpt_busy=false;if i<3{match r{Ok(Some(path))=>{self.gpt_slots[i].import_path=path;self.gpt_slots[i].import_confirm=false;},Ok(None)=>{},Err(e)=>self.gpt_slots[i].status=e}}}
            Message::GptImport if self.settings.web_mode&&!self.gpt_busy=>{
                let i=self.settings.gpt_active;let slot=&self.gpt_slots[i];
                if slot.library_ok&&slot.import_confirm&&!slot.import_path.trim().is_empty(){
                    if let Some(session)=&slot.session{
                        let reg=session.registration.clone();let chats=slot.library.clone();let path=std::path::PathBuf::from(slot.import_path.trim());
                        self.gpt_busy=true;self.gpt_slots[i].status="Reading export locally…".into();
                        return Task::perform(async move{tokio::task::spawn_blocking(move||library::import(&reg,&path,chats)).await.map_err(|_|"Import worker failed.".to_owned()).and_then(|r|r)},move|r|Message::GptImported(i,r));
                    }
                }
            }
            Message::GptImported(i,r)=>{
                self.gpt_busy=false;if i<3{let slot=&mut self.gpt_slots[i];match r{Ok((chats,status))=>{slot.library=chats;slot.import_confirm=false;slot.import_path.clear();slot.status=status;slot.selected=None;slot.history.clear();slot.draft.clear();},Err(e)=>slot.status=e}}
            }
            Message::GptLibraryLoaded(i,r)=>{
                self.gpt_busy=false;if i<3{let slot=&mut self.gpt_slots[i];match r{Ok(chats)=>{slot.library=chats;slot.library_ok=true;slot.status=format!("{} saved chats",slot.library.len());},Err(e)=>{slot.library_ok=false;slot.status=e;}}}
                return Task::done(Message::GptRefresh);
            }
            Message::GptDeleteLocal if self.settings.web_mode&&!self.gpt_busy=>{
                let i=self.settings.gpt_active;let slot=&mut self.gpt_slots[i];
                if slot.library_ok{if let Some(id)=slot.selected.take(){let mut chats=slot.library.clone();chats.retain(|c|c.id!=id);if let Some(session)=&slot.session{match library::save(&session.registration,&chats){Ok(())=>{slot.library=chats;slot.history.clear();slot.draft.clear();slot.status="Removed from this device only.".into();},Err(e)=>{slot.selected=Some(id);slot.status=e;}}}}}
            }
            Message::GptExportHelp=>open_external("https://help.openai.com/en/articles/7260999-exporting-your-chatgpt-history-and-data",&mut self.status),
            Message::GptLogin(i) if self.settings.web_mode&&!self.gpt_busy&&!self.update_installing&&i<3=>{
                let host=self.settings.gpt_host.get_or_insert_with(gpt::host_id).clone();
                if let Err(e)=self.settings.save(){self.status=format!("Cannot save host registration: {e}");return Task::none();}
                let previous=self.settings.gpt_registrations[i].clone();
                let cancel=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));self.gpt_cancel=Some(cancel.clone());self.gpt_busy=true;
                self.status="Complete sign-in and grant ChatGPT plan permission in your browser.".into();
                return Task::perform(async move{tokio::task::spawn_blocking(move||gpt::sign_in(host,previous,cancel)).await.map_err(|_|"Sign-in worker failed.".to_owned()).and_then(|r|r)},move|r|Message::GptSignedIn(i,r));
            }
            Message::GptCancel=>{if let Some(c)=&self.gpt_cancel{c.store(true,std::sync::atomic::Ordering::Release);self.status="Cancelling sign-in…".into();}}
            Message::GptSignedIn(i,result)=>{
                self.gpt_busy=false;let cancelled=self.gpt_cancel.take().is_some_and(|c|c.load(std::sync::atomic::Ordering::Acquire));
                if cancelled{self.status="Sign-in cancelled.".into();return Task::none();}
                match result{
                    Ok(session) if i<3=>{
                        if self.settings.gpt_registrations.iter().enumerate().any(|(j,other)|j!=i&&other.as_ref().is_some_and(|r|r.client_id==session.registration.client_id)){
                            self.status="This registration is already saved.".into();return Task::none();
                        }
                        self.settings.gpt_registrations[i]=Some(session.registration.clone());self.settings.gpt_active=i;
                        self.gpt_slots[i].session=Some(session);self.gpt_slots[i].models.clear();self.gpt_slots[i].model=None;self.gpt_slots[i].status="Connected. Loading models…".into();
                        self.save();self.status="GPT connected with your authorized ChatGPT plan.".into();
                        let reg=self.gpt_slots[i].session.as_ref().unwrap().registration.clone();self.gpt_busy=true;
                        return Task::perform(async move{tokio::task::spawn_blocking(move||library::load(&reg)).await.map_err(|_|"History worker failed.".to_owned()).and_then(|r|r)},move|r|Message::GptLibraryLoaded(i,r));
                    }
                    Ok(_)=>{},Err(e)=>self.status=e,
                }
            }
            Message::GptSelect(i) if self.settings.web_mode&&!self.gpt_busy&&i<3&&self.settings.gpt_registrations[i].is_some()=>{
                self.settings.gpt_active=i;self.save();self.status="GPT account selected.".into();
                if self.gpt_slots[i].session.as_ref().is_some_and(gpt::Session::fresh){return Task::done(Message::GptRefresh);}
            }
            Message::GptRefresh if self.settings.web_mode&&!self.gpt_busy&&!self.update_installing=>{
                let i=self.settings.gpt_active;
                if let Some(session)=self.gpt_slots[i].session.clone(){self.gpt_busy=true;self.gpt_refresh_at=Instant::now();return Task::perform(async move{tokio::task::spawn_blocking(move||gpt::models(&session)).await.map_err(|_|"Model worker failed.".to_owned()).and_then(|r|r)},move|r|Message::GptModels(i,r));}
            }
            Message::GptModels(i,r)=>{
                self.gpt_busy=false;
                if i<3{match r{Ok(models)=>{let slot=&mut self.gpt_slots[i];let selected=slot.model.as_ref().map(|m|m.slug.clone());slot.model=models.iter().find(|m|Some(&m.slug)==selected.as_ref()).cloned().or_else(||models.first().cloned());slot.models=models;slot.status=if slot.models.is_empty(){"No displayable models for this account.".into()}else{"Ready".into()};},Err(e)=>self.gpt_slots[i].status=e}}
            }
            Message::GptModel(model) if self.settings.web_mode&&!self.gpt_busy=>{let slot=&mut self.gpt_slots[self.settings.gpt_active];if slot.models.contains(&model){slot.model=Some(model);}}
            Message::GptPrompt(v) if self.settings.web_mode&&!self.gpt_busy=>{if v.len()<=65_536{self.gpt_slots[self.settings.gpt_active].draft=v;}else{self.status="GPT prompt is too large.".into();}}
            Message::GptNew if self.settings.web_mode&&!self.gpt_busy=>{let slot=&mut self.gpt_slots[self.settings.gpt_active];slot.history.clear();slot.draft.clear();slot.selected=None;self.tab=Tab::Chat;}
            Message::GptSend if self.settings.web_mode&&!self.gpt_busy&&!self.update_installing=>{
                let i=self.settings.gpt_active;let slot=&self.gpt_slots[i];if slot.selected.as_ref().is_some_and(|id|slot.library.iter().any(|c|c.id==*id&&c.imported)){return Task::none();}let prompt=slot.draft.trim().to_owned();
                if !prompt.is_empty(){if let (Some(session),Some(model))=(slot.session.clone(),slot.model.clone()){
                    if !session.fresh(){self.status="GPT session expired. Reconnect in Settings.".into();return Task::none();}
                    let history=slot.history.clone();self.gpt_busy=true;self.gpt_slots[i].status="Generating…".into();let request=prompt.clone();
                    return Task::perform(async move{tokio::task::spawn_blocking(move||gpt::answer(&session,&model,history,request)).await.map_err(|_|"GPT worker failed.".to_owned()).and_then(|r|r)},move|r|Message::GptAnswer(i,prompt.clone(),r));
                }}
            }
            Message::GptAnswer(i,prompt,r)=>{
                self.gpt_busy=false;if i<3{match r{Ok(answer)=>{let slot=&mut self.gpt_slots[i];slot.history.push(gpt::ChatMessage::user(prompt));slot.history.push(gpt::ChatMessage::assistant(answer));gpt::trim_history(&mut slot.history);slot.draft.clear();slot.status="Ready".into();let id=slot.selected.clone().unwrap_or_else(library::new_id);slot.selected=Some(id.clone());let chat=library::local(id,slot.history.clone());library::upsert(&mut slot.library,chat);self.save_gpt_library(i);},Err(e)=>self.gpt_slots[i].status=e}}
            }
            Message::GptSignOut if self.settings.web_mode&&!self.gpt_busy=>{
                let i=self.settings.gpt_active;let session=self.gpt_slots[i].session.take();self.gpt_slots[i]=gpt::Slot::default();
                if let Some(session)=session{self.gpt_busy=true;return Task::perform(async move{tokio::task::spawn_blocking(move||gpt::revoke(session)).await.map_err(|_|"Remote revocation not confirmed.".to_owned()).and_then(|r|r)},move|r|Message::GptSignedOut(i,r));}
                self.status="GPT signed out locally.".into();
            }
            Message::GptSignedOut(_,r)=>{self.gpt_busy=false;self.status=match r{Ok(())=>"GPT signed out.".into(),Err(e)=>format!("Signed out locally. {e}")};}
            Message::GptForget if self.settings.web_mode&&!self.gpt_busy&&self.gpt_slots[self.settings.gpt_active].session.is_none()=>{let i=self.settings.gpt_active;self.settings.gpt_registrations[i]=None;self.gpt_slots[i]=gpt::Slot::default();self.save();}
            Message::GptUsage=>open_external("https://chatgpt.com/settings/usage",&mut self.status),
            Message::DiscoverAccounts if !self.discovering_accounts&&self.switch_allowed()&&!self.settings.web_mode=>{
                let indices=(0..profiles::COUNT).filter(|i|*i!=self.settings.active_profile&&profiles::existing(*i)).collect::<Vec<_>>();
                if indices.is_empty(){return Task::none();}
                self.discovering_accounts=true;let binary=self.settings.binary.clone();
                return Task::perform(async move{tokio::task::spawn_blocking(move||indices.into_iter().map(|i|(i,profiles::probe(binary.clone(),i))).collect::<Vec<_>>()).await.unwrap_or_default()},Message::AccountsDiscovered);
            }
            Message::AccountsDiscovered(results)=>{
                self.discovering_accounts=false;
                for (i,result) in results{if i<profiles::COUNT&&i!=self.settings.active_profile{if let Ok(identity)=result{self.settings.identities[i]=identity;}}}
                self.save();
            }
            Message::AddAccount if self.switch_allowed()&&self.prompt.trim().is_empty()&&!self.settings.web_mode=>{
                let index=if self.settings.identities[self.settings.active_profile].is_none()&&!self.account_verified{Some(self.settings.active_profile)}else{(0..profiles::COUNT).find(|i|self.settings.identities[*i].is_none()&&*i!=self.settings.active_profile)};
                if let Some(index)=index{
                    if let Err(e)=profiles::home(index){self.status=format!("Cannot prepare account: {e}");return Task::none();}
                    if index!=self.settings.active_profile{
                        self.disconnect();self.prompt.clear();self.command.clear();self.search.clear();self.cwd=None;self.model_pages.clear();self.model_default=None;self.model_cursor=None;
                        self.settings.switch_profile(index);self.project=if self.settings.restore_project{self.settings.recent.first().cloned().unwrap_or_default()}else{String::new()};self.save();
                    }
                    self.adding_account=true;self.section=Section::Account;self.tab=Tab::Settings;self.compact_drawer=false;
                    if self.ready{if self.account_verified{self.adding_account=false;}else{return Task::done(Message::Login);}}else{return Task::done(Message::Connect);}
                }
            }
            Message::SelectProfile(index) if index<profiles::COUNT&&index!=self.settings.active_profile&&self.settings.identities[index].is_some()&&self.switch_allowed()&&self.prompt.trim().is_empty()=>{
                if let Err(e)=profiles::home(index){self.status=format!("Cannot prepare profile: {e}");return Task::none();}
                self.disconnect();self.prompt.clear();self.command.clear();self.search.clear();self.cwd=None;self.model_pages.clear();self.model_default=None;self.model_cursor=None;
                self.adding_account=false;self.settings.switch_profile(index);self.project=if self.settings.restore_project{self.settings.recent.first().cloned().unwrap_or_default()}else{String::new()};self.save();self.status="Connecting to selected account…".into();
                if !self.settings.web_mode{return Task::done(Message::Connect);}
            }
            Message::SwitchMode(web) if self.switch_allowed()&&self.prompt.trim().is_empty()=>{if self.settings.web_mode!=web{self.disconnect();self.prompt.clear();self.command.clear();self.settings.web_mode=web;self.tab=Tab::Chat;self.compact_drawer=false;self.save();self.status=if web{"GPT mode · separate ChatGPT authorization.".into()}else{"Connecting to Codex…".into()};if !web{self.project=if self.settings.restore_project{self.settings.recent.first().cloned().unwrap_or_default()}else{String::new()};return Task::done(Message::Connect);}}}
            Message::OpenChatGPT=>open_external("https://chatgpt.com/",&mut self.status),
            Message::Startup=>{let mut tasks=vec![];if self.settings.auto_check_updates{tasks.push(Task::done(Message::CheckUpdates));}if self.settings.auto_connect&&!self.settings.web_mode{tasks.push(Task::done(Message::Connect));}if self.settings.photo&&!self.settings.low_power{tasks.push(self.render_photo());}return Task::batch(tasks);}
            Message::ButtonRadius(v)=>{self.settings.button_radius=v;self.dirty=Some(Instant::now());}
            Message::InputRadius(v)=>{self.settings.input_radius=v;self.dirty=Some(Instant::now());}
            Message::SidebarWidth(v)=>{self.settings.sidebar_width=v;self.dirty=Some(Instant::now());}
            Message::UiScale(v)=>{self.settings.ui_scale=v;self.dirty=Some(Instant::now());}
            Message::ChatSize(v)=>{self.settings.chat_size=v;self.dirty=Some(Instant::now());}
            Message::Spacing(v)=>{self.settings.spacing=v;self.dirty=Some(Instant::now());}
            Message::Borders(v)=>{self.settings.borders=v;self.save();}
            Message::SidebarVisible(v)=>{self.settings.sidebar_visible=v;self.save();}
            Message::PhotoFit(v)=>{self.settings.photo_fit=v;self.save();}
            Message::FontFamily(v)=>{self.settings.font_family=v;self.save();}
            Message::ShowStatus(v)=>{self.settings.show_status=v;self.save();}
            Message::AccentDraft(v)=>{if !self.color_target{if let Some(c)=appearance::hex(&v){self.picker_hsv=appearance::hsv(c);}}self.accent_draft=v;},
            Message::BaseDraft(v)=>{if self.color_target{if let Some(c)=appearance::hex(&v){self.picker_hsv=appearance::hsv(c);}}self.base_draft=v;},
            Message::ApplyAccent=>{if appearance::hex(&self.accent_draft).is_some(){self.settings.accent=self.accent_draft.clone();self.sync_color();}else{self.status="Use a color in #RRGGBB format.".into();}}
            Message::ApplyBase=>{if appearance::hex(&self.base_draft).is_some(){self.settings.background=self.base_draft.clone();self.sync_color();}else{self.status="Use a color in #RRGGBB format.".into();}}
            Message::Section(s)=>{self.section=s;self.tab=Tab::Settings;self.compact_drawer=false;},
            Message::Search(s)=>self.search=s,
            Message::Background(s)=>{self.settings.background=s;self.sync_color();}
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
            Message::ResetAppearance if !self.photo_busy=>{if let Err(e)=appearance::remove(){self.status=e;return Task::none();}self.settings.background="White".into();self.settings.accent="Red".into();self.settings.opacity=0.96;self.settings.radius=14.0;self.settings.button_radius=12.0;self.settings.input_radius=12.0;self.settings.sidebar_width=248.0;self.settings.ui_scale=1.0;self.settings.chat_size=15.0;self.settings.spacing=12.0;self.settings.borders=true;self.settings.sidebar_visible=true;self.settings.photo_fit="Cover".into();self.settings.font_family="System".into();self.settings.show_status=false;self.settings.panel_color="Auto".into();self.settings.button_padding=9.0;self.settings.border_width=1.0;self.settings.photo_saturation=1.0;self.settings.show_copy=true;self.settings.show_model_picker=true;self.settings.show_console=true;self.accent_draft="#CC2335".into();self.base_draft="#F8F9FB".into();self.settings.blur=0.0;self.settings.dim=0.0;self.settings.low_power=false;self.settings.photo=false;self.photo_handle=None;self.sync_color();self.save();}
            Message::CopyChat=>return iced::clipboard::write(self.transcript.clone()),
            Message::OpenFolder=>{if let Some(p)=&self.cwd{open_external(p,&mut self.status);}}
            Message::AutoCheckUpdates(v)=>{self.settings.auto_check_updates=v;if !v{self.settings.auto_install_updates=false;}self.save();if v{return Task::done(Message::CheckUpdates);}}
            Message::AutoInstallUpdates(v)=>{self.settings.auto_install_updates=v;self.save();if v&&self.available_update.is_some(){return Task::done(Message::InstallUpdate);}}
            Message::PreviewUpdates(v) if !self.update_busy=>{self.settings.preview_updates=v;self.available_update=None;self.save();return Task::done(Message::CheckUpdates);}
            Message::AutoRefreshModels(v)=>{self.settings.auto_refresh_models=v;self.save();if v{self.refresh_models();}}
            Message::ModelRefresh=>{if !self.settings.web_mode&&self.can_open_chat(){self.list();}if self.settings.web_mode&&self.settings.auto_refresh_models&&!self.gpt_busy&&self.gpt_refresh_at.elapsed()>=Duration::from_secs(300)&&self.gpt_slots[self.settings.gpt_active].session.as_ref().is_some_and(gpt::Session::fresh){return Task::done(Message::GptRefresh);}if self.settings.auto_refresh_models&&self.model_refresh_at.elapsed()>=Duration::from_secs(300)&&!self.busy&&!self.command_busy{self.refresh_models();}if self.settings.auto_install_updates&&self.available_update.is_some()&&!self.busy&&!self.command_busy&&!self.update_busy&&!self.update_installed&&!self.chat_mutation_pending(){return Task::done(Message::InstallUpdate);}}
            Message::UpdateTimer=>return Task::done(Message::CheckUpdates),
            Message::CheckUpdates if !self.update_busy&&!self.update_installed=>{self.update_busy=true;self.update_status="Checking…".into();let preview=self.settings.preview_updates;return Task::perform(async move{tokio::task::spawn_blocking(move||updates::check(preview)).await.map_err(|e|e.to_string()).and_then(|r|r)},Message::UpdateResult);}
            Message::UpdateResult(r)=>{self.update_busy=false;match r{Ok(Some(v))=>{self.update_status=format!("Version {} is available.",v.version);self.available_update=Some(v);if self.settings.auto_install_updates&&!self.busy&&!self.command_busy&&!self.chat_mutation_pending(){return Task::done(Message::InstallUpdate);}},Ok(None)=>{self.available_update=None;self.update_status="No newer verified release found.".into();},Err(e)=>{self.available_update=None;self.update_status=e;}}}
            Message::InstallUpdate if self.can_install()=>{
                if let Err(e)=self.settings.save(){self.update_status=format!("Save failed: {e}");return Task::none();}
                if std::env::var_os("CODESPACE_RESTART_SUPPORTED").as_deref()!=Some(std::ffi::OsStr::new("1")){self.update_status="Run the packaged AppImage to use automatic restart.".into();return Task::none();}
                if let Some(release)=self.available_update.take(){self.update_busy=true;self.update_installing=true;self.update_status=format!("Downloading and verifying {}…",release.version);return Task::perform(async move{tokio::task::spawn_blocking(move||updates::install(release)).await.map_err(|e|e.to_string()).and_then(|r|r)},Message::InstalledUpdate);}
            }
            Message::InstalledUpdate(r)=>{self.update_busy=false;self.update_installing=false;match r{Ok(v)=>{self.update_installed=true;self.update_status=v;return Task::done(Message::RestartUpdated);},Err(e)=>self.update_status=format!("Update failed: {e}")}}
            Message::RestartUpdated if self.update_installed=>{
                if let Err(e)=self.settings.save(){self.update_status=format!("Update installed, but settings save failed: {e}. Retry restart or close manually.");return Task::none();}
                self.dirty=None;self.disconnect();RESTART.store(true,std::sync::atomic::Ordering::Release);return iced::exit();
            }

            Message::OpenReleases=>open_external(updates::RELEASES,&mut self.status),
            Message::Binary(v) if self.session.is_none()=>{self.settings.binary=v;self.dirty=Some(Instant::now());}
            Message::Project(v)=>self.project=v,
            Message::Recent(v)=>self.project=v,
            Message::Connect if self.session.is_none()&&!self.settings.web_mode=>{
                let home=match profiles::home(self.settings.active_profile){Ok(h)=>h,Err(e)=>{self.status=format!("Cannot prepare profile: {e}");return Task::none();}};
                self.session=Some(codex::Session::start(self.settings.binary.clone(),home,self.settings.active_profile!=0));
                self.status="Connecting…".into();
                self.rpc(Pending::Init,"initialize",json!({"clientInfo":{"name":"codespace","title":"CodeSpace","version":"0.19.0"}}));
            }
            Message::Disconnect if self.switch_allowed()=>{self.disconnect();self.project=if self.settings.restore_project{self.settings.recent.first().cloned().unwrap_or_default()}else{String::new()};self.status="Disconnected.".into();}
            Message::Refresh if self.ready && !self.busy=>{self.read_account(self.login_started.is_none());self.list();}
            Message::CheckLogin if self.ready&&!self.busy=>{self.auth_notice="Checking the selected Codex account…".into();self.read_account(self.login_started.is_none());}
            Message::Login=>self.begin_login(false),
            Message::DeviceLogin=>self.begin_login(true),
            Message::OpenLogin=>{
                if let Some(url)=self.auth_url.as_ref().filter(|u|codex::valid_login_url(u)) {
                    match Command::new("xdg-open").env_remove("LD_LIBRARY_PATH").arg(url).spawn() {
                        Ok(mut child)=>{std::thread::spawn(move||{let _=child.wait();});}
                        Err(e)=>self.status=format!("Browser launch failed: {e}")
                    }
                }
            }
            Message::CancelLogin=>{
                if let Some(id)=self.login_id.clone(){self.rpc(Pending::CancelLogin,"account/login/cancel",json!({"loginId":id}));}
                else if self.login_started.is_some(){self.finish_login();self.auth_notice="Sign-in cancelled. Check account status or try again.".into();}
            }
            Message::Logout if self.ready && !self.discovering_accounts && !self.busy && !self.command_busy && !self.chat_mutation_pending() && self.login_id.is_none() && !self.pending.values().any(|(p,_)|*p==Pending::Login)=>{
                self.rpc(Pending::Logout,"account/logout",json!({}));
            }
            Message::UseProject if self.ready && self.account_verified && !self.busy && !self.command_busy && !self.chat_mutation_pending()=>{
                match std::fs::canonicalize(&self.project) {
                    Ok(p) if p.is_dir()=>{
                        let path=p.to_string_lossy().into_owned();
                        if self.cwd.as_ref()!=Some(&path) {
                            self.reset_chat();self.chats.clear();self.pending.retain(|_,(p,_)| *p!=Pending::List);self.cwd=Some(path.clone());
                            self.workspace_write=false;
                        }
                        self.compact_drawer=false;self.project=path.clone();self.settings.remember(path);self.dirty=Some(Instant::now());self.list();
                        self.status="Project selected. Start or resume a chat.".into();
                    }
                    _=>self.status="Select an existing directory.".into()
                }
            }
            Message::NewChat if self.project_ready()=>{
                self.compact_drawer=false;self.tab=Tab::Chat;self.reset_chat();
                let params=json!({"cwd":self.cwd,"sandbox":"read-only","approvalPolicy":"never"});
                self.busy=self.rpc(Pending::New,"thread/start",params);
            }
            Message::SelectChat(chat) if self.can_open_chat()&&self.chats.iter().any(|c|c.id==chat.id)=>{
                let Some(path)=chat.cwd.as_ref().and_then(|p|std::fs::canonicalize(p).ok()).filter(|p|p.is_dir())else{self.status="The original project folder is unavailable; cannot resume this local chat.".into();return Task::none();};
                self.compact_drawer=false;self.tab=Tab::Chat;self.reset_chat();self.workspace_write=false;let path=path.to_string_lossy().into_owned();self.project=path.clone();self.cwd=Some(path);
                self.busy=self.rpc(Pending::Resume,"thread/resume",json!({"threadId":chat.id,"cwd":self.cwd,"sandbox":"read-only","approvalPolicy":"never"}));
            }
            Message::Model(v) if !self.busy=>{self.effort=Some(v.default.clone()).filter(|s|!s.is_empty());self.settings.model_id=Some(v.id.clone());self.settings.effort=self.effort.clone();self.model=Some(v);self.save();}
            Message::Effort(v) if !self.busy=>{self.effort=Some(v);self.settings.effort=self.effort.clone();self.save();},
            Message::Write(v) if self.project_ready()=>self.workspace_write=v,
            Message::Prompt(v)=>{if v.len()<=65536{self.prompt=v;}else{self.status="Prompt exceeds 64 KiB.".into();}},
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
                        let allowed=accept && self.account_verified && a.allow && self.workspace_write;
                        if self.send_raw(codex::decision(id,allowed)) {self.approvals.pop_front();}
                    }
                }
            }
            Message::Tab(v)=>{self.tab=v;self.compact_drawer=false;},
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
            Message::Accent(v)=>{self.settings.accent=v;self.sync_color();}
            Message::LowPower(v)=>{self.settings.low_power=v;self.save();if v{self.photo_handle=None;}else if self.settings.photo {self.photo_dirty=true;self.photo_changed=Some(Instant::now());}}
            Message::Save=>self.save(),
            Message::Tick=>{
                if self.dirty.is_some_and(|t|t.elapsed()>Duration::from_millis(350)){self.save();}
                if self.photo_dirty && !self.photo_busy && self.photo_changed.is_some_and(|t|t.elapsed()>Duration::from_millis(300)){return self.render_photo();}
                let budget=Instant::now();
                for _ in 0..128 {
                    if budget.elapsed()>Duration::from_millis(4){break;}
                    let event=match &self.session {Some(s)=>s.events.try_recv(),None=>break};
                    match event {
                        Ok(codex::Event::Frame(v))=>self.frame(v),
                        Ok(codex::Event::Closed(e))=>{self.disconnect();self.status=e;break;}
                        Err(mpsc::TryRecvError::Empty)=>break,
                        Err(mpsc::TryRecvError::Disconnected)=>{self.disconnect();self.status="Engine disconnected.".into();break;}
                    }
                }
                if self.ready&&!self.account_verified&&!self.busy&&self.auth_check_at.elapsed()>=Duration::from_secs(if self.login_started.is_some(){3}else{15}){self.read_account(false);}
                if self.login_started.is_some_and(|t|t.elapsed()>Duration::from_secs(600)){
                    if let Some(id)=self.login_id.clone(){self.rpc(Pending::CancelLogin,"account/login/cancel",json!({"loginId":id}));}
                    self.finish_login();self.auth_notice="Sign-in timed out. Check connection or start again.".into();self.status=self.auth_notice.clone();self.refresh();
                }
                let auth_timeout=self.pending.values().any(|(p,t)|matches!(p,Pending::Account|Pending::Login|Pending::CancelLogin)&&t.elapsed()>Duration::from_secs(75));
                if auth_timeout{
                    self.pending.retain(|_,(p,t)|!matches!(p,Pending::Account|Pending::Login|Pending::CancelLogin)||t.elapsed()<=Duration::from_secs(75));
                    self.finish_login();self.auth_notice="Account request timed out. Check login or reconnect.".into();self.status=self.auth_notice.clone();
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
                Pending::Login|Pending::CancelLogin=>{self.finish_login();self.auth_notice="Sign-in request failed. Try again or use the official device-code option if enabled for your account.".into();},
                Pending::Account=>{self.auth_notice="Account verification failed. Use Check login to retry.".into();},
                Pending::New|Pending::Resume|Pending::History|Pending::Turn=>{self.busy=false;self.turn=None;},
                Pending::Command=>self.command_busy=false,
                Pending::Limits=>{self.limits="Not available for this account or engine.".into();self.quota_windows.clear();},
                Pending::Plugins|Pending::Mcp=>self.integration_status=format!("Unavailable: {}",field(e,"message")),
                _=>{}
            }
            self.status=format!("Request failed: {}",field(e,"message"));return;
        }
        let r=&v["result"];
        match pending {
            Pending::Init=>{
                self.send_raw(json!({"method":"initialized"}));self.ready=true;self.status="Engine connected.".into();self.refresh();

            }
            Pending::Account=>{
                if !r.is_object()||r.get("account").is_none(){self.auth_notice="Invalid account response from Codex. Reconnect to the engine.".into();return;}
                let a=&r["account"];let idx=self.settings.active_profile;
                let identity=profiles::Identity::from_response(r);
                // A signed-out read while the browser flow is running is not a logout.
                // Never erase a saved identity or project merely because the callback is pending.
                if a.is_null(){
                    self.account_verified=false;
                    self.account=if self.login_started.is_some(){"Waiting for browser confirmation".into()}else{"Signed out in Codex".into()};
                    if self.login_started.is_none(){
                        self.clear_account_context();self.email.clear();self.workspace_name.clear();
                        self.auth_notice="Codex has not confirmed an account. Browser sign-in alone is not enough.".into();
                        if self.adding_account&&!self.discovering_accounts{self.adding_account=false;self.begin_login(false);}
                    }
                    return;
                }
                self.account=format!("{} · {}",field(a,"type"),field(a,"planType"));
                let Some(identity)=identity else{
                    self.account_verified=false;self.workspace_write=false;self.finish_login();
                    self.auth_notice=if field(a,"type")=="chatgpt"{"Codex reports a signed-in account but has not returned a verifiable identity. Retry account check; saved chats remain locked.".into()}else{"This is not a supported ChatGPT account session. Use official ChatGPT sign-in.".into()};
                    self.status=self.auth_notice.clone();return;
                };
                let duplicate=self.settings.identities.iter().enumerate().any(|(i,old)|i!=idx&&old.as_ref().is_some_and(|other|identity.same_user(other)));
                let changed=self.settings.identities[idx].as_ref().is_some_and(|old|!old.same_user(&identity));
                if changed||duplicate{self.clear_account_context();if changed{self.settings.clear_active_preferences();}}
                self.finish_login();self.adding_account=false;
                if duplicate{
                    self.account_verified=false;self.auth_notice="This account is already saved in another slot. Select it in Settings → Account, or sign out of this slot.".into();self.status=self.auth_notice.clone();return;
                }
                self.email=identity.email.clone();self.workspace_name=identity.workspace.clone();
                let was_verified=self.account_verified;
                self.account_verified=true;self.settings.identities[idx]=Some(identity);self.auth_notice.clear();self.save();
                if !was_verified||changed{
                    self.status="Account connected.".into();self.refresh_models();self.rpc(Pending::Limits,"account/rateLimits/read",json!({}));
                    self.restore_project_selection();self.list();if self.cwd.is_none()&&!self.project.is_empty(){let _=self.update(Message::UseProject);}
                }
            }
            Pending::Login=>{
                let device=field(r,"type")=="chatgptDeviceCode";
                let url=field(r,if device{"verificationUrl"}else{"authUrl"});
                self.login_id=r["loginId"].as_str().map(str::to_owned);
                if self.login_id.is_some()&&codex::valid_login_url(url){
                    self.auth_url=Some(url.to_owned());
                    self.device_code=if device{r["userCode"].as_str().filter(|s|s.len()<=128&&!s.chars().any(char::is_control)).map(str::to_owned)}else{None};
                    self.auth_notice=if device{"Use the one-time code on the official verification page.".into()}else{"Complete authorization in your browser. CodeSpace checks automatically.".into()};
                    self.status=self.auth_notice.clone();
                    let _=self.update(Message::OpenLogin);
                }else{self.finish_login();self.auth_notice="No trusted sign-in URL returned. Retry or reconnect.".into();self.status=self.auth_notice.clone();}
            }
            Pending::CancelLogin=>{self.adding_account=false;self.finish_login();self.auth_notice="Sign-in cancelled.".into();self.refresh();}
            Pending::Logout=>{self.account_verified=false;self.adding_account=false;self.clear_account_context();self.settings.clear_active_preferences();self.settings.identities[self.settings.active_profile]=None;self.save();self.email.clear();self.workspace_name.clear();self.quota_windows.clear();self.archived.clear();self.archive_cursor=None;self.archive_loaded=false;self.plugins.clear();self.mcp_servers.clear();self.reset_chat();self.chats.clear();self.pending.retain(|_,(p,_)| !matches!(p,Pending::List|Pending::Archived|Pending::Plugins|Pending::Mcp|Pending::Account|Pending::Limits|Pending::Models));self.auth_url=None;self.login_id=None;self.models.clear();self.model=None;self.effort=None;self.refresh();}
            Pending::Models=>{
                if let Some(items)=r["data"].as_array(){for m in items{
                    let Some(id)=m["model"].as_str().or_else(||m["id"].as_str())else{continue;};
                    if m["hidden"].as_bool()==Some(true)||self.model_pages.iter().any(|p|p.id==id){continue;}
                    if m["isDefault"].as_bool()==Some(true){self.model_default=Some(id.into());}
                    let efforts=m["supportedReasoningEfforts"].as_array().map(|a|a.iter().filter_map(|e|e["reasoningEffort"].as_str().map(str::to_owned)).collect()).unwrap_or_default();
                    self.model_pages.push(Model{id:id.into(),label:m["displayName"].as_str().unwrap_or(id).into(),efforts,default:field(m,"defaultReasoningEffort").into()});
                }}
                self.model_page_count+=1;
                if let Some(cursor)=r["nextCursor"].as_str(){
                    if self.model_page_count<10&&self.model_cursor.as_deref()!=Some(cursor){self.model_cursor=Some(cursor.into());if self.rpc(Pending::Models,"model/list",json!({"limit":100,"includeHidden":false,"cursor":cursor})){return;}}
                }
                if r["data"].is_array(){
                    self.models=std::mem::take(&mut self.model_pages);
                    let previous=self.model.as_ref().map(|m|m.id.clone()).or_else(||self.settings.model_id.clone());
                    self.model=self.models.iter().find(|m|Some(&m.id)==previous.as_ref()).cloned().or_else(||self.models.iter().find(|m|Some(&m.id)==self.model_default.as_ref()).cloned());
                    self.effort=self.model.as_ref().and_then(|m|self.settings.effort.clone().filter(|e|m.efforts.contains(e)).or_else(||Some(m.default.clone()).filter(|s|!s.is_empty())));
                }
            }
            Pending::Limits=>self.show_limits(&r["rateLimits"]),
            Pending::List=>{
                if !self.account_verified{return;}
                if let Some(items)=r["data"].as_array(){
                    if !self.chat_append{self.chats.clear();}
                    for t in items{
                        let Some(id)=t["id"].as_str()else{continue;};
                        if self.chats.iter().any(|c|c.id==id){continue;}
                        let name=t["name"].as_str().filter(|s|!s.is_empty()).or_else(||t["preview"].as_str().filter(|s|!s.is_empty())).unwrap_or(id);
                        self.chats.push(Chat{id:id.into(),label:name.chars().take(100).collect(),cwd:t["cwd"].as_str().map(str::to_owned)});
                    }
                    self.chat_cursor=r["nextCursor"].as_str().map(str::to_owned);
                }
            }
            Pending::Archived=>{
                if !self.archive_append{self.archived.clear();}
                if let Some(items)=r["data"].as_array(){for t in items{
                    if let Some(id)=t["id"].as_str(){if !self.archived.iter().any(|c|c.id==id){let name=t["name"].as_str().filter(|s|!s.is_empty()).or_else(||t["preview"].as_str().filter(|s|!s.is_empty())).unwrap_or(id);
                        self.archived.push(Chat{id:id.into(),label:name.chars().take(100).collect(),cwd:t["cwd"].as_str().map(str::to_owned)});}}
                }}
                self.archive_cursor=r["nextCursor"].as_str().map(str::to_owned);self.archive_loaded=true;
            }
            Pending::ArchiveChat=>{self.reset_chat();self.list();self.status="Chat archived.".into();return self.load_archive_now();}
            Pending::RestoreChat=>{self.list();self.status="Chat restored.".into();return self.load_archive_now();}
            Pending::RenameChat=>{self.rename_draft.clear();self.list();self.status="Chat renamed.".into();}
            Pending::Plugins=>{
                self.plugins.clear();
                if let Some(markets)=r["marketplaces"].as_array(){for market in markets{if let Some(items)=market["plugins"].as_array(){for plugin in items{if plugin["installed"].as_bool()==Some(true){self.plugins.push(format!("{}  ·  {}  ·  {}",field(plugin,"name"),plugin["localVersion"].as_str().or_else(||plugin["version"].as_str()).unwrap_or("version unavailable"),if plugin["enabled"].as_bool()==Some(true){"Enabled"}else{"Disabled"}));}}}}}
                self.plugins.sort();self.plugins.dedup();self.integration_status=format!("{} installed plugins",self.plugins.len());
            }
            Pending::Mcp=>{
                self.mcp_servers.clear();
                if let Some(items)=r["data"].as_array(){for v in items{let tools=v["tools"].as_object().map(|t|t.len()).unwrap_or(0);self.mcp_servers.push(format!("{}  ·  {} tools  ·  {}",field(v,"name"),tools,v["authStatus"].as_str().unwrap_or("auth status unavailable")));}}
                self.mcp_servers.sort();self.integration_status=if r["nextCursor"].is_string(){format!("{} servers shown · more available",self.mcp_servers.len())}else{format!("{} servers",self.mcp_servers.len())};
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
    fn load_archive_now(&mut self){self.pending.retain(|_,(p,_)|*p!=Pending::Archived);self.archive_append=false;self.rpc(Pending::Archived,"thread/list",json!({"archived":true,"limit":40,"currentAccountOnly":true}));}
    fn show_limits(&mut self,r:&Value) {
        let mut parts=vec![];self.quota_windows.clear();
        for k in ["primary","secondary"] {
            if let Some(p)=r[k]["usedPercent"].as_f64() {
                let remaining=(100.0-p).clamp(0.0,100.0);
                parts.push(format!("{}: {:.0}% remaining",k,remaining));
                let label=r[k]["windowDurationMins"].as_i64().map(|m|if m>=1440{format!("{} day window",m/1440)}else if m>=60{format!("{} hour window",m/60)}else{format!("{m} minute window")}).unwrap_or_else(||k.into());
                let reset=r[k]["resetsAt"].as_i64().map(|t|{let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;let left=t.saturating_sub(now).max(0)/60;format!("Resets in {} h {} min",left/60,left%60)}).unwrap_or_else(||"Reset time unavailable".into());
                self.quota_windows.push((label,remaining as f32,reset));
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
                let allow=same && self.account_verified && self.workspace_write && !preview.is_empty() && preview.len()<=12_000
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
                if let (Some(expected),Some(actual))=(self.login_id.as_deref(),p["loginId"].as_str()){if expected!=actual{return;}}
                self.finish_login();
                self.auth_notice=if p["success"].as_bool()==Some(true){"Browser authorization completed. Checking account…".into()}else{"Sign-in did not complete. Retry or use the official device-code option if enabled.".into()};
                self.status=self.auth_notice.clone();
                self.pending.retain(|_,(p,_)|*p!=Pending::Account);
                self.refresh();return;
            }
            "account/updated"=>{
                if field(p,"reason")!="workspaceRoutingReady"{self.account_verified=false;self.workspace_write=false;self.quota_windows.clear();self.limits="Checking account…".into();}
                self.pending.retain(|_,(p,_)|*p!=Pending::Account);self.refresh();return;
            }
            "account/rateLimits/updated"=>{if self.account_verified{self.show_limits(&p["rateLimits"]);}return;}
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
    fn button_style(&self,kind:u8)->impl Fn(&Theme,button::Status)->button::Style+'static {
        let radius=self.settings.button_radius;
        move |theme,status| {
            let mut s=match kind{1=>button::secondary(theme,status),2=>button::text(theme,status),_=>button::primary(theme,status)};
            s.border.radius=radius.into();
            if status==button::Status::Disabled{s.background=Some(Color::from_rgba(0.5,0.5,0.5,0.10).into());let t=theme.palette().text;s.text_color=Color::from_rgba(t.r,t.g,t.b,0.55);}else if kind==0{if let Some(iced::Background::Color(c))=s.background{s.text_color=appearance::contrast_text(c);}}
            s
        }
    }
    fn btn<'a>(&self,content:impl Into<Element<'a,Message>>)->iced::widget::Button<'a,Message>{
        button(content).padding([self.settings.button_padding,self.settings.button_padding+5.0]).style(self.button_style(0))
    }
    fn input<'a>(&self,placeholder:&str,value:&str)->iced::widget::TextInput<'a,Message>{
        let radius=self.settings.input_radius;
        text_input(placeholder,value).padding(10).style(move |theme,status|{
            let mut s=text_input::default(theme,status);s.border.radius=radius.into();s
        })
    }
    fn pick<'a,T>(&self,options:Vec<T>,selected:Option<T>,on_selected:impl Fn(T)->Message+'a)->iced::widget::PickList<'a,T,Vec<T>,T,Message>
    where T:ToString+PartialEq+Clone+'a{
        let radius=self.settings.input_radius;
        pick_list(options,selected,on_selected).padding(10).style(move |theme,status|{
            let mut s=pick_list::default(theme,status);s.border.radius=radius.into();s
        }).menu_style(move |theme|{
            let mut s=iced::widget::overlay::menu::default(theme);s.border.radius=radius.into();s
        })
    }
    fn panel<'a>(&self,content:impl Into<Element<'a,Message>>,width:Length)->iced::widget::Container<'a,Message> {
        let radius=self.settings.radius;let border_width=if self.settings.borders{self.settings.border_width}else{0.0};
        let dark=appearance::dark(&self.settings.background);
        let surface=if self.settings.panel_color=="Auto"{appearance::surface(&self.settings.background)}else{let candidate=appearance::base(&self.settings.panel_color);if appearance::dark(&self.settings.background)==appearance::dark(&self.settings.panel_color){candidate}else{appearance::surface(&self.settings.background)}};
        let alpha=if self.settings.low_power {1.0}else{self.settings.opacity.max(if self.settings.photo{0.82}else{0.65})};
        container(content).padding(self.settings.spacing+4.0).width(width).style(move |_|container::Style{
            background:Some(Color::from_rgba(surface.r,surface.g,surface.b,alpha).into()),
            border:iced::Border{radius:radius.into(),width:border_width,color:if dark{Color::from_rgb8(61,65,72)}else{Color::from_rgb8(226,229,235)}},
            ..Default::default()
        })
    }
    fn nav<'a>(&self,label:&'a str,tab:Tab)->iced::widget::Button<'a,Message>{
        self.btn(text(label).size(14)).padding([10,16]).style(self.button_style(if self.tab==tab{0}else{2})).on_press(Message::Tab(tab))
    }
    fn section_button<'a>(&self,label:&str,section:Section)->iced::widget::Button<'a,Message>{
        self.btn(text(label.to_owned()).size(13)).padding([8,10]).style(self.button_style(if self.section==section{1}else{2})).on_press(Message::Section(section))
    }
    fn profile_picker(&self)->Element<'_,Message>{
        let mut items=column![].spacing(4);
        if self.settings.web_mode{return items.into();}
        let count=self.settings.identities.iter().filter(|a|a.is_some()).count();
        for (i,identity) in self.settings.identities.iter().enumerate(){
            if let Some(id)=identity{
                let active=i==self.settings.active_profile;
                let label=format!("{}{}",if active&&self.account_verified{"✓  "}else if active{"…  "}else{""},id.label(self.settings.show_email));
                let mut b=self.btn(text(label).size(13)).width(Length::Fill).style(self.button_style(if active{1}else{2}));
                if self.switch_allowed()&&!active&&self.prompt.trim().is_empty(){b=b.on_press(Message::SelectProfile(i));}
                items=items.push(b);
            }
        }
        if count<profiles::COUNT{
            let mut add=self.btn("+ Add account").style(self.button_style(2)).width(Length::Fill);
            if self.switch_allowed()&&self.prompt.trim().is_empty(){add=add.on_press(Message::AddAccount);}
            items=items.push(add);
        }
        if self.discovering_accounts{items=items.push(text("Checking saved accounts…").size(11));}
        items.into()
    }
    fn active_name(&self)->String{
        if self.settings.web_mode{self.settings.gpt_registrations[self.settings.gpt_active].as_ref().map(|r|r.label(self.settings.show_email)).unwrap_or_else(||"Sign in".into())}
        else{self.settings.identities[self.settings.active_profile].as_ref().map(|a|a.label(self.settings.show_email)).unwrap_or_else(||"Sign in".into())}
    }
    fn gpt_account_view(&self)->Element<'_,Message>{
        let active=self.settings.gpt_active;let slot=&self.gpt_slots[active];
        let mut body=column![text("GPT accounts").size(26),text("Each connection uses separate official ChatGPT consent. No Codex credentials are used.").size(13)].spacing(12);
        for (i,reg) in self.settings.gpt_registrations.iter().enumerate(){if let Some(reg)=reg{
            let label=format!("{}{}",if i==active{"✓  "}else{""},reg.label(self.settings.show_email));
            let mut b=self.btn(text(label).size(14)).width(Length::Fill).style(self.button_style(if i==active{1}else{2}));
            if !self.gpt_busy&&i!=active{b=b.on_press(Message::GptSelect(i));}
            body=body.push(b);
        }}
        if let Some(i)=self.settings.gpt_registrations.iter().position(|r|r.is_none()){let mut add=self.btn("+ Add GPT account").style(self.button_style(1));if !self.gpt_busy{add=add.on_press(Message::GptLogin(i));}body=body.push(add);}
        let fresh=slot.session.as_ref().is_some_and(gpt::Session::fresh);
        let mut login=self.btn(if self.settings.gpt_registrations[active].is_some(){"Reconnect with ChatGPT"}else{"Continue with ChatGPT"});
        if !self.gpt_busy&&!fresh{login=login.on_press(Message::GptLogin(active));}
        let mut logout=self.btn("Sign out").style(self.button_style(1));if !self.gpt_busy&&slot.session.is_some(){logout=logout.on_press(Message::GptSignOut);}
        body=body.push(row![login,logout].spacing(8).wrap());
        if !self.gpt_busy&&slot.session.is_none()&&self.settings.gpt_registrations[active].is_some(){body=body.push(self.btn("Forget saved connection").style(self.button_style(2)).on_press(Message::GptForget));}
        if self.gpt_cancel.is_some(){body=body.push(self.btn("Cancel sign-in").style(self.button_style(1)).on_press(Message::GptCancel));}
        body.push(text(if fresh{"Using ChatGPT plan"}else{"Not connected · sign-in required"}).size(14)).push(checkbox("Show email address",self.settings.show_email).on_toggle(Message::ShowEmail)).push(self.btn("Manage ChatGPT usage").style(self.button_style(1)).on_press(Message::GptUsage)).push(text("Preview: authorization tokens stay in memory; chats are saved locally per verified registration. Reconnect after restart or expiry. Eligible accounts and explicit plan permission are required.").size(12)).into()
    }
    fn gpt_history_settings(&self)->Element<'_,Message>{
        let slot=&self.gpt_slots[self.settings.gpt_active];
        let mut pick=self.btn("Choose JSON file").style(self.button_style(1));if !self.gpt_busy{pick=pick.on_press(Message::GptChooseImport);}
        let mut load=self.btn("Import snapshot");if !self.gpt_busy&&slot.session.is_some()&&slot.library_ok&&slot.import_confirm&&!slot.import_path.trim().is_empty(){load=load.on_press(Message::GptImport);}
        let mut input=self.input("Path to conversations.json",&slot.import_path).width(Length::Fill);if !self.gpt_busy{input=input.on_input(Message::GptImportPath);}
        column![text("Browser history import").size(26),text("ChatGPT does not expose website conversations through Sign in with ChatGPT. Export your data, extract the ZIP and select the JSON conversation file. Imports stay local and never update the browser.").size(14),self.btn("How to export ChatGPT data").style(self.button_style(1)).on_press(Message::GptExportHelp),text(format!("Import to: {}",self.active_name())).size(15),row![input,pick].spacing(8).wrap(),checkbox("This export belongs to the selected account",slot.import_confirm).on_toggle(Message::GptImportConfirm),load,text(&slot.status).size(13),text("Selected text branch only. Attachments and tool results are excluded. Limits: 64 MiB export, 32 MiB local library, 120 KB per chat. Sign in to access the local library.").size(12)].spacing(12).into()
    }
    fn gpt_chat_view(&self)->Element<'_,Message>{
        let i=self.settings.gpt_active;let slot=&self.gpt_slots[i];let fresh=slot.session.as_ref().is_some_and(gpt::Session::fresh);
        let mut history=String::new();for message in &slot.history{history.push_str(&message.render());}
        let mut body=column![].spacing(10).height(Length::Fill);
        let imported=slot.selected.as_ref().and_then(|id|slot.library.iter().find(|c|c.id==*id&&c.imported));
        if let Some(chat)=imported{
            body=body.push(row![text(if chat.truncated{"Browser snapshot · shortened"}else{"Browser snapshot · read-only"}).size(13),iced::widget::Space::with_width(Length::Fill),self.btn("Continue as local copy").style(self.button_style(1)).on_press(Message::GptCopyImported),self.btn("Remove local copy").style(self.button_style(2)).on_press(Message::GptDeleteLocal)].spacing(5).wrap());
            return body.push(self.panel(scrollable(text(history).size(self.settings.chat_size)).height(Length::Fill),Length::Fill).height(Length::Fill)).into();
        }
        if !fresh{
            let mut login=self.btn("Continue with ChatGPT");if !self.gpt_busy{login=login.on_press(Message::GptLogin(i));}
            let mut start=column![text("GPT").size(30),text("Chat directly in CodeSpace using your authorized ChatGPT plan.").size(15),login,self.btn("Open ChatGPT website").style(self.button_style(1)).on_press(Message::OpenChatGPT)].spacing(12);
            if self.gpt_cancel.is_some(){start=start.push(self.btn("Cancel sign-in").style(self.button_style(1)).on_press(Message::GptCancel));}
            body=body.push(self.panel(container(start).center_x(Length::Fill).center_y(Length::Fill),Length::Fill).height(Length::Fill));
        }else{
            let content=if history.is_empty(){"How can I help?".to_owned()}else{history};
            body=body.push(self.panel(scrollable(text(content).size(self.settings.chat_size)).height(Length::Fill),Length::Fill).height(Length::Fill));
            let mut refresh=self.btn("Refresh models").style(self.button_style(1));if !self.gpt_busy{refresh=refresh.on_press(Message::GptRefresh);}
            let picker=self.pick(slot.models.clone(),slot.model.clone(),Message::GptModel).placeholder("Choose a model").width(Length::Fill);
            let mut send=self.btn("Send");if !self.gpt_busy&&slot.model.is_some()&&!slot.draft.trim().is_empty(){send=send.on_press(Message::GptSend);}
            let mut input=self.input("Message GPT…",&slot.draft).width(Length::Fill);if !self.gpt_busy{input=input.on_input(Message::GptPrompt).on_submit(Message::GptSend);}
            body=body.push(self.panel(column![row![picker,refresh].spacing(8),row![input,send].spacing(8),text("Using ChatGPT plan · no workspace or shell access").size(12),text(&slot.status).size(13)].spacing(8),Length::Fill));
        }
        body.into()
    }
    fn auth_controls(&self)->Element<'_,Message>{
        let pending=self.login_started.is_some();
        let mut actions=row![].spacing(8);
        if self.ready{
            if pending{
                if self.auth_url.is_some(){actions=actions.push(self.btn("Open sign-in page").on_press(Message::OpenLogin));}
                actions=actions.push(self.btn("Cancel").style(self.button_style(1)).on_press(Message::CancelLogin));
            }else if !self.account_verified{
                actions=actions.push(self.btn("Sign in with ChatGPT").on_press(Message::Login)).push(self.btn("Device code").style(self.button_style(1)).on_press(Message::DeviceLogin));
            }
            actions=actions.push(self.btn("Check login").style(self.button_style(1)).on_press(Message::CheckLogin));
        }
        let mut body=column![].spacing(9);
        if !self.auth_notice.is_empty(){body=body.push(text(&self.auth_notice).size(14));}
        if let Some(code)=&self.device_code{body=body.push(text(format!("Your one-time code: {code}")).size(19).font(iced::Font::MONOSPACE));}
        body.push(actions.wrap()).into()
    }
    fn account_view(&self)->Element<'_,Message>{
        let mut engine=self.input("Codex executable",&self.settings.binary).padding(11);
        if self.session.is_none(){engine=engine.on_input(Message::Binary);}
        let connect=if self.session.is_some(){self.btn("Disconnect").style(self.button_style(1)).on_press(Message::Disconnect)}else{self.btn("Connect").on_press(Message::Connect)};
        let mut content=column![text("Account").size(26),self.profile_picker(),text(if self.account_verified{"Connected"}else{"Not verified in this session"}).size(13),text(&self.account).size(18),text(&self.limits).size(14),
            
            text("Engine").size(17),row![engine,connect].spacing(8),
            checkbox("Connect automatically on launch",self.settings.auto_connect).on_toggle(Message::AutoConnect)].spacing(16);
        if self.ready {
            let mut logout=self.btn("Sign out").style(self.button_style(1));let mut refresh=self.btn("Refresh").style(self.button_style(1));
            if !self.busy&&!self.command_busy&&!self.discovering_accounts&&self.login_started.is_none(){logout=logout.on_press(Message::Logout);refresh=refresh.on_press(Message::Refresh);}
            content=content.push(self.auth_controls()).push(row![logout,refresh].spacing(8).wrap());
        }
        if !self.settings.web_mode{let mut discover=self.btn("Find saved accounts").style(self.button_style(1));if self.switch_allowed(){discover=discover.on_press(Message::DiscoverAccounts);}content=content.push(discover).push(text("Saved account names come from Codex. Inactive accounts are rechecked when selected.").size(12));}

        content.into()
    }
    fn swatch<'a>(&self,hex:&'a str)->iced::widget::Button<'a,Message>{
        let color=appearance::hex(hex).unwrap_or(Color::BLACK);
        let active=if self.color_target{&self.base_draft}else{&self.accent_draft};
        let selected=active.eq_ignore_ascii_case(hex);
        let target=self.color_target;
        button(text(if selected{"✓"}else{" "}).size(15)).width(Length::Fixed(34.0)).height(Length::Fixed(34.0)).padding(0)
            .style(move |theme:&Theme,_|{
                button::Style{background:Some(color.into()),text_color:appearance::contrast_text(color),border:iced::Border{radius:9.0.into(),width:if selected{2.0}else{1.0},color:if selected{theme.palette().text}else{Color::from_rgba(0.5,0.5,0.5,0.5)}},..Default::default()}
            }).on_press(if target{Message::Background(hex.into())}else{Message::Accent(hex.into())})
    }
    fn color_picker(&self)->Element<'_,Message>{
        let mut palette=row![].spacing(6);
        for hex in ["#CC2335","#F43F5E","#F97316","#FACC15","#16A34A","#14B8A6","#06B6D4","#2563EB","#7C3AED","#A855F7","#52525B","#FFFFFF","#000000"]{palette=palette.push(self.swatch(hex));}
        let [h,s,v]=self.picker_hsv;
        let color=appearance::from_hsv(self.picker_hsv);
        let preview=container(text(appearance::hex_string(color)).size(15).color(appearance::contrast_text(color))).center_x(Length::Fill).padding(12).style(move |_|container::Style{background:Some(color.into()),border:iced::Border{radius:10.0.into(),width:1.0,color:Color::from_rgba(0.5,0.5,0.5,0.5)},..Default::default()});
        let hex=if self.color_target{&self.base_draft}else{&self.accent_draft};
        let input=if self.color_target{self.input("#RRGGBB",hex).on_input(Message::BaseDraft).on_submit(Message::ApplyBase)}else{self.input("#RRGGBB",hex).on_input(Message::AccentDraft).on_submit(Message::ApplyAccent)};
        column![row![self.btn("Accent").style(self.button_style(if self.color_target{2}else{0})).on_press(Message::ColorTarget(false)),self.btn("Background").style(self.button_style(if self.color_target{0}else{2})).on_press(Message::ColorTarget(true))].spacing(6),
            palette.wrap(),
            preview,
            text(format!("Hue · {:.0}°",h)).size(13),slider(0.0..=360.0,h,|v|Message::ColorChannel(0,v)).step(1.0_f32),
            text(format!("Saturation · {:.0}%",s*100.0)).size(13),slider(0.0..=1.0,s,|v|Message::ColorChannel(1,v)).step(0.01_f32),
            text(format!("Brightness · {:.0}%",v*100.0)).size(13),slider(0.0..=1.0,v,|v|Message::ColorChannel(2,v)).step(0.01_f32),
            row![input.width(Length::Fill),self.btn("Apply").on_press(if self.color_target{Message::ApplyBase}else{Message::ApplyAccent})].spacing(8)
        ].spacing(8).into()
    }
    fn settings_view(&self)->Element<'_,Message>{
        let groups:[(&str,&[Section]);5]=[
            ("Account",&[Section::Account,Section::Usage,Section::Models]),
            ("App",&[Section::General,Section::Appearance,Section::Workspace,Section::Performance]),
            ("Data & privacy",&[Section::Archive,Section::Data]),
            ("Integrations",&[Section::Plugins,Section::Mcp]),
            ("About",&[Section::Updates,Section::About])
        ];
        let sections=groups.iter().flat_map(|(_,s)|s.iter().copied()).collect::<Vec<_>>();
        let mut menu=column![text("Settings").size(23)].spacing(5);
        for (group,items) in groups{menu=menu.push(container(text(group).size(11)).padding([10,8]));for section in items{menu=menu.push(self.section_button(&section.to_string(),*section).width(Length::Fill));}}
        let narrow=self.window_width/self.settings.ui_scale<1050.0;
        let body:Element<'_,Message>=match self.section{
            Section::Account if self.settings.web_mode=>self.gpt_account_view(),
            Section::Account=>column![self.account_view(),checkbox("Show email address",self.settings.show_email).on_toggle(Message::ShowEmail),text(if self.settings.show_email{self.email.as_str()}else{"Email hidden"}).size(14),text(if self.workspace_name.is_empty(){"Workspace unavailable"}else{self.workspace_name.as_str()}).size(14),text("Credentials are managed by the official Codex engine.").size(12)].spacing(12).into(),
            Section::Usage=>{
                let mut body=column![text("Usage").size(26),text(&self.account).size(15),text(&self.limits).size(14)].spacing(14);
                for (name,remaining,reset) in &self.quota_windows{body=body.push(self.panel(column![text(name).size(17),text(format!("{:.0}% remaining",remaining)).size(20),iced::widget::progress_bar(0.0..=100.0,*remaining),text(reset).size(12)].spacing(9),Length::Fill));}
                let mut refresh=self.btn("Refresh usage");if self.ready&&!self.busy{refresh=refresh.on_press(Message::Refresh);}
                body.push(refresh).push(text("Limits are supplied by Codex; unavailable values are not estimated.").size(12)).into()
            }
            Section::Models=>{
                let efforts=self.model.as_ref().map(|m|m.efforts.clone()).unwrap_or_default();
                let mut refresh=self.btn("Refresh models");if self.ready&&!self.busy{refresh=refresh.on_press(Message::Refresh);}
                let mut body=column![text("Models & reasoning").size(26),checkbox("Refresh models every 5 minutes while connected",self.settings.auto_refresh_models).on_toggle(Message::AutoRefreshModels),text("Default model").size(14),self.pick(self.models.clone(),self.model.clone(),Message::Model).placeholder("Engine default").width(Length::Fill),text("Reasoning effort").size(14),self.pick(efforts,self.effort.clone(),Message::Effort).placeholder("Default").width(Length::Fill),refresh,text(format!("{} models reported by the engine",self.models.len())).size(13)].spacing(12);
                for model in &self.models{body=body.push(self.panel(column![text(&model.label).size(16),text(model.efforts.join(" · ")).size(12)].spacing(4),Length::Fill));}
                body.into()
            }
            Section::General=>column![text("General").size(26),checkbox("Connect automatically",self.settings.auto_connect).on_toggle(Message::AutoConnect),checkbox("Restore last project on launch",self.settings.restore_project).on_toggle(Message::RestoreProject),checkbox("Show connection status",self.settings.show_status).on_toggle(Message::ShowStatus),checkbox("Show sidebar",self.settings.sidebar_visible).on_toggle(Message::SidebarVisible),checkbox("Show console tab",self.settings.show_console).on_toggle(Message::ShowConsole),checkbox("Show model selector in chat",self.settings.show_model_picker).on_toggle(Message::ShowModelPicker),checkbox("Show copy button in chat",self.settings.show_copy).on_toggle(Message::ShowCopy),text("Preferences are saved automatically.").size(12)].spacing(16).into(),
            Section::Performance=>column![text("Performance").size(26),checkbox("Low-power mode",self.settings.low_power).on_toggle(Message::LowPower),text("Initial chat display budget (bytes)").size(14),self.pick(["8000","16000","24000","48000","64000"].map(str::to_owned).to_vec(),Some(self.settings.history_chunk.to_string()),Message::HistoryChunk).width(Length::Fill),text("Idle event interval (ms)").size(14),self.pick(["250","500","1000","1500"].map(str::to_owned).to_vec(),Some(self.settings.idle_poll_ms.to_string()),Message::IdlePoll).width(Length::Fill),text("Active requests keep their faster polling rate. Lower history budgets reduce text layout work; earlier buffered text remains available.").size(13)].spacing(14).into(),
            Section::Archive=>{
                let mut body=column![text("Archived chats").size(26),text("Archive or restore conversations in the official Codex history.").size(13)].spacing(12);
                let mut load=self.btn("Refresh archive");if self.ready{load=load.on_press(Message::LoadArchive(false));}
                let mut archive=self.btn("Archive current chat").style(self.button_style(1));if self.project_ready()&&self.thread.is_some(){archive=archive.on_press(Message::ArchiveCurrent);}
                body=body.push(row![load,archive].spacing(8).wrap());
                if self.archive_loaded&&self.archived.is_empty(){body=body.push(text("No archived chats found."));}
                for c in &self.archived{let mut restore=self.btn("Restore").style(self.button_style(1));if self.ready&&!self.busy{restore=restore.on_press(Message::RestoreChat(c.id.clone()));}body=body.push(self.panel(row![text(&c.label).width(Length::Fill),restore].spacing(8),Length::Fill));}
                if self.archive_cursor.is_some(){body=body.push(self.btn("Load more").on_press(Message::LoadArchive(true)));}
                body.into()
            }
            Section::Data if self.settings.web_mode=>self.gpt_history_settings(),
            Section::Data=>column![text("Local data & privacy").size(26),text("CodeSpace preferences and imported wallpaper stay in the local configuration directory. Codex manages its own account credentials and conversation history.").size(14),checkbox("Remember recent projects",self.settings.remember_projects).on_toggle(Message::RememberProjects),text(format!("{} recent projects",self.settings.recent.len())).size(14),row![self.btn("Open local settings folder").on_press(Message::OpenConfig),self.btn("Clear recent projects").style(self.button_style(1)).on_press(Message::ClearRecent)].spacing(8).wrap(),self.btn("Copy current buffered chat").style(self.button_style(1)).on_press(Message::CopyChat),text("Clearing recent projects does not delete project files or Codex chats. Server-side privacy and account controls remain in the official service.").size(13)].spacing(14).into(),
            Section::Plugins=>{
                let mut refresh=self.btn("Load installed plugins");if self.ready&&!self.busy{refresh=refresh.on_press(Message::RefreshPlugins);}
                let mut body=column![text("Installed plugins").size(26),refresh,text(&self.integration_status).size(13)].spacing(12);
                for item in &self.plugins{body=body.push(self.panel(text(item).size(14),Length::Fill));}
                body.push(text("Inventory only. No automatic installation or permission changes.").size(12)).into()
            }
            Section::Mcp=>{
                let mut refresh=self.btn("Load MCP servers");if self.ready&&!self.busy{refresh=refresh.on_press(Message::RefreshMcp);}
                let mut body=column![text("MCP servers").size(26),refresh,text(&self.integration_status).size(13)].spacing(12);
                for item in &self.mcp_servers{body=body.push(self.panel(text(item).size(14),Length::Fill));}
                body.push(text("Reports server names, tool counts and authentication status. Tool execution and authorization are not changed here.").size(12)).into()
            }
            Section::About=>column![text("CodeSpace").size(28),text(concat!("Version ",env!("CARGO_PKG_VERSION"))).size(17),text(format!("{} · {}",std::env::consts::OS,std::env::consts::ARCH)),text(if self.ready{"Codex engine connected"}else{"Codex engine disconnected"}),text("Unofficial native client · Rust + Iced · MIT"),self.btn("Copy diagnostics").on_press(Message::CopyDiagnostics),text("Diagnostics exclude credentials, email, project paths and chat content.").size(12)].spacing(14).into(),
            Section::Appearance=>{
                let mut choose=self.btn("Browse…").style(self.button_style(1));if !self.picker_busy&&!self.photo_busy{choose=choose.on_press(Message::Pick(false));}
                let mut import=self.btn("Apply photo");if !self.photo_busy&&!self.photo_path.trim().is_empty(){import=import.on_press(Message::ImportPhoto);}
                let mut remove=self.btn("Remove photo").style(self.button_style(1));if !self.photo_busy{remove=remove.on_press(Message::RemovePhoto);}
                column![text("Appearance").size(26),text("Colors").size(17),
                    row![self.btn("White").style(self.button_style(if self.settings.background=="White"{0}else{1})).on_press(Message::Background("White".into())),
                        self.btn("Gray").style(self.button_style(if self.settings.background=="Gray"{0}else{1})).on_press(Message::Background("Gray".into())),
                        self.btn("Black").style(self.button_style(if self.settings.background=="Black"{0}else{1})).on_press(Message::Background("Black".into()))].spacing(8).wrap(),
                    self.color_picker(),
                    text("Layout").size(17),row![self.btn("Compact").on_press(Message::Preset("Compact".into())),self.btn("Balanced").on_press(Message::Preset("Balanced".into())),self.btn("Spacious").on_press(Message::Preset("Spacious".into()))].spacing(8).wrap(),text("Panel color").size(13),self.pick(["Auto","White","Mist","Ivory","Gray","Graphite","Black"].map(str::to_owned).to_vec(),Some(self.settings.panel_color.clone()),Message::PanelColor).width(Length::Fill),text(format!("Control padding · {:.0} px",self.settings.button_padding)),slider(6.0..=16.0,self.settings.button_padding,Message::ButtonPadding).step(1.0_f32),text(format!("Border thickness · {:.1} px",self.settings.border_width)),slider(0.0..=3.0,self.settings.border_width,Message::BorderWidth).step(0.5_f32),
                    text(format!("Interface scale · {:.0}%",self.settings.ui_scale*100.0)),slider(0.85..=1.25,self.settings.ui_scale,Message::UiScale).step(0.05_f32),
                    text(format!("Chat text · {:.0} px",self.settings.chat_size)),slider(12.0..=22.0,self.settings.chat_size,Message::ChatSize).step(1.0_f32),
                    self.pick(["System","Monospace"].map(str::to_owned).to_vec(),Some(self.settings.font_family.clone()),Message::FontFamily).width(Length::Fill),
                    text(format!("Sidebar width · {:.0} px",self.settings.sidebar_width)),slider(210.0..=340.0,self.settings.sidebar_width,Message::SidebarWidth).step(5.0_f32),
                    text(format!("Layout spacing · {:.0} px",self.settings.spacing)),slider(6.0..=24.0,self.settings.spacing,Message::Spacing).step(1.0_f32),
                    text(format!("Button rounding · {:.0} px",self.settings.button_radius)),slider(0.0..=24.0,self.settings.button_radius,Message::ButtonRadius).step(1.0_f32),
                    text(format!("Input rounding · {:.0} px",self.settings.input_radius)),slider(0.0..=24.0,self.settings.input_radius,Message::InputRadius).step(1.0_f32),
                    checkbox("Panel borders",self.settings.borders).on_toggle(Message::Borders),
                    checkbox("Show sidebar",self.settings.sidebar_visible).on_toggle(Message::SidebarVisible),
                    checkbox("Always show connection status",self.settings.show_status).on_toggle(Message::ShowStatus),
                    text(format!("Panel opacity · {:.0}%",self.settings.opacity*100.0)),slider(0.65..=1.0,self.settings.opacity,Message::Opacity).step(0.01_f32),
                    text(format!("Corner radius · {:.0} px",self.settings.radius)),slider(0.0..=24.0,self.settings.radius,Message::Radius).step(1.0_f32),
                    text("Wallpaper").size(17),text(if self.settings.photo{"A local wallpaper is saved."}else{"PNG, JPEG or WebP · up to 32 MB"}).size(13),
                    row![self.input("Image path",&self.photo_path).on_input(Message::PhotoPath).padding(10).width(Length::Fill),choose].spacing(8),
                    row![import,remove].spacing(8),
                    self.pick(["Cover","Contain","Stretch"].map(str::to_owned).to_vec(),Some(self.settings.photo_fit.clone()),Message::PhotoFit).width(Length::Fill),
                    text(format!("Photo blur · {:.0} px",self.settings.blur)),slider(0.0..=30.0,self.settings.blur,Message::Blur).step(1.0_f32),
                    text(format!("Photo dimming · {:.0}%",self.settings.dim*100.0)),slider(0.0..=0.8,self.settings.dim,Message::Dim).step(0.01_f32),
                    text(format!("Photo saturation · {:.0}%",self.settings.photo_saturation*100.0)),slider(0.0..=1.5,self.settings.photo_saturation,Message::PhotoSaturation).step(0.05_f32),checkbox("Low-power mode (no photo or translucent panels)",self.settings.low_power).on_toggle(Message::LowPower),
                    row![self.btn("Reset appearance").style(self.button_style(1)).on_press(Message::ResetAppearance)].spacing(8)
                ].spacing(12).into()
            }
            Section::Workspace=>column![text("Workspace").size(26),text("Project folder").size(16),
                text(self.cwd.as_deref().unwrap_or("No project selected")).size(14),
                text("Current chat name").size(14),row![self.input("New name",&self.rename_draft).on_input(Message::RenameDraft).width(Length::Fill),self.btn("Rename").on_press(Message::RenameCurrent)].spacing(8),
                row![self.btn("Choose folder").on_press(Message::Pick(true)),self.btn("Open folder").style(self.button_style(1)).on_press(Message::OpenFolder)].spacing(8),
                checkbox("Allow changes inside selected project (network off)",self.workspace_write).on_toggle(Message::Write),
                text("Read-only by default. Workspace write access must be enabled for each session. Unsupported escalation requests are declined.").size(13)].spacing(14).into(),
            Section::Updates=>{
                let mut check=self.btn("Check for updates");if !self.update_busy&&!self.update_installed{check=check.on_press(Message::CheckUpdates);}let mut install=self.btn("Download & install");if self.available_update.is_some()&&self.can_install(){install=install.on_press(Message::InstallUpdate);}let restart=if self.update_installed{self.btn("Restart now").on_press(Message::RestartUpdated)}else{self.btn("Restart now")};
                column![text("Updates").size(26),text(concat!("CodeSpace ",env!("CARGO_PKG_VERSION"))).size(19),text(if self.settings.preview_updates{"Preview channel"}else{"Stable channel"}).size(13),checkbox("Check automatically at launch and every hour",self.settings.auto_check_updates).on_toggle(Message::AutoCheckUpdates),checkbox("Install updates automatically when idle",self.settings.auto_install_updates).on_toggle(Message::AutoInstallUpdates),checkbox("Include preview releases",self.settings.preview_updates).on_toggle(Message::PreviewUpdates),
                    text(&self.update_status).size(15),row![check,install,restart,self.btn("Open releases").style(self.button_style(1)).on_press(Message::OpenReleases)].spacing(8).wrap(),
                    text("Updates verify the GitHub SHA-256 digest, replace the same AppImage and restart automatically. One non-executable rollback copy is kept in private settings. Finish active work and clear unsent drafts before installing. No sudo.").size(13)].spacing(16).into()
            }
        };
        let content=self.panel(scrollable(body).height(Length::Fill),Length::Fill).height(Length::Fill);
        if narrow{column![self.pick(sections,Some(self.section),Message::Section).width(Length::Fill),content].spacing(10).height(Length::Fill).into()}else{row![self.panel(scrollable(menu).height(Length::Fill),Length::Fixed(205.0)).height(Length::Fill),content].spacing(12).height(Length::Fill).into()}
    }
    fn view(&self)->Element<'_,Message> {
        if self.update_installing{return container(column![text("Updating CodeSpace").size(28),text(&self.update_status).size(15),text("The window will restart automatically after verification.").size(13)].spacing(14)).center_x(Length::Fill).center_y(Length::Fill).into();}
        let mut choose=self.btn("…").style(self.button_style(1)).padding(10);
        if !self.picker_busy&&!self.busy&&!self.command_busy{choose=choose.on_press(Message::Pick(true));}
        let mut use_project=self.btn("Open project").width(Length::Fill).style(self.button_style(1));
        if self.ready&&self.account_verified&&!self.busy&&!self.command_busy{use_project=use_project.on_press(Message::UseProject);}
        let mut new_chat=self.btn("+  New chat").padding(12).width(Length::Fill);if self.project_ready(){new_chat=new_chat.on_press(Message::NewChat);}
        let mut sidebar=column![text("CodeSpace").size(25),
            new_chat,
            row![self.input("Project folder",&self.project).padding(10).on_input(Message::Project).width(Length::Fill),choose].spacing(5),use_project].spacing(10);
        if !self.settings.recent.is_empty(){sidebar=sidebar.push(self.pick(self.settings.recent.clone(),None::<String>,Message::Recent).placeholder("Recent projects").width(Length::Fill));}
        sidebar=sidebar.push(self.input("Search chats",&self.search).padding(10).on_input(Message::Search));
        let mut chats=column![].spacing(4);
        let search=self.search.to_lowercase();
        for c in &self.chats {
            if !search.is_empty()&&!c.label.to_lowercase().contains(&search){continue;}
            let active=self.thread.as_deref()==Some(c.id.as_str());
            let mut b=self.btn(text(&c.label).size(13)).padding(10).width(Length::Fill).style(self.button_style(if active{1}else{2}));
            if self.can_open_chat(){b=b.on_press(Message::SelectChat(c.clone()));}chats=chats.push(b);
        }
        if self.chat_cursor.is_some(){let mut more=self.btn("Load more chats");if self.can_open_chat(){more=more.on_press(Message::MoreChats);}chats=chats.push(more);}
        let mut refresh=self.btn("Refresh local chats").style(self.button_style(1));if self.can_open_chat(){refresh=refresh.on_press(Message::RefreshChats);}
        sidebar=sidebar.push(row![refresh,self.btn("Cloud").style(self.button_style(2)).on_press(Message::OpenCloudCodex)].spacing(6).wrap()).push(scrollable(chats).height(Length::Fill))
            .push(row![self.btn(text(self.active_name()).size(13)).style(self.button_style(2)).width(Length::Fill).on_press(Message::Section(Section::Account)),self.btn("Settings").style(self.button_style(1)).on_press(Message::Section(Section::Appearance))].spacing(6));
        if self.settings.web_mode{
            let slot=&self.gpt_slots[self.settings.gpt_active];
            let mut new=self.btn("+ New chat").width(Length::Fill);if !self.gpt_busy{new=new.on_press(Message::GptNew);}
            let mut history=column![].spacing(4);let filter=slot.search.to_lowercase();
            for chat in &slot.library{
                if !filter.is_empty()&&!chat.title.to_lowercase().contains(&filter){continue;}
                let label=if chat.imported{format!("Browser · {}",chat.title)}else{chat.title.clone()};
                let mut b=self.btn(text(label).size(13)).width(Length::Fill).style(self.button_style(if slot.selected.as_ref()==Some(&chat.id){1}else{2}));
                if !self.gpt_busy&&slot.draft.trim().is_empty(){b=b.on_press(Message::GptOpen(chat.id.clone()));}
                history=history.push(b);
            }
            sidebar=column![text("CodeSpace").size(25),new,self.input("Search chats",&slot.search).on_input(Message::GptSearch),self.btn("Import browser chats").style(self.button_style(1)).on_press(Message::Section(Section::Data)),scrollable(history).height(Length::Fill),row![self.btn(text(self.active_name()).size(13)).style(self.button_style(2)).width(Length::Fill).on_press(Message::Section(Section::Account)),self.btn("Settings").style(self.button_style(1)).on_press(Message::Section(Section::Appearance))].spacing(6)].spacing(10);
        }
        let compact=self.compact();
        let sidebar=self.panel(sidebar,if compact{Length::Fill}else{Length::Fixed(self.settings.sidebar_width)}).height(Length::Fill);
        let mut tabs=row![self.btn("☰").style(self.button_style(2)).on_press(Message::ToggleSidebar)].spacing(6);
        let mut codex=self.btn("Codex").style(self.button_style(if self.settings.web_mode{2}else{0}));let mut gpt=self.btn("GPT").style(self.button_style(if self.settings.web_mode{0}else{2}));if self.switch_allowed(){codex=codex.on_press(Message::SwitchMode(false));gpt=gpt.on_press(Message::SwitchMode(true));}tabs=tabs.push(codex).push(gpt);
        if self.tab==Tab::Settings {tabs=tabs.push(self.btn("Back to chat").style(self.button_style(1)).on_press(Message::Tab(Tab::Chat)));}
        else if !self.settings.web_mode {tabs=tabs.push(self.nav("Chat",Tab::Chat)).push(self.nav("Changes",Tab::Changes));if self.settings.show_console{tabs=tabs.push(self.nav("Console",Tab::Terminal));}}
        let mut center=column![tabs.wrap()].spacing(self.settings.spacing).width(Length::Fill).height(Length::Fill);
        let quiet=matches!(self.status.as_str(),"Engine connected."|"Chat ready."|"Turn: completed"|"Project selected. Start or resume a chat."|"Start the local Codex engine.");
        if self.settings.show_status||!quiet {center=center.push(text(&self.status).size(12));}
        if let Some(a)=self.approvals.front(){
            let mut yes=self.btn("Approve once");if a.allow{yes=yes.on_press(Message::Approve(a.id.clone(),true));}
            center=center.push(self.panel(column![text("Review requested file change").size(17),scrollable(text(&a.description).size(12)).height(Length::Fixed(150.0)),row![yes,self.btn("Decline").style(self.button_style(1)).on_press(Message::Approve(a.id.clone(),false))].spacing(8)].spacing(8),Length::Fill));
        }
        match self.tab{
            Tab::Chat if self.settings.web_mode=>{center=center.push(self.gpt_chat_view());}
            Tab::Chat=>{
                if self.transcript.is_empty(){
                    let mut start=column![text(if !self.ready{"Connect to Codex"}else if !self.account_verified{"Connect your account"}else if self.thread.is_some(){"What shall we build?"}else{"New conversation"}).size(29)].spacing(13);
                    if !self.ready{start=start.push(self.btn("Connect to Codex").on_press(Message::Connect));}else if !self.account_verified{start=start.push(self.auth_controls()).push(self.btn("Account settings").style(self.button_style(2)).on_press(Message::Section(Section::Account)));}else if self.cwd.is_none(){start=start.push(self.btn("Open project").on_press(Message::Pick(true)));}else if self.thread.is_none()&&self.project_ready(){start=start.push(self.btn("New chat").on_press(Message::NewChat));}
                    center=center.push(self.panel(container(start).center_x(Length::Fill).center_y(Length::Fill),Length::Fill).height(Length::Fill));
                }else{
                    let mut cut=self.transcript.len().saturating_sub(self.transcript_limit);
                    while !self.transcript.is_char_boundary(cut){cut+=1;}
                    let mut tools=row![].spacing(8);
                    if cut>0{tools=tools.push(self.btn("Show earlier").style(self.button_style(1)).on_press(Message::MoreHistory));}
                    if self.settings.show_copy{tools=tools.push(iced::widget::Space::with_width(Length::Fill)).push(self.btn("Copy").style(self.button_style(1)).on_press(Message::CopyChat));}
                    center=center.push(self.panel(column![tools,scrollable(text(&self.transcript[cut..]).size(self.settings.chat_size).font(if self.settings.font_family=="Monospace"{iced::Font::MONOSPACE}else{iced::Font::DEFAULT})).height(Length::Fill)].spacing(8),Length::Fill).height(Length::Fill));
                }
                let efforts=self.model.as_ref().map(|m|m.efforts.clone()).unwrap_or_default();
                let model=self.pick(self.models.clone(),self.model.clone(),Message::Model).placeholder("Default model").width(Length::Fill);
                let effort=self.pick(efforts,self.effort.clone(),Message::Effort).placeholder("Default effort").width(Length::Fill);
                let mut send=self.btn("Send").padding(13);if self.project_ready()&&self.thread.is_some()&&!self.prompt.trim().is_empty(){send=send.on_press(Message::Send);}
                let mut stop=self.btn("Stop").style(self.button_style(1)).padding(13);if self.turn.is_some(){stop=stop.on_press(Message::Stop);}
                if self.account_verified{center=center.push(self.panel(column![
                    if self.settings.show_model_picker{column![row![model,effort].spacing(8)]}else{column![]},
                    row![self.input("Describe your task…",&self.prompt).on_input(Message::Prompt).on_submit(Message::Send).padding(13).width(Length::Fill),send,stop].spacing(8),
                    checkbox("Allow workspace changes (network off)",self.workspace_write).on_toggle(Message::Write)
                ].spacing(10),Length::Fill));}
            }
            Tab::Changes=>{
                let body=if self.diff.is_empty(){"No changes reported for this turn."}else{&self.diff};
                center=center.push(self.panel(column![text("File changes").size(24),scrollable(text(body).font(iced::Font::MONOSPACE).size(13)).height(Length::Fill)].spacing(12),Length::Fill).height(Length::Fill));
            }
            Tab::Terminal=>{
                let body=if self.output.is_empty(){"Command output appears here."}else{&self.output};
                let mut run=self.btn("Run");if self.project_ready()&&!self.command.trim().is_empty(){run=run.on_press(Message::RunCommand);}
                center=center.push(self.panel(column![text("Command console").size(24),text("Read-only sandbox · no interactive shell · 15 s timeout").size(13),scrollable(text(body).font(iced::Font::MONOSPACE).size(13)).height(Length::Fill),row![self.input("Command and arguments",&self.command).on_input(Message::Command).on_submit(Message::RunCommand).padding(10).width(Length::Fill),run].spacing(8)].spacing(12),Length::Fill).height(Length::Fill));
            }
            Tab::Settings=>center=center.push(self.settings_view()),
        }
        let foreground=if compact&&self.compact_drawer {
            container(column![self.btn("Back").style(self.button_style(2)).on_press(Message::ToggleSidebar),sidebar].spacing(6)).padding(self.settings.spacing).width(Length::Fill).height(Length::Fill)
        }else{
            let mut layout=row![].spacing(self.settings.spacing);
            if !compact&&self.settings.sidebar_visible{layout=layout.push(sidebar);}
            layout=layout.push(center);
            container(layout).padding(self.settings.spacing).width(Length::Fill).height(Length::Fill)
        };
        if let Some(handle)=self.photo_handle.as_ref().filter(|_|self.settings.photo&&!self.settings.low_power){
            stack![image(handle.clone()).width(Length::Fill).height(Length::Fill).content_fit(match self.settings.photo_fit.as_str(){"Contain"=>iced::ContentFit::Contain,"Stretch"=>iced::ContentFit::Fill,_=>iced::ContentFit::Cover}),foreground].width(Length::Fill).height(Length::Fill).into()
        }else{foreground.into()}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn text_limit_preserves_utf8(){let mut s=String::new();append(&mut s,"абвгд",5);assert!(s.len()<=5);assert!(s.ends_with('д'));}
    #[test] fn pending_signin_preserves_profile_preferences(){
        let mut s=Space::default();s.settings=Settings::default();
        s.settings.identities[0]=profiles::Identity::from_response(&json!({"account":{"type":"chatgpt","email":"test@example.invalid","planType":"plus"}}));
        s.settings.recent.push("/test/project".into());
        s.login_started=Some(Instant::now());s.login_id=Some("login-test".into());s.pending.insert(12,(Pending::Account,Instant::now()));
        s.frame(json!({"id":12,"result":{"account":null,"requiresOpenaiAuth":true}}));
        assert!(s.settings.identities[0].is_some());assert_eq!(s.settings.recent,vec!["/test/project"]);assert!(s.login_started.is_some());assert!(!s.account_verified);
    }
    #[test] fn browser_callback_discards_stale_account_read(){
        let mut s=Space::default();s.settings=Settings::default();
        s.login_started=Some(Instant::now());s.login_id=Some("test".into());s.pending.insert(22,(Pending::Account,Instant::now()));
        s.notify("account/login/completed",&json!({"loginId":"test","success":true}));
        assert!(s.login_started.is_none());assert!(!s.pending.contains_key(&22));
        s.frame(json!({"id":22,"result":{"account":null}}));
        assert!(s.auth_notice.contains("Checking account"));
    }
    #[test] fn default_is_read_only(){let s=Space::default();assert_eq!(s.sandbox()["type"],"readOnly");}
    #[test] fn history_formats_messages(){let t=json!({"turns":[{"items":[{"type":"userMessage","content":[{"type":"text","text":"Hello"}]},{"type":"agentMessage","text":"World"}]}]});let h=history(&t);assert!(h.contains("Hello")&&h.contains("World"));}
}
