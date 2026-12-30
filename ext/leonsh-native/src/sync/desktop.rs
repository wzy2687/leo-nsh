//! Blocking work lives on a worker. The resulting batch contains verified
//! snapshots and holds the per-binding lock until the UI accepts or defers it.
use super::*;
use crate::workspace::Workspace;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Default)]
pub(crate) struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub(crate) fn stop(&mut self) {
        self.0.store(true, Ordering::Release);
        *self = Self::default();
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.0.load(Ordering::Acquire) {
            return Err("sync stopped".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Request {
    Test {
        server: String,
        token: String,
    },
    Preview {
        server: String,
        token: String,
        root: String,
        #[serde(default)]
        scope: Scope,
    },
    Enable {
        server: String,
        token: String,
        root: String,
        identity: Identity,
        #[serde(default)]
        scope: Scope,
    },
    History {
        id: Uuid,
        path: String,
        revision: Option<i64>,
    },
    Restore {
        id: Uuid,
        path: String,
        revision: i64,
        expected: i64,
    },
    Sync {
        id: Uuid,
        upload: bool,
        refresh: bool,
    },
    Review {
        id: Uuid,
        path: String,
    },
    Resolve {
        id: Uuid,
        path: String,
        choice: review::Resolution,
    },
    Wait {
        id: Uuid,
        cursor: i64,
    },
}

#[derive(Default)]
pub(super) struct Plan {
    pub(super) cancel: Cancellation,
    blocked: HashSet<PathBuf>,
    root: PathBuf,
    upload: bool,
    refresh: bool,
    pub(super) waiting: BTreeMap<String, &'static str>,
    pub(super) ready: Vec<String>,
    pub(super) groups: Vec<Vec<String>>,
    pub(super) versions: BTreeMap<String, i64>,
}

impl Plan {
    pub(super) fn protected(&self, path: &str) -> bool {
        let file = self.root.join(path);
        self.blocked.contains(&file) || file.canonicalize().is_ok_and(|p| self.blocked.contains(&p))
    }
    pub(super) fn skip(&mut self, path: &str, record: &Record, head: Option<&Revision>) -> bool {
        let base = record.base.as_ref();
        let reason = if self.protected(path) {
            "Waiting for local edits"
        } else if !self.upload
            && (record.local.as_ref() != base.and_then(|r| r.digest.as_ref())
                || matches!(record.pending, Some(Transfer::Sending { .. })))
        {
            "Waiting to upload"
        } else if !self.refresh && (head != base || matches!(record.pending, Some(Transfer::Installing { .. }))) {
            "Update available"
        } else {
            return false;
        };
        self.waiting.insert(path.to_string(), reason);
        true
    }
}

pub(crate) struct Batch {
    client: Client,
    plan: Plan,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_only_directions_and_mid_pass_disable_are_honored() {
        let mut cancellation = Cancellation::default();
        let mut policy = Plan { cancel: cancellation.clone(), ..Plan::default() };
        let path = "project.leo";
        let record = Record { local: Some(hash(b"local")), ..Record::default() };
        assert!(policy.skip(path, &record, None));
        policy.upload = true;
        assert!(!policy.skip(path, &record, None));
        let head = Revision {
            batch: None,
            revision: 3,
            file_id: Uuid::new_v4(),
            path: path.into(),
            digest: Some(hash(b"other")),
            size: 5,
            device_id: Uuid::new_v4(),
            request_id: Uuid::new_v4(),
            created_at: 1,
        };
        assert!(policy.skip(path, &record, Some(&head)));
        policy.refresh = true;
        assert!(!policy.skip(path, &record, Some(&head)));
        policy.blocked.insert(path.into());
        assert!(policy.skip(path, &record, Some(&head)));
        cancellation.stop();
        assert!(policy.cancel.check().is_err());
        assert!(cancellation.check().is_ok());
    }
}

fn open(id: Uuid) -> Result<(Client, String)> {
    let dir = credentials::directory(id)?;
    let client = Client::open(&dir)?;
    let token = credentials::read(&dir, &client.binding)?;
    Ok((client, token))
}

fn root(input: &str) -> Result<PathBuf> {
    let path = crate::atfile::expand_tilde(input);
    if !path.is_absolute() || !path.is_dir() {
        return Err("choose an existing absolute workspace directory".into());
    }
    Ok(path.canonicalize()?)
}

fn request(raw: &str, blocked: HashSet<PathBuf>, cancel: Cancellation) -> Result<(Value, Option<Batch>)> {
    cancel.check()?;
    let mut batch = None;
    let value = match serde_json::from_str(raw)? {
        Request::Test { server, token } => {
            let info = Remote::new(&server, &token)?.info()?;
            json!({"identity":info.identity, "limits":info.limits})
        }
        Request::Preview { server, token, root: input, scope } => {
            let root = root(&input)?;
            let info = Remote::new(&server, &token)?.info()?;
            let identity = info.identity;
            let files = Client::preview_with(&root, &server, identity.workspace_id, &token, &scope)?;
            json!({"identity":identity, "limits":info.limits, "files":files})
        }
        Request::Enable { server, token, root: input, identity, scope } => {
            let root = root(&input)?;
            let id = Uuid::new_v4();
            let dir = credentials::create(id, &root)?;
            let client = Client::enable_with(&dir, &root, &server, identity.workspace_id, &token, scope)?;
            if client.binding.identity != identity {
                return Err("device changed; preview again".into());
            }
            credentials::store(&dir, &client.binding, &token)?;
            json!({"id": id})
        }
        Request::Wait { id, cursor } => {
            // Listening never touches the client journal. A comparison or
            // Save may start on the same frame as the notification stream.
            let (binding, token) = credentials::load(&credentials::directory(id)?)?;
            let remote = Remote::new(&binding.server, &token)?;
            remote.wait(cursor)?;
            json!({})
        }
        Request::Sync { id, upload, refresh } => {
            let (mut client, token) = open(id)?;
            let mut plan =
                Plan { root: client.binding.root.clone(), blocked, upload, refresh, cancel, ..Plan::default() };
            if let Err(e) = client.synchronize(&token, Some(&mut plan)) {
                return Ok((json!({"error":e.to_string(), "status":client.status()?}), None));
            }
            batch = Some(Batch { client, plan });
            json!({"ready":true})
        }
        Request::History { id, path, revision } => {
            let (client, token) = open(id)?;
            json!({"history":client.history(&token,&path,revision)?})
        }
        Request::Restore { id, path, revision, expected } => {
            let (client, token) = open(id)?;
            let mut plan = Plan { root: client.binding.root.clone(), blocked, cancel, ..Plan::default() };
            client.restore_with(&token, &path, revision, expected, Some(&mut plan))?;
            batch = Some(Batch { client, plan });
            json!({"ready":true})
        }
        Request::Review { id, path } => {
            let (client, token) = open(id)?;
            let plan = Plan { root: client.binding.root.clone(), blocked, ..Plan::default() };
            if plan.protected(&path) {
                return Err("finish editing and save before comparing".into());
            }
            json!({"review":client.review(&token, &path)?})
        }
        Request::Resolve { id, path, choice } => {
            let (client, token) = open(id)?;
            let mut plan = Plan { root: client.binding.root.clone(), blocked, cancel, ..Plan::default() };
            if plan.protected(&path) {
                return Err("save local edits and compare again".into());
            }
            let copy = client.resolve(&token, &path, choice, &mut plan)?;
            batch = Some(Batch { client, plan });
            json!({"ready":true, "copy":copy})
        }
    };
    Ok((value, batch))
}

pub(crate) async fn run(
    raw: String,
    blocked: HashSet<PathBuf>,
    cancel: Cancellation,
) -> Result<(Value, Option<Batch>)> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new().name("leo-sync".into()).spawn(move || {
        let _ = tx.send(request(&raw, blocked, cancel));
    })?;
    rx.await?
}

impl Batch {
    fn apply(&self, ws: &mut Workspace, path: &str, busy: bool) -> Result<Vec<u32>> {
        let client = &self.client;
        let root = &client.binding.root;
        let mut record = load(&client.db, path)?;
        let Some(Transfer::Installing { before, revision }) = &record.pending else {
            return Err("missing staged revision".into());
        };
        let actual = files::digest(root, path)?;
        if actual != *before && actual != revision.digest {
            record.pending = None;
            record.keep_copy = None;
            save(&client.db, path, &record)?;
            return Err("file changed while downloading; rescan".into());
        }
        let changed = if actual == revision.digest {
            vec![]
        } else {
            let data = revision.digest.as_deref().map(|d| snapshot(&client.db, d)).transpose()?;
            if let Some(bytes) = &data {
                validate(bytes, Version::Result)?;
            }
            ws.apply_sync(&root.join(path), data.as_deref(), busy, || {
                client.install_copy(&record.keep_copy, before)?;
                files::install(root, path, before, data.as_deref())
            })?
        };
        record.local = revision.digest.clone();
        record.base = Some(revision.clone());
        record.pending = None;
        record.keep_copy = None;
        record.problem = None;
        save(&client.db, path, &record)?;
        Ok(changed)
    }

    pub(crate) fn finish(mut self, ws: &mut Workspace, busy: bool) -> Result<Value> {
        let mut changed = Vec::new();
        let mut status = self.client.status()?;
        for files in std::mem::take(&mut self.plan.groups) {
            match self.client.install_group(&files, Some((ws, busy))) {
                Ok(ids) => {
                    changed.extend(ids);
                    status.pending.retain(|p| !files.contains(p));
                }
                Err(e) => {
                    for path in files {
                        self.plan.waiting.insert(path.clone(), "Waiting to apply group");
                        status.problems.insert(path, e.to_string());
                    }
                }
            }
        }
        for path in std::mem::take(&mut self.plan.ready) {
            match self.apply(ws, &path, busy) {
                Ok(ids) => {
                    changed.extend(ids);
                    status.pending.retain(|p| *p != path);
                }
                Err(e) => {
                    self.plan.waiting.insert(path.clone(), "Waiting to apply");
                    status.problems.insert(path, e.to_string());
                }
            }
        }
        Ok(json!({"status":status, "waiting":self.plan.waiting, "versions":self.plan.versions,
            "changed":changed, "cursor":self.client.cursor}))
    }
}
