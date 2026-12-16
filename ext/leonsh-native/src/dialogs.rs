//! Cross-platform native Open/Save `.leo` file dialogs executed safely off the UI thread.
//! - macOS: `/usr/bin/osascript` (avoids AppKit main-thread deadlock from worker threads)
//! - Windows: PowerShell WinForms `OpenFileDialog` / `SaveFileDialog`
//! - Linux: `zenity` with `kdialog` fallback

use std::process::Command;

/// Opens a native OS dialog to pick an existing `.leo` outline file.
/// Returns `None` if cancelled or unsupported.
pub fn choose_open_leo_file() -> Option<String> {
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
        let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.OpenFileDialog
$dlg.Title = 'Open a Leo outline'
$dlg.Filter = 'Leo outlines (*.leo;*.leojs)|*.leo;*.leojs|All files (*.*)|*.*'
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $dlg.FileName }
"#;
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() { None } else { Some(path) }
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
pub fn choose_save_leo_file(suggested_name: &str) -> Option<String> {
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
        let mut path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() {
            return None;
        }
        if !path.ends_with(".leo") && !path.ends_with(".leojs") {
            path.push_str(".leo");
        }
        Some(path)
    }

    #[cfg(target_os = "windows")]
    {
        let escaped = safe_name.replace('\'', "''");
        let script = format!(
            r#"
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.SaveFileDialog
$dlg.Title = 'Save the outline as'
$dlg.FileName = '{escaped}'
$dlg.Filter = 'Leo outlines (*.leo;*.leojs)|*.leo;*.leojs|All files (*.*)|*.*'
$dlg.DefaultExt = 'leo'
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $dlg.FileName }}
"#
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let mut path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() {
            return None;
        }
        if !path.ends_with(".leo") && !path.ends_with(".leojs") {
            path.push_str(".leo");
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
                let mut path = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !path.is_empty() {
                    if !path.ends_with(".leo") && !path.ends_with(".leojs") {
                        path.push_str(".leo");
                    }
                    return Some(path);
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
