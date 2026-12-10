use serde_json::Value;
pub const RELEASES:&str="https://github.com/kkdslou/CodeSpace/releases";
fn version(s:&str)->Option<[u64;3]>{
    let v=s.strip_prefix('v').unwrap_or(s).split('.').map(str::parse::<u64>).collect::<Result<Vec<_>,_>>().ok()?;
    v.try_into().ok()
}
pub fn check()->Result<String,String>{
    let out=std::process::Command::new("curl").args(["--disable","--fail","--silent","--show-error","--proto","=https","--proto-redir","=https","--max-time","12","--max-filesize","2000000","https://api.github.com/repos/kkdslou/CodeSpace/releases?per_page=20"]).output().map_err(|e|e.to_string())?;
    if !out.status.success(){return Err("Could not reach GitHub releases.".into());}
    let data:Value=serde_json::from_slice(&out.stdout).map_err(|e|e.to_string())?;
    let current=version(env!("CARGO_PKG_VERSION")).ok_or("Invalid local version")?;
    let latest=data.as_array().ok_or("Invalid releases response")?.iter().filter(|r|r["draft"].as_bool()==Some(false) && r["assets"].as_array().is_some_and(|a|a.iter().any(|v|v["name"].as_str().is_some_and(|n|n.ends_with("-x86_64.AppImage"))))).filter_map(|r|version(r["tag_name"].as_str()?)).max();
    Ok(match latest{Some(v) if v>current=>format!("Version {}.{}.{} is available. Open Releases to download.",v[0],v[1],v[2]),Some(_)=>"You have the latest published version.".into(),None=>"No compatible release found.".into()})
}
#[cfg(test)]mod tests{use super::*;#[test]fn numeric_versions(){assert!(version("v0.10.0")>version("0.9.0"));assert!(version("v0.7.0-beta").is_none());}}
