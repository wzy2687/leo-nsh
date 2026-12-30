//! Direct HTTP is limited to a Tailscale IPv4 endpoint. The address range
//! alone isn't sufficient: an ISP or another VPN can also use RFC 6598.
use serde::Deserialize;
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    path::PathBuf,
    process::Command,
};

pub fn in_range(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v) if matches!(v.octets(), [100, 64..=127, _, _]))
}

#[derive(Deserialize)]
struct Node {
    #[serde(rename = "TailscaleIPs")]
    ips: Option<Vec<IpAddr>>,
}

impl Node {
    fn owns(&self, ip: IpAddr) -> bool {
        self.ips.as_ref().is_some_and(|ips| ips.contains(&ip))
    }
}

#[derive(Deserialize)]
struct Status {
    #[serde(rename = "BackendState")]
    state: String,
    #[serde(rename = "Self")]
    local: Node,
    #[serde(rename = "Peer")]
    peers: Option<HashMap<String, Node>>,
}

impl Status {
    fn check(&self, source: IpAddr, target: IpAddr) -> io::Result<()> {
        if self.state != "Running" || !in_range(source) || !self.local.owns(source) {
            return Err(io::Error::other("Tailscale is not running or the local address is not its IPv4 address"));
        }
        if source != target && !(in_range(target) && self.peers.iter().flat_map(|p| p.values()).any(|n| n.owns(target)))
        {
            return Err(io::Error::other("sync address is not a device in this Tailscale network"));
        }
        Ok(())
    }
}

fn executable() -> io::Result<PathBuf> {
    // Don't search the current working directory for a program to run.
    #[cfg(windows)]
    let mut paths = vec![
        PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into()))
            .join(r"Tailscale\tailscale.exe"),
    ];
    #[cfg(not(windows))]
    let mut paths = vec![PathBuf::from("/usr/bin/tailscale"), PathBuf::from("/usr/local/bin/tailscale")];
    #[cfg(target_os = "macos")]
    paths.extend([
        PathBuf::from("/opt/homebrew/bin/tailscale"),
        PathBuf::from("/Applications/Tailscale.app/Contents/MacOS/Tailscale"),
    ]);
    if let Some(path) = std::env::var_os("PATH") {
        paths.extend(
            std::env::split_paths(&path)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(if cfg!(windows) { "tailscale.exe" } else { "tailscale" })),
        );
    }
    paths
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
        .ok_or_else(|| io::Error::other("Tailscale CLI not found; install the CLI or use HTTPS"))
}

fn status() -> io::Result<Status> {
    let mut cmd = Command::new(executable()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let output = cmd.args(["status", "--json"]).env_remove("LEO_SYNC_TOKEN").output()?;
    if !output.status.success() {
        return Err(io::Error::other("cannot verify Tailscale status; check that Tailscale is connected"));
    }
    serde_json::from_slice(&output.stdout).map_err(|_| io::Error::other("cannot read Tailscale device addresses"))
}

pub fn check_listener(ip: IpAddr) -> io::Result<()> {
    status()?.check(ip, ip)
}

pub fn check_route(target: SocketAddr) -> io::Result<()> {
    // Ask the OS which source address it would use, without sending a datagram.
    let current = status()?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect(target)?;
    current.check(socket.local_addr()?.ip(), target.ip())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_or_known_peers_on_the_tailscale_route() {
        let mut status: Status = serde_json::from_str(
            r#"{
            "BackendState":"Running","Self":{"TailscaleIPs":["100.64.0.1","fd7a:115c:a1e0::1"]},
            "Peer":{"key":{"TailscaleIPs":["100.127.255.254"]}}
        }"#,
        )
        .unwrap();
        let local = "100.64.0.1".parse().unwrap();
        let peer = "100.127.255.254".parse().unwrap();
        assert!(status.check(local, local).is_ok());
        assert!(status.check(local, peer).is_ok());
        assert!(status.check(peer, peer).is_err());
        assert!(status.check("192.168.1.2".parse().unwrap(), peer).is_err());
        assert!(status.check(local, "100.70.1.1".parse().unwrap()).is_err());
        for addr in ["100.63.255.255", "100.128.0.0", "::ffff:100.64.0.1", "127.0.0.1", "10.0.0.1"] {
            assert!(!in_range(addr.parse().unwrap()));
        }
        status.state = "Stopped".to_string();
        assert!(status.check(local, peer).is_err());
    }
}
