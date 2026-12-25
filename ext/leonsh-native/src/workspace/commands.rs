//! Script commands shared by the minibuffer and local save directives.
use super::{CustomCommandDto, Outline, Path, PathBuf, Workspace};
use crate::atfile;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Serialize)]
pub(super) struct Script {
    pub language: String,
    pub code: String,
}

pub(super) type Registry = BTreeMap<String, Script>;

pub(super) fn defaults() -> Registry {
    BTreeMap::from([(
        "to_md".into(),
        Script {
            language: "javascript".into(),
            code: include_str!("../../scripts/to_md.js").into(),
        },
    )])
}

pub(super) fn from_node(outline: &Outline, gnx: &str) -> Script {
    let pos = outline.find_position_of_gnx(gnx).unwrap_or_default();
    let language = match outline.detect_language(&pos).as_str() {
        "python" => "python",
        "typescript" => "typescript",
        _ => "javascript",
    };
    Script {
        language: language.into(),
        code: Workspace::compose_script(outline, gnx),
    }
}

pub(super) fn personal(outline: &Outline) -> Registry {
    let mut scripts = defaults();
    outline.visit_settings(|node| {
        if let Some(name) = node.command_name() {
            scripts.insert(name.to_lowercase(), from_node(outline, &node.gnx));
        }
    });
    scripts
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Parameters {
    pub args: Vec<Value>,
    pub output: Option<PathBuf>,
}

#[derive(Clone, Serialize)]
pub(super) struct Invocation {
    pub name: String,
    pub script: Script,
    pub params: Parameters,
}

/// Arguments are data, never expressions. Accept JSON plus single-quoted strings.
fn parse_args(text: &str) -> Result<Vec<Value>, String> {
    let mut json = String::from("[");
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (None, '"' | '\'') => {
                quote = Some(ch);
                json.push('"');
            }
            (Some(q), c) if c == q => {
                quote = None;
                json.push('"');
            }
            (Some(_), '\\') => {
                let next = chars.next().ok_or("incomplete escape")?;
                if next != '\'' {
                    json.push('\\');
                }
                json.push(next);
            }
            (Some('\''), '"') => json.push_str("\\\""),
            _ => json.push(ch),
        }
    }
    json.push(']');
    serde_json::from_str(&json).map_err(|e| format!("expected literal arguments: {e}"))
}

pub(super) fn call_name(text: &str) -> &str {
    text.split_once('(').map_or(text, |(name, _)| name).trim()
}

/// A script can declare its output so the trust dialog can display it and
/// changing an ancestor's @path invalidates the previous permission.
fn output_path(
    outline: &Outline,
    pos: &[usize],
    target: Option<&str>,
    args: &[Value],
) -> Result<PathBuf, String> {
    let file = args
        .first()
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
        .ok_or("expected a quoted output path as the first argument")?;
    let path = atfile::resolve_external_path_at(outline, pos, file, target);
    if target.is_none() && !path.is_absolute() {
        return Err("Save the outline before using a relative output path".into());
    }
    let is_outline = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("leo") || s.eq_ignore_ascii_case("leojs"));
    if is_outline
        || target.is_some_and(|dest| {
            path == Path::new(dest)
                || path
                    .canonicalize()
                    .is_ok_and(|p| Path::new(dest).canonicalize().is_ok_and(|d| p == d))
        })
    {
        return Err(format!("cannot overwrite an outline: {}", path.display()));
    }
    Ok(path)
}

pub(super) fn prepare(
    text: &str,
    script: Script,
    outline: &Outline,
    pos: &[usize],
    target: Option<&str>,
) -> Result<Invocation, String> {
    let name = call_name(text).to_string();
    let args = if let Some((_, rest)) = text.split_once('(') {
        parse_args(
            rest.strip_suffix(')')
                .ok_or("missing closing parenthesis")?,
        )?
    } else {
        Vec::new()
    };
    let output = match script.code.trim_start().lines().next().map(str::trim) {
        Some("// @output script_args[0]" | "# @output script_args[0]") => {
            Some(output_path(outline, pos, target, &args)?)
        }
        _ => None,
    };
    Ok(Invocation {
        name,
        script,
        params: Parameters { args, output },
    })
}

impl Workspace {
    pub(super) fn available_commands(&self, outline: &Outline) -> Vec<CustomCommandDto> {
        let mut commands = outline.scan_custom_commands();
        for name in self.personal.commands.keys() {
            if !commands.iter().any(|item| &item.name == name) {
                commands.push(CustomCommandDto {
                    name: name.clone(),
                    gnx: String::new(),
                });
            }
        }
        commands
    }

    pub(super) fn run_custom_command(&mut self, text: &str) -> Result<String, String> {
        if self.save_hook.is_some() {
            return Err("Declare the command directly on the save directive".into());
        }
        let name = call_name(text).to_lowercase();
        let outline = &self.active_doc().ok_or("No active outline")?.outline;
        let script = outline
            .scan_custom_commands()
            .into_iter()
            .find(|c| c.name == name)
            .map(|c| from_node(outline, &c.gnx))
            .or_else(|| self.personal.commands.get(&name).cloned())
            .ok_or_else(|| format!("Unknown command: {name}"))?;
        let call = prepare(
            text,
            script,
            outline,
            &outline.selected,
            outline.file_path.as_deref(),
        )
        .map_err(|e| format!("{text}: {e}"))?;
        self.invoke_command(&call)?;
        Ok(String::new())
    }

    pub(super) fn invoke_command(&mut self, call: &Invocation) -> Result<(), String> {
        let previous = std::mem::replace(&mut self.script_params, call.params.clone());
        let result = self.run_script_code(&call.script.code, &call.script.language);
        self.script_params = previous;
        result.map_err(|e| format!("{}: {e}", call.name))
    }
}
