mod codex;
mod settings;
mod storage;
mod profiles;
mod projects;
mod appearance;
mod updates;
mod prompt_io;
mod chat_ui;
mod activity;

use iced::{widget::{button, checkbox, column, container, pick_list, row, scrollable, slider, text, text_input, text_editor, image, stack}, Color, Element, Length, Subscription, Task, Theme};
use serde_json::{json, Value};
use std::{collections::{HashMap, VecDeque}, process::Command, sync::mpsc, time::{Duration, Instant}};
use settings::Settings;

const MAX_TEXT: usize = 180_000;
const MAX_PROMPT:usize=512*1024;
fn prompt_fits(s:&str)->bool{s.len()<=MAX_PROMPT}
fn quota_label(minutes:i64)->String{match minutes{300=>"5-hour".into(),10080=>"Weekly".into(),m if m>=1440=>format!("{} day window",m/1440),m if m>=60=>format!("{} hour window",m/60),m=>format!("{m} minute window")}}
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
enum Tab { Chat, Projects, Changes, Terminal, Settings }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section { Account, Usage, Models, General, Appearance, Workspace, Performance, Archive, Data, Plugins, Mcp, Updates, About }
impl std::fmt::Display for Section {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str(match self{Self::Account=>"Account & login",Self::Usage=>"Usage",Self::Models=>"Models & reasoning",Self::General=>"General",Self::Appearance=>"Appearance",Self::Workspace=>"Workspace",Self::Performance=>"Performance",Self::Archive=>"Archive",Self::Data=>"Local data & privacy",Self::Plugins=>"Installed plugins",Self::Mcp=>"MCP servers",Self::Updates=>"Updates",Self::About=>"About & diagnostics"})}
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending { PluginChange, DeleteChat, Init, Account, Login, CancelLogin, Logout, Models, Limits, List, New, Resume, History, Turn, Stop, Command, Archived, ArchiveChat, RestoreChat, RenameChat, Plugins, Mcp }
#[derive(Debug,Clone,PartialEq,Eq)]
enum ContextTarget{Chat(String),Project(String)}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum ContextStage{Menu,Rename,Delete}
struct ContextMenu{target:ContextTarget,stage:ContextStage,draft:String}
struct Approval { id:Value, description:String, allow:bool, permission:bool, grant:Option<Value>, preview:String }
#[derive(Debug,Clone)]enum PluginAction{Install(String),Uninstall(String),Toggle(String,bool)}
struct Space {
    context:Option<ContextMenu>,mutation_target:Option<String>,
    account_verified:bool, discovering_accounts:bool, adding_account:bool,
    auth_check_at:Instant,login_started:Option<Instant>,device_code:Option<String>,auth_notice:String,
    project_id:Option<String>,roots:Vec<String>,project_name:String,project_roots:Vec<String>,project_edit:Option<String>,folder_name:String,send_on_start:bool,
    settings:Settings, project:String, cwd:Option<String>, session:Option<codex::Session>,
    next:u64, pending:HashMap<u64,(Pending,Instant)>, ready:bool, status:String,
    account:String, auth_url:Option<String>, login_id:Option<String>, limits:String,
    models:Vec<Model>, model:Option<Model>, effort:Option<String>,
    chats:Vec<Chat>, chat_cursor:Option<String>, chat_append:bool, thread:Option<String>, turn:Option<String>, busy:bool,
    approvals:VecDeque<Approval>, proposed:HashMap<String,String>,
    prompt:String, prompt_editor:text_editor::Content, sent_prompt:Option<String>, prompt_epoch:u64,prompt_loading:bool,prompt_notice:String, transcript:String, conversation:chat_ui::Conversation, follow_chat:bool, scroll_latest:bool, activity:activity::Activity, details_follow:bool, details_dirty:bool, details_jump:bool, console_follow:bool, console_dirty:bool, console_jump:bool, output:String, diff:String, streamed:bool,
    workspace_write:bool, workspace_network:bool, network_confirm:bool, development_mode:bool, development_confirm:bool, permissions_expanded:bool, tab:Tab, command:String, command_busy:bool, dirty:Option<Instant>,
    email:String, workspace_name:String, quota_windows:Vec<(String,f32,String)>, archived:Vec<Chat>, archive_cursor:Option<String>, archive_append:bool, archive_loaded:bool, rename_draft:String, plugins:Vec<chat_ui::Plugin>, plugin_confirm:Option<PluginAction>, plugin_search:String, mcp_servers:Vec<String>, integration_status:String,
    accent_draft:String, base_draft:String,
    ui_theme:Theme, color_target:bool, picker_hsv:[f32;3], window_width:f32, compact_drawer:bool, transcript_limit:usize,
    section:Section, search:String, photo_path:String, photo_handle:Option<image::Handle>, photo_busy:bool, photo_dirty:bool, photo_changed:Option<Instant>, picker_busy:bool, update_busy:bool, update_status:String,
    available_update:Option<updates::Release>, update_installed:bool, update_installing:bool, model_refresh_at:Instant, model_pages:Vec<Model>, model_default:Option<String>, model_cursor:Option<String>, model_page_count:usize,
}
impl Default for Space {
    fn default()->Self {
        let settings=Settings::load();
        let project=String::new();
        let accent_draft=appearance::hex_string(appearance::accent(&settings.accent));
        let base_draft=appearance::hex_string(appearance::base(&settings.background));
        let ui_theme=appearance::theme(&settings);
        let picker_hsv=appearance::hsv(appearance::accent(&settings.accent));
        let history_chunk=settings.history_chunk;
        Self {context:None,mutation_target:None,account_verified:false,discovering_accounts:false,adding_account:false,auth_check_at:Instant::now(),login_started:None,device_code:None,auth_notice:String::new(),project_id:None,roots:vec![],project_name:String::new(),project_roots:vec![],project_edit:None,folder_name:String::new(),send_on_start:false,settings, project, cwd:None, session:None, next:1, pending:HashMap::new(), ready:false,
            status:"Start the local Codex engine.".into(), account:"Not connected".into(), auth_url:None, login_id:None, limits:"Unavailable".into(),
            models:vec![],model:None,effort:None,chats:vec![],chat_cursor:None,chat_append:false,thread:None,turn:None,busy:false,
            approvals:VecDeque::new(),proposed:HashMap::new(),prompt:String::new(),prompt_editor:text_editor::Content::new(),sent_prompt:None,prompt_epoch:0,prompt_loading:false,prompt_notice:String::new(),transcript:String::new(),conversation:chat_ui::Conversation::default(),follow_chat:true,scroll_latest:false,activity:activity::Activity::default(),details_follow:true,details_dirty:false,details_jump:false,console_follow:true,console_dirty:false,console_jump:false,output:String::new(),diff:String::new(),streamed:false,
            workspace_write:false,workspace_network:false,network_confirm:false,development_mode:false,development_confirm:false,permissions_expanded:false,tab:Tab::Chat,command:String::new(),command_busy:false,dirty:None,
            email:String::new(),workspace_name:String::new(),quota_windows:vec![],archived:vec![],archive_cursor:None,archive_append:false,archive_loaded:false,rename_draft:String::new(),plugins:vec![],plugin_confirm:None,plugin_search:String::new(),mcp_servers:vec![],integration_status:"Not loaded".into(),
            accent_draft,base_draft,ui_theme,color_target:false,picker_hsv,window_width:1220.0,compact_drawer:false,transcript_limit:history_chunk,section:Section::Appearance,search:String::new(),photo_path:String::new(),photo_handle:None,photo_busy:false,photo_dirty:false,photo_changed:None,picker_busy:false,update_busy:false,update_status:"Checking is enabled by default.".into(),available_update:None,update_installed:false,update_installing:false,model_refresh_at:Instant::now(),model_pages:vec![],model_default:None,model_cursor:None,model_page_count:0 }
    }
}
#[derive(Debug, Clone)]
enum Message {
    TogglePermissions, ScrollConsole(f32), LatestConsole, CopyConsole, ToggleActivity, ScrollDetails(f32), LatestDetails, ScrollChat(f32), LatestChat, CopyBubble(String), Zoom(i32), PluginSearch(String), PluginChoose(PluginAction), PluginConfirm, PluginCancel,
    Context(ContextTarget), CloseContext, ContextRename, ContextDraft(String), ContextSave, ContextArchive, ContextDelete, ContextConfirm,
    Binary(String), Project(String), Connect, Disconnect, Tick, Refresh, Login, DeviceLogin, CheckLogin, OpenLogin, CancelLogin, Logout,
    UseProject, Recent(String), NewChat, SelectChat(Chat), Model(Model), Effort(String), Write(bool), Network(bool), NetworkConfirm, NetworkCancel, Development(bool), DevelopmentConfirm, DevelopmentCancel,
    PromptEdit(text_editor::Action), PastePrompt, LoadPrompt, PromptClipboard(u64,Option<String>), PromptLoaded(u64,Result<Option<String>,String>), Send, Stop, Approve(Value,bool), Tab(Tab), Command(String), RunCommand,
    Opacity(f32), Radius(f32), Accent(String), LowPower(bool), Save,
    ButtonRadius(f32), InputRadius(f32), SidebarWidth(f32), UiScale(f32), ChatSize(f32), Spacing(f32), Borders(bool), SidebarVisible(bool), PhotoFit(String), FontFamily(String), ShowStatus(bool), AccentDraft(String), BaseDraft(String), ApplyAccent, ApplyBase,
    RestoreProject(bool), ShowEmail(bool), HistoryChunk(String), IdlePoll(String), LoadArchive(bool), ArchiveCurrent, RestoreChat(String), RenameDraft(String), RenameCurrent, RefreshPlugins, RefreshMcp, OpenConfig, ClearRecent, CopyDiagnostics,
    PanelColor(String), ButtonPadding(f32), BorderWidth(f32), PhotoSaturation(f32), RememberProjects(bool), ShowCopy(bool), ShowModelPicker(bool), ShowConsole(bool), Preset(String),
    RefreshChats, MoreChats, OpenCloudCodex, GeneralChat, ProjectName(String), FolderName(String), AddRoot, DropRoot(usize), CreateFolder, SaveProject, OpenProject(String), EditProject(String), RemoveProject(String), NewProject,
    SelectProfile(usize), AddAccount, DiscoverAccounts, AccountsDiscovered(Vec<(usize,Result<Option<profiles::Identity>,String>)>),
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
            None=>{self.status="Codex engine is disconnected. Reconnect in Settings → Account.".into();false}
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
    fn restore_project_selection(&mut self){}
    fn list(&mut self) {
        if !self.account_verified||self.pending.values().any(|(p,_)|*p==Pending::List){return;}
        self.chat_append=false;
        self.rpc(Pending::List,"thread/list",json!({"limit":100,"currentAccountOnly":true,"sortKey":"updated_at","sortDirection":"desc"}));
    }
    fn can_open_chat(&self)->bool{self.ready&&self.account_verified&&!self.busy&&!self.command_busy&&!self.chat_mutation_pending()&&!self.update_installing&&self.prompt.trim().is_empty()}
    fn clear_prompt(&mut self){self.prompt.clear();self.prompt_editor=text_editor::Content::new();self.sent_prompt=None;self.prompt_epoch=self.prompt_epoch.wrapping_add(1);self.prompt_loading=false;self.prompt_notice.clear();}
    fn restore_failed_prompt(&mut self){if let Some(p)=self.sent_prompt.take(){if self.prompt.trim().is_empty(){self.prompt_editor=text_editor::Content::with_text(&p);self.prompt=p;}}}
    fn recover_connection(&mut self){let draft=if self.prompt.trim().is_empty(){self.sent_prompt.take().unwrap_or_default()}else{self.prompt.clone()};self.disconnect();if !draft.is_empty(){self.prompt_editor=text_editor::Content::with_text(&draft);self.prompt=draft;self.prompt_notice="Draft kept. Reconnect the same account before sending.".into();}}
    fn can_edit_prompt(&self)->bool{self.ready&&self.account_verified&&!self.update_installing&&!self.discovering_accounts&&!self.send_on_start&&self.sent_prompt.is_none()&&!self.prompt_loading}
    fn edit_prompt(&mut self,action:text_editor::Action){
        if !self.can_edit_prompt(){self.prompt_notice="Codex is connecting or submitting a message. Your draft is unchanged.".into();return;}
        if let text_editor::Action::Edit(text_editor::Edit::Paste(value))=&action{
            let selected=self.prompt_editor.selection().map_or(0,|s|s.len());
            if self.prompt.len().saturating_sub(selected).saturating_add(value.len())>MAX_PROMPT{
                self.prompt_notice="Paste exceeds 512 KiB. Your draft was preserved.".into();return;
            }
        }
        let editing=action.is_edit();
        self.prompt_editor.perform(action);
        if editing{
            let value=self.prompt_editor.text();
            // The editor exposes a terminal newline even for an empty buffer.
            let value=value.strip_suffix('\n').unwrap_or(&value);
            if prompt_fits(value){self.prompt=value.to_owned();self.prompt_notice.clear();}
            else{self.prompt_editor=text_editor::Content::with_text(&self.prompt);self.prompt_notice="Message exceeds 512 KiB. Your previous draft was preserved.".into();}
        }
    }
    fn reset_chat(&mut self) {
        self.prompt_epoch=self.prompt_epoch.wrapping_add(1);self.prompt_loading=false;self.prompt_notice.clear();self.send_on_start=false;self.thread=None;self.turn=None;self.transcript_limit=self.settings.history_chunk;self.rename_draft.clear();self.transcript.clear();self.conversation.clear();self.permissions_expanded=false;self.follow_chat=true;self.scroll_latest=true;self.activity=activity::Activity::default();self.details_follow=true;self.details_dirty=false;self.details_jump=false;self.console_follow=true;self.console_dirty=true;self.console_jump=true;self.output.clear();self.diff.clear();
        self.approvals.clear();self.proposed.clear();self.streamed=false;self.busy=false;
    }
    fn clear_account_context(&mut self){self.context=None;self.mutation_target=None;self.reset_chat();self.chats.clear();self.chat_cursor=None;self.chat_append=false;self.archived.clear();self.archive_cursor=None;self.archive_loaded=false;self.archive_append=false;self.plugins.clear();self.plugin_confirm=None;self.plugin_search.clear();self.mcp_servers.clear();self.integration_status="Not loaded".into();self.quota_windows.clear();self.limits="Unavailable".into();self.models.clear();self.model_pages.clear();self.model_default=None;self.model_cursor=None;self.model_page_count=0;self.model=None;self.effort=None;self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;self.clear_prompt();self.command.clear();self.search.clear();self.cwd=None;self.roots.clear();self.project_id=None;self.project_name.clear();self.project_roots.clear();self.project_edit=None;self.folder_name.clear();self.project.clear();self.pending.retain(|_,(p,_)|!matches!(p,Pending::List|Pending::Archived|Pending::Plugins|Pending::Mcp|Pending::Models|Pending::Limits));}
    fn disconnect(&mut self) {
        self.account_verified=false;self.clear_account_context();self.session=None;self.ready=false;self.pending.clear();self.finish_login();self.auth_notice.clear();
        self.busy=false;self.command_busy=false;self.turn=None;self.thread=None;self.approvals.clear();
        self.adding_account=false;self.account="Disconnected".into();self.email.clear();self.workspace_name.clear();self.quota_windows.clear();self.archived.clear();self.archive_cursor=None;self.archive_loaded=false;self.plugins.clear();self.plugin_confirm=None;self.plugin_search.clear();self.mcp_servers.clear();self.integration_status="Not loaded".into();self.limits="Unavailable".into();self.models.clear();self.model=None;self.effort=None;
    }
    fn permission_controls(&self)->Element<'_,Message>{
        let mut body=column![checkbox("Allow changes inside selected project",self.workspace_write).on_toggle(Message::Write)].spacing(5);
        if self.workspace_write&&projects::write_safe(&self.roots){
            let mut network=checkbox("Network access for next request",self.workspace_network);
            if self.project_ready()&&!self.development_mode{network=network.on_toggle(Message::Network);}
            let mut dev=checkbox("Development mode · this chat",self.development_mode);
            if self.project_ready(){dev=dev.on_toggle(Message::Development);}
            body=body.push(network).push(dev);
            if self.development_mode{body=body.push(text("Network and scoped workspace writes enabled. Unsupported command escalation is declined automatically.").size(12));}
            if self.development_confirm{
                let mut confirm=self.btn("Enable for this chat");if self.project_ready(){confirm=confirm.on_press(Message::DevelopmentConfirm);}
                body=body.push(text("Allow network access and project writes for future requests in this chat until disabled. Commands remain sandboxed. External command escalation is declined, not granted. Network commands can transmit readable data.").size(12))
                    .push(row![confirm,self.btn("Cancel").style(self.button_style(1)).on_press(Message::DevelopmentCancel)].spacing(6).wrap());
            }
        }
        if self.network_confirm{
            let mut allow=self.btn("Allow network once");
            if self.project_ready(){allow=allow.on_press(Message::NetworkConfirm);}
            body=body.push(text("Commands in this request may connect to internet services and transmit accessible data. Use only trusted projects and sources. Filesystem restrictions stay active.").size(12))
                .push(row![allow,self.btn("Cancel").style(self.button_style(1)).on_press(Message::NetworkCancel)].spacing(6).wrap());
        }
        body.into()
    }
    fn sandbox(&self)->Value {
        if self.workspace_write && projects::write_safe(&self.roots) {
            json!({"type":"workspaceWrite","writableRoots":self.roots,"networkAccess":self.workspace_network||self.development_mode,"excludeTmpdirEnvVar":true,"excludeSlashTmp":true})
        } else {json!({"type":"readOnly"})}
    }
    fn chat_mutation_pending(&self)->bool{self.pending.values().any(|(p,_)|matches!(p,Pending::ArchiveChat|Pending::RestoreChat|Pending::RenameChat|Pending::DeleteChat|Pending::Logout|Pending::PluginChange))}
    fn switch_allowed(&self)->bool{!self.pending.values().any(|(p,_)|matches!(p,Pending::PluginChange|Pending::Plugins))&&!self.prompt_loading&&!self.discovering_accounts&&!self.busy&&!self.command_busy&&!self.update_installing&&!self.picker_busy&&self.login_started.is_none()&&!self.pending.values().any(|(p,_)|matches!(p,Pending::Login|Pending::CancelLogin|Pending::Logout|Pending::ArchiveChat|Pending::RestoreChat|Pending::RenameChat|Pending::DeleteChat))}
    fn can_install(&self)->bool{self.switch_allowed()&&!self.photo_busy&&!self.update_busy&&!self.update_installed&&self.prompt.trim().is_empty()&&self.auth_url.is_none()&&self.approvals.is_empty()}
    fn project_ready(&self)->bool { self.ready && self.account_verified && !self.prompt_loading && !self.update_installing && !self.busy && !self.command_busy && !self.chat_mutation_pending() }
    fn context_allowed(&self)->bool{self.project_switch_allowed()&&!self.chat_mutation_pending()}
    fn target_info(&self,t:&ContextTarget)->Option<(String,bool)>{match t{ContextTarget::Chat(id)=>self.chats.iter().find(|c|c.id==*id).map(|c|(c.label.clone(),false)).or_else(||self.archived.iter().find(|c|c.id==*id).map(|c|(c.label.clone(),true))),ContextTarget::Project(id)=>self.settings.projects[self.settings.active_profile].iter().find(|p|p.id==*id).map(|p|(p.name.clone(),p.archived))}}
    fn chat_mutate(&mut self,p:Pending,id:String,name:Option<String>){
        if !self.context_allowed(){return;}
        let method=match p{Pending::ArchiveChat=>"thread/archive",Pending::RestoreChat=>"thread/unarchive",Pending::DeleteChat=>"thread/delete",Pending::RenameChat=>"thread/name/set",_=>return};
        let mut params=json!({"threadId":id});if let Some(n)=name{params["name"]=json!(n);}
        if self.rpc(p,method,params){self.mutation_target=Some(id);self.context=None;self.status="Updating conversation…".into();}
    }
    fn project_switch_allowed(&self)->bool{self.switch_allowed()&&self.prompt.trim().is_empty()&&self.account_verified}
    fn open_project(&mut self,id:&str)->Result<(),String>{
        let p=self.settings.projects[self.settings.active_profile].iter().find(|p|p.id==id&&!p.archived).cloned().ok_or("Project not found or archived.")?;
        let roots=projects::validate_roots(&p.roots)?;
        self.reset_chat();self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;self.cwd=roots.first().cloned();self.roots=roots;
        self.project_id=Some(p.id);self.project.clear();self.tab=Tab::Chat;self.compact_drawer=false;self.status=format!("Opened {}.",p.name);
        Ok(())
    }
    fn project_instructions(&self)->String{
        format!("User selected these project directories: {}. The first is the working directory. Respect the current sandbox and all user approval gates. Perform ordinary development, tests and builds directly inside the workspace using the engine's supported foreground or managed command sessions. Keep build output, caches and temporary files in the selected workspace when practical; checkpoint long tasks and use incremental builds. Do not attempt to launch detached services or escape the sandbox. If an external command or system-level change is denied, try a supported in-workspace alternative, report the blocker if no alternative exists, and do not claim success without verification. Never install system packages, modify system settings, publish code, or start a user-gated phase without the user's permission.",self.roots.join(", "))
    }
    fn start_chat(&mut self,send:bool){
        if !self.project_ready(){return;}
        let cwd=match self.cwd.clone(){Some(p)=>p,None=>match projects::chat_home(self.settings.active_profile){Ok(p)=>p,Err(e)=>{self.status=e;return;}}};
        self.reset_chat();self.cwd=Some(cwd);self.tab=Tab::Chat;self.compact_drawer=false;
        let mut params=json!({"cwd":self.cwd,"sandbox":"read-only","approvalPolicy":"never"});
        if let Some(model)=&self.model{params["model"]=json!(model.id);}
        if self.roots.is_empty(){self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;params["developerInstructions"]=json!("General conversation. Answer directly; do not inspect or modify files or run commands unless specifically needed and authorized.");}
        else{params["developerInstructions"]=json!(self.project_instructions());}
        self.busy=self.rpc(Pending::New,"thread/start",params);self.send_on_start=send&&self.busy;
        if self.busy{self.status="Creating conversation…".into();}
    }
    fn send_prompt(&mut self){
        if !self.project_ready()||self.thread.is_none()||self.prompt.trim().is_empty(){return;}
        if self.workspace_write&&!projects::write_safe(&self.roots){self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;self.status="Workspace path changed or is too broad. Write access disabled.".into();return;}
        if !prompt_fits(&self.prompt){self.status="Message exceeds 512 KiB.".into();return;}
        let prompt=self.prompt.clone();
        let mut params=json!({"threadId":self.thread,"cwd":self.cwd,"input":[{"type":"text","text":prompt}],
            "approvalPolicy":if self.workspace_write{"on-request"}else{"never"},"sandboxPolicy":self.sandbox()});
        if let Some(model)=&self.model{params["model"]=json!(model.id);}
        if let Some(effort)=&self.effort{if !effort.is_empty(){params["effort"]=json!(effort);}}
        if self.rpc(Pending::Turn,"turn/start",params){
            self.workspace_network=false;self.network_confirm=false;
            append(&mut self.transcript,&format!("\nYou\n{prompt}\n\nCodex\n"),MAX_TEXT);
            self.conversation.set_turn(None);self.conversation.put(format!("pending-{}",uuid::Uuid::new_v4()),true,prompt.clone());self.follow_chat=true;self.scroll_latest=true;
            self.clear_prompt();self.sent_prompt=Some(prompt);self.busy=true;self.streamed=false;self.status="Working…".into();self.diff.clear();self.activity.begin();self.details_dirty=true;self.details_follow=true;self.details_jump=self.activity.expanded;self.console_dirty=true;self.console_follow=true;self.console_jump=true;append(&mut self.output,"\n--- New turn ---\n",MAX_LOG);
        }
    }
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
            Message::Context(target) if self.context_allowed()=>{
                if self.context.as_ref().is_some_and(|c|c.target==target){self.context=None;}
                else if let Some((name,_))=self.target_info(&target){self.context=Some(ContextMenu{target,stage:ContextStage::Menu,draft:name});}
            }
            Message::CloseContext=>self.context=None,
            Message::ContextRename if self.context_allowed()=>{if let Some(c)=&mut self.context{c.stage=ContextStage::Rename;}}
            Message::ContextDraft(v)=>{if let Some(c)=&mut self.context{c.draft=v.chars().take(120).collect();}}
            Message::ContextSave if self.context_allowed()=>{
                if let Some(c)=self.context.as_ref().filter(|c|c.stage==ContextStage::Rename){
                    let target=c.target.clone();let name=c.draft.trim().to_owned();
                    if name.is_empty()||name.chars().any(char::is_control){self.status="Enter a valid name.".into();return Task::none();}
                    if self.target_info(&target).is_none(){self.context=None;return Task::none();}
                    match target{ContextTarget::Chat(id)=>self.chat_mutate(Pending::RenameChat,id,Some(name)),
                    ContextTarget::Project(id)=>{let name=match projects::name(&name){Ok(v)=>v,Err(e)=>{self.status=e;return Task::none();}};if let Some(p)=self.settings.projects[self.settings.active_profile].iter_mut().find(|p|p.id==id){p.name=name;self.save();self.status="Project renamed.".into();self.context=None;}}}
                }
            }
            Message::ContextArchive if self.context_allowed()=>{
                if let Some(target)=self.context.as_ref().map(|c|c.target.clone()){
                    if let Some((_,archived))=self.target_info(&target){match target{
                        ContextTarget::Chat(id)=>self.chat_mutate(if archived{Pending::RestoreChat}else{Pending::ArchiveChat},id,None),
                        ContextTarget::Project(id)=>{
                            if let Some(p)=self.settings.projects[self.settings.active_profile].iter_mut().find(|p|p.id==id){p.archived=!archived;}
                            if !archived&&self.project_id.as_deref()==Some(id.as_str()){self.reset_chat();self.cwd=None;self.roots.clear();self.project_id=None;self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;}
                            if self.project_edit.as_deref()==Some(id.as_str()){self.project_edit=None;self.project_name.clear();self.project_roots.clear();}
                            self.context=None;self.save();self.status=if archived{"Project restored.".into()}else{"Project archived. Files and chats unchanged.".into()};
                        }
                    }}
                }
            }
            Message::ContextDelete if self.context_allowed()=>{if let Some(c)=&mut self.context{c.stage=ContextStage::Delete;}}
            Message::ContextConfirm if self.context_allowed()=>{
                if let Some(target)=self.context.as_ref().filter(|c|c.stage==ContextStage::Delete).map(|c|c.target.clone()){
                    if self.target_info(&target).is_none(){self.context=None;return Task::none();}
                    match target{ContextTarget::Chat(id)=>self.chat_mutate(Pending::DeleteChat,id,None),
                        ContextTarget::Project(id)=>{self.context=None;return Task::done(Message::RemoveProject(id));}}
                }
            }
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
            Message::ToggleSidebar=>{self.context=None;if self.compact(){self.compact_drawer=!self.compact_drawer;}else{self.settings.sidebar_visible=!self.settings.sidebar_visible;self.dirty=Some(Instant::now());}}
            Message::ColorTarget(v)=>{self.color_target=v;self.picker_hsv=appearance::hsv(if v{appearance::base(&self.settings.background)}else{appearance::accent(&self.settings.accent)});}
            Message::ColorChannel(i,v)=>{if i<3{self.picker_hsv[i]=v;let hex=appearance::hex_string(appearance::from_hsv(self.picker_hsv));if self.color_target{self.base_draft=hex;}else{self.accent_draft=hex;}}}
            Message::MoreHistory=>{self.follow_chat=false;self.transcript_limit=(self.transcript_limit+self.settings.history_chunk).min(2*1024*1024);}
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
                if let Some(id)=self.thread.clone(){self.chat_mutate(Pending::ArchiveChat,id,None);}
            }
            Message::RestoreChat(id) if self.ready&&self.account_verified&&!self.busy&&!self.command_busy&&!self.chat_mutation_pending()=>{
                if self.archived.iter().any(|t|t.id==id){self.chat_mutate(Pending::RestoreChat,id,None);}
            }
            Message::RenameDraft(v)=>self.rename_draft=v,
            Message::RenameCurrent if self.project_ready()&&!self.pending.values().any(|(p,_)|*p==Pending::RenameChat)=>{
                if let Some(id)=self.thread.clone(){let name=self.rename_draft.trim().chars().take(120).collect::<String>();if !name.is_empty(){self.chat_mutate(Pending::RenameChat,id,Some(name));}}
            }
            Message::PluginSearch(v)=>self.plugin_search=v.chars().take(120).collect(),
            Message::PluginChoose(action) if self.project_ready()=>{self.plugin_confirm=Some(action);}
            Message::PluginCancel=>self.plugin_confirm=None,
            Message::PluginConfirm if self.project_ready()&&!self.pending.values().any(|(p,_)|*p==Pending::Plugins)=>{
                if let Some(action)=self.plugin_confirm.take(){
                    let id=match &action{PluginAction::Install(id)|PluginAction::Uninstall(id)|PluginAction::Toggle(id,_)=>id};
                    if let Some(p)=self.plugins.iter().find(|p|&p.id==id).cloned(){
                        let result=match action{
                            PluginAction::Install(_) if !p.installed&&p.installable=>self.rpc(Pending::PluginChange,"plugin/install",p.install_params()),
                            PluginAction::Uninstall(_) if p.installed=>self.rpc(Pending::PluginChange,"plugin/uninstall",json!({"pluginId":p.id})),
                            PluginAction::Toggle(_,enabled) if p.installed&&p.id.bytes().all(|b|b.is_ascii_alphanumeric()||b"_-@".contains(&b))=>self.rpc(Pending::PluginChange,"config/value/write",json!({"keyPath":format!("plugins.\"{}\".enabled",p.id),"value":enabled,"mergeStrategy":"upsert"})),
                            _=>false
                        };
                        if result{self.integration_status="Applying plugin change…".into();}else{self.integration_status="Action unavailable or not permitted.".into();}
                    }
                }
            }
            Message::RefreshPlugins if self.project_ready()&&!self.pending.values().any(|(p,_)|*p==Pending::Plugins)=>{
                self.integration_status="Loading plugin catalog…".into();self.plugin_confirm=None;
                self.rpc(Pending::Plugins,"plugin/list",json!({"forceRefetch":true}));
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
            Message::DiscoverAccounts if !self.discovering_accounts&&self.switch_allowed()=>{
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
            Message::AddAccount if self.switch_allowed()&&self.prompt.trim().is_empty()=>{
                let index=if self.settings.identities[self.settings.active_profile].is_none()&&!self.account_verified{Some(self.settings.active_profile)}else{(0..profiles::COUNT).find(|i|self.settings.identities[*i].is_none()&&*i!=self.settings.active_profile)};
                if let Some(index)=index{
                    if let Err(e)=profiles::home(index){self.status=format!("Cannot prepare account: {e}");return Task::none();}
                    if index!=self.settings.active_profile{
                        self.disconnect();self.clear_prompt();self.command.clear();self.search.clear();self.cwd=None;self.model_pages.clear();self.model_default=None;self.model_cursor=None;
                        self.settings.switch_profile(index);self.project.clear();self.save();
                    }
                    self.adding_account=true;self.section=Section::Account;self.tab=Tab::Settings;self.compact_drawer=false;
                    if self.ready{if self.account_verified{self.adding_account=false;}else{return Task::done(Message::Login);}}else{return Task::done(Message::Connect);}
                }
            }
            Message::SelectProfile(index) if index<profiles::COUNT&&index!=self.settings.active_profile&&self.settings.identities[index].is_some()&&self.switch_allowed()&&self.prompt.trim().is_empty()=>{
                if let Err(e)=profiles::home(index){self.status=format!("Cannot prepare profile: {e}");return Task::none();}
                self.disconnect();self.clear_prompt();self.command.clear();self.search.clear();self.cwd=None;self.model_pages.clear();self.model_default=None;self.model_cursor=None;
                self.adding_account=false;self.settings.switch_profile(index);self.project.clear();self.save();self.status="Connecting to selected account…".into();
                {return Task::done(Message::Connect);}
            }
            Message::Startup=>{let mut tasks=vec![];if self.settings.auto_check_updates{tasks.push(Task::done(Message::CheckUpdates));}if self.settings.auto_connect{tasks.push(Task::done(Message::Connect));}if self.settings.photo&&!self.settings.low_power{tasks.push(self.render_photo());}return Task::batch(tasks);}
            Message::ButtonRadius(v)=>{self.settings.button_radius=v;self.dirty=Some(Instant::now());}
            Message::InputRadius(v)=>{self.settings.input_radius=v;self.dirty=Some(Instant::now());}
            Message::SidebarWidth(v)=>{self.settings.sidebar_width=v;self.dirty=Some(Instant::now());}
            Message::UiScale(v)=>{self.settings.ui_scale=v.clamp(0.5,2.0);self.dirty=Some(Instant::now());}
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
            Message::Section(s)=>{self.context=None;self.section=s;self.tab=Tab::Settings;self.compact_drawer=false;},
            Message::Search(s)=>self.search=s,
            Message::Background(s)=>{self.settings.background=s;self.sync_color();}
            Message::PhotoPath(s)=>self.photo_path=s,
            Message::Pick(folder) if !self.picker_busy=>{self.picker_busy=true;return Task::perform(async move{tokio::task::spawn_blocking(move||appearance::choose(folder)).await.map_err(|e|e.to_string()).and_then(|r|r)},move |r|Message::Picked(folder,r));}
            Message::Picked(folder,r)=>{self.picker_busy=false;match r{Ok(Some(path)) if folder=>{self.project=path;self.tab=Tab::Projects;return Task::done(Message::AddRoot);},Ok(Some(path))=>{self.photo_path=path;return Task::done(Message::ImportPhoto);},Ok(None)=>{},Err(e)=>self.status=e}}
            Message::ImportPhoto if !self.photo_busy && !self.photo_path.trim().is_empty()=>{self.photo_busy=true;let path=std::path::PathBuf::from(self.photo_path.trim());return Task::perform(async move{tokio::task::spawn_blocking(move||appearance::import(&path)).await.map_err(|e|e.to_string()).and_then(|r|r)},Message::Imported);}
            Message::Imported(r)=>{self.photo_busy=false;match r{Ok(())=>{self.settings.photo=true;self.save();self.status="Background saved locally.".into();return self.render_photo();},Err(e)=>self.status=e}}
            Message::PhotoRendered(r)=>{self.photo_busy=false;match r{Ok(h) if self.settings.photo&&!self.settings.low_power=>self.photo_handle=Some(h),Ok(_)=>{},Err(e)=>self.status=e}}
            Message::Blur(v)=>{self.settings.blur=v;self.dirty=Some(Instant::now());self.photo_dirty=true;self.photo_changed=Some(Instant::now());}
            Message::Dim(v)=>{self.settings.dim=v;self.dirty=Some(Instant::now());self.photo_dirty=true;self.photo_changed=Some(Instant::now());}
            Message::RemovePhoto if !self.photo_busy=>{match appearance::remove(){Ok(())=>{self.settings.photo=false;self.photo_handle=None;self.save();},Err(e)=>self.status=e}}
            Message::AutoConnect(v)=>{self.settings.auto_connect=v;self.save();}
            Message::ResetAppearance if !self.photo_busy=>{if let Err(e)=appearance::remove(){self.status=e;return Task::none();}self.settings.background="White".into();self.settings.accent="Red".into();self.settings.opacity=0.96;self.settings.radius=14.0;self.settings.button_radius=12.0;self.settings.input_radius=12.0;self.settings.sidebar_width=248.0;self.settings.ui_scale=1.0;self.settings.chat_size=15.0;self.settings.spacing=12.0;self.settings.borders=true;self.settings.sidebar_visible=true;self.settings.photo_fit="Cover".into();self.settings.font_family="System".into();self.settings.show_status=false;self.settings.panel_color="Auto".into();self.settings.button_padding=9.0;self.settings.border_width=1.0;self.settings.photo_saturation=1.0;self.settings.show_copy=true;self.settings.show_model_picker=true;self.settings.show_console=true;self.accent_draft="#CC2335".into();self.base_draft="#F8F9FB".into();self.settings.blur=0.0;self.settings.dim=0.0;self.settings.low_power=false;self.settings.photo=false;self.photo_handle=None;self.sync_color();self.save();}
            Message::CopyChat=>return iced::clipboard::write(self.conversation.copy()),
            Message::CopyBubble(s)=>return iced::clipboard::write(s),
            Message::ScrollConsole(y)=>{if !self.console_jump{self.console_follow=y>=0.97;}},
            Message::LatestConsole=>{self.console_follow=true;self.console_jump=true;},
            Message::CopyConsole=>return iced::clipboard::write(self.output.clone()),
            Message::TogglePermissions=>self.permissions_expanded=!self.permissions_expanded,
            Message::ToggleActivity=>{self.activity.expanded=!self.activity.expanded;if self.activity.expanded{self.details_follow=true;self.details_jump=true;}else{self.details_jump=false;}},
            Message::ScrollDetails(y)=>{if !self.details_jump{self.details_follow=y>=0.97;}},
            Message::LatestDetails=>{self.details_follow=true;self.details_jump=true;},
            Message::ScrollChat(y)=>{if !self.scroll_latest{self.follow_chat=y>=0.97;}},
            Message::LatestChat=>{self.follow_chat=true;self.scroll_latest=true;},
            Message::Zoom(step)=>{let current=(self.settings.ui_scale*100.0).round() as i32;self.settings.ui_scale=(if step==0{100}else{(current+step).clamp(50,200)}) as f32/100.0;self.dirty=Some(Instant::now());},
            Message::OpenFolder=>{if let Some(p)=&self.cwd{open_external(p,&mut self.status);}}
            Message::AutoCheckUpdates(v)=>{self.settings.auto_check_updates=v;if !v{self.settings.auto_install_updates=false;}self.save();if v{return Task::done(Message::CheckUpdates);}}
            Message::AutoInstallUpdates(v)=>{self.settings.auto_install_updates=v;self.save();if v&&self.available_update.is_some(){return Task::done(Message::InstallUpdate);}}
            Message::PreviewUpdates(v) if !self.update_busy=>{self.settings.preview_updates=v;self.available_update=None;self.save();return Task::done(Message::CheckUpdates);}
            Message::AutoRefreshModels(v)=>{self.settings.auto_refresh_models=v;self.save();if v{self.refresh_models();}}
            Message::ModelRefresh=>{if self.can_open_chat(){self.list();}if !self.busy&&!self.command_busy{self.refresh_limits();}if self.settings.auto_refresh_models&&self.model_refresh_at.elapsed()>=Duration::from_secs(300)&&!self.busy&&!self.command_busy{self.refresh_models();}if self.settings.auto_install_updates&&self.available_update.is_some()&&!self.busy&&!self.command_busy&&!self.update_busy&&!self.update_installed&&!self.chat_mutation_pending(){return Task::done(Message::InstallUpdate);}}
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
            Message::Recent(v)=>{self.project=v;self.tab=Tab::Projects;},
            Message::Connect if self.session.is_none()=>{
                let home=match profiles::home(self.settings.active_profile){Ok(h)=>h,Err(e)=>{self.status=format!("Cannot prepare profile: {e}");return Task::none();}};
                self.session=Some(codex::Session::start(self.settings.binary.clone(),home,self.settings.active_profile!=0));
                self.status="Connecting…".into();
                self.rpc(Pending::Init,"initialize",json!({"clientInfo":{"name":"codespace","title":"CodeSpace","version":env!("CARGO_PKG_VERSION")}}));
            }
            Message::Disconnect if self.switch_allowed()=>{self.disconnect();self.project.clear();self.status="Disconnected.".into();}
            Message::Refresh if self.ready && !self.busy=>{self.read_account(self.login_started.is_none());self.list();self.refresh_limits();}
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
            Message::GeneralChat if self.project_switch_allowed()=>{
                self.reset_chat();self.cwd=None;self.roots.clear();self.project_id=None;self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;self.tab=Tab::Chat;self.compact_drawer=false;self.status="General conversation.".into();
            }
            Message::NewProject if self.project_switch_allowed()=>{self.project_name.clear();self.project_roots.clear();self.project_edit=None;self.project.clear();self.folder_name.clear();self.tab=Tab::Projects;self.compact_drawer=false;}
            Message::ProjectName(v)=>self.project_name=v.chars().take(80).collect(),
            Message::FolderName(v)=>self.folder_name=v.chars().take(80).collect(),
            Message::AddRoot if self.project_switch_allowed()=>{
                match projects::directory(self.project.trim()){
                    Ok(p)=>{if !self.project_roots.contains(&p)&&self.project_roots.len()<projects::MAX_ROOTS{self.project_roots.push(p);}self.project.clear();}
                    Err(e)=>self.status=e,
                }
            }
            Message::DropRoot(i) if self.project_switch_allowed()=>{if i<self.project_roots.len(){self.project_roots.remove(i);}}
            Message::CreateFolder if self.project_switch_allowed()=>{
                let parent=if !self.project.trim().is_empty(){self.project.trim()}else{self.project_roots.first().map(String::as_str).unwrap_or("")};
                if self.project_roots.len()>=projects::MAX_ROOTS{self.status="Project directory limit reached.".into();return Task::none();}
                match projects::create_subfolder(parent,&self.folder_name){Ok(p)=>{self.project_roots.push(p);self.folder_name.clear();self.project.clear();},Err(e)=>self.status=e}
            }
            Message::SaveProject if self.project_switch_allowed()=>{
                let name=match projects::name(&self.project_name){Ok(n)=>n,Err(e)=>{self.status=e;return Task::none();}};
                let roots=match projects::validate_roots(&self.project_roots){Ok(v)=>v,Err(e)=>{self.status=e;return Task::none();}};
                let list=&mut self.settings.projects[self.settings.active_profile];
                let id=self.project_edit.clone().unwrap_or_else(||uuid::Uuid::new_v4().to_string());
                if list.len()>=projects::MAX_PROJECTS&&!list.iter().any(|p|p.id==id){self.status="Project limit reached.".into();return Task::none();}
                list.retain(|p|p.id!=id);list.insert(0,projects::Project{id:id.clone(),name,roots,archived:false});
                self.save();if let Err(e)=self.open_project(&id){self.status=e;}
            }
            Message::OpenProject(id) if self.project_switch_allowed()=>{if let Err(e)=self.open_project(&id){self.status=e;}}
            Message::EditProject(id) if self.project_switch_allowed()=>{
                if let Some(p)=self.settings.projects[self.settings.active_profile].iter().find(|p|p.id==id){self.project_name=p.name.clone();self.project_roots=p.roots.clone();self.project_edit=Some(id);self.project.clear();self.folder_name.clear();self.tab=Tab::Projects;}
            }
            Message::RemoveProject(id) if self.project_switch_allowed()=>{
                self.settings.projects[self.settings.active_profile].retain(|p|p.id!=id);
                if self.project_id.as_deref()==Some(id.as_str()){self.reset_chat();self.cwd=None;self.roots.clear();self.project_id=None;self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;}
                if self.project_edit.as_deref()==Some(id.as_str()){self.project_edit=None;self.project_roots.clear();self.project_name.clear();}
                self.save();self.status="Project removed from list. Files and chats were not deleted.".into();
            }
            Message::UseProject if self.project_switch_allowed()=>{self.tab=Tab::Projects;return Task::done(Message::AddRoot);}
            Message::NewChat if self.project_switch_allowed()=>{
                self.reset_chat();self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;self.tab=Tab::Chat;self.compact_drawer=false;self.status="New conversation. Type a message.".into();
            }
            Message::SelectChat(chat) if self.can_open_chat()&&self.chats.iter().any(|c|c.id==chat.id)=>{
                let Some(path)=chat.cwd.as_ref().and_then(|p|std::fs::canonicalize(p).ok()).filter(|p|p.is_dir())else{self.status="The original project folder is unavailable; cannot resume this local chat.".into();return Task::none();};
                self.compact_drawer=false;self.tab=Tab::Chat;self.reset_chat();self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;let path=path.to_string_lossy().into_owned();self.project.clear();self.cwd=Some(path.clone());self.project_id=None;self.roots.clear();if !projects::is_chat_home(&path,self.settings.active_profile){if let Some(p)=self.settings.projects[self.settings.active_profile].iter().find(|p|p.roots.first()==Some(&path)){self.project_id=Some(p.id.clone());self.roots=projects::validate_roots(&p.roots).unwrap_or_else(|_|vec![path.clone()]);}else{self.roots=vec![path];}}
                let mut params=json!({"threadId":chat.id,"cwd":self.cwd,"sandbox":"read-only","approvalPolicy":"never"});if !self.roots.is_empty(){params["developerInstructions"]=json!(self.project_instructions());}self.busy=self.rpc(Pending::Resume,"thread/resume",params);
            }
            Message::Model(v) if !self.busy=>{self.effort=Some(v.default.clone()).filter(|s|!s.is_empty());self.settings.model_id=Some(v.id.clone());self.settings.effort=self.effort.clone();self.model=Some(v);self.save();}
            Message::Effort(v) if !self.busy=>{self.effort=Some(v);self.settings.effort=self.effort.clone();self.save();},
            Message::Write(v) if self.project_ready()=>{self.workspace_write=v&&projects::write_safe(&self.roots);if !self.workspace_write{self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;}if v&&!self.workspace_write{self.status="Write access requires a scoped project folder, not a whole disk or system directory.".into();}},
            Message::Network(v) if self.project_ready()=>{
                if !v{self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;}
                else if self.workspace_write&&projects::write_safe(&self.roots){self.network_confirm=true;}
                else{self.status="Enable scoped project write access before enabling network access.".into();}
            }
            Message::NetworkConfirm if self.project_ready()&&self.network_confirm&&self.workspace_write&&projects::write_safe(&self.roots)=>{self.workspace_network=true;self.network_confirm=false;self.status="Network enabled for the next project request only.".into();}
            Message::NetworkCancel=>{self.network_confirm=false;self.workspace_network=false;self.development_mode=false;self.development_confirm=false;},
            Message::Development(v) if self.project_ready()=>{
                if !v{self.development_mode=false;self.development_confirm=false;self.workspace_network=false;self.network_confirm=false;}
                else if self.workspace_write&&projects::write_safe(&self.roots){self.development_confirm=true;self.network_confirm=false;}
                else{self.status="Choose a scoped project and enable workspace writes first.".into();}
            }
            Message::DevelopmentConfirm if self.project_ready()&&self.development_confirm&&self.workspace_write&&projects::write_safe(&self.roots)=>{
                self.development_mode=true;self.development_confirm=false;self.workspace_network=false;self.network_confirm=false;
                self.status="Development mode enabled for this chat. Workspace commands and network allowed; external escalation declined.".into();
            }
            Message::DevelopmentCancel=>self.development_confirm=false,
            Message::PromptEdit(action)=>self.edit_prompt(action),
            Message::PastePrompt if self.can_edit_prompt()=>{
                self.prompt_loading=true;let epoch=self.prompt_epoch;self.prompt_notice="Reading clipboard…".into();
                return iced::clipboard::read().map(move|v|Message::PromptClipboard(epoch,v));
            }
            Message::PromptClipboard(epoch,value) if epoch==self.prompt_epoch&&self.prompt_loading=>{
                if let Some(s)=value.filter(|s|!s.is_empty()){return Task::done(Message::PromptLoaded(epoch,Ok(Some(s))));}
                return Task::perform(async{tokio::task::spawn_blocking(prompt_io::desktop_clipboard).await.map_err(|_|"Clipboard worker failed.".to_owned()).and_then(|r|r)},move|r|Message::PromptLoaded(epoch,r));
            }
            Message::LoadPrompt if self.can_edit_prompt()=>{
                self.prompt_loading=true;let epoch=self.prompt_epoch;self.prompt_notice="Choose a UTF-8 text file…".into();
                return Task::perform(async{tokio::task::spawn_blocking(prompt_io::choose).await.map_err(|_|"Text file worker failed.".to_owned()).and_then(|r|r)},move|r|Message::PromptLoaded(epoch,r));
            }
            Message::PromptLoaded(epoch,result) if epoch==self.prompt_epoch&&self.prompt_loading=>{
                self.prompt_loading=false;
                match result{
                    Ok(Some(value))=>{
                        let value=prompt_io::normalize(&value);
                        if value.is_empty(){self.prompt_notice="No text found.".into();}
                        else{
                            self.edit_prompt(text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(value))));
                            if self.prompt_notice.is_empty(){self.prompt_notice=format!("Draft ready · {} bytes. Press Send or Enter.",self.prompt.len());}
                        }
                    },
                    Ok(None)=>self.prompt_notice="No text received (or cancelled). Try copying again or Load text.".into(),
                    Err(e)=>self.prompt_notice=e
                }
            }
            Message::Send=>{
                if self.prompt.trim().is_empty(){self.prompt_notice="Enter or paste a message first.".into();}
                else if !self.project_ready(){self.prompt_notice="Cannot send yet: finish the active task or reconnect to Codex. Your draft is preserved.".into();}
                else{self.prompt_notice.clear();if self.thread.is_none(){self.start_chat(true);}else{self.send_prompt();}if !self.busy{self.prompt_notice=self.status.clone();}}
            }
            Message::Stop=>{
                if let (Some(thread),Some(turn))=(self.thread.clone(),self.turn.clone()) {
                    self.rpc(Pending::Stop,"turn/interrupt",json!({"threadId":thread,"turnId":turn}));
                }
            }
            Message::Approve(id,accept)=>{
                if let Some(a)=self.approvals.front() {
                    if a.id==id {
                        let allowed=accept && self.account_verified && a.allow && self.workspace_write&&projects::write_safe(&self.roots);
                        let reply=if a.permission{
                            let grant=if allowed{a.grant.as_ref().and_then(|g|chat_ui::scoped_grant(g,&self.roots)).unwrap_or_else(||json!({}))}else{json!({})};
                            json!({"id":id,"result":{"permissions":grant,"scope":"turn"}})
                        }else{codex::decision(id,allowed&&chat_ui::scoped_changes(&a.preview,&self.roots,self.cwd.as_deref()))};if self.send_raw(reply) {self.approvals.pop_front();}
                    }
                }
            }
            Message::Tab(v)=>{self.context=None;self.tab=v;if v==Tab::Chat{self.follow_chat=true;self.scroll_latest=true;if self.activity.expanded{self.details_follow=true;self.details_jump=true;}}if v==Tab::Terminal{self.console_follow=true;self.console_jump=true;}self.compact_drawer=false;},
            Message::Command(v)=>self.command=v,
            Message::RunCommand if self.project_ready() && !self.roots.is_empty() && !self.command.trim().is_empty()=>{
                // No implicit shell, no elevation, no network, no writable roots.
                let argv=self.command.split_whitespace().collect::<Vec<_>>();
                let params=json!({"command":argv,"cwd":self.cwd,"sandboxPolicy":{"type":"readOnly"},"timeoutMs":15000});
                if self.rpc(Pending::Command,"command/exec",params) {
                    self.command_busy=true;self.console_follow=true;self.console_dirty=true;self.console_jump=true;append(&mut self.output,&format!("\n$ {}\n",self.command),MAX_LOG);self.status="Running read-only command…".into();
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
                        Ok(codex::Event::Closed(e))=>{self.recover_connection();self.status=e;break;}
                        Err(mpsc::TryRecvError::Empty)=>break,
                        Err(mpsc::TryRecvError::Disconnected)=>{self.recover_connection();self.status="Engine disconnected.".into();break;}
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
                // Metadata requests must not tear down an active build or agent turn.
                self.pending.retain(|_,(p,t)|!matches!(p,Pending::List|Pending::Archived|Pending::Models|Pending::Limits|Pending::Plugins|Pending::Mcp)||t.elapsed()<=Duration::from_secs(75));
                if self.pending.values().any(|(p,t)|t.elapsed()>Duration::from_secs(if *p==Pending::Turn{300}else{75})) {
                    self.recover_connection();self.status="RPC timed out; reconnect to recover.".into();
                }
            }
            _=>{}
        }
        if self.tab==Tab::Terminal&&(self.console_jump||(self.console_follow&&self.console_dirty)){self.console_jump=false;self.console_dirty=false;return iced::widget::scrollable::snap_to(iced::widget::scrollable::Id::new("command-console"),iced::widget::scrollable::RelativeOffset::END);}
        let mut scroll_tasks=Vec::new();
        if self.tab==Tab::Chat&&(self.scroll_latest||(self.follow_chat&&self.conversation.dirty)){self.scroll_latest=false;self.conversation.dirty=false;scroll_tasks.push(iced::widget::scrollable::snap_to(iced::widget::scrollable::Id::new("chat-history"),iced::widget::scrollable::RelativeOffset::END));}
        if self.tab==Tab::Chat&&self.activity.expanded&&(self.details_jump||(self.details_follow&&self.details_dirty)){self.details_jump=false;self.details_dirty=false;scroll_tasks.push(iced::widget::scrollable::snap_to(iced::widget::scrollable::Id::new("activity-details"),iced::widget::scrollable::RelativeOffset::END));}
        Task::batch(scroll_tasks)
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
                Pending::New|Pending::Resume|Pending::History|Pending::Turn=>{self.busy=false;self.turn=None;self.send_on_start=false;if pending==Pending::Turn{self.activity.finish("Request failed");self.conversation.reject_pending();self.restore_failed_prompt();}if matches!(pending,Pending::New|Pending::Turn){self.prompt_notice=format!("Codex rejected the request: {}",field(e,"message"));}},
                Pending::Command=>{self.command_busy=false;self.console_dirty=true;append(&mut self.output,&format!("\nCommand failed: {}\n",field(e,"message")),MAX_LOG);},
                Pending::Limits=>{self.limits="Not available for this account or engine.".into();self.quota_windows.clear();},
                Pending::Plugins|Pending::PluginChange|Pending::Mcp=>self.integration_status=format!("Unavailable: {}",field(e,"message")),
                _=>{}
            }
            if matches!(pending,Pending::DeleteChat|Pending::ArchiveChat|Pending::RestoreChat|Pending::RenameChat){self.mutation_target=None;}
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
                        let draft=self.prompt.clone();self.clear_account_context();if self.settings.identities[idx].is_some()&&!draft.is_empty(){self.prompt_editor=text_editor::Content::with_text(&draft);self.prompt=draft;}self.email.clear();self.workspace_name.clear();
                        self.auth_notice="Codex has not confirmed an account. Browser sign-in alone is not enough.".into();
                        if self.adding_account&&!self.discovering_accounts{self.adding_account=false;self.begin_login(false);}
                    }
                    return;
                }
                self.account=format!("{} · {}",field(a,"type"),field(a,"planType"));
                let Some(identity)=identity else{
                    self.account_verified=false;self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;self.finish_login();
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
                    self.status="Account connected.".into();self.refresh_models();self.refresh_limits();
                    self.restore_project_selection();self.list();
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
            Pending::Logout=>{self.account_verified=false;self.adding_account=false;self.clear_account_context();self.settings.clear_active_preferences();self.settings.identities[self.settings.active_profile]=None;self.save();self.email.clear();self.workspace_name.clear();self.quota_windows.clear();self.archived.clear();self.archive_cursor=None;self.archive_loaded=false;self.plugins.clear();self.plugin_confirm=None;self.plugin_search.clear();self.mcp_servers.clear();self.reset_chat();self.chats.clear();self.pending.retain(|_,(p,_)| !matches!(p,Pending::List|Pending::Archived|Pending::Plugins|Pending::Mcp|Pending::Account|Pending::Limits|Pending::Models));self.auth_url=None;self.login_id=None;self.models.clear();self.model=None;self.effort=None;self.refresh();}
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
            Pending::Limits=>{if self.account_verified{self.show_limits(&r["rateLimits"]);}},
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
            Pending::ArchiveChat|Pending::RestoreChat|Pending::RenameChat|Pending::DeleteChat=>{
                if let Some(id)=self.mutation_target.take(){
                    if matches!(pending,Pending::ArchiveChat|Pending::DeleteChat)&&self.thread.as_deref()==Some(id.as_str()){self.reset_chat();}
                    if matches!(pending,Pending::ArchiveChat|Pending::DeleteChat){self.chats.retain(|c|c.id!=id);}
                    if matches!(pending,Pending::RestoreChat|Pending::DeleteChat){self.archived.retain(|c|c.id!=id);}
                }
                self.rename_draft.clear();self.pending.retain(|_,(p,_)|!matches!(p,Pending::List|Pending::Archived));self.list();self.load_archive_now();
                self.status=match pending{Pending::ArchiveChat=>"Chat archived.",Pending::RestoreChat=>"Chat restored.",Pending::DeleteChat=>"Chat deleted by Codex.",_=>"Chat renamed."}.into();
            }
            Pending::Plugins=>{
                if self.account_verified{self.plugins=chat_ui::Plugin::parse(r);self.integration_status=format!("{} plugins · {} installed",self.plugins.len(),self.plugins.iter().filter(|p|p.installed).count());}
            }
            Pending::PluginChange=>{
                self.integration_status=if r["appsNeedingAuth"].as_array().is_some_and(|a|!a.is_empty()){"Installed; additional authorization is required in the official app.".into()}else{"Plugin change returned. Refreshing catalog; a new conversation may be required.".into()};
                if self.account_verified{self.rpc(Pending::Plugins,"plugin/list",json!({}));}
            }
            Pending::Mcp=>{
                self.mcp_servers.clear();
                if let Some(items)=r["data"].as_array(){for v in items{let tools=v["tools"].as_object().map(|t|t.len()).unwrap_or(0);self.mcp_servers.push(format!("{}  ·  {} tools  ·  {}",field(v,"name"),tools,v["authStatus"].as_str().unwrap_or("auth status unavailable")));}}
                self.mcp_servers.sort();self.integration_status=if r["nextCursor"].is_string(){format!("{} servers shown · more available",self.mcp_servers.len())}else{format!("{} servers",self.mcp_servers.len())};
            }
            Pending::New|Pending::Resume=>{
                self.thread=r["thread"]["id"].as_str().map(str::to_owned);self.busy=false;
                self.transcript=history(&r["thread"]);self.conversation.clear();self.conversation.turns(&r["thread"]["turns"],false);if pending==Pending::Resume{self.activity.history(&r["thread"]["turns"],false);self.restore_console(&r["thread"]["turns"],false);}self.follow_chat=true;self.scroll_latest=true;
                self.status=if self.thread.is_some() {"Chat ready.".into()} else {"No thread ID returned.".into()};
                if pending==Pending::Resume && self.transcript.is_empty() {
                    if let Some(id)=self.thread.clone(){self.busy=self.rpc(Pending::History,"thread/turns/list",json!({"threadId":id,"limit":50,"sortDirection":"desc","itemsView":"full"}));}
                }
                let send=pending==Pending::New&&self.send_on_start;self.send_on_start=false;if send{if self.thread.is_some(){self.send_prompt();if !self.busy{self.prompt_notice=self.status.clone();}}else{self.prompt_notice="Codex did not return a thread ID. Your draft is preserved.".into();}}
                self.list();
            }
            Pending::History=>{
                self.busy=false;self.conversation.turns(&r["data"],true);self.activity.history(&r["data"],true);self.restore_console(&r["data"],true);self.follow_chat=true;self.scroll_latest=true;
                if let Some(turns)=r["data"].as_array(){ for turn in turns.iter().rev(){if let Some(items)=turn["items"].as_array(){for item in items {append(&mut self.transcript,&item_text(item),MAX_TEXT);}}}}
            }
            Pending::Turn=>{self.sent_prompt=None;if self.busy {self.turn=r["turn"]["id"].as_str().map(str::to_owned);self.conversation.set_turn(self.turn.as_deref());}}
            Pending::Stop=>self.status="Interrupt requested.".into(),
            Pending::Command=>{
                self.command_busy=false;
                self.console_dirty=true;append(&mut self.output,&format!("Exit: {}\n\n",r["exitCode"]),MAX_LOG);
                append(&mut self.output,field(r,"stdout"),MAX_LOG);append(&mut self.output,field(r,"stderr"),MAX_LOG);
                self.status="Command finished.".into();
            }
        }
    }
    fn load_archive_now(&mut self){self.pending.retain(|_,(p,_)|*p!=Pending::Archived);self.archive_append=false;self.rpc(Pending::Archived,"thread/list",json!({"archived":true,"limit":40,"currentAccountOnly":true}));}
    fn refresh_limits(&mut self){if self.ready&&self.account_verified&&!self.pending.values().any(|(p,_)|*p==Pending::Limits){self.rpc(Pending::Limits,"account/rateLimits/read",json!({}));}}
    fn show_limits(&mut self,r:&Value) {
        let mut parts=vec![];self.quota_windows.clear();
        for k in ["primary","secondary"] {
            if let Some(p)=r[k]["usedPercent"].as_f64() {
                let remaining=(100.0-p).clamp(0.0,100.0);
                parts.push(format!("{}: {:.0}% remaining",k,remaining));
                let label=r[k]["windowDurationMins"].as_i64().map(quota_label).unwrap_or_else(||k.into());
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
                let proposed=self.proposed.get(field(p,"itemId")).cloned().unwrap_or_default();
                let preview=if method.contains("commandExecution") {command} else {proposed.as_str()};
                // Refuse network requests, filesystem grants, unknown commands and other threads.
                // Sandbox escalation is never approved automatically or from a truncated preview.
                let allow=same && self.account_verified && self.workspace_write && projects::write_safe(&self.roots) && !preview.is_empty() && preview.len()<=12_000
                    && p["networkApprovalContext"].is_null() && p["grantRoot"].is_null()
                    && p["proposedExecpolicyAmendment"].is_null() && p["proposedNetworkPolicyAmendments"].is_null()
                    && method.contains("fileChange")&&chat_ui::scoped_changes(preview,&self.roots,self.cwd.as_deref());
                if !same||!self.account_verified||self.approvals.len()>=8 {self.send_raw(codex::decision(id,false));return;}
                if !allow&&self.development_mode&&self.workspace_write&&projects::write_safe(&self.roots)&&method=="item/commandExecution/requestApproval"{
                    if self.send_raw(codex::decision(id.clone(),false)){
                        append(&mut self.output,"\n[External command escalation declined by Development mode; Codex can try an in-workspace alternative.]\n",MAX_LOG);self.console_dirty=true;self.activity.outcome="External escalation declined".into();self.details_dirty=true;return;
                    }
                }
                if !allow{let description=format!("{}\n{}\n{}\n\nThis action requires access outside the allowed project scope. Continue without escalation to let Codex try an alternative.",method,field(p,"reason"),preview.chars().take(12000).collect::<String>());self.approvals.push_back(Approval{id,description,allow:false,permission:false,grant:None,preview:String::new()});return;}
                self.approvals.push_back(Approval{id,description:format!("{}\n{}\n{}",method,field(p,"reason"),preview),allow,permission:false,grant:None,preview:preview.to_owned()});
            }
            "item/permissions/requestApproval"=>{
                let same=self.account_verified&&self.thread.is_some()&&p["threadId"].as_str()==self.thread.as_deref()&&self.turn.is_some()&&p["turnId"].as_str()==self.turn.as_deref();
                let requested=p["permissions"].to_string();
                if !same||self.approvals.len()>=8{self.send_raw(json!({"id":id,"result":{"permissions":{},"scope":"turn"}}));return;}
                let grant=if self.workspace_write&&requested.len()<=12000{chat_ui::scoped_grant(&p["permissions"],&self.roots)}else{None};
                let allow=grant.is_some();
                self.approvals.push_back(Approval{id,description:format!("Additional permissions requested\n{}\n{}\n\n{}",field(p,"reason"),requested.chars().take(12000).collect::<String>(),if allow{"Grant for this turn only, inside the selected project."}else{"Extra access is outside the permitted project scope."}),allow,permission:true,grant,preview:String::new()});
            }
            _=>{self.send_raw(codex::deny_unknown(id));}
        }
    }
    fn restore_console(&mut self,turns:&Value,reverse:bool){
        if let Some(a)=turns.as_array(){
            let iter:Box<dyn Iterator<Item=&Value>>=if reverse{Box::new(a.iter().rev())}else{Box::new(a.iter())};
            for t in iter{if let Some(items)=t["items"].as_array(){for item in items{
                if field(item,"type")=="commandExecution"{
                    append(&mut self.output,&format!("\n$ {}\n",field(item,"command")),MAX_LOG);
                    append(&mut self.output,field(item,"aggregatedOutput"),MAX_LOG);
                    if let Some(code)=item["exitCode"].as_i64(){append(&mut self.output,&format!("\nExit: {code}\n"),MAX_LOG);}
                }
            }}}
        }
        self.console_dirty=true;self.console_jump=true;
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
                if field(p,"reason")!="workspaceRoutingReady"{self.account_verified=false;self.workspace_write=false;self.workspace_network=false;self.network_confirm=false;self.development_mode=false;self.development_confirm=false;self.quota_windows.clear();self.limits="Checking account…".into();}
                self.pending.retain(|_,(p,_)|*p!=Pending::Account);self.refresh();return;
            }
            "account/rateLimits/updated"=>{if self.account_verified{self.show_limits(&p["rateLimits"]);}return;}
            "serverRequest/resolved"=>{
                self.approvals.retain(|a|a.id!=p["requestId"]);return;
            }
            _=>{}
        }
        if self.thread.is_none() || p["threadId"].as_str()!=self.thread.as_deref(){return;}
        if matches!(method,"turn/started"|"turn/plan/updated"|"item/started"|"item/completed"|"item/mcpToolCall/progress"|"turn/completed"){self.details_dirty=true;}
        match method {
            "turn/started"=>{self.turn=p["turn"]["id"].as_str().map(str::to_owned);self.conversation.set_turn(self.turn.as_deref());self.busy=true;if self.activity.started.is_none(){self.activity.begin();}self.activity.outcome="Processing".into();}
            "item/agentMessage/delta"=>{if let Some(id)=p["turnId"].as_str(){self.conversation.set_turn(Some(id));}append(&mut self.transcript,field(p,"delta"),MAX_TEXT);self.conversation.delta(field(p,"itemId"),field(p,"delta"));self.streamed=true;}
            "item/commandExecution/outputDelta"=>{append(&mut self.output,field(p,"delta"),MAX_LOG);self.console_dirty=true;},
            "turn/plan/updated"=>self.activity.update_plan(p),
            "item/mcpToolCall/progress"=>self.activity.progress(field(p,"itemId"),field(p,"message")),
            "turn/diff/updated"=>{self.diff.clear();append(&mut self.diff,field(p,"diff"),MAX_LOG);}
            "item/started"=>{
                let item=&p["item"];self.activity.item(item,false);
                if field(item,"type")=="agentMessage" { self.streamed=false; }
                if field(item,"type")=="fileChange" {
                    let changes=item["changes"].to_string();
                    if changes.len()<=12_000 && self.proposed.len()<64 {self.proposed.insert(field(item,"id").into(),changes);}
                }
                if field(item,"type")=="commandExecution" {
                    append(&mut self.output,&format!("\n$ {}\n",field(item,"command")),MAX_LOG);self.console_dirty=true;
                }
            }
            "item/completed"=>{
                if let Some(id)=p["turnId"].as_str(){self.conversation.set_turn(Some(id));}let item=&p["item"];self.conversation.item(item);self.activity.item(item,true);
                match field(item,"type") {
                    "agentMessage" if !self.streamed=>append(&mut self.transcript,field(item,"text"),MAX_TEXT),
                    "agentMessage"=>append(&mut self.transcript,"\n",MAX_TEXT),
                    "commandExecution"=>{if let Some(code)=item["exitCode"].as_i64(){append(&mut self.output,&format!("\n[Exit: {code}]\n"),MAX_LOG);self.console_dirty=true;}},
                    "fileChange"=>{
                        self.proposed.remove(field(item,"id"));
                        if self.diff.is_empty(){append(&mut self.diff,&item["changes"].to_string(),MAX_LOG);}
                    }
                    _=>{}
                }
            }
            "turn/completed"=>{
                self.turn=None;self.busy=false;self.approvals.clear();self.proposed.clear();
                self.activity.finish(field(&p["turn"],"status"));self.status=format!("Turn: {}",field(&p["turn"],"status"));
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
    fn active_name(&self)->String{self.settings.identities[self.settings.active_profile].as_ref().map(|a|a.label(self.settings.show_email)).unwrap_or_else(||"Sign in".into())}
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
        {let mut discover=self.btn("Find saved accounts").style(self.button_style(1));if self.switch_allowed(){discover=discover.on_press(Message::DiscoverAccounts);}content=content.push(discover).push(text("Saved account names come from Codex. Inactive accounts are rechecked when selected.").size(12));}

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
    fn context_row<'a>(&'a self,content:impl Into<Element<'a,Message>>,target:ContextTarget)->Element<'a,Message>{
        let mut area=iced::widget::mouse_area(content);
        if self.context_allowed(){area=area.on_right_press(Message::Context(target.clone()));}
        let mut body=column![area].spacing(3);
        if self.context_allowed(){
            if let Some(c)=self.context.as_ref().filter(|c|c.target==target){
                let mut menu=column![].spacing(5);
                let is_project=matches!(&target,ContextTarget::Project(_));
                let archived=self.target_info(&target).is_some_and(|(_,a)|a);
                match c.stage{
                    ContextStage::Menu=>{
                        menu=menu.push(self.btn("Rename").width(Length::Fill).style(self.button_style(2)).on_press(Message::ContextRename))
                            .push(self.btn(if archived{"Restore"}else{"Archive"}).width(Length::Fill).style(self.button_style(2)).on_press(Message::ContextArchive))
                            .push(self.btn("Delete").width(Length::Fill).style(self.button_style(2)).on_press(Message::ContextDelete));
                    }
                    ContextStage::Rename=>{
                        menu=menu.push(text("New name").size(12)).push(self.input("Name",&c.draft).on_input(Message::ContextDraft).on_submit(Message::ContextSave).width(Length::Fill))
                            .push(self.btn("Save").width(Length::Fill).on_press(Message::ContextSave));
                    }
                    ContextStage::Delete=>{
                        menu=menu.push(text(if is_project{"Remove project from list? Files and chats stay."}else{"Permanently delete this Codex conversation?"}).size(13))
                            .push(self.btn("Confirm delete").width(Length::Fill).on_press(Message::ContextConfirm));
                    }
                }
                menu=menu.push(self.btn("Cancel").width(Length::Fill).style(self.button_style(1)).on_press(Message::CloseContext));
                body=body.push(self.panel(menu,Length::Fill));
            }
        }
        body.into()
    }
    fn projects_view(&self)->Element<'_,Message>{
        if !self.account_verified{return self.panel(column![text("Projects").size(26),text("Connect your Codex account to manage its projects.")].spacing(10),Length::Fill).into();}
        let mut body=column![text("Projects").size(26),text("Select one or more directories. A mounted disk can be selected by its mount path; broad roots stay read-only.").size(13)].spacing(12);
        let allowed=self.project_switch_allowed();
        let mut new=self.btn("+ New project");if allowed{new=new.on_press(Message::NewProject);}body=body.push(new);
        for p in self.settings.projects[self.settings.active_profile].iter().filter(|p|!p.archived){
            let mut open=self.btn("Open");let mut edit=self.btn("Edit folders").style(self.button_style(1));let mut more=self.btn("⋯").style(self.button_style(2));
            if allowed{open=open.on_press(Message::OpenProject(p.id.clone()));edit=edit.on_press(Message::EditProject(p.id.clone()));more=more.on_press(Message::Context(ContextTarget::Project(p.id.clone())));}
            body=body.push(self.context_row(self.panel(column![text(&p.name).size(17),text(p.roots.join("\n")).size(12),row![open,edit,more].spacing(6).wrap()].spacing(5),Length::Fill),ContextTarget::Project(p.id.clone())));
        }
        let mut choose=self.btn("Browse").style(self.button_style(1));let mut add=self.btn("Add directory");let mut create=self.btn("Create folder").style(self.button_style(1));let mut save=self.btn("Save & open");
        if allowed{choose=choose.on_press(Message::Pick(true));add=add.on_press(Message::AddRoot);create=create.on_press(Message::CreateFolder);if !self.project_name.trim().is_empty()&&!self.project_roots.is_empty(){save=save.on_press(Message::SaveProject);}}
        body=body.push(text(if self.project_edit.is_some(){"Edit project"}else{"Create project"}).size(21))
            .push(self.input("Project name",&self.project_name).on_input(Message::ProjectName).width(Length::Fill))
            .push(row![self.input("/absolute/path/to/folder",&self.project).on_input(Message::Project).width(Length::Fill),choose,add].spacing(6).wrap())
            .push(row![self.input("New subfolder name",&self.folder_name).on_input(Message::FolderName).width(Length::Fill),create].spacing(6).wrap());
        for (i,p) in self.project_roots.iter().enumerate(){let mut remove=self.btn("Remove").style(self.button_style(2));if allowed{remove=remove.on_press(Message::DropRoot(i));}body=body.push(row![text(format!("{}{}",if i==0{"Primary · "}else{""},p)).size(13).width(Length::Fill),remove].spacing(6));}
        if !self.settings.recent.is_empty(){body=body.push(self.pick(self.settings.recent.clone(),None::<String>,Message::Recent).placeholder("Previously opened folders").width(Length::Fill));}
        body=body.push(save).push(text("Removing a project does not delete its folders or chats. Clear any unsent draft before switching.").size(12));
        self.panel(scrollable(body).height(Length::Fill),Length::Fill).height(Length::Fill).into()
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
                let mut body=column![text("Archive").size(26),text("Archive or restore conversations in the official Codex history.").size(13)].spacing(12);
                let mut load=self.btn("Refresh archive");if self.ready{load=load.on_press(Message::LoadArchive(false));}
                let mut archive=self.btn("Archive current chat").style(self.button_style(1));if self.project_ready()&&self.thread.is_some(){archive=archive.on_press(Message::ArchiveCurrent);}
                body=body.push(row![load,archive].spacing(8).wrap());
                if self.archive_loaded&&self.archived.is_empty(){body=body.push(text("No archived chats found."));}
                for c in &self.archived{let mut restore=self.btn("Restore").style(self.button_style(1));if self.context_allowed(){restore=restore.on_press(Message::RestoreChat(c.id.clone()));}body=body.push(self.context_row(self.panel(row![text(&c.label).width(Length::Fill),restore].spacing(8),Length::Fill),ContextTarget::Chat(c.id.clone())));}
                if self.account_verified{body=body.push(text("Archived projects").size(20));for p in self.settings.projects[self.settings.active_profile].iter().filter(|p|p.archived){let mut more=self.btn("⋯").style(self.button_style(1));if self.context_allowed(){more=more.on_press(Message::Context(ContextTarget::Project(p.id.clone())));}body=body.push(self.context_row(self.panel(row![text(&p.name).width(Length::Fill),more].spacing(8),Length::Fill),ContextTarget::Project(p.id.clone())));}}
                if self.archive_cursor.is_some(){body=body.push(self.btn("Load more").on_press(Message::LoadArchive(true)));}
                body.into()
            }
            Section::Data=>column![text("Local data & privacy").size(26),text("CodeSpace preferences and imported wallpaper stay in the local configuration directory. Codex manages its own account credentials and conversation history.").size(14),checkbox("Remember recent projects",self.settings.remember_projects).on_toggle(Message::RememberProjects),text(format!("{} recent projects",self.settings.recent.len())).size(14),row![self.btn("Open local settings folder").on_press(Message::OpenConfig),self.btn("Clear recent projects").style(self.button_style(1)).on_press(Message::ClearRecent)].spacing(8).wrap(),self.btn("Copy current buffered chat").style(self.button_style(1)).on_press(Message::CopyChat),text("Clearing recent projects does not delete project files or Codex chats. Server-side privacy and account controls remain in the official service.").size(13)].spacing(14).into(),
            Section::Plugins=>{
                let allowed=self.project_ready()&&!self.pending.values().any(|(p,_)|*p==Pending::Plugins);
                let mut refresh=self.btn("Refresh catalog");if allowed{refresh=refresh.on_press(Message::RefreshPlugins);}
                let mut body=column![text("Plugins").size(26),refresh,self.input("Search plugins",&self.plugin_search).on_input(Message::PluginSearch),text(&self.integration_status).size(13)].spacing(10);
                if let Some(a)=&self.plugin_confirm{
                    let (verb,id)=match a{PluginAction::Install(id)=>("Install",id),PluginAction::Uninstall(id)=>("Uninstall",id),PluginAction::Toggle(id,true)=>("Enable",id),PluginAction::Toggle(id,false)=>("Disable",id)};
                    let mut confirm=self.btn("Confirm");if allowed{confirm=confirm.on_press(Message::PluginConfirm);}
                    body=body.push(self.panel(column![text(format!("{verb} {id}?")).size(16),text("Plugins can have additional capabilities and may require separate authorization. Only install plugins you trust.").size(12),row![confirm,self.btn("Cancel").style(self.button_style(1)).on_press(Message::PluginCancel)].spacing(6)].spacing(6),Length::Fill));
                }
                let search=self.plugin_search.to_lowercase();
                for p in &self.plugins{
                    if !search.is_empty()&&!format!("{} {} {}",p.name,p.market,p.description).to_lowercase().contains(&search){continue;}
                    let mut controls=row![].spacing(6);
                    if p.installed{
                        let mut toggle=self.btn(if p.enabled{"Disable"}else{"Enable"}).style(self.button_style(1));let mut remove=self.btn("Uninstall").style(self.button_style(2));
                        if allowed{toggle=toggle.on_press(Message::PluginChoose(PluginAction::Toggle(p.id.clone(),!p.enabled)));remove=remove.on_press(Message::PluginChoose(PluginAction::Uninstall(p.id.clone())));}
                        controls=controls.push(toggle).push(remove);
                    }else{let mut install=self.btn(if p.installable{"Install"}else{"Official app required"});if allowed&&p.installable{install=install.on_press(Message::PluginChoose(PluginAction::Install(p.id.clone())));}controls=controls.push(install);}
                    body=body.push(self.panel(column![text(&p.name).size(17),text(format!("{} · {}",p.market,if p.installed{if p.enabled{"Enabled"}else{"Disabled"}}else{"Not installed"})).size(12),text(&p.description).size(13),controls.wrap()].spacing(6),Length::Fill));
                }
                body.push(text("Catalog availability and installation requirements are enforced by Codex. External authorization and custom marketplace installation are not automated.").size(12)).into()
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
                    text(format!("Interface scale · {:.0}%",self.settings.ui_scale*100.0)),slider(0.5..=2.0,self.settings.ui_scale,Message::UiScale).step(0.05_f32),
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
                row![self.btn("Manage projects").on_press(Message::Tab(Tab::Projects)),self.btn("Open folder").style(self.button_style(1)).on_press(Message::OpenFolder)].spacing(8),
                self.permission_controls(),
                text("Read-only by default. Project writes require explicit permission. Network can be enabled for one request or the current chat using Development mode. System access remains restricted.").size(13)].spacing(14).into(),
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
    fn sidebar_limits(&self)->Element<'_,Message>{
        let mut body=column![].spacing(6);
        for label in ["5-hour","Weekly"]{
            let data=if self.account_verified{self.quota_windows.iter().find(|(name,_,_)|name==label)}else{None};
            let value=data.map(|(_,v,_)|*v);
            let color=value.map(|v|if v<=10.0{Color::from_rgb(0.86,0.25,0.25)}else if v<=25.0{Color::from_rgb(0.85,0.60,0.20)}else{appearance::accent(&self.settings.accent)}).unwrap_or(Color::TRANSPARENT);
            let bar=iced::widget::progress_bar(0.0..=100.0,value.unwrap_or(0.0)).height(Length::Fixed(4.0)).style(move|theme|{
                let mut style=iced::widget::progress_bar::primary(theme);style.bar=color.into();style.border.radius=3.0.into();style
            });
            body=body.push(column![row![text(label).size(11),iced::widget::Space::with_width(Length::Fill),text(value.map(|v|format!("{v:.0}% left")).unwrap_or_else(||"—".into())).size(11)].spacing(4),bar].spacing(3));
        }
        body.into()
    }
    fn activity_view(&self)->Element<'_,Message>{
        let active=self.busy||self.command_busy;
        let title=if !self.approvals.is_empty(){"Waiting for approval".into()}else if self.command_busy{"Running console command".into()}else if self.activity.outcome.is_empty(){"Waiting for Codex".into()}else{self.activity.outcome.clone()};
        let time=self.activity.started.map(|t|{let s=t.elapsed().as_secs();format!(" · {}m {:02}s",s/60,s%60)}).unwrap_or_default();
        let count=self.activity.entries.len();
        let mut body=column![row![text(format!("{}{} · {} actions",if active{title}else{"Activity".into()},time,count)).size(12).width(Length::Fill),self.btn(if self.activity.expanded{"Hide details"}else{"Details"}).padding([4,7]).style(self.button_style(2)).on_press(Message::ToggleActivity),self.btn("Console").padding([4,7]).style(self.button_style(2)).on_press(Message::Tab(Tab::Terminal))].spacing(5)].spacing(4);
        if self.activity.expanded{
            let mut details=column![].spacing(6);
            if !self.activity.explanation.is_empty(){details=details.push(text(&self.activity.explanation).size(12));}
            for (step,status) in &self.activity.plan{details=details.push(text(format!("{}  {step}",match status.as_str(){"completed"=>"✓","inProgress"=>"▶",_=>"○"})).size(12));}
            for e in &self.activity.entries{
                let elapsed=e.elapsed.map(|ms|format!(" · {:.1}s",ms as f64/1000.0)).unwrap_or_default();
                details=details.push(text(format!("{} · {}{}",e.title,e.state,elapsed)).size(12));
                if !e.detail.is_empty(){details=details.push(text(&e.detail).size(11));}
            }
            body=body.push(row![iced::widget::Space::with_width(Length::Fill),self.btn("Latest").style(self.button_style(2)).on_press(Message::LatestDetails)].spacing(4)).push(scrollable(details).id(iced::widget::scrollable::Id::new("activity-details")).on_scroll(|v|Message::ScrollDetails(v.relative_offset().y)).height(Length::Fixed(150.0)));
        }
        self.panel(body,Length::Fill).padding(6).into()
    }
    fn view(&self)->Element<'_,Message> {
        if self.update_installing{return container(column![text("Updating CodeSpace").size(28),text(&self.update_status).size(15),text("The window will restart automatically after verification.").size(13)].spacing(14)).center_x(Length::Fill).center_y(Length::Fill).into();}
        let mut new_chat=self.btn("+ New chat").padding([7,10]).width(Length::Fill);if self.project_switch_allowed(){new_chat=new_chat.on_press(Message::NewChat);}
        let mut sidebar=column![text("CodeSpace").size(23),new_chat,self.input("Search chats",&self.search).padding(6).on_input(Message::Search)].spacing(7);
        let mut navigation=column![].spacing(4);
        navigation=navigation.push(row![text("Projects").size(12).width(Length::Fill),self.btn("+").padding([3,7]).style(self.button_style(2)).on_press(Message::NewProject)].spacing(3));
        if self.account_verified{
            for p in self.settings.projects[self.settings.active_profile].iter().filter(|p|!p.archived){
                let active=self.project_id.as_ref()==Some(&p.id);
                let mut b=self.btn(text(format!("{}{}",if active{"▸ "}else{""},chat_ui::short_title(&p.name,28))).size(13)).padding([6,8]).width(Length::Fill).style(self.button_style(if active{1}else{2}));
                if self.project_switch_allowed(){b=b.on_press(Message::OpenProject(p.id.clone()));}
                navigation=navigation.push(self.context_row(b,ContextTarget::Project(p.id.clone())));
            }
            if !self.settings.projects[self.settings.active_profile].iter().any(|p|!p.archived){navigation=navigation.push(text("No projects").size(11));}
        }
        let mut general=self.btn("General").padding([3,5]).style(self.button_style(if self.roots.is_empty(){1}else{2}));
        if self.project_switch_allowed(){general=general.on_press(Message::GeneralChat);}
        let mut refresh=self.btn("Refresh").padding([3,5]).style(self.button_style(2));if self.can_open_chat(){refresh=refresh.on_press(Message::RefreshChats);}
        navigation=navigation.push(row![text("Chats").size(12).width(Length::Fill),general,refresh].spacing(3));
        let search=self.search.to_lowercase();
        let mut shown=0;
        for c in &self.chats {
            if !search.is_empty()&&!c.label.to_lowercase().contains(&search){continue;}
            shown+=1;
            let active=self.thread.as_deref()==Some(c.id.as_str());
            let title=chat_ui::short_title(&c.label,29);
            // Different thread IDs can have identical previews; never silently discard them.
            let duplicate=self.chats.iter().any(|other|other.id!=c.id&&chat_ui::short_title(&other.label,29)==title);
            let label=if duplicate{let suffix=c.id.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<String>();format!("{} · {}",chat_ui::short_title(&c.label,21),suffix)}else{title};
            let mut b=self.btn(text(label).size(13)).padding([6,8]).width(Length::Fill).style(self.button_style(if active{1}else{2}));
            if self.can_open_chat(){b=b.on_press(Message::SelectChat(c.clone()));}navigation=navigation.push(self.context_row(b,ContextTarget::Chat(c.id.clone())));
        }
        if shown==0&&self.account_verified{navigation=navigation.push(text(if search.is_empty(){"No chats"}else{"No matching chats"}).size(11));}
        if self.chat_cursor.is_some(){let mut more=self.btn("Load more").padding([4,7]).style(self.button_style(2));if self.can_open_chat(){more=more.on_press(Message::MoreChats);}navigation=navigation.push(more);}
        sidebar=sidebar.push(scrollable(navigation).height(Length::Fill))
            .push(row![self.btn("Cloud ↗").padding([3,6]).style(self.button_style(2)).on_press(Message::OpenCloudCodex),self.btn("Archive").padding([3,6]).style(self.button_style(2)).on_press(Message::Section(Section::Archive))].spacing(5))
            .push(self.sidebar_limits())
            .push(row![self.btn(text(self.active_name()).size(12)).padding([5,6]).style(self.button_style(2)).width(Length::Fill).on_press(Message::Section(Section::Account)),self.btn("Settings").padding([5,6]).style(self.button_style(1)).on_press(Message::Section(Section::Appearance))].spacing(5));
        let compact=self.compact();
        let sidebar=self.panel(sidebar,if compact{Length::Fill}else{Length::Fixed(self.settings.sidebar_width)}).height(Length::Fill);
        let mut tabs=row![self.btn("☰").style(self.button_style(2)).on_press(Message::ToggleSidebar)].spacing(6);
        if self.tab==Tab::Settings {tabs=tabs.push(self.btn("Back to chat").style(self.button_style(1)).on_press(Message::Tab(Tab::Chat)));}
        else {tabs=tabs.push(self.nav("Chat",Tab::Chat)).push(self.nav("Projects",Tab::Projects));if !self.roots.is_empty(){tabs=tabs.push(self.nav("Changes",Tab::Changes));}if self.settings.show_console{tabs=tabs.push(self.nav("Console",Tab::Terminal));}}
        tabs=tabs.push(self.btn("−").style(self.button_style(2)).on_press(Message::Zoom(-10))).push(self.btn(text(format!("{:.0}%",self.settings.ui_scale*100.0))).style(self.button_style(2)).on_press(Message::Zoom(0))).push(self.btn("+").style(self.button_style(2)).on_press(Message::Zoom(10)));
        let mut center=column![tabs.wrap()].spacing(self.settings.spacing.min(8.0)).width(Length::Fill).height(Length::Fill);
        let quiet=matches!(self.status.as_str(),"Engine connected."|"Chat ready."|"Turn: completed"|"Project selected. Start or resume a chat."|"Start the local Codex engine.");
        if self.settings.show_status||!quiet {center=center.push(text(&self.status).size(12));}
        if self.tab==Tab::Chat&&self.account_verified{let scope=self.project_id.as_ref().and_then(|id|self.settings.projects[self.settings.active_profile].iter().find(|p|&p.id==id)).map(|p|format!("Project: {}",p.name)).unwrap_or_else(||if self.roots.is_empty(){"General chat".into()}else{"Local workspace".into()});center=center.push(text(scope).size(11));}
        if let Some(a)=self.approvals.front(){
            let mut yes=self.btn("Approve once");if a.allow&&self.account_verified&&self.workspace_write&&projects::write_safe(&self.roots){yes=yes.on_press(Message::Approve(a.id.clone(),true));}
            let actions=if a.allow{row![yes,self.btn("Decline").style(self.button_style(1)).on_press(Message::Approve(a.id.clone(),false))].spacing(8)}
                else{row![self.btn("Continue without escalation").on_press(Message::Approve(a.id.clone(),false))].spacing(8)};
            center=center.push(self.panel(column![text(if a.allow{"Review Codex request"}else{"Action outside allowed scope"}).size(17),scrollable(text(&a.description).size(12)).height(Length::Fixed(150.0)),actions].spacing(8),Length::Fill));
        }
        match self.tab{
            Tab::Chat=>{
                if self.conversation.items.is_empty(){
                    let mut start=column![text(if !self.ready{"Connect to Codex"}else if !self.account_verified{"Connect your account"}else if self.roots.is_empty(){"How can Codex help?"}else{"What shall we build?"}).size(29)].spacing(13);
                    if !self.ready{start=start.push(self.btn("Connect to Codex").on_press(Message::Connect));}else if !self.account_verified{start=start.push(self.auth_controls()).push(self.btn("Account settings").style(self.button_style(2)).on_press(Message::Section(Section::Account)));}else if self.roots.is_empty(){start=start.push(text("Ask anything, without opening a project.").size(14));}else{start=start.push(text("Type a message to start working in your project.").size(14));}
                    center=center.push(self.panel(container(start).center_x(Length::Fill).center_y(Length::Fill),Length::Fill).height(Length::Fill));
                }else{
                    let mut tools=row![].spacing(6);
                    let display=self.conversation.display_items();
                    let count=display.len();
                    let mut bytes=0usize;let mut start=count;
                    for (i,item) in display.iter().enumerate().rev(){bytes+=item.text.len();start=i;if bytes>=self.transcript_limit{break;}}
                    if start>0{tools=tools.push(self.btn("Show earlier").style(self.button_style(1)).on_press(Message::MoreHistory));}
                    tools=tools.push(iced::widget::Space::with_width(Length::Fill)).push(self.btn("Latest ↓").style(self.button_style(1)).on_press(Message::LatestChat));
                    if self.settings.show_copy{tools=tools.push(self.btn("Copy").style(self.button_style(1)).on_press(Message::CopyChat));}
                    let mut messages=column![].spacing(14).width(Length::Fill);
                    let dark=appearance::dark(&self.settings.background);let accent=appearance::accent(&self.settings.accent);
                    for item in display.into_iter().skip(start){
                        let user=item.user;
                        let surface=if user{if dark{Color::from_rgb(0.19+accent.r*0.12,0.12+accent.g*0.12,0.12+accent.b*0.12)}else{Color::from_rgb(0.94+accent.r*0.03,0.89+accent.g*0.03,0.89+accent.b*0.03)}}else if dark{Color::from_rgb8(35,36,40)}else{Color::from_rgb8(244,245,247)};
                        let radius=self.settings.radius;
                        let copy=self.btn("Copy").style(self.button_style(2)).padding(4).on_press(Message::CopyBubble(item.text.clone()));
                        let bubble=container(column![row![text(if user{"You"}else{"Codex"}).size(12),iced::widget::Space::with_width(Length::Fill),copy].spacing(4),text(item.text).size(self.settings.chat_size).font(if self.settings.font_family=="Monospace"{iced::Font::MONOSPACE}else{iced::Font::DEFAULT})].spacing(6)).padding(12).width(Length::FillPortion(8)).style(move |_|container::Style{background:Some(surface.into()),border:iced::Border{radius:radius.into(),..Default::default()},text_color:Some(if dark{Color::WHITE}else{Color::from_rgb8(29,33,41)}),..Default::default()});
                        let spacer=iced::widget::Space::with_width(Length::FillPortion(2));
                        messages=messages.push(if user{row![spacer,bubble]}else{row![bubble,spacer]});
                    }
                    center=center.push(self.panel(column![tools,scrollable(messages).id(iced::widget::scrollable::Id::new("chat-history")).on_scroll(|v|Message::ScrollChat(v.relative_offset().y)).height(Length::Fill)].spacing(8),Length::Fill).height(Length::Fill));
                }
                if self.account_verified&&(self.busy||!self.activity.entries.is_empty()||!self.activity.plan.is_empty()){center=center.push(self.activity_view());}
                let efforts=self.model.as_ref().map(|m|m.efforts.clone()).unwrap_or_default();
                let model=self.pick(self.models.clone(),self.model.clone(),Message::Model).padding([4,7]).placeholder("Default model").width(Length::Fill);
                let effort=self.pick(efforts,self.effort.clone(),Message::Effort).padding([4,7]).placeholder("Default effort").width(Length::Fill);
                let mut send=self.btn("Send").padding([5,12]);if self.project_ready()&&!self.prompt.trim().is_empty(){send=send.on_press(Message::Send);}
                let mut stop=self.btn("Stop").style(self.button_style(1)).padding([5,9]);if self.turn.is_some(){stop=stop.on_press(Message::Stop);}
                let radius=self.settings.input_radius;
                let height=(self.prompt_editor.line_count().clamp(1,5) as f32*18.0+18.0).clamp(38.0,108.0);
                let mut composer=text_editor(&self.prompt_editor).placeholder(if self.roots.is_empty(){"Message Codex…"}else{"Describe your task…"}).height(Length::Fixed(height)).padding(6).size(self.settings.chat_size).style(move|theme,status|{let mut s=text_editor::default(theme,status);s.border.radius=radius.into();s});
                if self.can_edit_prompt(){composer=composer.on_action(Message::PromptEdit).key_binding(|event|{
                    use iced::keyboard::{Key,key::Named};
                    if event.status==text_editor::Status::Focused{
                        match event.key.as_ref(){
                            Key::Named(Named::Enter) if !event.modifiers.shift()=>return Some(text_editor::Binding::Custom(Message::Send)),
                            Key::Character("v"|"V"|"м"|"М") if event.modifiers.command()&&!event.modifiers.alt()=>return Some(text_editor::Binding::Custom(Message::PastePrompt)),
                            _=>{}
                        }
                    }
                    text_editor::Binding::from_key_press(event)
                });}
                let mut paste=self.btn("Paste").padding([4,7]).style(self.button_style(2));let mut load=self.btn("Load text").padding([4,7]).style(self.button_style(2));
                if self.can_edit_prompt(){paste=paste.on_press(Message::PastePrompt);load=load.on_press(Message::LoadPrompt);}
                let mut composer_panel=column![].spacing(5);
                if self.settings.show_model_picker{composer_panel=composer_panel.push(row![model,effort].spacing(5));}
                composer_panel=composer_panel.push(composer);
                let mut actions=row![paste,load].spacing(4);
                if !self.roots.is_empty(){
                    let scope=if self.development_mode{"Dev mode"}else if self.workspace_write{"Write"}else{"Read-only"};
                    actions=actions.push(self.btn(text(format!("{scope} {}",if self.permissions_expanded{"▴"}else{"▾"})).size(12)).padding([4,6]).style(self.button_style(1)).on_press(Message::TogglePermissions));
                }
                let count=text(format!("{:.1}/512 KiB",self.prompt.len() as f32/1024.0)).size(10);
                if compact{
                    composer_panel=composer_panel.push(actions.wrap()).push(row![count,iced::widget::Space::with_width(Length::Fill),send,stop].spacing(5));
                }else{
                    composer_panel=composer_panel.push(actions.push(iced::widget::Space::with_width(Length::Fill)).push(count).push(send).push(stop));
                }
                if !self.prompt_notice.is_empty(){composer_panel=composer_panel.push(text(&self.prompt_notice).size(11));}
                if !self.roots.is_empty()&&(self.permissions_expanded||self.development_confirm||self.network_confirm){composer_panel=composer_panel.push(self.permission_controls());}
                if self.account_verified{center=center.push(self.panel(composer_panel,Length::Fill).padding(7));}
            }
            Tab::Projects=>center=center.push(self.projects_view()),
            Tab::Changes=>{
                let body=if self.diff.is_empty(){"No changes reported for this turn."}else{&self.diff};
                center=center.push(self.panel(column![text("File changes").size(24),scrollable(text(body).font(iced::Font::MONOSPACE).size(13)).height(Length::Fill)].spacing(12),Length::Fill).height(Length::Fill));
            }
            Tab::Terminal=>{
                let body=if self.output.is_empty(){"Command output appears here."}else{&self.output};
                let mut run=self.btn("Run");if self.project_ready()&&!self.roots.is_empty()&&!self.command.trim().is_empty(){run=run.on_press(Message::RunCommand);}
                center=center.push(self.panel(column![row![text("Command console").size(24).width(Length::Fill),self.btn("Latest").style(self.button_style(1)).on_press(Message::LatestConsole),self.btn("Copy log").style(self.button_style(2)).on_press(Message::CopyConsole)].spacing(6).wrap(),text("Codex output · manual commands: read-only sandbox, 15 s timeout").size(13),scrollable(text(body).font(iced::Font::MONOSPACE).size(13)).id(iced::widget::scrollable::Id::new("command-console")).on_scroll(|v|Message::ScrollConsole(v.relative_offset().y)).height(Length::Fill),row![self.input("Command and arguments",&self.command).on_input(Message::Command).on_submit(Message::RunCommand).padding(10).width(Length::Fill),run].spacing(8)].spacing(12),Length::Fill).height(Length::Fill));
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
    #[test] fn general_chat_does_not_require_project(){let mut s=Space::default();s.settings=Settings::default();s.ready=true;s.account_verified=true;s.cwd=None;assert!(s.project_ready());assert_eq!(s.sandbox()["type"],"readOnly");}
    #[test] fn context_targets_selected_chat_not_active(){
        let mut s=Space::default();s.settings=Settings::default();s.ready=true;s.account_verified=true;s.thread=Some("active".into());
        s.chats.push(Chat{id:"other".into(),label:"Other chat".into(),cwd:None});
        let _=s.update(Message::Context(ContextTarget::Chat("other".into())));
        assert_eq!(s.context.as_ref().unwrap().target,ContextTarget::Chat("other".into()));
        let _=s.update(Message::ContextDelete);assert_eq!(s.context.as_ref().unwrap().stage,ContextStage::Delete);assert_eq!(s.thread.as_deref(),Some("active"));
        s.mutation_target=Some("other".into());s.pending.insert(42,(Pending::DeleteChat,Instant::now()));
        s.frame(json!({"id":42,"result":{}}));assert_eq!(s.thread.as_deref(),Some("active"));assert!(s.chats.is_empty());
    }
    #[test] fn older_projects_default_unarchived(){let p:projects::Project=serde_json::from_value(json!({"id":"old","name":"Old","roots":["/tmp"]})).unwrap();assert!(!p.archived);}
    #[test] fn long_multiline_prompt_limit(){let s="line of text\n".repeat(10000);assert!(s.len()>65536);assert!(prompt_fits(&s));assert!(!prompt_fits(&"x".repeat(MAX_PROMPT+1)));}
    #[test] fn quota_windows_are_labeled_by_duration(){assert_eq!(quota_label(300),"5-hour");assert_eq!(quota_label(10080),"Weekly");assert_ne!(quota_label(60),"5-hour");}
    #[test] fn markdown_paste_and_first_turn_rpc(){
        let mut s=Space::default();s.settings=Settings::default();s.ready=true;s.account_verified=true;
        let dir=tempfile::tempdir().unwrap();s.cwd=Some(dir.path().to_string_lossy().into_owned());
        let (session,rx)=codex::Session::mock();s.session=Some(session);
        let source="# Етап 1\n\n- Перевір інструменти\n- Не запускай повну компіляцію\n\n".repeat(1300);
        assert!(source.len()>65536);assert!(prompt_fits(&source));
        let _=s.update(Message::PromptEdit(text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(source.clone())))));
        assert_eq!(s.prompt.trim_end(),source.trim_end());let actual=s.prompt.clone();
        let _=s.update(Message::Send);let start=rx.try_recv().unwrap();assert_eq!(start["method"],"thread/start");assert!(s.busy);
        s.frame(json!({"id":start["id"],"result":{"thread":{"id":"test-thread","turns":[]}}}));
        let turn=rx.try_recv().unwrap();assert_eq!(turn["method"],"turn/start");assert_eq!(turn["params"]["input"][0]["text"],actual);
        s.frame(json!({"id":turn["id"],"error":{"code":-32602,"message":"test rejection"}}));
        assert_eq!(s.prompt,actual);assert!(s.prompt_notice.contains("test rejection"));
    }
    #[test] fn project_network_requires_explicit_confirmation(){
        let mut s=Space::default();s.settings=Settings::default();s.ready=true;s.account_verified=true;
        let d=tempfile::tempdir().unwrap();let root=d.path().canonicalize().unwrap().to_string_lossy().into_owned();s.roots=vec![root.clone()];s.cwd=Some(root);
        let _=s.update(Message::Network(true));assert!(!s.workspace_network);
        let _=s.update(Message::Write(true));assert!(s.workspace_write);assert_eq!(s.sandbox()["networkAccess"],false);
        let _=s.update(Message::Network(true));assert!(s.network_confirm);assert!(!s.workspace_network);
        let _=s.update(Message::NetworkConfirm);assert_eq!(s.sandbox()["networkAccess"],true);
        let _=s.update(Message::Write(false));assert!(!s.workspace_network);assert_eq!(s.sandbox()["type"],"readOnly");
    }
    #[test] fn development_mode_does_not_grant_external_commands(){
        let mut s=Space::default();s.settings=Settings::default();s.ready=true;s.account_verified=true;
        let d=tempfile::tempdir().unwrap();let root=d.path().canonicalize().unwrap().to_string_lossy().into_owned();s.roots=vec![root.clone()];s.cwd=Some(root);
        let _=s.update(Message::Development(true));assert!(!s.development_mode);
        let _=s.update(Message::Write(true));let _=s.update(Message::Development(true));assert!(s.development_confirm);assert_eq!(s.sandbox()["networkAccess"],false);
        let _=s.update(Message::DevelopmentConfirm);assert!(s.development_mode);assert_eq!(s.sandbox()["type"],"workspaceWrite");assert_eq!(s.sandbox()["networkAccess"],true);
        let (session,rx)=codex::Session::mock();s.session=Some(session);s.thread=Some("thread".into());s.turn=Some("turn".into());s.busy=true;
        s.server_request("item/commandExecution/requestApproval",json!(42),&json!({"threadId":"thread","turnId":"turn","itemId":"x","command":"test command"}));
        assert_eq!(rx.try_recv().unwrap(),codex::decision(json!(42),false));assert!(s.approvals.is_empty());
        s.busy=false;let _=s.update(Message::Write(false));assert!(!s.development_mode);assert_eq!(s.sandbox()["type"],"readOnly");
    }
    #[test] fn default_is_read_only(){let s=Space::default();assert_eq!(s.sandbox()["type"],"readOnly");}
    #[test] fn history_formats_messages(){let t=json!({"turns":[{"items":[{"type":"userMessage","content":[{"type":"text","text":"Hello"}]},{"type":"agentMessage","text":"World"}]}]});let h=history(&t);assert!(h.contains("Hello")&&h.contains("World"));}
}
