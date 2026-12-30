//! Workspace service and local administration.
mod config;
mod http;
mod store;

use serde_json::json;
use std::{env, net::SocketAddr, path::Path};
use store::Store;

const HELP: &str = "leo-nsh-sync init DATA_DIR WORKSPACE_NAME
leo-nsh-sync register DATA_DIR WORKSPACE_ID DEVICE_NAME
leo-nsh-sync list DATA_DIR
leo-nsh-sync revoke DATA_DIR DEVICE_ID
leo-nsh-sync serve DATA_DIR [IP:PORT]
Optional DATA_DIR/limits.json: listen (127.0.0.1:7816), allowed_ips, max_file_mib (128), max_group_mib (512).
Tailscale IPv4 requires an explicit address and non-empty allowed_ips. Restart serve to reload.";

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() || args == ["--help"] {
        println!("{HELP}");
        return Ok(());
    }
    let [action, dir, rest @ ..] = args.as_slice() else {
        return Err(HELP.into());
    };
    let dir = Path::new(dir);
    let init = action == "init" && rest.len() == 1;
    if init {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut store = Store::open(dir, init).map_err(|e| format!("{e:?}"))?;
    let uuid = |s: &str| uuid::Uuid::parse_str(s).map_err(|e| e.to_string());
    let result = match (action.as_str(), rest) {
        ("init", [name]) => store.create_workspace(name).map(|id| json!({"workspace_id":id})),
        ("register", [ws, name]) => {
            store.register(uuid(ws)?, name).map(|(id, token)| json!({"device_id":id,"token":token}))
        }
        ("list", []) => store.inventory().map(|devices| json!(devices)),
        ("revoke", [id]) => store.revoke(uuid(id)?).map(|_| json!({"revoked":true})),
        ("serve", [] | [_]) => {
            let config = config::load(dir, rest.first().map(String::as_str))?;
            store.limits = config.limits;
            let listener = tokio::net::TcpListener::bind(config.listen).await.map_err(|e| e.to_string())?;
            println!(
                "{}",
                json!({"limits":store.limits, "listening":listener.local_addr().map_err(|e|e.to_string())?.to_string()})
            );
            let app = http::router(store, config.peers).into_make_service_with_connect_info::<SocketAddr>();
            return axum::serve(listener, app).await.map_err(|e| e.to_string());
        }
        _ => return Err(HELP.into()),
    };
    println!("{}", result.map_err(|e| format!("{e:?}"))?);
    Ok(())
}
