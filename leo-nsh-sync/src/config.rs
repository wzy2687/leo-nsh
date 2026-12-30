//! Local service policy. Only the size limits are advertised to clients.
use leo_sync_protocol::{Limits, tailscale};
use serde::Deserialize;
use std::{
    collections::HashSet,
    net::{IpAddr, SocketAddr},
    path::Path,
};

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    #[serde(deserialize_with = "specified")]
    listen: Option<SocketAddr>,
    #[serde(deserialize_with = "specified")]
    allowed_ips: Option<Vec<IpAddr>>,
    max_file_mib: usize,
    max_group_mib: usize,
}

// Only omitted keys get defaults. Explicit nulls are configuration errors.
fn specified<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl Default for Settings {
    fn default() -> Self {
        let limits = Limits::default();
        Self { listen: None, allowed_ips: None, max_file_mib: limits.max_file_mib, max_group_mib: limits.max_group_mib }
    }
}

pub struct Config {
    pub listen: SocketAddr,
    pub limits: Limits,
    pub peers: Peers,
}

pub struct Peers(Option<HashSet<IpAddr>>);
impl Peers {
    pub fn allows(&self, ip: IpAddr) -> bool {
        match &self.0 {
            None => ip.is_loopback(),
            Some(list) => list.contains(&ip),
        }
    }
}

pub fn load(dir: &Path, cli: Option<&str>) -> Result<Config, String> {
    let path = dir.join("limits.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::from("{}"),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let address = cli.map(|s| s.parse::<SocketAddr>()).transpose().map_err(|_| "invalid listen address")?;
    let config = parse(&text, address).map_err(|e| format!("{}: {e}", path.display()))?;
    if !config.listen.ip().is_loopback() {
        tailscale::check_listener(config.listen.ip())
            .map_err(|e| format!("cannot listen on {}: {e}", config.listen))?;
    }
    Ok(config)
}

fn parse(text: &str, cli: Option<SocketAddr>) -> Result<Config, String> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with('{') {
        return Err("expected a JSON object".into());
    }
    let settings: Settings = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if let (Some(file), Some(arg)) = (settings.listen, cli)
        && file != arg
    {
        return Err("listen conflicts with command-line address; specify one address".into());
    }
    let listen = settings.listen.or(cli).unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 7816)));
    let local = listen.ip().is_loopback();
    if !local && !tailscale::in_range(listen.ip()) {
        return Err("listen must use a loopback or a specific Tailscale IPv4 address".into());
    }
    let peers = match settings.allowed_ips {
        None if local => Peers(None),
        Some(list) if !list.is_empty() => {
            if list.iter().any(|ip| if local { !ip.is_loopback() } else { !tailscale::in_range(*ip) }) {
                return Err(
                    "allowed_ips must contain only exact IPs of the listener's network (loopback or Tailscale IPv4)"
                        .into(),
                );
            }
            Peers(Some(list.into_iter().collect()))
        }
        None => return Err("Tailscale requires an explicit allowed_ips list".into()),
        Some(_) => return Err("allowed_ips must not be empty".into()),
    };
    let limits = Limits { max_file_mib: settings.max_file_mib, max_group_mib: settings.max_group_mib }.validate()?;
    Ok(Config { listen, limits, peers })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_legacy_limits_remain_loopback_only() {
        for text in ["{}", r#"{"max_file_mib":128,"max_group_mib":512}"#] {
            let config = parse(text, None).unwrap();
            assert_eq!(config.listen, "127.0.0.1:7816".parse().unwrap());
            assert!(config.peers.allows("::1".parse().unwrap()));
            assert!(!config.peers.allows("100.64.0.1".parse().unwrap()));
        }
    }

    #[test]
    fn allowlist_is_exact_with_no_implicit_self_access() {
        let text = r#"{"listen":"100.64.0.1:7816","allowed_ips":["100.64.0.2"],"max_file_mib":4}"#;
        let config = parse(text, None).unwrap();
        assert_eq!(config.limits.max_file_mib, 4);
        assert!(config.peers.allows("100.64.0.2".parse().unwrap()));
        for denied in ["100.64.0.1", "100.64.0.20", "127.0.0.1", "::ffff:100.64.0.2"] {
            assert!(!config.peers.allows(denied.parse().unwrap()));
        }
        assert!(parse(text, Some("127.0.0.1:7816".parse().unwrap())).is_err());
        assert!(parse("{}", Some(config.listen)).is_err());
    }
}
