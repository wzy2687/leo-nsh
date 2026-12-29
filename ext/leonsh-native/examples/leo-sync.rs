//! Explicitly configured, offline-capable workspace client.
use leonsh_native::sync::{Client, Result, Scope};
use std::{env, path::Path, process::ExitCode};

const HELP: &str = "leo-sync preview|preview-all ROOT SERVER WORKSPACE_ID
leo-sync enable|enable-all STATE_DIR ROOT SERVER WORKSPACE_ID
leo-sync history STATE_DIR PATH [REVISION]
leo-sync restore STATE_DIR PATH REVISION EXPECTED_HEAD
leo-sync status|scan|sync|watch|disable|resume STATE_DIR
Provide LEO_SYNC_TOKEN in the environment for preview, enable, sync and watch.";

fn token() -> Result<String> {
    Ok(env::var("LEO_SYNC_TOKEN").map_err(|_| "set LEO_SYNC_TOKEN for this process")?)
}

fn run() -> Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    let scope = Scope {
        extras: args.first().is_some_and(|s| s.ends_with("-all")),
        exclude: env::var("LEO_SYNC_EXCLUDE").unwrap_or_default(),
    };
    let client = match args.as_slice() {
        [action, state, path, rest @ ..] if action == "history" && rest.len() <= 1 => {
            let result = Client::open(Path::new(state))?.history(
                &token()?,
                path,
                rest.first().map(|v| v.parse()).transpose()?,
            )?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(ExitCode::SUCCESS);
        }
        [action, state, path, rev, expected] if action == "restore" => {
            let client = Client::open(Path::new(state))?;
            client.restore(&token()?, path, rev.parse()?, expected.parse()?)?;
            client
        }
        [action, state] if action == "watch" => {
            Client::watch(Path::new(state), &token()?, |r| match r {
                Ok(status) => println!("{}", serde_json::to_string(&status).unwrap()),
                Err(e) => eprintln!("{e}"),
            })?;
            return Ok(ExitCode::SUCCESS);
        }
        [action, root, url, id] if action == "preview" || action == "preview-all" => {
            let plan = Client::preview_with(Path::new(root), url, id.parse()?, &token()?, &scope)?;
            println!("{}", serde_json::to_string_pretty(&plan)?);
            return Ok(ExitCode::SUCCESS);
        }
        [action, state, root, url, id] if action == "enable" || action == "enable-all" => {
            Client::enable_with(Path::new(state), Path::new(root), url, id.parse()?, &token()?, scope)?
        }
        [action, state] => {
            let mut client = Client::open(Path::new(state))?;
            match action.as_str() {
                "status" => (),
                "scan" => client.scan()?,
                "disable" => client.set_enabled(false)?,
                "resume" => client.set_enabled(true)?,
                "sync" => {
                    client.sync(&token()?)?;
                }
                _ => return Err(HELP.into()),
            }
            client
        }
        _ => return Err(HELP.into()),
    };
    let status = client.status()?;
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(if status.problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) })
}
fn main() -> ExitCode {
    run().unwrap_or_else(|e| {
        eprintln!("{e}");
        ExitCode::from(2)
    })
}
