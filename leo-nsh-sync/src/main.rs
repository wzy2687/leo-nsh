//! Workspace service and local administration.
mod http;
mod store;

use serde_json::json;
use std::{env, net::SocketAddr, path::Path};
use store::Store;

const HELP: &str = "leo-nsh-sync init DATA_DIR WORKSPACE_NAME
leo-nsh-sync register DATA_DIR WORKSPACE_ID DEVICE_NAME
leo-nsh-sync list DATA_DIR
leo-nsh-sync revoke DATA_DIR DEVICE_ID
leo-nsh-sync serve DATA_DIR [127.0.0.1:7816]";

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() || args == ["--help"] {
        println!("{HELP}");
        return Ok(());
    }
    let [action, dir, rest @ ..] = args.as_slice() else { return Err(HELP.into()) };
    let dir = Path::new(dir);
    let init = action == "init" && rest.len() == 1;
    if init {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let store = Store::open(dir, init).map_err(|e| format!("{e:?}"))?;
    let uuid = |s: &str| uuid::Uuid::parse_str(s).map_err(|e| e.to_string());
    let result = match (action.as_str(), rest) {
        ("init", [name]) => store.create_workspace(name).map(|id| json!({"workspace_id":id})),
        ("register", [ws, name]) => {
            store.register(uuid(ws)?, name).map(|(id, token)| json!({"device_id":id,"token":token}))
        }
        ("list", []) => store.inventory().map(|devices| json!(devices)),
        ("revoke", [id]) => store.revoke(uuid(id)?).map(|_| json!({"revoked":true})),
        ("serve", [] | [_]) => {
            let addr: SocketAddr =
                rest.first().map_or("127.0.0.1:7816", String::as_str).parse().map_err(|_| "invalid listen address")?;
            if !addr.ip().is_loopback() {
                return Err("Listen on loopback and use an HTTPS reverse proxy for other devices".into());
            }
            let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| e.to_string())?;
            println!("{}", json!({"listening":listener.local_addr().map_err(|e|e.to_string())?.to_string()}));
            return axum::serve(listener, http::router(store)).await.map_err(|e| e.to_string());
        }
        _ => return Err(HELP.into()),
    };
    println!("{}", result.map_err(|e| format!("{e:?}"))?);
    Ok(())
}
