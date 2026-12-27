//! Small local client. Discovery and authentication stay here, outside the Skill.
mod create;

use leonsh_ai::{Batch, Live, MAX_REPLY, MAX_REQUEST, Request, live_dir};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

fn connect(info: &Live) -> io::Result<TcpStream> {
    let short = Duration::from_millis(400);
    let mut stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, info.port).into(), short)?;
    stream.set_read_timeout(Some(short))?;
    // A stale descriptor can point to a different service. Never send it a node or token.
    let mut hello = [0; 32];
    stream.read_exact(&mut hello)?;
    if hello != info.session.as_bytes() || info.token.len() != 64 {
        return Err(io::Error::other("wrong session"));
    }
    stream.set_read_timeout(Some(Duration::from_secs(12)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    Ok(stream)
}

fn instances(pid: Option<u32>) -> io::Result<Vec<(Live, TcpStream)>> {
    let mut found = Vec::new();
    let dir = live_dir()?;
    if !dir.try_exists()? {
        return Ok(found);
    }
    for file in std::fs::read_dir(dir)? {
        let file = file?;
        let name = file.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("leonsh-")
            || !name.ends_with(".json")
            || !file.file_type()?.is_file()
            || file.metadata()?.len() > 1024
        {
            continue;
        }
        let Ok(bytes) = std::fs::read(file.path()) else {
            continue;
        };
        let Ok(info) = serde_json::from_slice::<Live>(&bytes) else {
            continue;
        };
        if pid.is_some_and(|p| p != info.pid) {
            continue;
        }
        if let Ok(stream) = connect(&info) {
            found.push((info, stream));
        }
    }
    Ok(found)
}

fn call(info: Live, mut stream: TcpStream, request: Request) -> io::Result<Value> {
    let bytes = serde_json::to_vec(&request)?;
    if bytes.len() > MAX_REQUEST {
        return Err(io::Error::other("request_too_large"));
    }
    stream.write_all(info.token.as_bytes())?;
    stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
    stream.write_all(&bytes)?;
    let mut buf = [0; 4];
    stream.read_exact(&mut buf)?;
    let size = u32::from_be_bytes(buf) as usize;
    if size > MAX_REPLY {
        return Err(io::Error::other("reply_too_large"));
    }
    let mut reply = vec![0; size];
    stream.read_exact(&mut reply)?;
    Ok(serde_json::from_slice(&reply)?)
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    let Some(i) = args.iter().position(|s| s == flag) else {
        return Ok(None);
    };
    if i + 1 == args.len() || args[i + 1].starts_with("--") {
        return Err(format!("missing value for {flag}"));
    }
    args.remove(i);
    Ok(Some(args.remove(i)))
}

fn read_input(input: impl Read) -> Result<String, String> {
    let mut raw = String::new();
    input
        .take(MAX_REQUEST as u64 + 1)
        .read_to_string(&mut raw)
        .map_err(|_| "expected UTF-8")?;
    if raw.len() > MAX_REQUEST {
        return Err("request_too_large".into());
    }
    if raw.starts_with('\u{feff}') {
        raw.remove(0);
    }
    Ok(raw)
}

fn parse(mut args: Vec<String>, input: impl Read) -> Result<Request, String> {
    let mut offset = 0;
    let mut limit = 100;
    if matches!(args.first().map(String::as_str), Some("tree" | "search")) {
        if let Some(val) = take_flag(&mut args, "--offset")? {
            offset = val.parse().map_err(|_| "invalid offset")?;
        }
        if let Some(val) = take_flag(&mut args, "--limit")? {
            limit = val.parse().map_err(|_| "invalid limit")?;
        }
    }
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    Ok(match words.as_slice() {
        ["context"] => Request::Context,
        ["tree"] | ["tree", _] => Request::Tree {
            pos: args.get(1).cloned(),
            offset,
            limit,
        },
        ["read", pos] => Request::Read {
            pos: pos.to_string(),
        },
        ["search", query] => Request::Search {
            query: query.to_string(),
            offset,
            limit,
        },
        ["select", pos, "--revision", rev] => Request::Select {
            pos: pos.to_string(),
            revision: rev.to_string(),
        },
        ["save", "--revision", rev] => Request::Save {
            revision: rev.to_string(),
        },
        ["apply", "--stdin"] => {
            let Batch { revision, edits } = serde_json::from_str(&read_input(input)?)
                .map_err(|e| format!("invalid_batch: {e}"))?;
            Request::Apply { revision, edits }
        }
        _ => return Err("invalid arguments, see leonsh guide".into()),
    })
}

fn run(mut args: Vec<String>) -> Result<Value, String> {
    // File creation is local to this process. It is never a bridge request.
    if args.first().is_some_and(|arg| arg == "create") {
        return create::run(&args[1..], io::stdin().lock());
    }
    let pid = take_flag(&mut args, "--pid")?
        .map(|s| s.parse().map_err(|_| "invalid pid"))
        .transpose()?;
    let list = args == ["instances"];
    let request = if list {
        None
    } else {
        Some(parse(args, io::stdin().lock())?)
    };
    let mut found = instances(pid).map_err(|e| e.to_string())?;
    let pids: Vec<u32> = found.iter().map(|(i, _)| i.pid).collect();
    let Some(request) = request else {
        return Ok(json!({"ok":true,"pids":pids}));
    };
    match found.len() {
        0 => Err("not_running".into()),
        1 => {
            let (info, stream) = found.pop().unwrap();
            call(info, stream, request).map_err(|e| format!("connection_error: {e}"))
        }
        _ => Ok(json!({"ok":false,"error":"ambiguous_instance","pids":pids})),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args == ["guide"] || args == ["--help"] || args == ["help"] {
        print!("{}", include_str!("../../../docs/ai-leo.md"));
        return;
    }
    let result = run(args).unwrap_or_else(|error| json!({"ok": false, "error": error}));
    println!("{result}");
    if result["ok"] != true {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_utf8_batch_and_destructive_operations() {
        let parse_batch = |raw: &str| parse(vec!["apply".into(), "--stdin".into()], raw.as_bytes());
        let batch =
            r#"{"revision":"r","edits":[{"pos":"0","gnx":"a","op":"set-body","body":"正文"}]}"#;
        assert!(matches!(parse_batch(batch), Ok(Request::Apply { .. })));
        assert!(parse_batch(&batch.replace("body\":", "text\":")).is_err());
        assert!(parse_batch(&batch.replace("set-body", "execute-script")).is_err());
        assert!(parse_batch(&batch.replace("set-body", "delete")).is_err());
        assert!(parse_batch(&batch.replace("revision", "version")).is_err());
        assert!(parse(vec!["save".into()], io::empty()).is_err());
    }
}
