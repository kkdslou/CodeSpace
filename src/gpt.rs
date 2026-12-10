//! Experimental, independent Sign in with ChatGPT client.
//! Never reads Codex credentials; secrets stay in memory only.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD,Engine};
use jsonwebtoken::{decode,decode_header,Algorithm,DecodingKey,Validation};
use reqwest::blocking::{Client,Response};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{fmt,io::{BufRead,BufReader,Read,Write},net::{TcpListener,TcpStream},process::Command,sync::{Arc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
use url::Url;
const AUTH:&str="https://auth.openai.com";
const RESOURCE:&str="https://api.openai.com/v1";
const MAX_JSON:usize=2*1024*1024;
const MAX_TEXT:usize=120_000;
const SCOPES:&str="openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub struct Registration{pub client_id:String,pub subject:String,pub email:String,pub name:String}
impl Registration{
    pub fn label(&self,show_email:bool)->String{
        if show_email&&!self.email.is_empty(){self.email.clone()}
        else if !self.name.is_empty(){self.name.clone()}
        else if !self.email.is_empty(){self.email.split('@').next().unwrap_or(&self.email).to_owned()}
        else{"ChatGPT account".into()}
    }
}
struct Secrets{access:String,refresh:Option<String>,expires:Instant}
#[derive(Clone)]
pub struct Session{pub registration:Registration,secrets:Arc<Secrets>}
impl fmt::Debug for Session{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str("GptSession { credentials: [redacted] }")}}
impl Session{pub fn fresh(&self)->bool{self.secrets.expires>Instant::now()+Duration::from_secs(20)}}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Model{pub slug:String,pub label:String}
impl fmt::Display for Model{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(&self.label)}}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct ChatMessage{role:String,content:String}
impl ChatMessage{
    pub fn user(content:String)->Self{Self{role:"user".into(),content}}
    pub fn assistant(content:String)->Self{Self{role:"assistant".into(),content}}
    pub fn valid(&self)->bool{matches!(self.role.as_str(),"user"|"assistant")&&self.content.len()<=MAX_TEXT}
    pub fn len(&self)->usize{self.content.len()}
    pub fn user_text(&self)->Option<&str>{(self.role=="user").then_some(self.content.as_str())}
    pub fn render(&self)->String{format!("{}\n{}\n\n",if self.role=="user"{"You"}else{"GPT"},self.content)}
}
#[derive(Default)]
pub struct Slot{
    pub session:Option<Session>,pub models:Vec<Model>,pub model:Option<Model>,
    pub history:Vec<ChatMessage>,pub draft:String,pub status:String,
    pub library:Vec<crate::library::Chat>,pub selected:Option<String>,pub library_ok:bool,pub search:String,pub import_path:String,pub import_confirm:bool,
}
pub fn host_id()->String{format!("urn:uuid:{}",uuid::Uuid::new_v4())}
fn random()->String{format!("{}{}",uuid::Uuid::new_v4().simple(),uuid::Uuid::new_v4().simple())}
fn client(seconds:u64)->Result<Client,String>{
    Client::builder().https_only(true).redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(seconds)).build().map_err(|_|"Cannot initialize secure HTTPS transport.".into())
}
fn clean(s:Option<&str>)->String{s.unwrap_or("").chars().filter(|c|!c.is_control()).take(254).collect()}
fn json_response(mut r:Response)->Result<Value,String>{
    let status=r.status();
    let mut bytes=Vec::new();(&mut r).take(MAX_JSON as u64+1).read_to_end(&mut bytes).map_err(|_|"Network response interrupted.")?;
    if bytes.len()>MAX_JSON{return Err("Server response exceeds size limit.".into());}
    let v:Value=serde_json::from_slice(&bytes).map_err(|_|format!("Invalid JSON response (HTTP {}).",status.as_u16()))?;
    if !status.is_success(){return Err(format!("OpenAI request declined (HTTP {}). Check authorization or plan usage.",status.as_u16()));}
    Ok(v)
}
struct Callback{code:String,client_id:Option<String>}
fn callback(target:&str,port:u16,state:&str)->Result<Option<Callback>,String>{
    if !target.starts_with("/auth/callback?")||target.len()>16_384{return Ok(None);}
    let u=Url::parse(&format!("http://127.0.0.1:{port}{target}")).map_err(|_|"Invalid authorization callback.")?;
    if u.path()!="/auth/callback"||u.host_str()!=Some("127.0.0.1")||u.port()!=Some(port){return Ok(None);}
    let mut values=std::collections::HashMap::new();
    for (k,v) in u.query_pairs(){if values.insert(k.into_owned(),v.into_owned()).is_some(){return Ok(None);}}
    if values.get("state").map(String::as_str)!=Some(state){return Ok(None);}
    if values.contains_key("error"){return Err("Sign-in was declined or cancelled.".into());}
    let code=values.remove("code").filter(|s|!s.is_empty()&&s.len()<=8192&&!s.chars().any(char::is_control)).ok_or("Missing authorization code.")?;
    Ok(Some(Callback{code,client_id:values.remove("client_id")}))
}
fn respond(stream:&mut TcpStream,success:bool){
    let text=if success{"Return to CodeSpace to finish signing in."}else{"This callback was not accepted. Return to CodeSpace."};
    let _=write!(stream,"HTTP/1.1 {}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",if success{"200 OK"}else{"400 Bad Request"},text.len(),text);
}
fn receive(listener:TcpListener,port:u16,state:&str,cancel:&AtomicBool)->Result<Callback,String>{
    listener.set_nonblocking(true).map_err(|_|"Cannot configure callback listener.")?;
    let deadline=Instant::now()+Duration::from_secs(180);
    while Instant::now()<deadline&&!cancel.load(Ordering::Acquire){
        let (mut stream,peer)=match listener.accept(){Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>{std::thread::sleep(Duration::from_millis(80));continue;},Err(_)=>return Err("Callback listener failed.".into())};
        if !peer.ip().is_loopback(){continue;}
        let _=stream.set_read_timeout(Some(Duration::from_secs(2)));let _=stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut request=String::new();
        let mut headers=String::new();
        {
            let mut reader=BufReader::new(&mut stream).take(24*1024);
            if reader.read_line(&mut request).is_err()||request.len()>16_384{continue;}
            loop{let mut line=String::new();match reader.read_line(&mut line){Ok(0)|Err(_)=>break,Ok(_)=>{if line=="\r\n"||line=="\n"{break;}headers.push_str(&line);}}}
        }
        let mut parts=request.split_whitespace();
        if parts.next()!=Some("GET"){respond(&mut stream,false);continue;}
        let Some(target)=parts.next()else{continue;};
        if !headers.lines().any(|line|line.split_once(':').is_some_and(|(k,v)|k.eq_ignore_ascii_case("Host")&&v.trim()==format!("127.0.0.1:{port}"))){respond(&mut stream,false);continue;}
        match callback(target,port,state){
            Ok(Some(cb))=>{respond(&mut stream,true);return Ok(cb);}
            Ok(None)=>respond(&mut stream,false),
            Err(e)=>{respond(&mut stream,false);return Err(e);}
        }
    }
    Err(if cancel.load(Ordering::Acquire){"Sign-in cancelled."}else{"Sign-in timed out."}.into())
}
fn valid_client(id:&str)->bool{!id.is_empty()&&id!="dynamic_agent_client"&&id.len()<=200&&id.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-')}
fn identity(http:&Client,token:&str,client_id:&str,nonce:&str)->Result<Registration,String>{
    if token.len()>65_536{return Err("Oversized ID token.".into());}
    let header=decode_header(token).map_err(|_|"Invalid ID token header.")?;
    if header.alg!=Algorithm::RS256{return Err("Unsupported identity signature.".into());}
    let kid=header.kid.filter(|s|!s.is_empty()).ok_or("Missing identity signing key.")?;
    let keys=json_response(http.get(format!("{AUTH}/.well-known/jwks.json")).send().map_err(|_|"Cannot load identity signing keys.")?)?;
    let mut matches=keys["keys"].as_array().ok_or("Invalid signing key response.")?.iter().filter(|k|k["kid"].as_str()==Some(kid.as_str()));
    let k=matches.next().ok_or("Unknown identity signing key.")?;
    if matches.next().is_some()||k["kty"].as_str()!=Some("RSA")||k["alg"].as_str().is_some_and(|x|x!="RS256")||k["use"].as_str().is_some_and(|x|x!="sig"){return Err("Invalid signing key.".into());}
    let n=k["n"].as_str().ok_or("Missing RSA modulus.")?;
    if URL_SAFE_NO_PAD.decode(n).map_err(|_|"Invalid RSA modulus.")?.len()<256{return Err("Identity signing key is too small.".into());}
    let key=DecodingKey::from_rsa_components(n,k["e"].as_str().ok_or("Missing RSA exponent.")?).map_err(|_|"Invalid RSA key.")?;
    let mut validation=Validation::new(Algorithm::RS256);
    validation.set_issuer(&[AUTH]);validation.set_audience(&[client_id]);validation.set_required_spec_claims(&["exp","iss","aud","sub"]);validation.leeway=5;validation.validate_nbf=true;
    let claims=decode::<Value>(token,&key,&validation).map_err(|_|"Identity verification failed.")?.claims;
    if claims["nonce"].as_str()!=Some(nonce){return Err("Identity nonce mismatch.".into());}
    let sub=claims["sub"].as_str().filter(|v|!v.is_empty()&&v.len()<=1024).ok_or("Missing verified identity.")?;
    Ok(Registration{client_id:client_id.into(),subject:sub.into(),email:clean(claims["email"].as_str()),name:clean(claims["name"].as_str())})
}
pub fn sign_in(host:String,previous:Option<Registration>,cancel:Arc<AtomicBool>)->Result<Session,String>{
    let http=client(25)?;
    let listener=TcpListener::bind(("127.0.0.1",0)).map_err(|_|"Cannot start local sign-in callback.")?;
    let port=listener.local_addr().map_err(|_|"Cannot read callback port.")?.port();
    let redirect=format!("http://127.0.0.1:{port}/auth/callback");
    let state=random();let nonce=random();let verifier=random();
    let challenge=URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut auth=Url::parse(&format!("{AUTH}/api/accounts/authorize")).map_err(|_|"Invalid authorization endpoint.")?;
    {
        let mut q=auth.query_pairs_mut();
        q.append_pair("client_id",previous.as_ref().map(|p|p.client_id.as_str()).unwrap_or("dynamic_agent_client"));
        if let Some(p)=&previous{if !valid_client(&p.client_id){return Err("Invalid saved client registration.".into());}if !p.email.is_empty(){q.append_pair("login_hint",&p.email);}}else{q.append_pair("agent_name_hint","CodeSpace");}
        q.append_pair("ext_agent_host_id",&host).append_pair("response_type","code").append_pair("redirect_uri",&redirect).append_pair("scope",SCOPES).append_pair("resource",RESOURCE).append_pair("state",&state).append_pair("nonce",&nonce).append_pair("code_challenge_method","S256").append_pair("code_challenge",&challenge);
    }
    let mut browser=Command::new("xdg-open").env_remove("LD_LIBRARY_PATH").arg(auth.as_str()).spawn().map_err(|_|"Cannot open the system browser.")?;
    std::thread::spawn(move||{let _=browser.wait();});
    let cb=receive(listener,port,&state,&cancel)?;
    if cancel.load(Ordering::Acquire){return Err("Sign-in cancelled.".into());}
    let id=match previous.as_ref(){Some(p)=>{if cb.client_id.as_deref().is_some_and(|v|v!=p.client_id){return Err("Authorization returned a different registration.".into());}p.client_id.clone()},None=>cb.client_id.filter(|v|valid_client(v)).ok_or("Missing issued client registration.")?};
    let data=json_response(http.post(format!("{AUTH}/api/accounts/oauth/token")).form(&[("grant_type","authorization_code"),("client_id",id.as_str()),("code",cb.code.as_str()),("code_verifier",verifier.as_str()),("redirect_uri",redirect.as_str()),("resource",RESOURCE)]).send().map_err(|_|"Authorization exchange failed.")?)?;
    let reg=identity(&http,data["id_token"].as_str().ok_or("No verifiable identity token.")?,&id,&nonce)?;
    if previous.as_ref().is_some_and(|p|p.subject!=reg.subject){return Err("Different account returned. Select the intended account in the browser.".into());}
    let scopes=data["scope"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>();
    if !scopes.contains(&"chatgpt.tokens.use.direct")||!scopes.contains(&"resource.invoke"){return Err("ChatGPT plan permission was not granted.".into());}
    if !data["token_type"].as_str().is_some_and(|s|s.eq_ignore_ascii_case("Bearer")){return Err("Unsupported authorization token type.".into());}
    let access=data["access_token"].as_str().filter(|s|!s.is_empty()&&s.len()<=65_536).ok_or("Missing access token.")?.to_owned();
    let expires=data["expires_in"].as_u64().filter(|s|*s>20&&*s<=86400*7).ok_or("Invalid access-token expiry.")?;
    let refresh=data["refresh_token"].as_str().filter(|s|!s.is_empty()&&s.len()<=65_536).map(str::to_owned);
    if cancel.load(Ordering::Acquire){return Err("Sign-in cancelled.".into());}
    Ok(Session{registration:reg,secrets:Arc::new(Secrets{access,refresh,expires:Instant::now()+Duration::from_secs(expires)})})
}
fn require(s:&Session)->Result<(),String>{if s.fresh(){Ok(())}else{Err("GPT session expired. Reconnect in Settings → Account.".into())}}
pub fn models(s:&Session)->Result<Vec<Model>,String>{
    require(s)?;
    let v=json_response(client(25)?.get(format!("{RESOURCE}/models")).bearer_auth(&s.secrets.access).send().map_err(|_|"Model catalog request failed.")?)?;
    let items=v["models"].as_array().ok_or("No supported model catalog was returned.")?;
    let mut out=vec![];
    for m in items{if m["visibility"].as_str()!=Some("list"){continue;}if let Some(id)=m["slug"].as_str().filter(|v|!v.is_empty()&&v.len()<=200){if !out.iter().any(|v:&Model|v.slug==id){out.push(Model{slug:id.into(),label:m["display_name"].as_str().unwrap_or(id).chars().filter(|c|!c.is_control()).take(100).collect()});}}}
    Ok(out)
}
pub fn trim_history(history:&mut Vec<ChatMessage>){
    while history.len()>100||history.iter().map(|m|m.content.len()).sum::<usize>()>MAX_TEXT{
        if history.len()<=2{break;}history.drain(..2);
    }
}
fn apply_event(v:&Value,out:&mut String,completed:&mut bool)->Result<(),String>{
    match v["type"].as_str(){
        Some("response.output_text.delta"|"response.refusal.delta")=>{if let Some(d)=v["delta"].as_str(){if out.len()+d.len()>MAX_TEXT{return Err("Response exceeds local display limit.".into());}out.push_str(d);}},
        Some("response.completed")=>*completed=true,
        Some("response.failed"|"response.incomplete"|"error")=>return Err("GPT request did not complete. Review usage or reconnect.".into()),
        _=>{}
    }Ok(())
}
fn consume_stream(reader:impl Read)->Result<String,String>{
    let mut reader=BufReader::new(reader).take(12*1024*1024);
    let mut out=String::new();let mut event=String::new();let mut complete=false;
    loop{
        let mut line=String::new();let n=(&mut reader).take(MAX_JSON as u64+1).read_line(&mut line).map_err(|_|"GPT stream interrupted.")?;
        if n==0{break;}if n>MAX_JSON{return Err("GPT stream event too large.".into());}
        let line=line.trim_end_matches(['\r','\n']);
        if line.is_empty(){
            if !event.is_empty(){let v:Value=serde_json::from_str(&event).map_err(|_|"Invalid GPT stream event.")?;apply_event(&v,&mut out,&mut complete)?;event.clear();if complete{break;}}
        }else if let Some(data)=line.strip_prefix("data:"){let data=data.strip_prefix(' ').unwrap_or(data);if data=="[DONE]"{continue;}if !event.is_empty(){event.push('\n');}if event.len()+data.len()>MAX_JSON{return Err("GPT stream event too large.".into());}event.push_str(data);}
    }
    if !complete&&!event.is_empty(){let v:Value=serde_json::from_str(&event).map_err(|_|"Invalid final GPT event.")?;apply_event(&v,&mut out,&mut complete)?;}
    if !complete{return Err("GPT stream ended before completion.".into());}
    if out.trim().is_empty(){return Err("No text was returned.".into());}Ok(out)
}
pub fn answer(s:&Session,model:&Model,history:Vec<ChatMessage>,prompt:String)->Result<String,String>{
    require(s)?;
    let mut input=history;input.push(ChatMessage::user(prompt));
    while input.len()>1&&input.iter().map(|m|m.content.len()).sum::<usize>()>MAX_TEXT{input.drain(..2.min(input.len()-1));}
    let response=client(180)?.post(format!("{RESOURCE}/responses")).bearer_auth(&s.secrets.access).header("Accept","text/event-stream").json(&json!({"model":model.slug,"input":input,"store":false,"stream":true})).send().map_err(|_|"GPT request failed.")?;
    if !response.status().is_success(){return Err(format!("GPT request declined (HTTP {}). Check plan usage or reconnect.",response.status().as_u16()));}
    consume_stream(response)
}
pub fn revoke(s:Session)->Result<(),String>{
    let Some(refresh)=s.secrets.refresh.as_ref()else{return Err("No refresh token; remote revocation not confirmed.".into());};
    let http=client(15)?;
    let config=json_response(http.get(format!("{AUTH}/.well-known/openid-configuration")).send().map_err(|_|"Cannot discover revocation endpoint.")?)?;
    let endpoint=Url::parse(config["revocation_endpoint"].as_str().ok_or("No revocation endpoint.")?).map_err(|_|"Invalid revocation endpoint.")?;
    if endpoint.scheme()!="https"||endpoint.host_str()!=Some("auth.openai.com")||endpoint.port().is_some()||!endpoint.username().is_empty()||endpoint.password().is_some(){return Err("Untrusted revocation endpoint.".into());}
    let response=http.post(endpoint).form(&[("token",refresh.as_str()),("token_type_hint","refresh_token"),("client_id",s.registration.client_id.as_str())]).send().map_err(|_|"Remote revocation not confirmed.")?;
    if response.status().is_success(){Ok(())}else{Err("Remote revocation not confirmed. Disconnect in ChatGPT settings if needed.".into())}
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn callbacks_require_state(){assert!(callback("/auth/callback?code=abc&state=wrong",1455,"right").unwrap().is_none());assert!(callback("/auth/callback?code=abc&state=right&state=wrong",1455,"right").unwrap().is_none());assert_eq!(callback("/auth/callback?code=abc&state=right&client_id=oaiapp_a",1455,"right").unwrap().unwrap().code,"abc");}
    #[test]fn stream_requires_completion(){assert_eq!(consume_stream(b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"hello\"}\n\ndata: {\"type\":\"response.completed\"}\n\n".as_slice()).unwrap(),"hello");assert!(consume_stream(b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"hello\"}\n\n".as_slice()).is_err());}
    #[test]fn independent_slots(){let mut a=Slot::default();let b=Slot::default();a.history.push(ChatMessage::user("private".into()));assert!(b.history.is_empty());assert!(b.session.is_none());}
}
