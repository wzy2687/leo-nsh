use super::{Result, desktop::Cancellation, snapshot};
use leo_sync_blocks::Cache;
use leo_sync_protocol::{Commit, Identity, Limits, Manifest, Revision, ServerInfo, chunks, hash, tailscale};
use rusqlite::Connection;
use std::{
    borrow::Cow,
    cell::Cell,
    collections::BTreeSet,
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use ureq::unversioned::{
    resolver::DefaultResolver,
    transport::{ConnectionDetails, Connector, TcpConnector},
};
use url::{Host, Url};

// Metadata is independent of a workspace's file size policy.
const MAX_METADATA: u64 = 16 * 1024 * 1024;

// Chunk manifests are small, but final verification and SQLite writes scale
// with the full reconstructed bytes. Keep the same timeout budget on retries.
fn commit_timeout<'a>(items: impl Iterator<Item = &'a Commit>, wire: usize) -> Duration {
    let bytes: u64 = items.filter_map(|c| c.chunks.as_ref()).flatten().map(|b| b.size as u64).sum();
    transfer_timeout(bytes.max(wire as u64))
}

fn transfer_timeout(bytes: u64) -> Duration {
    Duration::from_secs(30 + bytes / (512 * 1024))
}

/// Check each new TCP connection, including reconnects during a transfer.
/// The same verified keep-alive connection can carry multiple chunk requests.
#[derive(Debug)]
struct TailnetConnector(SocketAddr);

impl Connector for TailnetConnector {
    type Out = <TcpConnector as Connector<()>>::Out;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> std::result::Result<Option<Self::Out>, ureq::Error> {
        if details.addrs.len() != 1 || details.addrs[0] != self.0 {
            return Err(std::io::Error::other("unexpected address for Tailscale sync").into());
        }
        tailscale::check_route(self.0)?;
        TcpConnector::default().connect(details, chained)
    }
}

pub(super) struct Remote {
    agent: ureq::Agent,
    url: String,
    auth: String,
    chunked: Cell<bool>,
    pub(super) cancel: Cancellation,
}

impl Remote {
    pub fn new(server: &str, token: &str) -> Result<Self> {
        let url = Url::parse(server)?;
        let local = matches!(url.host(),Some(Host::Ipv4(ip)) if ip.is_loopback())
            || matches!(url.host(),Some(Host::Ipv6(ip)) if ip.is_loopback());
        let tailnet = match (url.scheme(), url.host()) {
            ("http", Some(Host::Ipv4(ip))) if tailscale::in_range(IpAddr::V4(ip)) => {
                // URL parsing also accepts decimal, octal and shortened IPv4 forms.
                // Only the explicit dotted address is a direct Tailscale opt-in.
                let literal = server.split_once("://").and_then(|(_, s)| s.split([':', '/']).next());
                if literal != Some(ip.to_string().as_str()) || url.port() == Some(0) {
                    return Err("use a literal Tailscale IPv4 address and a valid port".into());
                }
                Some(SocketAddr::from((ip, url.port_or_known_default().unwrap_or(80))))
            }
            _ => None,
        };
        if !(url.scheme() == "https" || (url.scheme() == "http" && local) || tailnet.is_some())
            || url.cannot_be_a_base()
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("expected HTTPS or HTTP on a loopback or verified Tailscale IPv4 address".into());
        }
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("missing or invalid device token".into());
        }
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .max_redirects(0)
            .build();
        let agent = match tailnet {
            Some(target) => ureq::Agent::with_parts(config, TailnetConnector(target), DefaultResolver::default()),
            None => ureq::Agent::new_with_config(config),
        };
        Ok(Self {
            agent,
            url: url.as_str().trim_end_matches('/').into(),
            auth: format!("Bearer {token}"),
            chunked: Cell::new(false),
            cancel: Cancellation::default(),
        })
    }

    fn get(&self, route: &str) -> Result<Vec<u8>> {
        self.get_bytes(route, MAX_METADATA)
    }

    fn get_bytes(&self, route: &str, limit: u64) -> Result<Vec<u8>> {
        let mut response = self
            .agent
            .get(format!("{}/v1/{route}", self.url))
            .header("Authorization", &self.auth)
            .config()
            .timeout_global(Some(transfer_timeout(limit)))
            .build()
            .call()?;
        if response.status() != 200 {
            return Err(format!("GET {route} failed: HTTP {}", response.status()).into());
        }
        Ok(response.body_mut().with_config().limit(limit).read_to_vec()?)
    }
    pub fn info(&self) -> Result<ServerInfo> {
        let info: ServerInfo = serde_json::from_slice(&self.get("identity")?)?;
        info.limits.validate()?;
        Ok(info)
    }

    // Wait for a revision hint or the next heartbeat. Either way, refresh
    // from the manifest, including edits saved locally while we were idle.
    pub fn wait(&self, cursor: i64) -> Result<()> {
        use std::io::{BufRead, BufReader, Read};
        let mut response = self
            .agent
            .get(format!("{}/v1/events", self.url))
            .header("Authorization", &self.auth)
            .config()
            .timeout_global(Some(Duration::from_secs(8)))
            .build()
            .call()?;
        if response.status() != 200 {
            return Err(format!("events failed: HTTP {}", response.status()).into());
        }
        let reader = BufReader::new(response.body_mut().as_reader().take(4096));
        for line in reader.lines() {
            let line = line?;
            if line.starts_with(':') {
                return Ok(());
            }
            if let Some(value) = line.strip_prefix("data:") {
                if value.trim().parse::<i64>()? != cursor {
                    return Ok(());
                }
            }
        }
        Err("event stream closed".into())
    }
    pub fn manifest(&self, identity: &Identity) -> Result<Manifest> {
        let m: Manifest = serde_json::from_slice(&self.get("manifest")?)?;
        if m.identity != *identity {
            return Err("workspace or device does not match this binding".into());
        }
        m.limits.validate()?;
        self.chunked.set(m.chunk_protocol == chunks::VERSION);
        Ok(m)
    }

    fn chunk_request(&self, action: &str, body: Vec<u8>) -> Result<Vec<u8>> {
        self.cancel.check()?;
        let binary = action == "upload";
        let mut response = self
            .agent
            .post(format!("{}/v1/chunks/{action}", self.url))
            .header("Authorization", &self.auth)
            .header("Content-Type", if binary { "application/octet-stream" } else { "application/json" })
            .send(body)?;
        if response.status() != if binary { 204 } else { 200 } {
            return Err(format!("chunk {action} failed: HTTP {}", response.status()).into());
        }
        Ok(response.body_mut().with_config().limit(chunks::MAX_PACKET as u64).read_to_vec()?)
    }

    // Ask on each retry. A lost acknowledgement or process restart does not
    // require a local cursor, and chunks from a different file can be reused.
    fn upload(&self, db: &Connection, items: &[&Commit]) -> Result<()> {
        if !self.chunked.get() {
            return Ok(());
        }
        let cache = Cache::client(db);
        let ids = items
            .iter()
            .filter_map(|c| c.chunks.as_ref())
            .flatten()
            .map(|b| b.digest.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let mut bases = items.iter().map(|c| c.expected).filter(|&v| v > 0).collect();
        for query in ids.chunks(chunks::QUERY) {
            let request = chunks::Query { ids: query.to_vec(), bases: std::mem::take(&mut bases) };
            let need: Vec<String> =
                serde_json::from_slice(&self.chunk_request("missing", serde_json::to_vec(&request)?)?)?;
            // A server may request only IDs advertised by this exact upload.
            if need.windows(2).any(|w| w[0] >= w[1]) || need.iter().any(|id| query.binary_search(id).is_err()) {
                return Err("invalid missing chunk response".into());
            }
            for pack in need.chunks(chunks::PACK) {
                self.chunk_request("upload", cache.packet(pack)?)?;
            }
        }
        self.cancel.check()
    }

    // Older services have no chunk endpoints and reject unknown JSON fields.
    fn wire<'a>(&self, db: &Connection, c: &'a Commit) -> Result<Cow<'a, Commit>> {
        if self.chunked.get() || c.chunks.is_none() {
            return Ok(Cow::Borrowed(c));
        }
        let data = snapshot(db, c.digest.as_deref().ok_or("missing snapshot")?)?;
        let mut old = Commit::new(c.file_id, c.path.clone(), c.expected, Some(&data));
        old.request_id = c.request_id;
        Ok(Cow::Owned(old))
    }

    pub fn download(&self, db: &Connection, head: &Revision) -> Result<Vec<u8>> {
        super::files::check_size(head.size, Limits::MAX)?;
        if self.chunked.get() {
            let digest = head.digest.as_deref().ok_or("missing remote digest")?;
            let layout: Vec<chunks::Block> =
                serde_json::from_slice(&self.get(&format!("revisions/{}/chunks", head.revision))?)?;
            if chunks::size(&layout, head.size as usize)? != head.size as usize {
                return Err("layout does not match revision size".into());
            }
            let cache = Cache::client(db);
            let ids = layout.iter().map(|b| b.digest.clone()).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
            for pack in cache.missing(&ids)?.chunks(chunks::PACK) {
                let packet = self.chunk_request("fetch", serde_json::to_vec(pack)?)?;
                cache.stage(&packet, Some(pack))?;
            }
            self.cancel.check()?;
            return Ok(cache.assemble(&layout, digest, head.size as usize)?);
        }
        let data = self.get_bytes(&format!("revisions/{}", head.revision), head.size + 1)?;
        if data.len() as u64 != head.size || Some(hash(&data)) != head.digest {
            return Err("remote content does not match manifest".into());
        }
        Ok(data)
    }
    pub fn history(&self, id: uuid::Uuid) -> Result<Vec<Revision>> {
        Ok(serde_json::from_slice(&self.get(&format!("history/{id}"))?)?)
    }
    pub fn group(&self, rev: i64) -> Result<Vec<Revision>> {
        Ok(serde_json::from_slice(&self.get(&format!("groups/{rev}"))?)?)
    }
    pub fn batch(&self, db: &Connection, items: &[&Commit], identity: &Identity) -> Result<Option<Vec<Revision>>> {
        self.upload(db, items)?;
        let wire = items.iter().map(|c| self.wire(db, c)).collect::<Result<Vec<_>>>()?;
        let body = serde_json::to_vec(&wire)?;
        drop(wire);
        let mut response = self
            .agent
            .post(format!("{}/v1/batch", self.url))
            .header("Authorization", &self.auth)
            .header("Content-Type", "application/json")
            .config()
            .timeout_global(Some(commit_timeout(items.iter().copied(), body.len())))
            .build()
            .send(body)?;
        let status = response.status();
        let bytes = response.body_mut().with_config().limit(2 * 1024 * 1024).read_to_vec()?;
        if status == 409 {
            return Ok(None);
        }
        if status != 200 {
            return Err(format!("group commit failed: HTTP {status}").into());
        }
        let receipts: Vec<Revision> = serde_json::from_slice(&bytes)?;
        if receipts.len() != items.len()
            || items.iter().zip(&receipts).any(|(c, r)| {
                c.file_id != r.file_id
                    || c.request_id != r.request_id
                    || c.path != r.path
                    || c.digest != r.digest
                    || identity.device_id != r.device_id
                    || r.revision <= c.expected
                    || r.batch != (items.len() > 1).then_some(receipts[0].revision)
            })
        {
            return Err("mismatched group receipt".into());
        }
        Ok(Some(receipts))
    }
    /// None means another device won the compare-and-swap; refresh before retrying.
    pub fn commit(&self, db: &Connection, c: &Commit, identity: &Identity) -> Result<Option<Revision>> {
        self.upload(db, &[c])?;
        let body = serde_json::to_vec(&self.wire(db, c)?)?;
        let mut res = self
            .agent
            .post(format!("{}/v1/commit", self.url))
            .header("Authorization", &self.auth)
            .header("Content-Type", "application/json")
            .config()
            .timeout_global(Some(commit_timeout(std::iter::once(c), body.len())))
            .build()
            .send(body)?;
        let status = res.status();
        let bytes = res.body_mut().with_config().limit(32768).read_to_vec()?;
        if status == 409 {
            let error: serde_json::Value = serde_json::from_slice(&bytes)?;
            if error["error"] == "stale_revision" || error["error"] == "path_taken" {
                return Ok(None);
            }
        }
        if status != 200 {
            return Err(format!("commit failed: HTTP {status}").into());
        }
        let r: Revision = serde_json::from_slice(&bytes)?;
        if r.file_id != c.file_id
            || r.request_id != c.request_id
            || r.path != c.path
            || r.digest != c.digest
            || r.device_id != identity.device_id
            || r.revision <= c.expected
        {
            return Err("mismatched commit receipt".into());
        }
        Ok(Some(r))
    }
}
