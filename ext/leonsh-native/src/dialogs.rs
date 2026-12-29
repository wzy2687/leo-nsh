//! Cross-platform native Open/Save `.leo` file dialogs executed safely off the UI thread.
//! - macOS: `/usr/bin/osascript` (avoids AppKit main-thread deadlock from worker threads)
//! - Windows: native Common Item Dialogs via `rfd`
//! - Linux: `zenity` with `kdialog` fallback

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Command;

pub async fn choose_sync_folder() -> Option<String> {
    #[cfg(windows)]
    {
        let dir = rfd::AsyncFileDialog::new().set_title("Choose local workspace").pick_folder().await?;
        dir.path().to_str().map(str::to_owned)
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        #[cfg(target_os = "macos")]
        let out = Command::new("/usr/bin/osascript").args(["-e", "POSIX path of (choose folder)"]).output();
        #[cfg(target_os = "linux")]
        let out = Command::new("zenity").args(["--file-selection", "--directory"])
            .output().or_else(|_| Command::new("kdialog").arg("--getexistingdirectory").output());
        let out = out.ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    None
}

#[cfg(windows)]
fn outline_dialog(title: &str) -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("Leo outlines (*.leo;*.leojs)", &["leo", "leojs"])
        .add_filter("All files (*.*)", &["*"])
}

/// The file an outline is saved in for the name the Save dialog gave: `.leo` is added to a name
/// that ends in neither `.leo` nor `.leojs`. The dialog asked about replacing the file of the name
/// it was given, not of this one: when the name with `.leo` is a file that is there, `replace`
/// asks, and without a yes nothing is saved.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn outline_save_path(chosen: String, replace: impl FnOnce(&str) -> bool) -> Option<String> {
    if chosen.ends_with(".leo") || chosen.ends_with(".leojs") {
        return Some(chosen);
    }
    let path = format!("{chosen}.leo");
    if std::path::Path::new(&path).exists() && !replace(&path) {
        return None;
    }
    Some(path)
}

/// Asks whether the file `path` is to be replaced. Only "Replace" is a yes: Cancel, Escape, a
/// dialog that could not be shown or went away unanswered are not.
#[cfg(target_os = "macos")]
fn confirm_replace(path: &str) -> bool {
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    // The name and the path are arguments of the script, not part of its text.
    let out = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            r#"button returned of (display alert ("\"" & item 1 of argv & "\" already exists. Do you want to replace it?") message ("Replacing it overwrites the file that is there now:" & return & item 2 of argv) as warning buttons {"Cancel", "Replace"} default button "Cancel" cancel button "Cancel")"#,
            "-e",
            "end run",
            "--",
            &name,
            path,
        ])
        .output();
    matches!(out, Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "Replace")
}

/// Asks whether the file `path` is to be replaced (zenity: yes is exit code 0).
#[cfg(target_os = "linux")]
fn confirm_replace(path: &str) -> bool {
    Command::new("zenity")
        .args([
            "--question",
            "--no-markup",
            "--title=Save the outline as",
            &format!("--text={path} already exists. Replace it?"),
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Opens a native OS dialog to pick an existing `.leo` outline file.
/// Returns `None` if cancelled or unsupported.
pub async fn choose_open_leo_file() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                r#"POSIX path of (choose file with prompt "Open a Leo outline" of type {"leo", "leojs", "xml", "json"})"#,
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() { None } else { Some(path) }
    }

    #[cfg(target_os = "windows")]
    {
        let file = outline_dialog("Open a Leo outline").pick_file().await?;
        file.path().to_str().map(str::to_owned)
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Open a Leo outline",
                "--file-filter=Leo outlines | *.leo *.leojs *.xml *.json",
            ])
            .output()
        {
            if out.status.success() {
                let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !path.is_empty() {
                    return Some(path);
                }
            }
            return None;
        }
        let out = Command::new("kdialog")
            .args(["--getopenfilename", ".", "*.leo *.leojs|Leo outlines"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() { None } else { Some(path) }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

/// Opens a native OS dialog to pick a save path for a `.leo` outline file.
pub async fn choose_save_leo_file(suggested_name: &str) -> Option<String> {
    let safe_name = if suggested_name.trim().is_empty() {
        "untitled.leo"
    } else {
        suggested_name.trim()
    };

    #[cfg(target_os = "macos")]
    {
        let escaped = safe_name.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            r#"POSIX path of (choose file name with prompt "Save the outline as" default name "{escaped}")"#
        );
        let out = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() {
            return None;
        }
        outline_save_path(path, confirm_replace)
    }

    #[cfg(target_os = "windows")]
    {
        let file = outline_dialog("Save the outline as")
            .set_file_name(safe_name)
            .save_file()
            .await?;
        let mut path = file.path().to_str()?.to_owned();
        // The "All files" filter can bypass the dialog's default extension.
        if !file.path().extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("leo") || ext.eq_ignore_ascii_case("leojs")
        }) {
            path.push_str(".leo");
            // The dialog only checked the original name for an overwrite.
            if std::path::Path::new(&path).exists()
                && rfd::AsyncMessageDialog::new()
                    .set_title("Save the outline as")
                    .set_description(format!("{path} already exists. Replace it?"))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show()
                    .await
                    != rfd::MessageDialogResult::Yes
            {
                return None;
            }
        }
        Some(path)
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("zenity")
            .args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                "--title=Save the outline as",
                &format!("--filename={safe_name}"),
            ])
            .output()
        {
            if out.status.success() {
                let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !path.is_empty() {
                    return outline_save_path(path, confirm_replace);
                }
            }
            return None;
        }
        None
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::outline_save_path;

    #[test]
    fn a_name_that_gets_leo_added_does_not_replace_a_file_unasked() {
        let dir = std::env::temp_dir().join(format!("leo_nsh_save_name_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let at = |name: &str| dir.join(name).to_str().unwrap().to_string();
        std::fs::write(dir.join("notes.leo"), "the outline that is there").unwrap();
        std::fs::write(dir.join("full.leo"), "x").unwrap();
        std::fs::write(dir.join("full.leojs"), "{}").unwrap();

        // "notes" becomes "notes.leo", which is there: asked, and only a yes saves.
        let mut asked = Vec::new();
        assert_eq!(outline_save_path(at("notes"), |p| { asked.push(p.to_string()); false }), None);
        assert_eq!(outline_save_path(at("notes"), |p| { asked.push(p.to_string()); true }), Some(at("notes.leo")));
        assert_eq!(asked, [at("notes.leo"), at("notes.leo")]);
        // Any other name that gets `.leo` added is asked about the same way.
        std::fs::write(dir.join("data.json.leo"), "x").unwrap();
        assert_eq!(outline_save_path(at("data.json"), |_| false), None);

        // Nothing is there under the new name: not asked.
        assert_eq!(outline_save_path(at("new"), |_| panic!("asked")), Some(at("new.leo")));
        // A name the dialog was given whole: the dialog asked about it already.
        assert_eq!(outline_save_path(at("full.leo"), |_| panic!("asked")), Some(at("full.leo")));
        assert_eq!(outline_save_path(at("full.leojs"), |_| panic!("asked")), Some(at("full.leojs")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
