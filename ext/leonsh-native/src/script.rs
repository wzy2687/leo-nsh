//! Runs a node's script. Scripts are JavaScript or TypeScript and run in an engine that is part
//! of this program: nothing else has to be installed.
//!
//! A script sees what a Leo script sees, under the same names where a name exists in Leo:
//!
//! - `g`: `g.es(...)`, files (`g.readFile`, `g.writeFile`), paths, `g.shell`, finding nodes.
//! - `c`: the outline. `c.p`, `c.all_positions()`, `c.selectPosition(p)`, `c.save()`,
//!   `c.doCommandByName(name)`, settings (`c.config.getString(name)`, `getBool`, `getInt`).
//! - `p`: the selected node. `p.h`, `p.b`, `p.children()`, `p.insertAsLastChild(h)` and so on.
//!
//! A position names a node (by gnx) and where it is. As in Leo, `p.h` and `p.b` reach the node
//! itself, so they keep working after other nodes are inserted or deleted around it; the place
//! is looked up again when it is needed.
//!
//! TypeScript is turned into JavaScript by dropping the types; types are not checked.

use crate::model::{decode_pos, encode_pos, Outline, PosPath};
use crate::workspace::Workspace;
use boa_engine::{Context, JsArgs, JsNativeError, JsResult, JsString, JsValue, NativeFunction, Source};
use std::cell::Cell;
use std::path::{Path, PathBuf};

thread_local! {
    /// The workspace of the script that is running on this thread.
    static HOST: Cell<*mut Workspace> = const { Cell::new(std::ptr::null_mut()) };
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    static MUTATED: Cell<bool> = const { Cell::new(false) };
    static LOGGED: Cell<bool> = const { Cell::new(false) };
}

/// A script may run a command that runs a script; this is how deep that may go.
const MAX_SCRIPT_DEPTH: usize = 8;
/// A loop that goes round this many times is taken to be endless, and the script is stopped.
/// It is what stops `while (true) {}`, and the program waits for it: kept low enough that the
/// wait is a second or so, and far above what a script walking an outline needs.
const LOOP_LIMIT: u64 = 10_000_000;
/// How long `g.shell` waits for a command unless the script says otherwise.
const SHELL_SECONDS: f64 = 60.0;

const WRAP_HEAD: &str = "globalThis.__leo_script = function (g, c, p, log, print) {\n";
const WRAP_TAIL: &str = "\n};\n";

/// What a script did.
#[derive(Debug, Default)]
pub struct Outcome {
    /// What the script returned, as text, if it returned something.
    pub result: Option<String>,
    /// True when the script changed the outline.
    pub mutated: bool,
    /// True when the script wrote to the log.
    pub logged: bool,
}

/// Turns a script (JavaScript or TypeScript) into JavaScript the engine runs: the script becomes
/// the body of a function, so `return` works at the top, and the types are dropped.
pub fn to_javascript(code: &str) -> Result<String, String> {
    use oxc::allocator::Allocator;
    use oxc::codegen::Codegen;
    use oxc::parser::Parser;
    use oxc::semantic::SemanticBuilder;
    use oxc::span::SourceType;
    use oxc::transformer::{TransformOptions, Transformer};

    let wrapped = format!("{WRAP_HEAD}{code}{WRAP_TAIL}");
    let allocator = Allocator::default();
    let source_type = SourceType::ts().with_script(true);
    let parsed = Parser::new(&allocator, &wrapped, source_type).parse();
    if parsed.diagnostics.has_errors() {
        let mut lines: Vec<String> = Vec::new();
        for d in parsed.diagnostics.iter().take(3) {
            let at = d
                .labels
                .first()
                .map(|l| {
                    let mut offset = (l.offset() as usize).min(wrapped.len());
                    while !wrapped.is_char_boundary(offset) {
                        offset -= 1;
                    }
                    // The script starts on the second line of the text that was parsed.
                    let line = wrapped[..offset].matches('\n').count();
                    format!("line {}: ", line.max(1))
                })
                .unwrap_or_default();
            lines.push(format!("{at}{}", d.message));
        }
        return Err(lines.join("\n"));
    }
    let mut program = parsed.program;
    let scoping = SemanticBuilder::new().build(&program).semantic.into_scoping();
    let options = TransformOptions::default();
    let done = Transformer::new(&allocator, Path::new("script.ts"), &options).build_with_scoping(scoping, &mut program);
    if done.diagnostics.has_errors() {
        let text: Vec<String> = done.diagnostics.iter().take(3).map(|d| d.message.to_string()).collect();
        return Err(text.join("\n"));
    }
    Ok(Codegen::new().build(&program).code)
}

/// Runs `code` (a script as written in a node) against `ws`.
pub fn run(ws: &mut Workspace, code: &str) -> Result<Outcome, String> {
    let js = to_javascript(code).map_err(|e| format!("script syntax error: {e}"))?;
    if DEPTH.with(|d| d.get()) >= MAX_SCRIPT_DEPTH {
        return Err("script error: scripts nested too deeply".to_string());
    }

    /// Puts things back however the script ends.
    struct Restore {
        host: *mut Workspace,
        mutated: bool,
        logged: bool,
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            HOST.with(|h| h.set(self.host));
            DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
            // What an inner script changed, the outer script changed.
            MUTATED.with(|m| m.set(m.get() || self.mutated));
            LOGGED.with(|m| m.set(m.get() || self.logged));
        }
    }
    let _restore = Restore {
        host: HOST.with(|h| h.replace(ws as *mut Workspace)),
        mutated: MUTATED.with(|m| m.replace(false)),
        logged: LOGGED.with(|m| m.replace(false)),
    };
    DEPTH.with(|d| d.set(d.get() + 1));

    let mut context = Context::default();
    context.runtime_limits_mut().set_loop_iteration_limit(LOOP_LIMIT);
    context
        .register_global_callable(JsString::from("__leo"), 4, NativeFunction::from_fn_ptr(host_call))
        .map_err(|e| format!("script error: {e}"))?;
    context
        .eval(Source::from_bytes(PRELUDE.as_bytes()))
        .map_err(|e| format!("script error (setting up): {e}"))?;
    context
        .eval(Source::from_bytes(js.as_bytes()))
        .map_err(|e| format!("script syntax error: {e}"))?;
    let value = context
        .eval(Source::from_bytes(b"__leo_run()"))
        .map_err(|e| format!("script error: {}", describe_error(&e, &mut context)))?;
    let _ = context.run_jobs();

    // The prelude marks a returned value with '='; no mark, nothing returned.
    let result = value
        .as_string()
        .map(|s| s.to_std_string_lossy())
        .and_then(|text| text.strip_prefix('=').map(|t| t.to_string()));
    Ok(Outcome {
        result,
        mutated: MUTATED.with(|m| m.get()),
        logged: LOGGED.with(|m| m.get()),
    })
}

/// An error as the user should read it: its name and message, without the engine's wrapping.
fn describe_error(err: &boa_engine::JsError, context: &mut Context) -> String {
    if let Ok(native) = err.try_native(context) {
        return native.to_string();
    }
    err.to_string()
}

/// The one function scripts call into: `__leo(op, a, b, c)`, all text, answering text.
fn host_call(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let mut text: Vec<String> = Vec::with_capacity(args.len());
    for i in 0..args.len().min(4) {
        text.push(args.get_or_undefined(i).to_string(context)?.to_std_string_lossy());
    }
    let ptr = HOST.with(|h| h.get());
    if ptr.is_null() || text.is_empty() {
        return Err(JsNativeError::error().with_message("no outline to work on").into());
    }
    // SAFETY: `run` put the pointer there from a `&mut Workspace` that it does not use while the
    // script runs, and takes it away before it returns; scripts run on this thread only.
    let ws = unsafe { &mut *ptr };
    let arg = |i: usize| text.get(i).map(|s| s.as_str()).unwrap_or("");
    match host_op(ws, &text[0], arg(1), arg(2), arg(3)) {
        Ok(answer) => Ok(JsValue::from(JsString::from(answer.as_str()))),
        Err(message) => Err(JsNativeError::error().with_message(message).into()),
    }
}

fn mutated() {
    MUTATED.with(|m| m.set(true));
}

/// Where the node `gnx`, last seen at `path`, is now: there, or among its old siblings, or
/// anywhere. `None` when the node has left the outline.
pub fn resolve(outline: &Outline, path: &[usize], gnx: &str) -> Option<PosPath> {
    if !path.is_empty() && outline.gnx_at(path) == Some(gnx) {
        return Some(path.to_vec());
    }
    if !path.is_empty() {
        let parent = &path[..path.len() - 1];
        let siblings: Option<&[String]> = if parent.is_empty() {
            Some(&outline.root_children)
        } else {
            outline.node_at(parent).map(|n| n.children.as_slice())
        };
        if let Some(list) = siblings {
            let was = path[path.len() - 1];
            let nearest = list
                .iter()
                .enumerate()
                .filter(|(_, g)| g.as_str() == gnx)
                .min_by_key(|(i, _)| i.abs_diff(was))
                .map(|(i, _)| i);
            if let Some(i) = nearest {
                let mut found = parent.to_vec();
                found.push(i);
                return Some(found);
            }
        }
    }
    outline.find_position_of_gnx(gnx)
}

fn pos_arg(outline: &Outline, path: &str, gnx: &str) -> Result<PosPath, String> {
    let given = decode_pos(path).unwrap_or_default();
    resolve(outline, &given, gnx).ok_or_else(|| "the position's node is no longer in the outline".to_string())
}

/// Runs `change` on the outline and then puts the selection back on the node it was on:
/// as in Leo, a script's inserts and deletes do not move the selection.
fn keeping_selection<T>(outline: &mut Outline, change: impl FnOnce(&mut Outline) -> Result<T, String>) -> Result<T, String> {
    let selected = outline.selected.clone();
    let selected_gnx = outline.gnx_at(&selected).map(|s| s.to_string());
    let hoist = outline.hoist_marks();
    let done = change(outline);
    outline.restore_hoist(hoist);
    if let Some(gnx) = selected_gnx {
        if let Some(now) = resolve(outline, &selected, &gnx) {
            outline.selected = now;
        }
    }
    outline.repair_positions();
    done
}

/// A new node beside the one at `pos`: before it (`step` 0) or after it (`step` 1). Unlike
/// the insert-node command, never as a child of an open node.
fn insert_sibling(o: &mut Outline, pos: &[usize], step: usize, headline: &str) -> Result<PosPath, String> {
    let index = pos[pos.len() - 1] + step;
    if pos.len() > 1 {
        let parent = &pos[..pos.len() - 1];
        let parent_open = o.is_expanded(parent);
        let new = o.insert_child_at(parent, index, headline)?;
        // Inserting a child opens its parent; a script's insert should not.
        if !parent_open {
            o.set_expanded(parent, false);
        }
        return Ok(new);
    }
    let gnx = o.alloc_node(headline, "");
    if let Some(node) = o.nodes.get_mut(&gnx) {
        node.dirty = true;
    }
    let index = index.min(o.root_children.len());
    o.root_children.insert(index, gnx);
    o.changed = true;
    Ok(vec![index])
}

fn pair(outline: &Outline, path: &[usize]) -> String {
    format!("{}\t{}", encode_pos(path), outline.gnx_at(path).unwrap_or(""))
}

fn outline_dir(ws: &Workspace) -> PathBuf {
    ws.active_doc()
        .and_then(|d| d.outline.file_path.as_deref())
        .and_then(|p| Path::new(p).parent())
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// How a program that was run and waited for ended.
pub(crate) struct ChildOutput {
    /// Its exit code; `None` when it was stopped or ended without one.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// It was not done after the time it was given, and was stopped.
    pub timed_out: bool,
}

/// Runs `command` to its end and gives what it wrote. It gets `input` (or none: a program that
/// reads some sees the end at once), and one that is not done after `seconds` is stopped, with
/// what it started, since the program waits for it (0 or less: it is waited for for ever).
pub(crate) fn run_child(mut command: std::process::Command, input: Option<Vec<u8>>, seconds: f64) -> Result<ChildOutput, String> {
    use std::io::{Read, Write};
    #[cfg(unix)]
    use std::process::Command;
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    command
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own process group, so that stopping it stops what it started too.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|e| format!("cannot run the command: {e}"))?;

    // Its input is written and its pipes are read while it runs: a program that reads or writes
    // much would else wait for the other side, and this for it.
    if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }
    type Shared = std::sync::Arc<std::sync::Mutex<Vec<u8>>>;
    fn reader(pipe: Option<impl Read + Send + 'static>) -> (Shared, mpsc::Receiver<()>) {
        let bytes = Shared::default();
        let (tx, done) = mpsc::channel();
        let into = bytes.clone();
        std::thread::spawn(move || {
            if let Some(mut pipe) = pipe {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    into.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(&chunk[..n]);
                }
            }
            let _ = tx.send(());
        });
        (bytes, done)
    }
    let (out, out_done) = reader(child.stdout.take());
    let (err, err_done) = reader(child.stderr.take());

    let deadline = if seconds.is_finite() && seconds > 0.0 {
        Duration::try_from_secs_f64(seconds)
            .ok()
            .and_then(|d| Instant::now().checked_add(d))
    } else {
        None
    };
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(e) => return Err(format!("cannot run the command: {e}")),
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            timed_out = true;
            #[cfg(unix)]
            let _ = Command::new("kill").args(["-s", "KILL", "--", &format!("-{}", child.id())]).status();
            let _ = child.kill();
            break child.wait().ok();
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // What it wrote. Something it started may still hold the pipes: no long wait for their end.
    let wait = if timed_out { Duration::from_millis(300) } else { Duration::from_secs(2) };
    let _ = out_done.recv_timeout(wait);
    let _ = err_done.recv_timeout(wait);
    let taken = |b: &Shared| std::mem::take(&mut *b.lock().unwrap_or_else(|e| e.into_inner()));
    Ok(ChildOutput {
        code: if timed_out { None } else { status.and_then(|s| s.code()) },
        stdout: taken(&out),
        stderr: taken(&err),
        timed_out,
    })
}

/// Runs `command` in the system's shell, in `dir`, for `g.shell`: what it wrote and how it ended,
/// as JSON. It gets no input (a command that reads some sees the end at once), and one that is
/// not done after `seconds` is stopped, since the program waits for it.
fn run_shell(command: &str, dir: &Path, seconds: f64) -> Result<String, String> {
    use std::process::Command;

    let mut shell = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C");
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c");
        c
    };
    shell.arg(command).current_dir(dir);
    let ran = run_child(shell, None, seconds)?;
    let mut stderr = String::from_utf8_lossy(&ran.stderr).into_owned();
    if ran.timed_out {
        if !stderr.is_empty() && !stderr.ends_with('\n') {
            stderr.push('\n');
        }
        stderr.push_str(&format!("stopped: not done after {seconds} seconds (g.shell(command, seconds) waits longer; 0 waits for ever)\n"));
    }
    Ok(serde_json::json!({
        "code": ran.code.unwrap_or(-1),
        "stdout": String::from_utf8_lossy(&ran.stdout),
        "stderr": stderr,
        "timedOut": ran.timed_out,
    })
    .to_string())
}

/// A path a script gave: `~` is the home directory, a relative path starts at the outline's
/// directory.
fn script_path(ws: &Workspace, given: &str) -> PathBuf {
    let p = crate::atfile::expand_tilde(given.trim());
    if p.is_absolute() { p } else { outline_dir(ws).join(p) }
}

fn flag(on: bool) -> String {
    if on { "1".to_string() } else { String::new() }
}

fn host_op(ws: &mut Workspace, op: &str, a: &str, b: &str, c: &str) -> Result<String, String> {
    // What does not need an outline.
    match op {
        "hook" => return serde_json::to_string(&ws.save_hook).map_err(|e| e.to_string()),
        "params" => return serde_json::to_string(&ws.script_params).map_err(|e| e.to_string()),
        "write_output" => {
            let path = ws.script_params.output.as_ref().ok_or("No declared script output")?;
            let output = crate::atfile::ExternalText {
                kind: "script",
                path: path.clone(),
                content: a.to_owned(),
                errors: Vec::new(),
            };
            return crate::atfile::write_composed(&output).map(flag);
        }
        "log" => {
            LOGGED.with(|m| m.set(true));
            ws.log_msg(if a.is_empty() { "log" } else { a }, b);
            return Ok(String::new());
        }
        "read_file" => {
            let path = script_path(ws, a);
            return std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()));
        }
        "write_file" => {
            let path = script_path(ws, a);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            return std::fs::write(&path, b)
                .map(|_| String::new())
                .map_err(|e| format!("cannot write {}: {e}", path.display()));
        }
        "setting" => {
            return Ok(match ws.setting(a) {
                Some(v) => serde_json::Value::String(v).to_string(),
                None => "null".to_string(),
            });
        }
        "exists" => return Ok(flag(script_path(ws, a).exists())),
        "is_dir" => return Ok(flag(script_path(ws, a).is_dir())),
        "abs_path" => return Ok(script_path(ws, a).to_string_lossy().into_owned()),
        "list_dir" => {
            let path = script_path(ws, a);
            let mut names: Vec<String> = std::fs::read_dir(&path)
                .map_err(|e| format!("cannot list {}: {e}", path.display()))?
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            return serde_json::to_string(&names).map_err(|e| e.to_string());
        }
        "shell" => {
            // `b`: the seconds to wait (0 or Infinity: as long as it takes).
            let seconds = match b.trim().parse::<f64>() {
                Ok(s) if s == f64::INFINITY => 0.0,
                Ok(s) if s.is_finite() && s >= 0.0 => s,
                _ => SHELL_SECONDS,
            };
            return run_shell(a, &outline_dir(ws), seconds);
        }
        "command" => {
            mutated();
            return ws.run_command(a);
        }
        "save" => {
            return ws.save_active(None);
        }
        _ => {}
    }

    let doc = ws.active_doc_mut().ok_or("No active outline")?;
    let o = &mut doc.outline;
    match op {
        "sel" => Ok(pair(o, &o.selected.clone())),
        "resolve" => Ok(encode_pos(&pos_arg(o, a, b)?)),
        "gnx_at" => Ok(decode_pos(a).and_then(|p| o.gnx_at(&p).map(|s| s.to_string())).unwrap_or_default()),
        "has" => Ok(flag(o.nodes.contains_key(a))),
        "h" => Ok(o.nodes.get(a).ok_or("no such node")?.headline.clone()),
        "b" => Ok(o.nodes.get(a).ok_or("no such node")?.body.clone()),
        "set_h" | "set_b" => {
            let node = o.nodes.get(a).ok_or("no such node")?;
            let same = if op == "set_h" { node.headline == b } else { node.body == b };
            if !same {
                let node = o.nodes.get_mut(a).ok_or("no such node")?;
                if op == "set_h" {
                    node.headline = crate::model::one_line(b);
                } else {
                    node.body = b.to_string();
                }
                node.dirty = true;
                o.changed = true;
                mutated();
            }
            Ok(String::new())
        }
        "marked" => Ok(flag(o.nodes.get(a).ok_or("no such node")?.marked)),
        "set_marked" => {
            let on = !b.is_empty();
            if o.nodes.get(a).ok_or("no such node")?.marked != on {
                o.nodes.get_mut(a).ok_or("no such node")?.marked = on;
                o.changed = true;
                mutated();
            }
            Ok(String::new())
        }
        "dirty" => Ok(flag(o.nodes.get(a).ok_or("no such node")?.dirty)),
        "cloned" => Ok(flag(o.is_clone(a))),
        "expanded" => Ok(flag(o.is_expanded(&pos_arg(o, a, b)?))),
        "set_expanded" => {
            o.set_expanded(&pos_arg(o, a, b)?, !c.is_empty());
            Ok(String::new())
        }
        "children" => {
            let kids = &o.nodes.get(a).ok_or("no such node")?.children;
            serde_json::to_string(kids).map_err(|e| e.to_string())
        }
        "roots" => serde_json::to_string(&o.root_children).map_err(|e| e.to_string()),
        "all" | "subtree" => {
            let mut out: Vec<(String, String)> = Vec::new();
            fn walk(o: &Outline, gnx: &str, path: &mut PosPath, out: &mut Vec<(String, String)>, depth: usize) {
                out.push((encode_pos(path), gnx.to_string()));
                if depth > 500 {
                    return;
                }
                if let Some(n) = o.nodes.get(gnx) {
                    for (i, ch) in n.children.iter().enumerate() {
                        path.push(i);
                        walk(o, ch, path, out, depth + 1);
                        path.pop();
                    }
                }
            }
            if op == "all" {
                for (i, g) in o.root_children.iter().enumerate() {
                    walk(o, g, &mut vec![i], &mut out, 0);
                }
            } else {
                let mut path = pos_arg(o, a, b)?;
                walk(o, b, &mut path, &mut out, 0);
                out.remove(0); // The node itself.
            }
            serde_json::to_string(&out).map_err(|e| e.to_string())
        }
        "insert_child" => {
            // a, b: the parent; c: "<index>\t<headline>", index -1 for the end.
            let parent = pos_arg(o, a, b)?;
            let (index, headline) = c.split_once('\t').unwrap_or(("-1", c));
            let index = index.parse::<i64>().ok().filter(|i| *i >= 0).map(|i| i as usize).unwrap_or(usize::MAX);
            mutated();
            let new = keeping_selection(o, |o| o.insert_child_at(&parent, index, headline))?;
            Ok(pair(o, &new))
        }
        "insert_after" | "insert_before" => {
            let pos = pos_arg(o, a, b)?;
            mutated();
            let step = if op == "insert_after" { 1 } else { 0 };
            let new = keeping_selection(o, |o| insert_sibling(o, &pos, step, c))?;
            Ok(pair(o, &new))
        }
        "clone" => {
            let pos = pos_arg(o, a, b)?;
            mutated();
            let new = keeping_selection(o, |o| o.clone_node(&pos))?;
            Ok(pair(o, &new))
        }
        "delete" => {
            let pos = pos_arg(o, a, b)?;
            mutated();
            keeping_selection(o, |o| o.delete_node(&pos).map(|_| ()))?;
            Ok(String::new())
        }
        "move" => {
            let pos = pos_arg(o, a, b)?;
            mutated();
            let new = keeping_selection(o, |o| match c {
                "up" => o.move_up(&pos),
                "down" => o.move_down(&pos),
                "left" => o.move_left(&pos),
                "right" => o.move_right(&pos),
                _ => Err(format!("cannot move {c}")),
            })?;
            Ok(encode_pos(&new))
        }
        "select" => {
            let pos = pos_arg(o, a, b)?;
            o.reveal_position(&pos);
            o.selected = pos;
            Ok(String::new())
        }
        "language" => {
            let pos = pos_arg(o, a, b)?;
            Ok(o.detect_language(&pos))
        }
        "file_name" => Ok(o.file_path.clone().unwrap_or_default()),
        "changed" => Ok(flag(o.changed)),
        "set_changed" => {
            o.changed = !a.is_empty();
            Ok(String::new())
        }
        "expanded_body" => crate::sentinels::expanded_body(&o.nodes, a),
        "is_section" => Ok(flag(crate::sentinels::is_section_definition(a))),
        "script" => {
            // The text of a node's tree as a script: @others and sections expanded.
            Ok(crate::atfile::compose_clean_text(o, a))
        }
        _ => Err(format!("unknown operation: {op}")),
    }
}

/// What scripts see, in JavaScript, over the one host function.
const PRELUDE: &str = r#"
(function () {
  "use strict";
  const leo = globalThis.__leo;
  const on = (s) => s !== "";

  function show(a) {
    if (typeof a === "string") return a;
    if (a instanceof Position) return "<pos " + a.h + ">";
    if (a === undefined) return "undefined";
    if (a instanceof Error) return String(a);
    if (typeof a === "function" || typeof a === "symbol" || typeof a === "bigint") return String(a);
    try {
      const s = JSON.stringify(a, (k, v) => (v instanceof Position ? "<pos " + v.h + ">" : v));
      return s === undefined ? String(a) : s;
    } catch (e) {
      return String(a);
    }
  }
  const out = (kind) => (...args) => { leo("log", kind, args.map(show).join(" ")); };

  class Position {
    constructor(path, gnx) { this._path = path; this.gnx = gnx; }
    _at() { this._path = leo("resolve", this._path, this.gnx); return this._path; }
    _child(i, gnx) { return new Position(this._at() + "/" + i, gnx); }
    static _from(pair) { const i = pair.indexOf("\t"); return new Position(pair.slice(0, i), pair.slice(i + 1)); }

    get v() { return this; }
    get pos() { return this._at(); }
    get h() { return leo("h", this.gnx); }
    set h(text) { leo("set_h", this.gnx, String(text)); }
    get b() { return leo("b", this.gnx); }
    set b(text) { leo("set_b", this.gnx, String(text)); }
    get script() { return leo("script", this.gnx); }
    expandedBody() { return leo("expanded_body", this.gnx); }
    isSectionDefinition() { return on(leo("is_section", this.h)); }

    exists() { return on(leo("has", this.gnx)); }
    copy() { return new Position(this._path, this.gnx); }
    equals(other) { return !!other && other.gnx === this.gnx && other._at() === this._at(); }
    isMarked() { return on(leo("marked", this.gnx)); }
    setMarked(yes = true) { leo("set_marked", this.gnx, yes ? "1" : ""); }
    clearMarked() { leo("set_marked", this.gnx, ""); }
    isDirty() { return on(leo("dirty", this.gnx)); }
    isCloned() { return on(leo("cloned", this.gnx)); }
    isExpanded() { return on(leo("expanded", this._path, this.gnx)); }
    expand() { leo("set_expanded", this._path, this.gnx, "1"); }
    contract() { leo("set_expanded", this._path, this.gnx, ""); }
    language() { return leo("language", this._path, this.gnx); }

    level() { return this._at().split("/").length - 1; }
    childIndex() { const parts = this._at().split("/"); return Number(parts[parts.length - 1]); }
    numberOfChildren() { return JSON.parse(leo("children", this.gnx)).length; }
    hasChildren() { return this.numberOfChildren() > 0; }
    children() { return JSON.parse(leo("children", this.gnx)).map((g, i) => this._child(i, g)); }
    firstChild() { return this.nthChild(0); }
    lastChild() { const kids = this.children(); return kids.length ? kids[kids.length - 1] : null; }
    nthChild(n) { const kids = this.children(); return n >= 0 && n < kids.length ? kids[n] : null; }
    subtree() { return JSON.parse(leo("subtree", this._path, this.gnx)).map(([path, gnx]) => new Position(path, gnx)); }
    self_and_subtree() { return [this.copy(), ...this.subtree()]; }

    parent() {
      const at = this._at();
      const cut = at.lastIndexOf("/");
      if (cut < 0) return null;
      const up = at.slice(0, cut);
      return new Position(up, leo("gnx_at", up));
    }
    hasParent() { return this._at().includes("/"); }
    parents() { const all = []; for (let q = this.parent(); q; q = q.parent()) all.push(q); return all; }
    self_and_parents() { return [this.copy(), ...this.parents()]; }
    _sibling(step) {
      const at = this._at();
      const cut = at.lastIndexOf("/");
      const index = Number(at.slice(cut + 1)) + step;
      if (index < 0) return null;
      const path = at.slice(0, cut + 1) + index;
      const gnx = leo("gnx_at", path);
      return gnx ? new Position(path, gnx) : null;
    }
    next() { return this._sibling(1); }
    back() { return this._sibling(-1); }
    hasNext() { return !!this.next(); }
    hasBack() { return !!this.back(); }
    self_and_siblings() {
      const up = this.parent();
      if (up) return up.children();
      return JSON.parse(leo("roots")).map((g, i) => new Position(String(i), g));
    }
    following_siblings() { const i = this.childIndex(); return this.self_and_siblings().slice(i + 1); }

    insertAsLastChild(h = "newHeadline") { return Position._from(leo("insert_child", this._path, this.gnx, "-1\t" + h)); }
    insertAsFirstChild(h = "newHeadline") { return Position._from(leo("insert_child", this._path, this.gnx, "0\t" + h)); }
    insertAsNthChild(n, h = "newHeadline") { return Position._from(leo("insert_child", this._path, this.gnx, n + "\t" + h)); }
    insertAfter(h = "newHeadline") { return Position._from(leo("insert_after", this._path, this.gnx, String(h))); }
    insertBefore(h = "newHeadline") { return Position._from(leo("insert_before", this._path, this.gnx, String(h))); }
    clone() { return Position._from(leo("clone", this._path, this.gnx)); }
    doDelete() { leo("delete", this._path, this.gnx); }
    deleteAllChildren() { for (const ch of this.children().reverse()) ch.doDelete(); }
    moveOutlineUp() { this._path = leo("move", this._path, this.gnx, "up"); return this; }
    moveOutlineDown() { this._path = leo("move", this._path, this.gnx, "down"); return this; }
    moveOutlineLeft() { this._path = leo("move", this._path, this.gnx, "left"); return this; }
    moveOutlineRight() { this._path = leo("move", this._path, this.gnx, "right"); return this; }
    toString() { return "<pos " + this.h + ">"; }
  }

  const all = () => JSON.parse(leo("all")).map(([path, gnx]) => new Position(path, gnx));
  const unique = () => { const seen = new Set(); return all().filter((p) => !seen.has(p.gnx) && seen.add(p.gnx)); };

  const c = {
    get p() { return Position._from(leo("sel")); },
    rootPosition() { const roots = JSON.parse(leo("roots")); return roots.length ? new Position("0", roots[0]) : null; },
    lastTopLevel() { const roots = JSON.parse(leo("roots")); return roots.length ? new Position(String(roots.length - 1), roots[roots.length - 1]) : null; },
    all_positions: all,
    all_unique_positions: unique,
    all_nodes: unique,
    all_unique_nodes: unique,
    selectPosition(p) { if (p) leo("select", p._path, p.gnx); },
    fileName() { return leo("file_name"); },
    shortFileName() { return g.os_path_basename(leo("file_name")); },
    isChanged() { return on(leo("changed")); },
    setChanged(yes = true) { leo("set_changed", yes ? "1" : ""); },
    save() { return leo("save"); },
    redraw() {},
    doCommandByName(name) { return leo("command", String(name)); },
    executeMinibufferCommand(name) { return leo("command", String(name)); },
    // Settings, as Leo scripts read them: the outline's @settings first, then the user's.
    config: {
      get(name, fallback = null) { const v = JSON.parse(leo("setting", String(name))); return v === null ? fallback : v; },
      getString(name) { return c.config.get(name); },
      getColor(name) { return c.config.get(name); },
      getBool(name, fallback = null) {
        const v = c.config.get(name);
        if (v === null) return fallback;
        const t = String(v).trim().toLowerCase();
        return ["true", "1", "yes", "on"].includes(t) ? true : ["false", "0", "no", "off"].includes(t) ? false : fallback;
      },
      getInt(name) { const v = c.config.get(name); const n = v === null ? NaN : parseInt(String(v), 10); return Number.isNaN(n) ? null : n; },
      getFloat(name) { const v = c.config.get(name); const n = v === null ? NaN : parseFloat(String(v)); return Number.isNaN(n) ? null : n; },
    },
  };

  const g = {
    es: out("log"),
    es_print: out("log"),
    pr: out("log"),
    trace: out("info"),
    note: out("info"),
    blue: out("info"),
    warning: out("error"),
    error: out("error"),
    red: out("error"),
    readFile(path) { return leo("read_file", String(path)); },
    readFileIntoUnicodeString(path) { try { return leo("read_file", String(path)); } catch (e) { return null; } },
    writeFile(path, text) { leo("write_file", String(path), String(text)); return true; },
    writeOutput(text) { return on(leo("write_output", String(text))); },
    os_path_exists(path) { return on(leo("exists", String(path))); },
    os_path_isdir(path) { return on(leo("is_dir", String(path))); },
    os_path_abspath(path) { return leo("abs_path", String(path)); },
    os_path_finalize(path) { return leo("abs_path", String(path)); },
    // Paths with "/" or, as Windows writes them, with "\\" and a drive letter.
    os_path_basename(path) { return String(path).replace(/[\/\\]+$/, "").split(/[\/\\]/).pop(); },
    os_path_dirname(path) {
      const s = String(path);
      const i = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\"));
      return i < 0 ? "" : i === 0 || (i === 2 && s[1] === ":") ? s.slice(0, i + 1) : s.slice(0, i);
    },
    os_path_join(...parts) {
      let joined = "";
      for (const part of parts.map(String)) {
        if (!part) continue;
        const absolute = /^([\/\\]|[A-Za-z]:[\/\\])/.test(part);
        joined = absolute || !joined ? part : joined.replace(/[\/\\]+$/, "") + (joined.includes("\\") && !joined.includes("/") ? "\\" : "/") + part;
      }
      return joined;
    },
    shortFileName(path) { return g.os_path_basename(path); },
    listDir(path = ".") { return JSON.parse(leo("list_dir", String(path))); },
    shell(command, seconds) { return JSON.parse(leo("shell", String(command), seconds === undefined ? "" : String(seconds))); },
    execute_shell_commands(commands) {
      for (const command of Array.isArray(commands) ? commands : [commands]) {
        const done = g.shell(command);
        if (done.stdout) g.es(done.stdout.replace(/\n$/, ""));
        if (done.stderr) g.error(done.stderr.replace(/\n$/, ""));
      }
    },
    splitLines(text) { return text ? String(text).match(/[^\n]*\n|[^\n]+/g) || [] : []; },
    joinLines(lines) { return lines.join(""); },
    toUnicode(x) { return String(x); },
    isString(x) { return typeof x === "string"; },
    findNodeAnywhere(c2, headline) { return all().find((p) => p.h.trim() === String(headline).trim()) || null; },
    findTopLevelNode(c2, headline) { return (c.rootPosition() ? c.rootPosition().self_and_siblings() : []).find((p) => p.h.trim() === String(headline).trim()) || null; },
    findNodeInTree(c2, p, headline) { return p.subtree().find((q) => q.h.trim() === String(headline).trim()) || null; },
    findNodeInChildren(c2, p, headline) { return p.children().find((q) => q.h.trim() === String(headline).trim()) || null; },
    getScript(c2, p) { return p.script; },
  };

  globalThis.g = g;
  globalThis.hook = JSON.parse(leo("hook"));
  const params = JSON.parse(leo("params"));
  globalThis.args = globalThis.script_args = params.args;
  globalThis.script_output = params.output;
  globalThis.c = c;
  globalThis.console = { log: out("log"), info: out("info"), debug: out("info"), warn: out("error"), error: out("error") };
  globalThis.__leo_run = function () {
    const log = out("log");
    const result = globalThis.__leo_script(g, c, c.p, log, log);
    return result === undefined ? "" : "=" + show(result);
  };
})();
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn ws_with(script: &str) -> Workspace {
        let mut ws = Workspace::new();
        ws.new_outline();
        let doc = ws.active_doc_mut().unwrap();
        doc.outline.set_headline(&[0], "script".into()).unwrap();
        doc.outline.set_body(&[0], script.to_string()).unwrap();
        ws
    }

    fn logs(ws: &Workspace) -> Vec<String> {
        ws.logs.iter().map(|l| format!("{}:{}", l.kind, l.text)).collect()
    }

    #[test]
    fn typescript_types_are_dropped() {
        let js = to_javascript("const n: number = 2;\ninterface A { x: number }\nreturn (n as number) * 3;").unwrap();
        assert!(!js.contains(": number"), "{js}");
        assert!(!js.contains("interface"), "{js}");
        let err = to_javascript("const x = ;\n").unwrap_err();
        assert!(err.starts_with("line 1:"), "{err}");
    }

    #[test]
    fn scripts_run_without_any_outside_program() {
        let mut ws = ws_with(
            "const xs: number[] = [1, 2, 3];\ng.es('sum', xs.reduce((a, b) => a + b, 0));\nprint({ a: 1 });\nreturn p.h;",
        );
        ws.run_script("").unwrap();
        let logs = logs(&ws);
        assert!(logs.contains(&"log:sum 6".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:{\"a\":1}".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:script".to_string()), "{logs:?}");
    }

    #[test]
    fn positions_name_nodes_and_survive_changes_around_them() {
        let mut ws = ws_with(
            "const a = p.insertAfter('AAA');\nconst b = p.insertAfter('BBB');\na.h = 'renamed-A';\na.b = 'body of a';\n\
             const kid = a.insertAsLastChild('kid');\nkid.b = 'k';\n\
             g.es(c.all_positions().map((q) => q.level() + ':' + q.h).join(','));\n\
             g.es('a at', a.pos, 'b at', b.pos, 'parent', kid.parent().h, 'sel', c.p.h);\n\
             b.doDelete();\ng.es('after delete', a.pos, b.exists());",
        );
        ws.run_script("").unwrap();
        let logs = logs(&ws);
        assert!(logs.contains(&"log:0:script,0:BBB,0:renamed-A,1:kid".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:a at 2 b at 1 parent renamed-A sel script".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:after delete 1 false".to_string()), "{logs:?}");
        let o = &ws.active_doc().unwrap().outline;
        assert_eq!(o.root_children.len(), 2);
        assert_eq!(o.node_at(&[1]).unwrap().body, "body of a");
        // One undo takes the whole script back.
        ws.run_command("undo").unwrap();
        let o = &ws.active_doc().unwrap().outline;
        assert_eq!(o.root_children.len(), 1);
    }

    #[test]
    fn scripts_expand_the_requested_clone_only() {
        let mut ws = ws_with(
            "p.insertAsLastChild('abc'); const other = p.clone();\n\
             other.expand(); p.contract(); g.es(p.isExpanded(), other.isExpanded());",
        );
        ws.run_script("").unwrap();
        assert!(logs(&ws).contains(&"log:false true".to_string()));
        assert_eq!(ws.active_doc().unwrap().outline.build_tree_view().1, ["1"]);
    }

    #[test]
    fn insert_after_an_open_parent_makes_a_sibling() {
        let mut ws = ws_with(
            "const kid = p.insertAsLastChild('kid');\nconst after = p.insertAfter('after');\nconst before = kid.insertBefore('before');\n\
             g.es(c.all_positions().map((q) => q.level() + ':' + q.h).join(','));\n\
             g.es(after.back().h, before.next().h, kid.parent().h, p.numberOfChildren());",
        );
        ws.run_script("").unwrap();
        let logs = logs(&ws);
        assert!(logs.contains(&"log:0:script,1:before,1:kid,0:after".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:script kid script 2".to_string()), "{logs:?}");
    }

    #[test]
    fn errors_are_reported_and_endless_work_is_refused() {
        let mut ws = ws_with("const x = ;");
        let err = ws.run_script("").unwrap_err();
        assert!(err.contains("syntax error") && err.contains("line 1"), "{err}");

        let mut ws = ws_with("g.es('before');\nnothing.here();");
        let err = ws.run_script("").unwrap_err();
        assert!(err.contains("nothing"), "{err}");
        assert!(logs(&ws).contains(&"log:before".to_string()));

        let mut ws = ws_with("throw new Error('stop here');");
        let err = ws.run_script("").unwrap_err();
        assert!(err.contains("stop here"), "{err}");

        // Work that would never end is stopped, and says so.
        let mut ws = ws_with("g.es('going');\nwhile (true) {}");
        let err = ws.run_script("").unwrap_err();
        assert!(err.contains("iteration"), "{err}");
        assert!(logs(&ws).contains(&"log:going".to_string()));
        let mut ws = ws_with("function f() { return f(); }\nf();");
        let err = ws.run_script("").unwrap_err();
        assert!(err.contains("recursive"), "{err}");
        // Neither leaves an undo step: nothing changed.
        assert!(!ws.active_doc().unwrap().undo.can_undo());

        // Python is not JavaScript: say so, do not look for a Python.
        let mut ws = ws_with("for x in [1, 2]:\n    g.es(x)\n");
        let err = ws.run_script("").unwrap_err();
        assert!(err.contains("@language python"), "{err}");
    }

    #[test]
    fn scripts_expand_others_and_read_and_write_files() {
        let dir = std::env::temp_dir().join(format!("leonsh-script-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.txt");
        let mut ws = ws_with(&format!(
            "@language typescript\nfunction twice(n: number): number {{ return n * 2; }}\n@others\ng.writeFile({0:?}, String(helper()));\ng.es(g.readFile({0:?}), g.os_path_exists({0:?}));\n",
            file.to_string_lossy()
        ));
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            let kid = o.insert_child(&[0], "helper").unwrap();
            o.set_body(&kid, "function helper(): number {\n    return twice(21);\n}\n".into()).unwrap();
            o.selected = vec![0];
        }
        ws.run_script("").unwrap();
        assert!(logs(&ws).contains(&"log:42 true".to_string()), "{:?}\n{}", logs(&ws), ws.compose_by_gnx(""));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn scripts_read_settings_the_outlines_before_the_users() {
        let mut ws = Workspace::new();
        let mut user = std::collections::BTreeMap::new();
        user.insert("tab_width".to_string(), "2".to_string());
        user.insert("editor_font_size".to_string(), "15".to_string());
        user.insert("restore_session".to_string(), "false".to_string());
        ws.set_user_settings(&user);
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            let at = o.insert_node(&[0], "@settings").unwrap();
            o.insert_child(&at, "@int Tab-Width = -8").unwrap();
            o.selected = vec![0];
        }
        let code = "g.es([c.config.getInt('tab_width'), c.config.getInt('editor-font-size'), c.config.getBool('restore_session'), c.config.getString('nothing'), c.config.get('nothing', 'x')].join(' '))";
        run(&mut ws, code).unwrap();
        assert!(ws.logs.iter().any(|l| l.text == "-8 15 false  x"), "{:?}", ws.logs.iter().map(|l| l.text.clone()).collect::<Vec<_>>());
        // The outline's own tab width shows in the editor; a new outline takes the user's.
        assert_eq!(ws.state_dto().selected_tab_width, -8);
        assert_eq!(ws.state_dto().outline_settings.get("tabwidth").map(String::as_str), Some("-8"));
        ws.new_outline();
        assert_eq!(ws.state_dto().selected_tab_width, 2);
    }


    #[cfg(unix)]
    #[test]
    fn the_shell_gets_no_input_and_is_not_waited_for_for_ever() {
        let mut ws = ws_with(
            "const ok = g.shell('echo out; echo err 1>&2; exit 3');\n\
             g.es(ok.code, ok.stdout.trim(), ok.stderr.trim(), ok.timedOut);\n\
             const read = g.shell('cat');\n\
             g.es('cat', read.code, JSON.stringify(read.stdout));\n\
             const slow = g.shell('echo first; sleep 30', 0.3);\n\
             g.es('slow', slow.code, slow.timedOut, slow.stdout.trim(), slow.stderr.includes('stopped'));\n\
             const inf = g.shell('echo inf', Infinity);\n\
             const huge = g.shell('echo huge', 1e300);\n\
             g.es('extreme', inf.code, inf.stdout.trim(), huge.code, huge.stdout.trim());\n",
        );
        let started = std::time::Instant::now();
        ws.run_script("").unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        let logs = logs(&ws);
        assert!(logs.contains(&"log:3 out err false".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:cat 0 \"\"".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:slow -1 true first true".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:extreme 0 inf 0 huge".to_string()), "{logs:?}");
    }

    #[test]
    fn path_helpers_take_both_kinds_of_separator() {
        let mut ws = ws_with(
            "g.es(g.os_path_basename('/a/b/c.txt'), g.os_path_dirname('/a/b/c.txt'), g.os_path_join('/a', 'b', 'c.txt'), g.os_path_join('a', '/b'));\n\
             g.es(g.os_path_dirname('/c.txt'), JSON.stringify(g.os_path_dirname('c.txt')));\n\
             g.es(g.os_path_basename('C:\\\\proj\\\\app.leo'), g.os_path_dirname('C:\\\\proj\\\\app.leo'), g.os_path_dirname('C:\\\\app.leo'));\n\
             g.es(g.os_path_join('C:\\\\proj', 'src', 'a.ts'), g.os_path_join('C:\\\\proj', 'D:\\\\x'));\n",
        );
        ws.run_script("").unwrap();
        let logs = logs(&ws);
        assert!(logs.contains(&"log:c.txt /a/b /a/b/c.txt /b".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:/ \"\"".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:app.leo C:\\proj C:\\".to_string()), "{logs:?}");
        assert!(logs.contains(&"log:C:\\proj\\src\\a.ts D:\\x".to_string()), "{logs:?}");
    }
}
