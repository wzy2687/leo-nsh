//! Version history and explicit restore.
use super::*;
use serde_json::{Value, json};

impl Client {
    fn history_context(&self, token: &str, path: &str) -> Result<(Remote, BTreeMap<String, Revision>)> {
        path_key(path)?;
        if !self.binding.enabled || !self.binding.scope.allows(path) {
            return Err("file outside sync scope".into());
        }
        let remote = Remote::new(&self.binding.server, token)?;
        let heads = self.current_heads(&remote)?;
        heads.get(path).ok_or("no history for this file")?;
        Ok((remote, heads))
    }

    pub fn history(&self, token: &str, path: &str, revision: Option<i64>) -> Result<Value> {
        let (remote, heads) = self.history_context(token, path)?;
        let head = &heads[path];
        let versions = remote.history(head.file_id)?;
        if versions.first() != Some(head) {
            return Err("history changed; refresh".into());
        }
        let mut details = vec![];
        if let Some(rev) = revision {
            for old in members(&remote, &heads, path, rev)? {
                let current = &heads[&old.path];
                let diff = if old.digest == current.digest {
                    "Unchanged".to_owned()
                } else if files::binary(&old.path) || old.size.max(current.size) > 512 * 1024 {
                    format!(
                        "Current: {} bytes  {}\nSelected: {} bytes  {}",
                        current.size,
                        current.digest.as_deref().unwrap_or("(deleted)"),
                        old.size,
                        old.digest.as_deref().unwrap_or("(deleted)")
                    )
                } else {
                    let read = |r: &Revision| -> Result<String> {
                        Ok(if r.digest.is_none() {
                            String::new()
                        } else {
                            String::from_utf8(remote.download(&self.db, r)?)?
                        })
                    };
                    let (now, then) = (read(current)?, read(&old)?);
                    let d = similar::TextDiff::configure()
                        .timeout(std::time::Duration::from_millis(200))
                        .diff_lines(&now, &then);
                    let mut s = d.unified_diff().header("current", "selected").to_string();
                    if s.len() > 32768 {
                        s.truncate(s.floor_char_boundary(32768));
                        s.push_str("\n… preview truncated");
                    }
                    s
                };
                details.push(json!({"path":old.path,"revision":old.revision,"current":current.revision,"deleted":old.digest.is_none(),"diff":diff}));
            }
        }
        Ok(json!({"path":path,"head":head.revision,"versions":versions,"selected":revision,"members":details}))
    }

    pub fn restore(&self, token: &str, path: &str, revision: i64, expected: i64) -> Result<()> {
        self.restore_with(token, path, revision, expected, None)
    }

    pub(super) fn restore_with(
        &self,
        token: &str,
        path: &str,
        revision: i64,
        expected: i64,
        editor: Option<&mut desktop::Plan>,
    ) -> Result<()> {
        let (remote, heads) = self.history_context(token, path)?;
        if heads[path].revision != expected || revision == expected {
            return Err("select an older version and recheck the current head".into());
        }
        let mut rows = BTreeMap::new();
        let mut proposal = content::Payload::new();
        let selected = members(&remote, &heads, path, revision)?;
        content::check_sizes(self.limits, selected.iter().map(|v| v.size))?;
        for old in selected {
            let p = old.path.clone();
            let row = load(&self.db, &p)?;
            let h = &heads[&p];
            if row.base.as_ref() != Some(h)
                || row.local != h.digest
                || row.pending.is_some()
                || row.scan_problem.is_some()
                || editor.as_ref().is_some_and(|plan| plan.protected(&p))
                || files::digest(&self.binding.root, &p)? != row.local
            {
                return Err(format!("save and sync {p} before restoring").into());
            }
            let bytes = old.digest.as_ref().map(|_| remote.download(&self.db, &old)).transpose()?;
            proposal.insert(p.clone(), bytes);
            rows.insert(p, row);
        }
        self.publish(&remote, &heads, rows, proposal, &BTreeSet::new(), true, editor)
    }
}

fn members(remote: &Remote, heads: &BTreeMap<String, Revision>, path: &str, revision: i64) -> Result<Vec<Revision>> {
    let mut group = remote.group(revision)?;
    let head = &heads[path];
    let current = remote.group(head.revision)?;
    if !group.iter().any(|r| r.path == path && r.revision == revision)
        || current.iter().any(|r| heads.get(&r.path) != Some(r))
        || group.iter().any(|r| !current.iter().any(|h| h.file_id == r.file_id && h.path == r.path))
    {
        return Err("file identity or group membership changed; review manually".into());
    }
    // A source first attached after this version has no historical bytes
    // in the old group. Include its current version unchanged, never delete it.
    for member in current {
        if !group.iter().any(|r| r.file_id == member.file_id) {
            group.push(member);
        }
    }
    Ok(group)
}
