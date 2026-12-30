use super::Result;
use leo_sync_protocol::{Commit, Identity, Limits, Manifest, Revision, ServerInfo, hash};
use std::time::Duration;
use url::{Host, Url};

// Metadata is independent of a workspace's file size policy.
const MAX_METADATA: u64 = 16 * 1024 * 1024;

fn transfer_timeout(bytes: u64) -> Duration {
    Duration::from_secs(30 + bytes / (512 * 1024))
}

pub(super) struct Remote {
    agent: ureq::Agent,
    url: String,
    auth: String,
}

impl Remote {
    pub fn new(server: &str, token: &str) -> Result<Self> {
        let url = Url::parse(server)?;
        let local = matches!(url.host(),Some(Host::Ipv4(ip)) if ip.is_loopback())
            || matches!(url.host(),Some(Host::Ipv6(ip)) if ip.is_loopback());
        if !(url.scheme() == "https" || (url.scheme() == "http" && local))
            || url.cannot_be_a_base()
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("expected an HTTPS service URL (HTTP only on a loopback IP)".into());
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
        Ok(Self {
            agent: ureq::Agent::new_with_config(config),
            url: url.as_str().trim_end_matches('/').into(),
            auth: format!("Bearer {token}"),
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
        Ok(m)
    }
    pub fn download(&self, head: &Revision) -> Result<Vec<u8>> {
        super::files::check_size(head.size, Limits::MAX)?;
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
    pub fn batch(&self, items: &[&Commit], identity: &Identity) -> Result<Option<Vec<Revision>>> {
        let body = serde_json::to_vec(items)?;
        let mut response = self
            .agent
            .post(format!("{}/v1/batch", self.url))
            .header("Authorization", &self.auth)
            .header("Content-Type", "application/json")
            .config()
            .timeout_global(Some(transfer_timeout(body.len() as u64)))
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
    pub fn commit(&self, c: &Commit, identity: &Identity) -> Result<Option<Revision>> {
        let body = serde_json::to_vec(c)?;
        let mut res = self
            .agent
            .post(format!("{}/v1/commit", self.url))
            .header("Authorization", &self.auth)
            .header("Content-Type", "application/json")
            .config()
            .timeout_global(Some(transfer_timeout(body.len() as u64)))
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
