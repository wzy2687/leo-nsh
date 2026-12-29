//! Only non-secret preferences go into NSH storage. Never save a token in
//! an outline, a log or the workspace. Bind it to the original endpoint.
use super::*;
use std::io::Write;

pub(super) fn directory(id: Uuid) -> Result<PathBuf> {
    let parent = match std::env::var_os("LEONSH_SYNC_HOME") {
        Some(path) => PathBuf::from(path),
        None => std::env::home_dir().ok_or("no home directory")?.join("leo-nsh").join("sync"),
    };
    if !parent.is_absolute() {
        return Err("sync state must have an absolute path".into());
    }
    Ok(parent.join(id.to_string()))
}

pub(super) fn create(id: Uuid, root: &Path) -> Result<PathBuf> {
    let dir = directory(id)?;
    let parent = dir.parent().unwrap();
    if dir.starts_with(root) || root.starts_with(parent) {
        return Err("choose a workspace separate from the sync state".into());
    }
    fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    if parent.starts_with(root) || root.starts_with(&parent) {
        return Err("choose a workspace separate from the sync state".into());
    }
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    builder.create(&dir)?;
    Ok(dir)
}

pub(super) fn store(dir: &Path, binding: &Binding, token: &str) -> Result<()> {
    let content = serde_json::to_vec(&(binding, token))?;
    #[cfg(windows)]
    let content = protect(&content, true)?;
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.write(true).create_new(true).open(dir.join("device.key"))?;
    file.write_all(&content)?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn read(dir: &Path, binding: &Binding) -> Result<String> {
    let (original, token) = load(dir)?;
    if original != *binding || !binding.enabled {
        return Err("sync binding changed or disabled".into());
    }
    Ok(token)
}

pub(super) fn load(dir: &Path) -> Result<(Binding, String)> {
    let content = fs::read(dir.join("device.key"))?;
    #[cfg(windows)]
    let content = protect(&content, false)?;
    Ok(serde_json::from_slice(&content)?)
}

#[cfg(windows)]
fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData},
    };
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len().try_into()?, pbData: bytes.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // DPAPI reads the input for this call only and returns a LocalAlloc
    // buffer owned by the caller. No machine-wide key or UI prompts.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}
