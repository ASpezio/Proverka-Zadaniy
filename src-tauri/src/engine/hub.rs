//! Доверенные локальные расширения. Команды не переносятся с заданиями/настройками.
use super::{
    core::Core,
    json::{self, Json},
    text, vault,
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{ChildStdin, ChildStdout, Command, Stdio},
    time::Duration,
};

pub fn process(
    cmd: &mut Command,
    seconds: u64,
    talk: impl FnOnce(ChildStdin, ChildStdout) -> Result<Json, String> + Send + 'static,
) -> Result<Json, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Не удалось запустить процесс: {e}"))?;
    let input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = tx.send(talk(input, output));
    });
    let result = rx.recv_timeout(Duration::from_secs(seconds));
    let _ = child.kill();
    let _ = child.wait();
    result.map_err(|_| format!("Локальный инструмент не ответил за {seconds} с"))?
}

fn validate(server: &Json) -> Result<(), String> {
    let cmd = server.get("command").str_or("");
    if server.get("name").str_or("").trim().is_empty()
        || !std::path::Path::new(&cmd).is_absolute()
        || (cmd.starts_with("\\\\") || cmd.starts_with("//"))
        || matches!(super::core::ext_of(&cmd).as_str(), "bat" | "cmd")
        || cmd.contains('\0')
    {
        return Err("Нужны название и полный локальный путь к исполняемому файлу".into());
    }
    if !matches!(server.get("args"), Json::Arr(_))
        || server
            .get("args")
            .as_arr()
            .iter()
            .any(|a| a.as_str().is_none())
        || !matches!(server.get("env"), Json::Obj(_))
        || server
            .get("env")
            .as_obj()
            .iter()
            .any(|(k, v)| k.contains(['=', '\0']) || k.is_empty() || v.as_str().is_none())
    {
        return Err("args — массив строк, env — объект со строковыми значениями".into());
    }
    Ok(())
}
pub fn servers(core: &Core, save: Option<&Json>) -> Result<Json, String> {
    let path = core.data_dir.join("local-mcp.json");
    if let Some(data) = save {
        if !matches!(data, Json::Arr(_)) || data.to_string().len() > 65536 {
            return Err("Проверьте список MCP".into());
        }
        let mut names = std::collections::BTreeSet::new();
        for s in data.as_arr() {
            validate(s)?;
            if !names.insert(s.get("name").str_or("")) {
                return Err("Названия серверов должны различаться".into());
            }
        }
        vault::write_sealed_atomic(&path, data.to_string().as_bytes())
            .map_err(|e| e.to_string())?;
    }
    if !path.exists() {
        return Ok(Json::arr());
    }
    json::parse(&vault::read_to_string(path).map_err(|e| e.to_string())?)
}
pub fn call(core: &Core, name: &str, request: Option<(&str, Json)>) -> Result<Json, String> {
    let entries = servers(core, None)?;
    let server = entries
        .as_arr()
        .iter()
        .find(|s| s.get("name").as_str() == Some(name) && s.get("active").bool_or(false))
        .ok_or("Сервер MCP отключён или не найден")?;
    exchange(core, server, request, false)
}

/// Проверяем черновик без записи параметров и вызова инструментов.
pub fn probe(core: &Core, server: &Json) -> Result<Json, String> {
    exchange(core, server, None, true)
}

fn exchange(core: &Core, server: &Json, request: Option<(&str, Json)>, probe: bool) -> Result<Json, String> {
    validate(server)?;
    let path = server.get("command").str_or("");
    let mut cmd = if super::core::ext_of(&path) == "py" {
        let python = super::subject_runtime::installed_python(core).map_err(|_| {
            "Для .py установите предметную среду или выберите python.exe и укажите путь к скрипту в args"
        })?;
        let mut cmd = Command::new(python);
        cmd.arg(&path);
        cmd
    } else {
        Command::new(path)
    };
    cmd.args(server.get("args").as_arr().iter().filter_map(Json::as_str))
        .env_clear();
    for key in [
        "SystemRoot",
        "PATH",
        "TEMP",
        "TMP",
        "LANG",
        "HOME",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
    ] {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    for (key, value) in server.get("env").as_obj() {
        cmd.env(key, value.str_or(""));
    }
    let request = request.map(|(tool, args)| (tool.to_string(), args));
    process(&mut cmd, 15, move |mut input, output| {
        let mut reader = BufReader::new(output.take(2_097_152));
        let mut rpc = |id: i32, method: &str, params: Json| -> Result<Json, String> {
            let mut packet = Json::obj()
                .with("jsonrpc", "2.0")
                .with("method", method)
                .with("params", params);
            if id > 0 {
                packet.set("id", id)
            }
            writeln!(input, "{}", packet.to_string())
                .and_then(|_| input.flush())
                .map_err(|e| e.to_string())?;
            if id == 0 {
                return Ok(Json::Null);
            }
            for _ in 0..64 {
                let mut line = String::new();
                if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                    break;
                }
                let msg = json::parse(&line)?;
                if msg.get("jsonrpc").as_str() != Some("2.0")
                    || msg.get("id").as_f64() != Some(id as f64)
                    || !msg.get("method").is_null()
                {
                    continue;
                }
                if !msg.get("error").is_null() {
                    return Err(text::clip(
                        &msg.get("error").get("message").str_or("Ошибка MCP"),
                        300,
                    ));
                }
                return Ok(msg.get("result").clone());
            }
            Err("Отсутствует ответ MCP или превышен лимит 2 МиБ".into())
        };
        let hello = rpc(
            1,
            "initialize",
            Json::obj()
                .with("protocolVersion", super::mcp::PROTOCOL_VERSION)
                .with("capabilities", Json::obj())
                .with(
                    "clientInfo",
                    Json::obj()
                        .with("name", super::mcp::SERVER_NAME)
                        .with("version", "1.0"),
                ),
        )?;
        if hello.get("protocolVersion").as_str().is_none() {
            return Err("Не удалось согласовать протокол MCP".into());
        }
        rpc(0, "notifications/initialized", Json::obj())?;
        if probe {
            return Ok(Json::obj()
                .with("protocol", hello.get("protocolVersion").clone())
                .with("name", hello.get("serverInfo").get("name").str_or("")));
        }
        if let Some((tool, args)) = request {
            verdict(&rpc(
                2,
                "tools/call",
                Json::obj().with("name", tool).with("arguments", args),
            )?)
        } else {
            let mut tools = Json::arr();
            let mut params = Json::obj();
            for id in 2..18 {
                let list = rpc(id, "tools/list", params)?;
                for t in list.get("tools").as_arr() {
                    if let Some(n) = t.get("name").as_str() {
                        tools.push(Json::from(n))
                    }
                }
                let Some(cursor) = list.get("nextCursor").as_str() else {
                    break;
                };
                params = Json::obj().with("cursor", cursor);
            }
            Ok(tools)
        }
    })
}
fn verdict(reply: &Json) -> Result<Json, String> {
    let raw = reply
        .get("content")
        .as_arr()
        .iter()
        .find_map(|r| r.get("text").as_str())
        .unwrap_or("");
    if reply.get("isError").bool_or(false) {
        return Err(format!("Ошибка MCP: {}", text::clip(raw, 400)));
    }
    let mut v = reply.get("structuredContent").clone();
    if v.is_null() {
        v = json::parse(raw).unwrap_or_default()
    }
    let status = match v.get("status").as_str().or(v.get("verdict").as_str()) {
        Some(s @ ("pass" | "fail" | "review")) => s,
        _ => return Err(format!("Нет вердикта MCP: {}", text::clip(raw, 300))),
    };
    Ok(Json::obj().with("status", status).with(
        "message",
        text::clip(
            &v.get("diagnostics").str_or(&v.get("message").str_or("")),
            1200,
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_verdict() {
        let reply=json::parse(r#"{"content":[{"type":"text","text":"{\"status\":\"fail\",\"diagnostics\":\"SQL\"}"}]}"#).unwrap();
        assert_eq!(verdict(&reply).unwrap().get("message").str_or(""), "SQL");
        assert!(verdict(&reply.with("isError", true)).is_err());
        assert!(verdict(&Json::obj()).is_err());
    }
}
