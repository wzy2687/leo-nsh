//! Shared wire format. The CLI has no dependency on NSH or the outline engine.
use serde::{Deserialize, Serialize};
use std::{io, path::PathBuf};

pub const MAX_REQUEST: usize = 2 * 1024 * 1024;
pub const MAX_REPLY: usize = 16 * 1024 * 1024;

pub fn live_dir() -> io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("LEONSH_AI_DIR").filter(|p| !p.is_empty()) {
        return Ok(dir.into());
    }
    Ok(std::env::home_dir()
        .ok_or_else(|| io::Error::other("No home directory"))?
        .join("leo-nsh")
        .join("live"))
}

#[derive(Serialize, Deserialize)]
pub struct Live {
    pub pid: u32,
    pub port: u16,
    pub session: String,
    pub token: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    Context,
    Tree {
        pos: Option<String>,
        offset: usize,
        limit: usize,
    },
    Search {
        query: String,
        offset: usize,
        limit: usize,
    },
    Read {
        pos: String,
    },
    Select {
        pos: String,
        revision: String,
    },
    Apply {
        revision: String,
        edits: Vec<Edit>,
    },
    Save {
        revision: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub revision: String,
    pub edits: Vec<Edit>,
}

#[derive(Serialize, Deserialize)]
pub struct Edit {
    pub pos: String,
    pub gnx: String,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    Rename {
        headline: String,
    },
    SetBody {
        body: String,
    },
    Insert {
        headline: String,
        #[serde(default)]
        body: String,
    },
    Clone {},
    Move {
        direction: Direction,
    },
    Delete {},
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}
