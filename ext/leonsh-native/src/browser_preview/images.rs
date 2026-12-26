//! Local images are addressed by section and reference number, never by a client-supplied path.
use crate::model::{Outline, VNode};
use markdown::mdast::Node;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Leo's getPathFromNode gives the headline precedence and uses the first @path.
pub(super) fn directory(parent: &Path, node: &VNode) -> PathBuf {
    fn directive(line: &str) -> Option<&str> {
        line.strip_prefix("@path")?
            .strip_prefix(char::is_whitespace)
            .map(|s| s.trim().trim_matches(['"', '\'', '<', '>']))
            .filter(|s| !s.is_empty())
    }
    let path = directive(&node.headline).or_else(|| {
        if matches!(node.at_file_directive(), Some(("@file", _))) {
            return None;
        }
        crate::sentinels::body_lines(node.body.lines())
            .filter(|(_, literal)| !literal)
            .find_map(|(line, _)| directive(line))
    });
    match path {
        Some(raw) => parent.join(crate::atfile::expand_tilde(raw)),
        None => parent.to_owned(),
    }
}

pub(super) fn parent_directory(outline: &Outline, position: &[usize]) -> PathBuf {
    let mut base = outline
        .file_path
        .as_deref()
        .and_then(|p| std::path::absolute(p).ok())
        .and_then(|p| p.parent().map(Path::to_owned))
        .unwrap_or_default();
    for depth in 1..position.len() {
        if let Some(node) = outline.node_at(&position[..depth]) {
            base = directory(&base, node);
        }
    }
    base
}

fn relative(url: &str) -> Option<PathBuf> {
    let encoded = url.split(['?', '#']).next()?;
    let decoded = percent_encoding::percent_decode_str(encoded).decode_utf8().ok()?;
    let name = decoded.replace('\\', "/");
    if name.contains([':', '\0']) || name.starts_with('/') || name.is_empty() {
        return None;
    }
    Some(PathBuf::from(name))
}

// Collect actual images (including reference-style images), not links, code samples or unused definitions.
pub(super) fn references(markdown: &str) -> Vec<String> {
    if !markdown.contains("![") {
        return vec![];
    }
    let Ok(tree) = markdown::to_mdast(markdown, &markdown::ParseOptions::gfm()) else {
        return vec![];
    };
    let mut urls = Vec::new();
    let mut refs = HashSet::new();
    let mut definitions = Vec::new();
    let mut stack = vec![&tree];
    while let Some(node) = stack.pop() {
        match node {
            Node::Image(img) => urls.push(&img.url),
            Node::ImageReference(img) => {
                refs.insert(&img.identifier);
            }
            Node::Definition(def) => definitions.push(def),
            _ => {
                if let Some(children) = node.children() {
                    stack.extend(children.iter().rev());
                }
            }
        }
    }
    for def in definitions {
        if refs.remove(&def.identifier) {
            urls.push(&def.url);
        }
    }
    urls.into_iter()
        .filter(|s| relative(s).is_some())
        .cloned()
        .collect()
}

pub(super) fn read(base: &Path, url: &str) -> Option<(&'static str, Vec<u8>)> {
    const LIMIT: u64 = 24 * 1024 * 1024;
    if !base.is_absolute() {
        return None;
    }
    #[cfg(windows)]
    if !matches!(base.components().next(), Some(std::path::Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return None;
    }
    let base = base.canonicalize().ok()?;
    let file = base.join(relative(url)?).canonicalize().ok()?;
    if !file.starts_with(&base) || !file.is_file() {
        return None;
    }
    let extension = file.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg"
    ) {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&file)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let mime = match extension.as_str() {
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
        "jpg" | "jpeg" if bytes.starts_with(b"\xff\xd8\xff") => "image/jpeg",
        "webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => "image/webp",
        "gif" if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") => "image/gif",
        "bmp" if bytes.starts_with(b"BM") => "image/bmp",
        "svg" if std::str::from_utf8(&bytes).ok()?.contains("<svg") => "image/svg+xml",
        _ => return None,
    };
    Some((mime, bytes))
}
