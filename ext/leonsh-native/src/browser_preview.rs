//! One read-only local preview per workspace. Only persistent node maps cross
//! the thread boundary. Markdown rendering and slow readers never block edits.
use crate::model::{NodeMap, PosPath};
use crate::sentinels::{expanded_body, is_section_definition};
use crate::workspace::{OpenDoc, Workspace};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

#[cfg(test)]
mod tests;

pub struct BrowserPreview {
    pub url: String,
    file: u32,
    root: String,
    position: PosPath,
    updates: watch::Sender<NodeMap>,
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
        let (updates, mut input) = watch::channel(doc.outline.nodes.clone());
        let gnx = root.clone();
        std::thread::Builder::new()
            .name("markdown-preview".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let mut renderer = Renderer::default();
                    let nodes = input.borrow_and_update().clone();
                    let (pages, current) = watch::channel(renderer.render(&nodes, &gnx));
                    drop(nodes);
                    tokio::spawn(serve(listener, host, path, current));
                    // Dropping the sender ends the runtime, listener and all event streams.
                    while input.changed().await.is_ok() {
                        sleep(Duration::from_millis(80)).await;
                        if input.has_changed().is_err() {
                            break;
                        }
                        let nodes = input.borrow_and_update().clone();
                        let page = renderer.render(&nodes, &gnx);
                        if *pages.borrow() != page {
                            pages.send_replace(page);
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
        if !self.updates.borrow().ptr_eq(&outline.nodes) {
            self.updates.send_replace(outline.nodes.clone());
        }
        !self.updates.is_closed()
    }
}

#[derive(Serialize, PartialEq)]
struct Section {
    id: usize,
    depth: usize,
    title: String,
    html: String,
}

type Page = Arc<Vec<Arc<Section>>>;

#[derive(Default)]
struct Renderer {
    next_id: usize,
    // Clones share text but need a separate DOM element per occurrence.
    cache: HashMap<(String, usize), (String, Arc<Section>)>,
}

impl Renderer {
    fn render(&mut self, nodes: &NodeMap, root: &str) -> Page {
        let mut order = Vec::new();
        let mut occurrences = HashMap::new();
        let mut stack = vec![(root, 0)];
        let mut ancestors = Vec::new();
        let mut previous = std::mem::take(&mut self.cache);
        while let Some((gnx, depth)) = stack.pop() {
            ancestors.truncate(depth);
            if ancestors.contains(&gnx) {
                continue;
            }
            ancestors.push(gnx);
            let Some(node) = nodes.get(gnx) else { continue };
            let headline = node.headline.trim();
            if depth > 0 && (node.is_ignored() || is_section_definition(headline)) {
                continue;
            }
            for child in node.children.iter().rev() {
                stack.push((child.as_str(), depth + 1));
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
                Some((body, section)) if body == text && section.title == title && section.depth == depth => {
                    section
                }
                old => {
                    let id = old.map_or_else(
                        || {
                            self.next_id += 1;
                            self.next_id
                        },
                        |(_, s)| s.id,
                    );
                    // GFM escapes raw HTML and rejects dangerous URL protocols by default.
                    let html = markdown::to_html_with_options(&text, &markdown::Options::gfm())
                        .expect("GFM without MDX is infallible");
                    Arc::new(Section {
                        id,
                        depth,
                        title: title.to_owned(),
                        html,
                    })
                }
            };
            order.push(section.clone());
            self.cache.insert(key, (text, section));
        }
        Arc::new(order)
    }
}

fn updates(previous: &[Arc<Section>], page: &[Arc<Section>]) -> String {
    if previous.iter().map(|s| s.id).eq(page.iter().map(|s| s.id)) {
        // Most edits touch only one body. No need to transmit or reconcile the tree.
        let changed: Vec<_> = previous
            .iter()
            .zip(page)
            .filter(|(a, b)| !Arc::ptr_eq(a, b))
            .map(|(_, section)| section.as_ref())
            .collect();
        return format!("data: {}\n\n", serde_json::json!({ "changed": changed }));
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
        serde_json::json!({ "order": order, "changed": changed })
    )
}

async fn serve(listener: TcpListener, host: String, path: String, page: watch::Receiver<Page>) {
    let slots = Arc::new(tokio::sync::Semaphore::new(16));
    while let Ok((socket, _)) = listener.accept().await {
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let (host, path, current) = (host.clone(), path.clone(), page.clone());
        tokio::spawn(async move {
            let _slot = slot;
            let _ = respond(socket, &host, &path, current).await;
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

async fn respond(
    mut socket: TcpStream,
    host: &str,
    path: &str,
    mut current: watch::Receiver<Page>,
) -> io::Result<()> {
    let req = timeout(Duration::from_secs(3), request(&mut socket, host)).await?;
    let (mime, body) = match req.as_deref().and_then(|p| p.strip_prefix(path)) {
        Some("") => ("text/html", include_str!("browser_preview.html")),
        Some("preview.js") => ("text/javascript", include_str!("browser_preview.js")),
        Some("events") => ("text/event-stream", ""),
        _ => return write(&mut socket, "HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n").await,
    };
    let headers = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}; charset=utf-8\r\n\
        Connection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
        X-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\n\
        Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; \
        connect-src 'self'; img-src data:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'\r\n\r\n"
    );
    write(&mut socket, &headers).await?;
    if !body.is_empty() {
        return write(&mut socket, body).await;
    }

    // Every connection starts with a complete snapshot, even after a reconnect.
    let mut previous = Page::default();
    loop {
        let next = current.borrow_and_update().clone();
        write(&mut socket, &updates(&previous, &next)).await?;
        previous = next;
        loop {
            match timeout(Duration::from_secs(10), current.changed()).await {
                Ok(Ok(())) => break,
                Ok(Err(_)) => return Ok(()),
                Err(_) => write(&mut socket, ": live\n\n").await?,
            }
        }
    }
}
