//! Disk access is confined to the selected root. A scan failure is never
//! interpreted as the deletion of a subtree.
use super::{Result, Scope};
use leo_sync_protocol::{Limits, hash, path_key};
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(super) fn outline(path: &str) -> bool {
    matches!(extension(path).as_str(), "leo" | "leojs")
}

fn extension(path: &str) -> String {
    path.rsplit_once('.').map_or(String::new(), |(_, s)| s.to_ascii_lowercase())
}

pub(super) fn binary(path: &str) -> bool {
    matches!(
        extension(path).as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "bmp"
            | "svg"
            | "ico"
            | "avif"
            | "tif"
            | "tiff"
            | "pdf"
            | "docx"
            | "xlsx"
            | "pptx"
            | "zip"
            | "mp3"
            | "mp4"
            | "wav"
            | "webm"
            | "bin"
    )
}

pub(super) fn supported(path: &str) -> bool {
    if path.split('/').any(|p| p.starts_with(['.', '~']) || p.ends_with('~')) {
        return false;
    }
    let name = path.rsplit('/').next().unwrap().to_ascii_lowercase();
    if matches!(name.as_str(), "mysettings.leo" | "myleosettings.leo" | "mysettings.leojs" | "myleosettings.leojs") {
        return false;
    }
    outline(path)
        || binary(path)
        || matches!(
            extension(path).as_str(),
            "md" | "markdown"
                | "txt"
                | "rst"
                | "org"
                | "csv"
                | "py"
                | "rs"
                | "go"
                | "js"
                | "ts"
                | "jsx"
                | "tsx"
                | "java"
                | "c"
                | "cc"
                | "cpp"
                | "cxx"
                | "h"
                | "hpp"
                | "cs"
                | "html"
                | "css"
                | "sql"
                | "lua"
                | "rb"
                | "sh"
                | "swift"
                | "kt"
                | "tex"
        )
}

fn check_link(m: &fs::Metadata) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err("reparse point in workspace".into());
        }
    }
    if m.is_symlink() {
        return Err("symbolic link in workspace".into());
    }
    Ok(())
}

pub(super) fn list(root: &Path, scope: &Scope) -> Result<BTreeSet<String>> {
    if root.canonicalize()? != root || !root.is_dir() {
        return Err("workspace unavailable or redirected".into());
    }
    let mut result = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut pending = vec![String::new()];
    while let Some(prefix) = pending.pop() {
        for entry in fs::read_dir(root.join(&prefix))? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| "non-UTF-8 filename")?;
            if name.starts_with(['.', '~']) || scope.excluded(&format!("{prefix}{name}")) {
                continue;
            }
            let path = format!("{prefix}{name}");
            let m = fs::symlink_metadata(entry.path())?;
            check_link(&m)?;
            if !m.is_dir() && !scope.allows(&path) {
                continue;
            }
            let key = path_key(&path)?;
            if !names.insert(key) {
                return Err(format!("ambiguous local path {path}").into());
            }
            if m.is_dir() {
                pending.push(format!("{path}/"));
            } else if m.is_file() {
                result.insert(path);
            } else {
                return Err("expected a regular file".into());
            }
        }
    }
    Ok(result)
}

fn target(root: &Path, name: &str, create_dirs: bool) -> Result<PathBuf> {
    path_key(name)?;
    if !supported(name) || root.canonicalize()? != root {
        return Err("invalid target or root".into());
    }
    let mut path = root.to_owned();
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let parent = parts.peek().is_some();
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                check_link(&m)?;
                if (parent && !m.is_dir()) || (!parent && !m.is_file()) {
                    return Err("unexpected path type".into());
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if parent && create_dirs {
                    fs::create_dir(&path)?;
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}

pub(super) fn oversized(err: &(dyn std::error::Error + 'static)) -> bool {
    err.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == ErrorKind::FileTooLarge)
}

pub(super) fn check_size(len: u64, limits: Limits) -> Result<()> {
    if len > limits.file_bytes() as u64 {
        let message = format!("file exceeds the {} MiB sync limit", limits.max_file_mib);
        return Err(std::io::Error::new(ErrorKind::FileTooLarge, message).into());
    }
    Ok(())
}

pub(super) fn read(root: &Path, name: &str, limits: Limits) -> Result<Option<Vec<u8>>> {
    let path = target(root, name, false)?;
    let file = match fs::File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let len = file.metadata()?.len();
    check_size(len, limits)?;
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(limits.file_bytes() as u64 + 1).read_to_end(&mut bytes)?;
    check_size(bytes.len() as u64, limits)?;
    Ok(Some(bytes))
}

pub(super) fn digest(root: &Path, name: &str) -> Result<Option<String>> {
    // Recheck disk identity during installation, including rollback of older snapshots.
    Ok(read(root, name, Limits::MAX)?.as_deref().map(hash))
}

pub(super) fn install(root: &Path, name: &str, expected: &Option<String>, bytes: Option<&[u8]>) -> Result<()> {
    let dest = target(root, name, bytes.is_some())?;
    let check = || -> Result<()> {
        if &digest(root, name)? != expected {
            return Err("local file changed during sync".into());
        }
        Ok(())
    };
    let Some(data) = bytes else {
        check()?;
        if expected.is_some() {
            fs::remove_file(dest)?;
        }
        return Ok(());
    };
    let tmp = dest.with_file_name(format!(".leo-sync-{}.tmp", Uuid::new_v4()));
    let mut f = fs::File::create_new(&tmp)?;
    let result = (|| -> Result<()> {
        if expected.is_some() {
            let permissions = fs::metadata(&dest)?.permissions();
            if permissions.readonly() {
                return Err("read-only local file".into());
            }
            f.set_permissions(permissions)?;
        }
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        check()?;
        if expected.is_none() {
            // A file created after the check must not be replaced.
            fs::hard_link(&tmp, &dest)?;
        } else {
            fs::rename(&tmp, &dest)?;
        }
        Ok(())
    })();
    if expected.is_none() || result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
