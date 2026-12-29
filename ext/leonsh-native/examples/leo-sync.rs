//! Explicitly configured, offline-capable workspace client.
use leonsh_native::sync::{Client, Result};
use std::{env, path::Path, process::ExitCode};

const HELP: &str = "leo-sync preview ROOT SERVER WORKSPACE_ID
leo-sync enable STATE_DIR ROOT SERVER WORKSPACE_ID
leo-sync status|scan|sync|watch|disable|resume STATE_DIR
Provide LEO_SYNC_TOKEN in the environment for preview, enable, sync and watch.";

fn token() -> Result<String> {
    Ok(env::var("LEO_SYNC_TOKEN").map_err(|_| "set LEO_SYNC_TOKEN for this process")?)
}

fn run() -> Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    let client = match args.as_slice() {
        [action, state] if action == "watch" => {
            Client::watch(Path::new(state), &token()?, |r| match r {
                Ok(status) => println!("{}", serde_json::to_string(&status).unwrap()),
                Err(e) => eprintln!("{e}"),
            })?;
            return Ok(ExitCode::SUCCESS);
        }
        [action, root, url, id] if action == "preview" => {
            let plan = Client::preview(Path::new(root), url, id.parse()?, &token()?)?;
            println!("{}", serde_json::to_string_pretty(&plan)?);
            return Ok(ExitCode::SUCCESS);
        }
        [action, state, root, url, id] if action == "enable" => {
            Client::enable(Path::new(state), Path::new(root), url, id.parse()?, &token()?)?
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
