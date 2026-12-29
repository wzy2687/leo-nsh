//! A review is an immutable comparison. Resolution re-reads all identities
//! and snapshots; a stale editor never becomes permission to force a write.
use super::*;
use crate::merge::{Conflict, Field, MergeError};
use serde_json::{Value, json};

#[derive(Deserialize)]
pub(super) struct Resolution {
    revision: i64,
    local_digest: Digest,
    base_revision: Option<i64>,
    action: String,
    #[serde(default)]
    fields: Vec<(String, String, String)>,
    text: Option<String>,
}

struct Inputs {
    head: Revision,
    base: Option<String>,
    local: Option<String>,
    remote: Option<String>,
}

impl Inputs {
    fn fields(&self) -> Result<(Vec<Value>, Value)> {
        let mut rows = vec![];
        let (Some(b), Some(l), Some(r)) = (&self.base, &self.local, &self.remote) else {
            return Ok((rows, json!("No common version or a deletion. Compare complete files.")));
        };
        let Err(MergeError::Conflicts { conflicts }) = LeoMerge::merge(MergeBase::Xml(b), l, r) else {
            return Err("no unresolved conflict; sync again".into());
        };
        let reason = serde_json::to_value(&conflicts)?;
        let docs = [crate::xml::parse_leo_xml(b)?, crate::xml::parse_leo_xml(l)?, crate::xml::parse_leo_xml(r)?];
        for conflict in conflicts {
            let Conflict::Field { gnx, field: field @ (Field::Headline | Field::Body) } = conflict else {
                return Ok((vec![], reason));
            };
            let body = field == Field::Body;
            let read = |i: usize| {
                let n = &docs[i].nodes[&gnx];
                if body { n.body.clone() } else { n.headline.clone() }
            };
            let position = docs[1].find_position_of_gnx(&gnx).map(|p| crate::model::encode_pos(&p));
            rows.push(json!({"gnx":gnx, "field":field, "label":docs[1].nodes[&gnx].headline, "position":position,
                "base":read(0), "local":read(1), "remote":read(2)}));
        }
        Ok((rows, reason))
    }
}

impl Client {
    fn comparison(&self, token: &str, path: &str) -> Result<(Record, Inputs)> {
        path_key(path)?;
        if !self.binding.scope.allows(path) || files::binary(path) {
            return Err("not a synced text file".into());
        }
        let record = load(&self.db, path)?;
        if record.problem.is_none() || record.pending.is_some() || record.scan_problem.is_some() {
            return Err("sync again before comparing".into());
        }
        if files::digest(&self.binding.root, path)? != record.local {
            return Err("local file changed; sync and review again".into());
        }
        let remote = Remote::new(&self.binding.server, token)?;
        let head = index(remote.manifest(&self.binding.identity)?, &self.binding.scope)?
            .remove(path)
            .ok_or("no remote file")?;
        if self.tracked_elsewhere(&head, path)?
            || record.base.as_ref().is_some_and(|b| b.file_id != head.file_id || b.revision > head.revision)
        {
            return Err("different file identity; review the rename outside sync".into());
        }
        let read = |d: &String| -> Result<String> { Ok(String::from_utf8(snapshot(&self.db, d)?)?) };
        let base = record.base.as_ref().and_then(|b| b.digest.as_ref()).map(read).transpose()?;
        let local = record.local.as_ref().map(read).transpose()?;
        let standalone = head.batch.is_none() && path.to_ascii_lowercase().ends_with(".leo");
        if standalone && let Some(text) = &local {
            validate(text.as_bytes(), Version::Local)?;
        }
        let theirs = if head.digest.is_some() {
            let data = remote.download(&head)?;
            if standalone {
                validate(&data, Version::Remote)?;
            }
            cache(&self.db, &data)?;
            Some(String::from_utf8(data)?)
        } else {
            None
        };
        Ok((record, Inputs { head, base, local, remote: theirs }))
    }

    pub(super) fn review(&self, token: &str, path: &str) -> Result<Value> {
        let (record, inputs) = self.comparison(token, path)?;
        let (mut fields, reason) = if inputs.head.batch.is_some() || !path.to_ascii_lowercase().ends_with(".leo") {
            (vec![], json!(record.problem))
        } else {
            inputs.fields()?
        };
        let whole = fields.is_empty();
        if whole {
            fields.push(json!({"gnx":"", "label":path, "field":"File",
                "base":inputs.base, "local":inputs.local, "remote":inputs.remote}));
        }
        Ok(json!({"path":path, "revision":inputs.head.revision, "device":inputs.head.device_id,
            "local_device":self.binding.identity.device_id, "base_revision":record.base.map(|b| b.revision),
            "local_digest":record.local, "deleted":inputs.remote.is_none(),
            "fields":fields, "whole":whole, "reason":reason}))
    }

    pub(super) fn resolve(
        &self,
        token: &str,
        path: &str,
        choice: Resolution,
        plan: &mut desktop::Plan,
    ) -> Result<Option<String>> {
        let (mut record, inputs) = self.comparison(token, path)?;
        if record.local != choice.local_digest
            || inputs.head.revision != choice.revision
            || record.base.as_ref().map(|b| b.revision) != choice.base_revision
        {
            return Err("versions changed; keep your draft and compare again".into());
        }
        let mut duplicate = None;
        let data = match choice.action.as_str() {
            "local" => inputs.local,
            "remote" => inputs.remote,
            "both" if inputs.remote.is_some() && inputs.local.is_some() => {
                let (stem, ext) = path.rsplit_once('.').ok_or("missing extension")?;
                let copy = format!("{stem} (local {}).{ext}", Uuid::new_v4().simple());
                path_key(&copy)?;
                duplicate = Some(copy);
                inputs.remote
            }
            "xml" => Some(choice.text.ok_or("missing result")?),
            "fields" => Some(
                LeoMerge::resolve_fields(
                    inputs.base.as_deref().ok_or("no base")?,
                    inputs.local.as_deref().ok_or("no local")?,
                    inputs.remote.as_deref().ok_or("no remote")?,
                    &choice.fields,
                )
                .map_err(|e| format!("cannot apply result: {e:?}"))?,
            ),
            _ => return Err("unknown resolution".into()),
        };
        if inputs.head.batch.is_some() || !path.to_ascii_lowercase().ends_with(".leo") {
            let remote = Remote::new(&self.binding.server, token)?;
            let heads = index(remote.manifest(&self.binding.identity)?, &self.binding.scope)?;
            if heads.get(path) != Some(&inputs.head) {
                return Err("remote changed; compare again".into());
            }
            let mut rows = BTreeMap::new();
            for member in remote.group(inputs.head.revision)? {
                let p = member.path.clone();
                if heads.get(&p) != Some(&member) || plan.protected(&p) {
                    return Err("save and sync the entire group first".into());
                }
                rows.insert(p.clone(), load(&self.db, &p)?);
            }
            rows.get_mut(path).ok_or("missing group member")?.keep_copy = duplicate.clone();
            self.reconcile_group(&remote, &heads, rows, Some(plan), Some((path, data.as_deref().map(str::as_bytes))))?;
            return Ok(duplicate);
        }
        let digest = if let Some(bytes) = data.as_deref().map(str::as_bytes) {
            files::check_size(bytes.len() as u64)?;
            validate(bytes, Version::Result)?;
            Some(cache(&self.db, bytes)?)
        } else {
            None
        };
        if files::digest(&self.binding.root, path)? != record.local {
            return Err("edited while reviewing; sync again".into());
        }
        plan.cancel.check()?;
        let head = inputs.head;
        let before = record.local.clone();
        if digest == head.digest {
            // Journal the copy name too. Restarting halfway must never lose
            // the independent local copy the user asked to keep.
            record.keep_copy = duplicate.clone();
            record.pending = Some(Transfer::Installing { before, revision: head });
        } else {
            let commit = Commit::new(head.file_id, path.into(), head.revision, data.as_deref().map(str::as_bytes));
            record.pending = Some(Transfer::Sending { before: before.clone(), commit: commit.clone() });
            save(&self.db, path, &record)?;
            let Some(revision) = Remote::new(&self.binding.server, token)?.commit(&commit, &self.binding.identity)?
            else {
                record.pending = None;
                save(&self.db, path, &record)?;
                return Err("remote advanced; keep your draft and compare again".into());
            };
            record.pending = Some(Transfer::Installing { before, revision });
        }
        record.problem = None;
        save(&self.db, path, &record)?;
        plan.ready.push(path.into());
        Ok(duplicate)
    }
}
