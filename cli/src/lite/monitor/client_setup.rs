//! Configure user-scoped stdio entries without executing the displayed shell command.
use serde_json::{json, Value};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};
use toml_edit::{value, Array, DocumentMut};

type Outcome<T> = Result<T, &'static str>;
const SERVER: &str = "BrowserLite";
const INVALID: &str = "配置格式异常，未修改";
const CONFLICT: &str = "同名服务冲突，未修改";
const READ: &str = "无法读取客户端配置";
const WRITE: &str = "配置写入失败，请检查权限";
const CHANGED: &str = "配置已变化，请重试";
const VERIFY: &str = "配置校验失败，请检查客户端";

fn config_dir(key: &str, fallback: PathBuf) -> Outcome<PathBuf> {
    let path = env::var_os(key).filter(|v| !v.is_empty()).map_or(fallback, PathBuf::from);
    path.is_absolute().then_some(path).ok_or("客户端配置路径无效")
}

fn target(index: i32) -> Outcome<PathBuf> {
    let home = env::home_dir().ok_or("找不到用户目录")?;
    let (cli, file, marker) = match index {
        0 => {
            let dir = config_dir("CODEX_HOME", home.join(".codex"))?;
            ("codex", dir.join("config.toml"), dir)
        }
        1 => {
            let dir = config_dir("CLAUDE_CONFIG_DIR", home.join(".claude"))?;
            let file = if env::var_os("CLAUDE_CONFIG_DIR").is_some_and(|s| !s.is_empty()) {
                dir.join(".claude.json")
            } else {
                home.join(".claude.json")
            };
            ("claude", file, dir)
        }
        2 => (
            "agy",
            home.join(".gemini/config/mcp_config.json"),
            home.join(".gemini/antigravity"),
        ),
        _ => return Err("未知客户端"),
    };
    if !file.exists() && !marker.is_dir()
        && !env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|dir| {
            dir.is_absolute() && ["exe", "cmd", "ps1"].iter().any(|ext| {
                dir.join(format!("{cli}.{ext}")).is_file()
            })
        })
    {
        return Err("未检测到客户端");
    }
    Ok(file)
}

fn key<'a>(names: impl Iterator<Item = &'a str>) -> Outcome<String> {
    let mut matches = names.filter(|name| name.eq_ignore_ascii_case(SERVER));
    let name = matches.next().unwrap_or(SERVER);
    if matches.next().is_some() {
        return Err(CONFLICT);
    }
    Ok(name.to_owned())
}

// Only retarget a prior BrowserLite stdio entry. Keep custom options intact.
fn same_command(command: Option<&str>, stdio: bool, exe: &str) -> Outcome<bool> {
    let old = command.filter(|_| stdio).ok_or(CONFLICT)?;
    if old.eq_ignore_ascii_case(exe) {
        return Ok(true);
    }
    if !old.rsplit(['/', '\\']).next().is_some_and(|s| s.eq_ignore_ascii_case("BrowserLite.exe")) {
        return Err(CONFLICT);
    }
    Ok(false)
}

fn codex(text: &str, exe: &str) -> Outcome<Option<String>> {
    let mut doc = text.parse::<DocumentMut>().map_err(|_| INVALID)?;
    let servers = doc.as_table_mut().entry("mcp_servers").or_insert(toml_edit::table())
        .as_table_like_mut().ok_or(INVALID)?;
    let name = key(servers.iter().map(|(name, _)| name))?;
    if let Some(item) = servers.get_mut(&name) {
        let server = item.as_table_like_mut().ok_or(CONFLICT)?;
        let stdio = !server.contains_key("url")
            && server.get("args").and_then(|a| a.as_array()).is_some_and(|a| {
                a.len() == 1 && a.get(0).and_then(|v| v.as_str()) == Some("--mcp")
            });
        if same_command(server.get("command").and_then(|c| c.as_str()), stdio, exe)? {
            return Ok(None);
        }
        server.insert("command", value(exe));
    } else {
        let mut entry = toml_edit::Table::new();
        entry.insert("command", value(exe));
        let mut args = Array::new();
        args.push("--mcp");
        entry.insert("args", value(args));
        servers.insert(SERVER, toml_edit::Item::Table(entry));
    }
    Ok(Some(doc.to_string()))
}

fn json_client(text: &str, exe: &str, claude: bool) -> Outcome<Option<String>> {
    let mut doc: Value = serde_json::from_str(text).map_err(|_| INVALID)?;
    let servers = doc.as_object_mut().ok_or(INVALID)?.entry("mcpServers")
        .or_insert_with(|| json!({})).as_object_mut().ok_or(INVALID)?;
    let name = key(servers.keys().map(String::as_str))?;
    if let Some(entry) = servers.get_mut(&name) {
        let stdio = entry["args"] == json!(["--mcp"])
            && entry.get("url").is_none() && entry.get("serverUrl").is_none()
            && entry.get("type").is_none_or(|v| v == "stdio");
        if same_command(entry["command"].as_str(), stdio, exe)? {
            return Ok(None);
        }
        entry["command"] = json!(exe);
    } else {
        let mut entry = json!({"command":exe, "args":["--mcp"]});
        if claude {
            entry["type"] = json!("stdio");
        }
        servers.insert(name, entry);
    }
    serde_json::to_string_pretty(&doc).map(Some).map_err(|_| INVALID)
}

fn read(path: &Path) -> Outcome<Option<String>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => fs::read_to_string(path).map(Some).map_err(|_| READ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(READ),
    }
}

fn update(path: &Path, exe: &str, index: i32) -> Outcome<&'static str> {
    let patch = |text: &str| {
        let text = text.trim_start_matches('\u{feff}');
        if index == 0 {
            codex(text, exe)
        } else {
            json_client(text, exe, index == 1)
        }
    };
    let original = read(path)?;
    let empty = if index == 0 { "" } else { "{}" };
    let Some(next) = patch(original.as_deref().unwrap_or(empty))? else {
        return Ok("已配置");
    };
    if !matches!(patch(&next), Ok(None)) {
        return Err(VERIFY);
    }
    let dir = path.parent().ok_or(WRITE)?;
    fs::create_dir_all(dir).map_err(|_| WRITE)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| WRITE)?;
    temp.write_all(next.as_bytes()).map_err(|_| WRITE)?;
    temp.as_file().sync_all().map_err(|_| WRITE)?;
    if read(path)? != original {
        return Err(CHANGED);
    }
    if original.is_some() {
        temp.persist(path).map_err(|_| WRITE)?;
    } else {
        temp.persist_noclobber(path).map_err(|_| WRITE)?;
    }
    let saved = fs::read_to_string(path).map_err(|_| VERIFY)?;
    if !matches!(patch(&saved), Ok(None)) {
        return Err(VERIFY);
    }
    Ok("配置成功，请重启客户端")
}

pub(super) fn install(index: i32, exe: &str) -> Outcome<&'static str> {
    if !Path::new(exe).is_file() {
        return Err("找不到指定的 EXE");
    }
    update(&target(index)?, exe, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\工具\Bob's Browser\BrowserLite.exe";

    #[test]
    fn codex_keeps_comments_other_servers_and_options() {
        let source = r#"# keep this
[mcp_servers.other]
command = "other"
[mcp_servers.browserlite]
command = 'D:\old\BrowserLite.exe'
args = ["--mcp"]
startup_timeout_sec = 45
"#;
        let saved = codex(source, EXE).unwrap().unwrap();
        let doc = saved.parse::<DocumentMut>().unwrap();
        assert!(saved.contains("# keep this"));
        assert_eq!(doc["mcp_servers"]["other"]["command"].as_str(), Some("other"));
        let entry = &doc["mcp_servers"]["browserlite"];
        assert_eq!(entry["command"].as_str(), Some(EXE));
        assert_eq!(entry["startup_timeout_sec"].as_integer(), Some(45));
        assert_eq!(codex(&saved, EXE), Ok(None));
    }

    #[test]
    fn json_clients_keep_existing_configuration() {
        for claude in [true, false] {
            let saved = json_client(r#"{"other":1,"mcpServers":{"test":{"command":"ok"}}}"#, EXE, claude)
                .unwrap().unwrap();
            let doc: Value = serde_json::from_str(&saved).unwrap();
            assert_eq!(doc["other"], 1);
            assert_eq!(doc["mcpServers"]["test"]["command"], "ok");
            let entry = &doc["mcpServers"][SERVER];
            assert_eq!(entry["command"], EXE);
            assert_eq!(entry["args"], json!(["--mcp"]));
            assert_eq!(entry.get("type").is_some(), claude);
            assert_eq!(json_client(&saved, EXE, claude), Ok(None));
        }
    }

    #[test]
    fn repeated_install_and_conflicts_leave_files_intact() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..3 {
            let file = dir.path().join(index.to_string());
            update(&file, EXE, index).unwrap();
            let original = fs::read(&file).unwrap();
            assert_eq!(update(&file, EXE, index), Ok("已配置"));
            assert_eq!(fs::read(&file).unwrap(), original);
            let conflict = if index == 0 {
                "[mcp_servers.BrowserLite]\ncommand='other'"
            } else {
                r#"{"mcpServers":{"BrowserLite":{"url":"https://example.org"}}}"#
            };
            for (input, expected) in [(conflict, CONFLICT), ("{bad", INVALID)] {
                fs::write(&file, input).unwrap();
                assert_eq!(update(&file, EXE, index), Err(expected));
                assert_eq!(fs::read_to_string(&file).unwrap(), input);
            }
        }
    }
}
