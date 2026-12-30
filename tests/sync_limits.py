"""Exercise sync limit negotiation, enforcement and upgrades on a disposable server."""
import base64
import hashlib
from http.client import HTTPConnection
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import uuid

from sync_e2e import document, invoke, start, stop

MIB = 1024 * 1024


def commit(name, data):
    return dict(file_id=str(uuid.uuid4()), path=name, request_id=str(uuid.uuid4()), expected=0,
                content=base64.b64encode(data).decode(), digest=hashlib.sha256(data).hexdigest(), delete=False)


def check(server, client, tmp):
    data = tmp / "server"
    ws = invoke(server, "init", data, "small")["workspace_id"]
    token = invoke(server, "register", data, ws, "desktop")["token"]
    other = invoke(server, "register", data, ws, "laptop")["token"]
    config = data / "limits.json"
    for invalid in ('{}x', '[]', '{"max_file_mib":0}', '{"max_file_mb":1}',
                    '{"max_file_mib":513}', '{"max_file_mib":3,"max_group_mib":2}', '{"max_group_mib":1025}'):
        config.write_text(invalid)
        res = subprocess.run([server, "serve", data, "127.0.0.1:0"], capture_output=True, timeout=10)
        assert res.returncode and b"limits.json" in res.stderr
    root, state = tmp / "files", tmp / "state"
    root.mkdir()
    state.mkdir()
    limits = dict(max_file_mib=1, max_group_mib=2)
    config.write_text(json.dumps(limits), encoding="utf-8-sig")
    proc, addr = start(server, data, "127.0.0.1:0")
    url = f"http://{addr}"

    def api(method, path, status=200, content=None, device=token):
        conn = HTTPConnection(addr, timeout=15)
        try:
            payload = json.dumps(content).encode() if content is not None else None
            conn.request(method, "/v1/" + path, payload, {
                "Authorization": "Bearer " + device, "Content-Type": "application/json",
            })
            res = conn.getresponse()
            assert res.status == status, (path, res.status, status)
            return json.loads(res.read()) if status != 413 else None
        finally:
            conn.close()

    def sync(code=0):
        return invoke(client, "sync", state, token=token, exit_code=code)

    try:
        assert api("GET", "identity")["limits"] == limits
        assert api("GET", "manifest")["limits"] == limits
        # Reject an unauthenticated request before extracting its malformed commit.
        api("POST", "commit", 401, {}, device="invalid")
        api("POST", "batch", 401, {}, device="invalid")
        # A single extra byte fits the JSON envelope but not the decoded size limit.
        one = b"x" * MIB
        api("POST", "commit", 400, commit("large.bin", one + b"x"))
        api("POST", "commit", 413, commit("large.bin", one + b"x" * 8192))
        api("POST", "batch", 400, [commit("large.bin", one + b"x")])
        api("POST", "batch", 400, [commit("x.bin", one), commit("y.bin", one), commit("z.bin", b"x")])
        assert not api("GET", "manifest")["files"]
        print("Invalid configuration and oversized uploads rejected without partial writes.")

        book = (b'<leo_file><vnodes><v t="a"><vh>@edit a.txt</vh></v>'
                b'<v t="b"><vh>@edit b.txt</vh></v></vnodes><tnodes/></leo_file>')
        (root / "book.leo").write_bytes(book)
        (root / "a.txt").write_bytes(one)
        (root / "b.txt").write_bytes(one[len(book) - 1:])
        (root / "large.bin").write_bytes(one + b"x")
        (root / "small.bin").write_bytes(b"ok")
        preview = invoke(client, "preview-all", root, url, ws, token=token)
        assert "2 MiB" in preview["book.leo"] and "1 MiB" in preview["large.bin"]
        assert invoke(client, "enable-all", state, root, url, ws, token=token)["limits"] == limits
        problems = sync(1)["problems"]
        assert "2 MiB" in problems["book.leo"] and "1 MiB" in problems["large.bin"]
        assert [r["path"] for r in api("GET", "manifest")["files"]] == ["small.bin"]
        (root / "b.txt").write_bytes(one[len(book):])
        assert set(sync(1)["problems"]) == {"large.bin"}
        files = api("GET", "manifest")["files"]
        assert sum(v["size"] for v in files if v.get("batch")) == 2 * MIB
        print("Exact file and group limits accepted, unrelated files kept syncing.")

        stop(proc)
        config.write_text('{"max_file_mib":2}')
        proc, _ = start(server, data, addr)
        (root / "standalone.leo").write_bytes(document(text="x" * MIB))
        status = sync()
        assert status["limits"] == dict(max_file_mib=2, max_group_mib=512)
        assert not status["pending"]
        assert invoke(client, "status", state)["limits"] == status["limits"]
        stop(proc)
        config.write_text(json.dumps(limits))
        proc, _ = start(server, data, addr)
        assert "1 MiB" in sync(1)["problems"]["large.bin"]
        assert (root / "large.bin").read_bytes() == one + b"x"
        assert next(v["size"] for v in api("GET", "manifest")["files"] if v["path"] == "large.bin") == MIB + 1
        print("Existing binding picked up both limit changes, preserving oversized data.")

        stop(proc)
        config.write_text('{"max_file_mib":1,"max_group_mib":1}')
        proc, _ = start(server, data, addr)
        assert "1 MiB" in sync(1)["problems"]["book.leo"]
        replica, journal = tmp / "replica", tmp / "journal"
        replica.mkdir()
        journal.mkdir()
        invoke(client, "enable-all", journal, replica, url, ws, token=other)
        remote = invoke(client, "sync", journal, token=other, exit_code=1)
        assert set(remote["problems"]) == {"standalone.leo", "large.bin", "book.leo", "a.txt", "b.txt"}
        assert list(replica.iterdir()) == [replica / "small.bin"]
        (root / "standalone.leo").write_bytes(document(text="shorter"))
        (root / "large.bin").write_bytes(b"smaller")
        (root / "a.txt").write_bytes(b"")
        assert not sync()["problems"]
        sizes = {v["path"]: v["size"] for v in api("GET", "manifest")["files"]}
        assert sizes["large.bin"] == len(b"smaller") and sizes["a.txt"] == 0
        assert not invoke(client, "sync", journal, token=other)["problems"]
        for f in root.iterdir():
            assert (replica / f.name).read_bytes() == f.read_bytes()
        print("Shrinking local files resumed sync on both clients under the lower limits.")
    finally:
        stop(proc)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="leo-sync-limits-") as folder:
        check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), Path(folder))
