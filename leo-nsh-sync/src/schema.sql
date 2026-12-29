BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS workspaces (
    id BLOB PRIMARY KEY NOT NULL,
    name TEXT NOT NULL UNIQUE CHECK(length(trim(name)) > 0)
);
CREATE TABLE IF NOT EXISTS devices (
    id BLOB PRIMARY KEY NOT NULL,
    workspace BLOB NOT NULL REFERENCES workspaces(id),
    name TEXT NOT NULL CHECK(length(trim(name)) > 0),
    token_hash TEXT UNIQUE
);
CREATE TABLE IF NOT EXISTS objects (
    digest TEXT PRIMARY KEY NOT NULL,
    content BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS versions (
    rev INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace BLOB NOT NULL REFERENCES workspaces(id),
    file BLOB NOT NULL,
    path TEXT NOT NULL,
    digest TEXT REFERENCES objects(digest),
    size INTEGER NOT NULL,
    device BLOB NOT NULL REFERENCES devices(id),
    request BLOB NOT NULL,
    expected INTEGER NOT NULL,
    created INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE (workspace, device, request)
);
CREATE INDEX IF NOT EXISTS file_history ON versions(workspace,file,rev);
CREATE INDEX IF NOT EXISTS changes ON versions(workspace,rev);
CREATE TABLE IF NOT EXISTS batches (
    rev INTEGER PRIMARY KEY REFERENCES versions(rev),
    batch INTEGER NOT NULL REFERENCES versions(rev)
);
CREATE INDEX IF NOT EXISTS batch_history ON batches(batch);
CREATE TABLE IF NOT EXISTS heads (
    workspace BLOB NOT NULL REFERENCES workspaces(id),
    file BLOB NOT NULL,
    path_key TEXT NOT NULL,
    rev INTEGER NOT NULL REFERENCES versions(rev),
    PRIMARY KEY (workspace,file),
    UNIQUE (workspace,path_key)
);
COMMIT;
