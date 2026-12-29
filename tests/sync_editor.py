"""Run two real NSH editors against a disposable server, never personal settings."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import uuid
from xml.etree import ElementTree as ET

from sync_e2e import document, invoke, start, stop


def main(server):
    repo = Path(__file__).resolve().parents[1]
    with tempfile.TemporaryDirectory(prefix="leo-editor-sync-") as td:
        folder = Path(td)
        data = folder / "db"
        ws = invoke(server, "init", data, "pim")["workspace_id"]
        devices = []
        for name in ("office", "home"):
            root = folder / name
            root.mkdir()
            (root / "draft.leo").write_bytes(document("chapter", text=""))
            token = invoke(server, "register", data, ws, name)["token"]
            devices.append(dict(root=str(root), token=token))
        ws = invoke(server, "init", data, "book")["workspace_id"]
        for name in ("writer", "reader"):
            root = folder / name
            root.mkdir()
            (root / "draft.leo").write_bytes(
                b'<leo_file><vnodes><v t="a" a="E"><vh>@auto-md book.md</vh>'
                b'<v t="chapter"><vh>Chapter</vh></v></v></vnodes>'
                b'<tnodes><t tx="a">@language markdown\n</t><t tx="chapter">body\n</t></tnodes></leo_file>'
            )
            (root / "book.md").write_bytes(b"# Chapter\nbody\n")
            token = invoke(server, "register", data, ws, name)["token"]
            devices.append(dict(root=str(root), token=token))
        proc, addr = start(server, data, "127.0.0.1:0")
        entry = repo / f"SyncLive-{uuid.uuid4().hex}.test.tsx"
        try:
            args = json.dumps(dict(devices=devices, server=f"http://{addr}"))
            source = (repo / "tests" / "sync_editor.test.tsx.in").read_text(encoding="utf8")
            entry.write_text(source.replace("/*config*/", args), encoding="utf8")
            env = dict(os.environ, LEONSH_SYNC_HOME=str(folder / "clients"))
            subprocess.run([shutil.which("nsh"), "test", entry.name], cwd=repo, env=env, check=True, timeout=480)
            contents = [(folder / d / "draft.leo").read_bytes() for d in ("office", "home")]
            assert contents[0] == contents[1]
            assert "resolved" in ET.fromstring(contents[0]).find("./tnodes/t[@tx='root']").text
            for name in ("writer", "reader"):
                assert b"synced-chapter" in (folder / name / "book.md").read_bytes()
            for name in ("office", "home"):
                (copy,) = (folder / name).glob("draft (local *).leo")
                assert "private-copy" in ET.parse(copy).find("./tnodes/t[@tx='root']").text
                assert b"private-copy" not in contents[0]
            for token in (d["token"].encode() for d in devices):
                assert all(token not in b for b in contents)
        finally:
            entry.unlink(missing_ok=True)
            stop(proc)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path)
    main(parser.parse_args().server.resolve())
