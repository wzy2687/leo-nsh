//! Loopback transport. The network thread only authenticates, frames and
//! queues requests. The NSH window consumes them on its own editor thread.
use crate::workspace::{Workspace, ai::Session};
use leonsh_ai::{Live, MAX_REPLY, MAX_REQUEST, Request, live_dir};
use serde_json::{Value, json};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore, mpsc, oneshot};
use tokio::time::timeout;

// Resolve the guide from the running installation, never from the open
// outline's directory or the process working directory.
fn guide_in_bundle(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let root = if dir.ends_with("Contents/MacOS") {
        dir.parent()?.join("Resources")
    } else {
        dir.to_owned()
    };
    Some(root.join("ai-read.md"))
}

pub fn setup_guide() -> Option<PathBuf> {
    let path = guide_in_bundle(&std::env::current_exe().ok()?)?;
    if path.is_file() {
        return Some(path);
    }
    // The NSH development and test runners live outside the project.
    #[cfg(debug_assertions)]
    {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?;
        let guide = root.join("ai-read.md");
        if guide.is_file() {
            return Some(guide);
        }
    }
    None
}

pub struct Job {
    request: Request,
    reply: oneshot::Sender<Value>,
}

type Inbox = Arc<Mutex<mpsc::Receiver<Job>>>;

pub struct Bridge {
    session: Session,
    pub inbox: Inbox,
    pub pending: Option<Job>,
    live: PathBuf,
    _stop: oneshot::Sender<()>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.live);
        // Dropping _stop also drops all outstanding socket tasks.
    }
}

fn random_hex<const N: usize>() -> io::Result<String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("No system randomness"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn publish(dir: &Path, info: &Live) -> io::Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        builder.mode(0o700);
        options.mode(0o600);
    }
    builder.create(dir)?;
    let path = dir.join(format!("leonsh-{}-{}.json", info.pid, info.session));
    let mut file = options.open(&path)?;
    if let Err(e) = file.write_all(&serde_json::to_vec(info)?) {
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

impl Bridge {
    pub fn start(id: u32) -> io::Result<Self> {
        Self::bind(id, &live_dir()?)
    }

    fn bind(id: u32, dir: &Path) -> io::Result<Self> {
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        socket.set_nonblocking(true)?;
        let info = Arc::new(Live {
            pid: std::process::id(),
            port: socket.local_addr()?.port(),
            session: random_hex::<16>()?,
            token: random_hex::<32>()?,
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            TcpListener::from_std(socket)?
        };
        let (send, recv) = mpsc::channel(8);
        let (stop, done) = oneshot::channel();
        let live = publish(dir, &info)?;
        let bridge = Self {
            session: Session::new(id, info.session.clone()),
            live,
            inbox: Arc::new(Mutex::new(recv)),
            pending: None,
            _stop: stop,
        };
        std::thread::Builder::new()
            .name("leonsh-ai".into())
            .spawn(move || {
                runtime.block_on(async move {
                    tokio::spawn(serve(listener, info, send));
                    let _ = done.await;
                });
            })?;
        Ok(bridge)
    }

    /// True only when the UI should re-read state (never on ordinary reads).
    pub fn process(&mut self, ws: &mut Workspace, busy: bool) -> bool {
        let Some(Job { request, reply }) = self.pending.take() else {
            return false;
        };
        if reply.is_closed() {
            return false;
        }
        let refresh = matches!(
            request,
            Request::Apply { .. } | Request::Select { .. } | Request::Save { .. }
        );
        let result = if busy {
            Err("user_busy".to_owned())
        } else {
            self.session.execute(ws, request)
        };
        let updated = refresh && result.is_ok();
        let _ = reply.send(result.unwrap_or_else(|error| json!({"ok":false,"error":error})));
        updated
    }
}

async fn serve(listener: TcpListener, info: Arc<Live>, queue: mpsc::Sender<Job>) {
    let slots = Arc::new(Semaphore::new(16));
    while let Ok((stream, _)) = listener.accept().await {
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let queue = queue.clone();
        let info = info.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let _ = timeout(Duration::from_secs(10), handle(stream, &info, queue)).await;
        });
    }
}

async fn handle(mut stream: TcpStream, info: &Live, queue: mpsc::Sender<Job>) -> io::Result<()> {
    stream.write_all(info.session.as_bytes()).await?;
    let mut token = [0; 64];
    stream.read_exact(&mut token).await?;
    if token != info.token.as_bytes() {
        return Ok(());
    }
    let len = stream.read_u32().await? as usize;
    if len > MAX_REQUEST {
        return Ok(());
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    let result = match serde_json::from_slice(&bytes) {
        Err(_) => json!({"ok":false,"error":"invalid_request"}),
        Ok(request) => {
            let (reply, response) = oneshot::channel();
            if queue.try_send(Job { request, reply }).is_err() {
                json!({"ok":false,"error":"user_busy"})
            } else {
                response.await.map_err(|_| io::Error::other("disconnected"))?
            }
        }
    };
    let mut data = serde_json::to_vec(&result)?;
    if data.len() > MAX_REPLY {
        data = serde_json::to_vec(&json!({"ok":false,"error":"reply_too_large"}))?;
    }
    stream.write_u32(data.len() as u32).await?;
    stream.write_all(&data).await
}

#[cfg(test)]
mod tests;
