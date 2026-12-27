//! One read-only local preview per workspace. Markdown rendering and slow
//! readers never block edits.
use crate::model::{NodeMap, PosPath};
use crate::sentinels::{expanded_body, is_section_definition};
use crate::workspace::{OpenDoc, Workspace};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

mod images;
#[cfg(test)]
mod tests;

pub struct BrowserPreview {
    pub url: String,
    file: u32,
    root: String,
    position: PosPath,
    updates: watch::Sender<Snapshot>,
}

#[derive(Clone)]
struct Snapshot {
    nodes: NodeMap,
    base: PathBuf,
    // Relative to the pinned root, so clones can be followed independently.
    selected: Option<PosPath>,
}

impl BrowserPreview {
    pub fn matches(&self, doc: &OpenDoc) -> bool {
        self.file == doc.id && doc.outline.gnx_at(&doc.outline.selected) == Some(&self.root)
    }

    pub fn start(doc: &OpenDoc) -> io::Result<Self> {
        let position = doc.outline.selected.clone();
        let root = doc
            .outline
            .gnx_at(&position)
            .ok_or_else(|| io::Error::other("Missing node"))?
            .to_owned();
        let mut secret = [0; 16];
        getrandom::fill(&mut secret).map_err(|_| io::Error::other("Cannot allocate a preview URL"))?;
        let token = u128::from_be_bytes(secret);
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let host = listener.local_addr()?.to_string();
        let path = format!("/{token:032x}/");
        let url = format!("http://{host}{path}");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            TcpListener::from_std(listener)?
        };
        let (updates, mut input) = watch::channel(Snapshot {
            nodes: doc.outline.nodes.clone(),
            base: images::parent_directory(&doc.outline, &position),
            selected: Some(Vec::new()),
        });
        let gnx = root.clone();
        let example = doc.is_markdown_example();
        std::thread::Builder::new()
            .name("markdown-preview".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let mut renderer = Renderer::default();
                    let mut snapshot = input.borrow_and_update().clone();
                    let mut page = renderer.render(&snapshot.nodes, &gnx, &snapshot.base);
                    let (pages, current) = watch::channel(renderer.frame(&page, &snapshot));
                    tokio::spawn(serve(listener, host, path, current, example));
                    // Dropping the sender ends the runtime, listener and all event streams.
                    while input.changed().await.is_ok() {
                        sleep(Duration::from_millis(80)).await;
                        if input.has_changed().is_err() {
                            break;
                        }
                        let next = input.borrow_and_update().clone();
                        if !snapshot.nodes.ptr_eq(&next.nodes) || snapshot.base != next.base {
                            page = renderer.render(&next.nodes, &gnx, &next.base);
                        }
                        snapshot = next;
                        let frame = renderer.frame(&page, &snapshot);
                        if *pages.borrow() != frame {
                            pages.send_replace(frame);
                        }
                    }
                });
            })?;
        Ok(Self {
            url,
            file: doc.id,
            root,
            position,
            updates,
        })
    }

    pub fn sync(&mut self, ws: &Workspace) -> bool {
        let Some(doc) = ws.docs.iter().find(|d| d.id == self.file) else {
            return false;
        };
        let outline = &doc.outline;
        if outline.gnx_at(&self.position) != Some(&self.root) {
            let Some(path) = outline.find_position_of_gnx(&self.root) else {
                return false;
            };
            self.position = path;
        }
        let selected = outline
            .selected
            .strip_prefix(self.position.as_slice())
            .filter(|_| ws.active_id == Some(self.file));
        let base = images::parent_directory(outline, &self.position);
        self.updates.send_if_modified(|last| {
            if last.nodes.ptr_eq(&outline.nodes) && last.selected.as_deref() == selected && last.base == base
            {
                return false;
            }
            last.nodes = outline.nodes.clone();
            last.base = base;
            last.selected = selected.map(<[usize]>::to_vec);
            true
        });
        !self.updates.is_closed()
    }
}

#[derive(Serialize, PartialEq)]
struct Section {
    id: usize,
    depth: usize,
    title: String,
    markdown: String,
    images: Vec<String>,
    #[serde(skip)]
    base: PathBuf,
}

type Page = Arc<Vec<Arc<Section>>>;

#[derive(Clone, Default, PartialEq)]
struct Frame {
    page: Page,
    selected: Option<usize>,
}

#[derive(Default)]
struct Renderer {
    next_id: usize,
    positions: HashMap<PosPath, usize>,
    // Clones share text but need a separate DOM element per occurrence.
    cache: HashMap<(String, usize), Arc<Section>>,
}

impl Renderer {
    fn frame(&self, page: &Page, snapshot: &Snapshot) -> Frame {
        let selected = snapshot
            .selected
            .as_ref()
            .and_then(|path| self.positions.get(path))
            .copied();
        Frame {
            page: page.clone(),
            selected,
        }
    }

    fn render(&mut self, nodes: &NodeMap, root: &str, parent: &Path) -> Page {
        let mut order = Vec::new();
        let mut occurrences = HashMap::new();
        self.positions.clear();
        let mut stack = vec![(root, Vec::new())];
        let mut ancestors = Vec::new();
        let mut directories = vec![parent.to_owned()];
        let mut previous = std::mem::take(&mut self.cache);
        while let Some((gnx, path)) = stack.pop() {
            let depth = path.len();
            ancestors.truncate(depth);
            if ancestors.contains(&gnx) {
                continue;
            }
            ancestors.push(gnx);
            let Some(node) = nodes.get(gnx) else { continue };
            directories.truncate(depth + 1);
            let base = images::directory(&directories[depth], node);
            directories.push(base.clone());
            let headline = node.headline.trim();
            if depth > 0 && node.is_ignored() {
                continue;
            }
            if depth > 0 && is_section_definition(headline) {
                // A section has no heading of its own. Follow the enclosing chapter.
                if let Some(&parent) = self.positions.get(&path[..depth - 1]) {
                    self.positions.insert(path, parent);
                }
                continue;
            }
            for (index, child) in node.children.iter().enumerate().rev() {
                let mut child_path = path.clone();
                child_path.push(index);
                stack.push((child.as_str(), child_path));
            }
            let title = if depth == 0 {
                node.at_file_directive().map_or(headline, |(_, path)| path)
            } else if headline == "!Declarations" || crate::importer::is_placeholder(headline) {
                ""
            } else {
                headline
            };
            let count = occurrences.entry(gnx).or_insert(0);
            let key = (gnx.to_owned(), *count);
            *count += 1;
            // Re-expand references even when the parent body hasn't changed.
            let text = expanded_body(nodes, gnx).unwrap_or_else(|error| format!("> {error}"));
            let old = previous.remove(&key);
            let section = match old {
                Some(section)
                    if section.markdown == text
                        && section.title == title
                        && section.depth == depth
                        && section.base == base =>
                {
                    section
                }
                old => {
                    let id = old.map_or_else(
                        || {
                            self.next_id += 1;
                            self.next_id
                        },
                        |s| s.id,
                    );
                    Arc::new(Section {
                        id,
                        depth,
                        title: title.to_owned(),
                        images: images::references(&text),
                        markdown: text,
                        base,
                    })
                }
            };
            self.positions.insert(path, section.id);
            order.push(section.clone());
            self.cache.insert(key, section);
        }
        Arc::new(order)
    }
}

fn updates(previous: &Page, frame: &Frame) -> String {
    let Frame { page, selected } = frame;
    if Arc::ptr_eq(previous, page) {
        return format!(
            "data: {}\n\n",
            serde_json::json!({ "selected": selected, "changed": [] })
        );
    }
    if previous.iter().map(|s| s.id).eq(page.iter().map(|s| s.id)) {
        // Most edits touch only one body. No need to transmit or reconcile the tree.
        let changed: Vec<_> = previous
            .iter()
            .zip(page.iter())
            .filter(|(a, b)| !Arc::ptr_eq(a, b))
            .map(|(_, section)| section.as_ref())
            .collect();
        return format!(
            "data: {}\n\n",
            serde_json::json!({ "selected": selected, "changed": changed })
        );
    }
    let old: HashSet<_> = previous.iter().map(Arc::as_ptr).collect();
    let changed: Vec<_> = page
        .iter()
        .filter(|s| !old.contains(&Arc::as_ptr(s)))
        .map(AsRef::as_ref)
        .collect();
    let order: Vec<_> = page.iter().map(|s| s.id).collect();
    format!(
        "data: {}\n\n",
        serde_json::json!({ "selected": selected, "order": order, "changed": changed })
    )
}

async fn serve(
    listener: TcpListener,
    host: String,
    path: String,
    page: watch::Receiver<Frame>,
    example: bool,
) {
    let slots = Arc::new(tokio::sync::Semaphore::new(16));
    while let Ok((socket, _)) = listener.accept().await {
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let (host, path, current) = (host.clone(), path.clone(), page.clone());
        tokio::spawn(async move {
            let _slot = slot;
            let _ = respond(socket, &host, &path, current, example).await;
        });
    }
}

async fn request(socket: &mut TcpStream, host: &str) -> Option<String> {
    let mut buf = [0; 8192];
    let mut used = 0;
    loop {
        let n = socket.read(&mut buf[used..]).await.ok()?;
        if n == 0 {
            return None;
        }
        used += n;
        let mut headers = [httparse::EMPTY_HEADER; 48];
        let mut req = httparse::Request::new(&mut headers);
        if req.parse(&buf[..used]).ok()?.is_partial() {
            continue;
        }
        let mut hosts = req.headers.iter().filter(|h| h.name.eq_ignore_ascii_case("host"));
        if req.method != Some("GET") || hosts.next()?.value != host.as_bytes() || hosts.next().is_some() {
            return None;
        }
        return Some(req.path?.to_owned());
    }
}

async fn write(socket: &mut TcpStream, text: &str) -> io::Result<()> {
    timeout(Duration::from_secs(5), socket.write_all(text.as_bytes())).await?
}

const NOT_FOUND: &str = "HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n";

async fn respond(
    mut socket: TcpStream,
    host: &str,
    path: &str,
    mut current: watch::Receiver<Frame>,
    example: bool,
) -> io::Result<()> {
    let req = timeout(Duration::from_secs(3), request(&mut socket, host)).await?;
    let route = req.as_deref().and_then(|p| p.strip_prefix(path));
    let image;
    let (mime, body, gzip): (&str, &[u8], bool) = match route {
        Some("") => ("text/html", include_bytes!("browser_preview.html"), false),
        Some("preview.js") => ("text/javascript", include_bytes!("browser_preview.js"), false),
        Some("preview.css") => ("text/css", include_bytes!("browser_preview.css"), false),
        Some("renderer.js") => (
            "text/javascript",
            include_bytes!("../../../preview/dist/renderer.js.gz"),
            true,
        ),
        Some("mermaid.js") => (
            "text/javascript",
            include_bytes!("../../../preview/dist/mermaid.js.gz"),
            true,
        ),
        Some("vega.js") => (
            "text/javascript",
            include_bytes!("../../../preview/dist/vega.js.gz"),
            true,
        ),
        Some("echarts.js") => (
            "text/javascript",
            include_bytes!("../../../preview/dist/echarts.js.gz"),
            true,
        ),
        Some("layout.js") => (
            "text/javascript",
            include_bytes!("../../../preview/dist/layout.js.gz"),
            true,
        ),
        Some("infographic.js") => (
            "text/javascript",
            include_bytes!("../../../preview/dist/infographic.js.gz"),
            true,
        ),
        Some("boards.js") => (
            "text/javascript",
            include_bytes!("../../../preview/dist/boards.js.gz"),
            true,
        ),
        Some("katex.css") => (
            "text/css",
            include_bytes!("../../../preview/dist/katex.css.gz"),
            true,
        ),
        Some("licenses") => (
            "text/plain",
            include_bytes!("../../../preview/dist/licenses.txt.gz"),
            true,
        ),
        Some("events") => ("text/event-stream", b"", false),
        Some(key) if key.starts_with("image/") => {
            // Only indices from the current page can be requested, never arbitrary disk paths.
            let entry = key[6..].split_once('/').and_then(|(id, index)| {
                let id = id.parse::<usize>().ok()?;
                let frame = current.borrow();
                let section = frame.page.iter().find(|s| s.id == id)?;
                Some((
                    section.base.clone(),
                    section.images.get(index.parse::<usize>().ok()?)?.clone(),
                ))
            });
            let Some((base, url)) = entry else {
                return write(&mut socket, NOT_FOUND).await;
            };
            // The built-in outline has no directory on disk. Once saved, use normal @path resolution.
            if example && base == Path::new("../assets") && url == "app-icon.png" {
                ("image/png", include_bytes!("../../../assets/app-icon.png"), false)
            } else {
                let Some((mime, data)) =
                    tokio::task::spawn_blocking(move || images::read(&base, &url)).await?
                else {
                    return write(&mut socket, NOT_FOUND).await;
                };
                image = data;
                (mime, &image, false)
            }
        }
        _ => return write(&mut socket, NOT_FOUND).await,
    };
    let mime = if mime.starts_with("image/") {
        mime.to_owned()
    } else {
        format!("{mime}; charset=utf-8")
    };
    let encoding = if gzip { "Content-Encoding: gzip\r\n" } else { "" };
    // Only the isolated layout worker needs WebAssembly. Chart workers cannot fetch data.
    let policy = if route == Some("layout.js") {
        "default-src 'none'; script-src 'wasm-unsafe-eval'"
    } else if matches!(route, Some("vega.js" | "echarts.js")) {
        "default-src 'none'"
    } else if mime.starts_with("image/") {
        "sandbox; default-src 'none'; style-src 'unsafe-inline'"
    } else {
        "default-src 'none'; script-src 'self'; worker-src 'self'; style-src 'self' 'unsafe-inline'; font-src data:; \
         connect-src 'self'; img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"
    };
    let headers = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\n{encoding}\
        Connection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
        X-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\n\
        Content-Security-Policy: {policy}\r\n\r\n"
    );
    write(&mut socket, &headers).await?;
    if !body.is_empty() {
        return timeout(Duration::from_secs(10), socket.write_all(body)).await?;
    }

    // Every connection starts with a complete snapshot, even after a reconnect.
    let mut previous = Page::default();
    loop {
        let next = current.borrow_and_update().clone();
        write(&mut socket, &updates(&previous, &next)).await?;
        previous = next.page;
        loop {
            match timeout(Duration::from_secs(10), current.changed()).await {
                Ok(Ok(())) => break,
                Ok(Err(_)) => return Ok(()),
                Err(_) => write(&mut socket, ": live\n\n").await?,
            }
        }
    }
}
