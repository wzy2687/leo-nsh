//! Offline test harness. Never overwrite an input, even if OUTPUT aliases it.
use leonsh_native::merge::{LeoMerge, MergeBase, MergeError};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))
}

fn run() -> Result<ExitCode, String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [base, local, remote, output] = args.as_slice() else {
        return Err("Usage: leo-merge <BASE.leo|--empty-base> LOCAL.leo REMOTE.leo NEW.leo".into());
    };
    let source;
    let base = if base == "--empty-base" {
        MergeBase::Empty
    } else {
        source = read(Path::new(base))?;
        MergeBase::Xml(&source)
    };
    let local = read(Path::new(local))?;
    let remote = read(Path::new(remote))?;
    let xml = match LeoMerge::merge(base, &local, &remote) {
        Ok(xml) => xml,
        Err(err) => {
            eprintln!("{}", serde_json::to_string_pretty(&err).unwrap());
            return Ok(ExitCode::from(if matches!(err, MergeError::Conflicts { .. }) { 1 } else { 2 }));
        }
    };
    File::create_new(output)
        .and_then(|mut f| f.write_all(xml.as_bytes()))
        .map_err(|err| format!("{}: {err}", Path::new(output).display()))?;
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|err| {
        eprintln!("{err}");
        ExitCode::from(2)
    })
}
