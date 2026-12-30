"""Exercise the compiled server and three separate clients over real loopback HTTP."""

import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import sqlite3
import stat
import subprocess
import tempfile
import threading
import time
from urllib.error import HTTPError
from urllib.request import Request, build_opener, ProxyHandler
import uuid
import xml.etree.ElementTree as ET


def invoke(*command, token=None, exit_code=0):
    env = os.environ.copy()
    if token:
        env["LEO_SYNC_TOKEN"] = token
    result = subprocess.run(command, capture_output=True, timeout=30, env=env)
    assert result.returncode == exit_code, (
        command, result.returncode, result.stdout.decode(), result.stderr.decode()
    )
    return json.loads(result.stdout) if result.stdout else result.stderr.decode()


def document(*children, text="original"):
    nodes = "".join(f'<v t="{g}"><vh>{g}</vh></v>' for g in children)
    return (f'<leo_file><vnodes><v t="root"><vh>项目</vh>{nodes}</v></vnodes>'
            f'<tnodes><t tx="root">{text}</t></tnodes></leo_file>').encode()


def start(server, data, address):
    process = subprocess.Popen([server, "serve", data, address], stdout=subprocess.PIPE)
    try:
        bound = json.loads(process.stdout.readline())["listening"]
        return process, bound
    except BaseException:
        stop(process)
        raise


def stop(process):
    if process.poll() is None:
        process.terminate()
        process.wait(timeout=10)
    if process.stdout:
        process.stdout.close()


def watch_reconnect(server, client, temp):
    """Two offline edits must converge without a manual sync after the restart."""
    data = temp / "restart-db"
    ws = invoke(server, "init", data, "reconnect")["workspace_id"]
    keys = [invoke(server, "register", data, ws, n)["token"] for n in ("a", "b")]
    roots = [temp / f"work-{i}" for i in range(2)]
    states = [temp / f"journal-{i}" for i in range(2)]
    for path in roots + states:
        path.mkdir()
    files = [root / "project.leo" for root in roots]
    files[0].write_bytes(document("first", text="one\ntwo\nthree\n"))
    proc, addr = start(server, data, "127.0.0.1:0")
    watchers = []
    reports = [state / "watch.log" for state in states]
    errors = [state / "watch-errors.log" for state in states]

    def wait_for(condition, message):
        until = time.monotonic() + 20
        while not condition():
            assert all(w.poll() is None for w in watchers)
            assert time.monotonic() < until, message
            time.sleep(0.1)

    try:
        for i in range(2):
            invoke(client, "enable", states[i], roots[i], f"http://{addr}", ws, token=keys[i])
            invoke(client, "sync", states[i], token=keys[i])
            with reports[i].open("wb") as report, errors[i].open("wb") as log:
                watchers.append(subprocess.Popen(
                    [client, "watch", states[i]], env=dict(os.environ, LEO_SYNC_TOKEN=keys[i]),
                    stdout=report, stderr=log,
                ))
        wait_for(lambda: all(p.stat().st_size for p in reports), "watchers did not connect")
        assert files[0].read_bytes() == files[1].read_bytes()
        stop(proc)
        # Both devices make the same middle edit, a different neighbouring
        # edit and an independent append to the same parent.
        ids = [str(uuid.uuid4()) for _ in roots]
        for i, text in enumerate(("A\nshared\nthree\n", "one\nshared\nB\n")):
            files[i].write_bytes(document("first", ids[i], text=text))
        wait_for(lambda: all(p.stat().st_size for p in errors), "watchers did not observe the outage")
        proc, bound = start(server, data, addr)
        assert bound == addr
        wait_for(lambda: files[0].read_bytes() == files[1].read_bytes(), "watchers did not converge")
        doc = ET.parse(files[0])
        assert doc.findtext("./tnodes/t[@tx='root']") == "A\nshared\nB\n"
        children = [v.get("t") for v in doc.findall("./vnodes/v/v")]
        assert children[0] == "first" and sorted(children[1:]) == sorted(ids)
        for watcher in watchers:
            stop(watcher)
        watchers.clear()
        # Replay any interrupted installation and check that neither device
        # duplicates a node or creates another revision on the next pass.
        for i in range(2):
            assert not invoke(client, "sync", states[i], token=keys[i])["pending"]
        versions = invoke(client, "history", states[0], "project.leo", token=keys[0])["versions"]
        assert len(versions) == 3
        print("Both watchers reconnected, merging shared lines and UUID siblings exactly once.")
    finally:
        for watcher in watchers:
            stop(watcher)
        stop(proc)


def lost_reply(server, client, data, address, temp, grouped=False):
    """Simulate losing the first response *after* the server committed it."""
    ws = invoke(server, "init", data, f"lost-reply-{grouped}")["workspace_id"]
    token = invoke(server, "register", data, ws, "laptop")["token"]
    sent = []

    class Forward(BaseHTTPRequestHandler):
        def do_GET(self):
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            headers = {"Authorization": self.headers["Authorization"], "Content-Type": "application/json"}
            upstream = HTTPConnection(address, timeout=5)
            try:
                upstream.request(self.command, self.path, body, headers)
                response = upstream.getresponse()
                content = response.read()
                if self.path == ("/v1/batch" if grouped else "/v1/commit") and response.status == 200:
                    requests, receipts = json.loads(body), json.loads(content)
                    if grouped:
                        assert len(requests) == len(receipts) == 2
                        sent.append(([r["request_id"] for r in requests], [r["revision"] for r in receipts]))
                    else:
                        sent.append((requests["request_id"], receipts["revision"]))
                    if len(sent) == 1:
                        self.send_error(503)
                        return
                self.send_response(response.status)
                self.send_header("Content-Length", str(len(content)))
                self.end_headers()
                self.wfile.write(content)
            finally:
                upstream.close()

        do_POST = do_GET

        def log_message(self, *args):
            pass

    state, root = temp / f"retry-state-{grouped}", temp / f"retry-root-{grouped}"
    state.mkdir()
    root.mkdir()
    file = root / "retry.leo"
    if grouped:
        file.write_bytes(document("external").replace(b"<vh>external</vh>", b"<vh>@edit note.txt</vh>"))
        file = root / "note.txt"
    file.write_bytes(b"version one" if grouped else document(text="version one"))
    with HTTPServer(("127.0.0.1", 0), Forward) as proxy:
        worker = threading.Thread(target=proxy.serve_forever, daemon=True)
        worker.start()
        try:
            base = f"http://127.0.0.1:{proxy.server_port}"
            invoke(client, "enable-all" if grouped else "enable", state, root, base, ws, token=token)
            result = invoke(client, "sync", state, token=token, exit_code=1)
            assert "retry.leo" in result["pending"]
            assert not invoke(client, "sync", state, token=token)["pending"]
            assert len(sent) == 2 and sent[0] == sent[1]
            file.write_bytes(b"version two" if grouped else document(text="version two"))
            invoke(client, "sync", state, token=token)
            assert len(sent) == 3 and sent[2][1] > sent[1][1] and sent[2][0] != sent[1][0]
            assert len(invoke(client, "history", state, "retry.leo", token=token)["versions"]) == 2
            print("Lost reply recovered across a client restart, one revision per file. Grouped =", grouped)
        finally:
            proxy.shutdown()
            worker.join()


def continued_edit(server, client, temp):
    """An edit made before a merged revision is installed must not conflict with that merge."""
    data = temp / "continued-db"
    ws = invoke(server, "init", data, "continued")["workspace_id"]
    keys = [invoke(server, "register", data, ws, n)["token"] for n in ("typing", "other")]
    roots = [temp / f"continued-{i}" for i in range(2)]
    states = [temp / f"continued-state-{i}" for i in range(2)]
    for path in roots + states:
        path.mkdir()
    files = [root / "notes.leo" for root in roots]

    def note(body, other="other"):
        return (f'<leo_file><vnodes><v t="n"><vh>N</vh></v><v t="o"><vh>{other}</vh></v></vnodes>'
                f'<tnodes><t tx="n">{body}</t><t tx="o"></t></tnodes></leo_file>').encode()

    def call(i, code=0):
        return invoke(client, "sync", states[i], token=keys[i], exit_code=code)

    def snapshots(i):
        db = sqlite3.connect(states[i] / "client.db")
        try:
            return db.execute("SELECT count(*) FROM snapshots").fetchone()[0]
        finally:
            db.close()

    files[0].write_bytes(note("one\n"))
    proc, addr = start(server, data, "127.0.0.1:0")
    try:
        for i in range(2):
            invoke(client, "enable", states[i], roots[i], f"http://{addr}", ws, token=keys[i])
            call(i)
        files[1].write_bytes(note("one\n", "renamed"))
        call(1)
        # Keep only the common ancestor and the most recent offline edit.
        # A fresh process on each attempt also exercises crash-safe persistence.
        stop(proc)
        for n in range(5):
            files[0].write_bytes(note("one\ntwo\n" if n == 4 else f"one\ndraft {n}\n"))
            if n % 2:
                invoke(client, "scan", states[0])
            else:
                call(0, code=2)
            assert snapshots(0) == 2, (n, snapshots(0))
        proc, _ = start(server, data, addr)
        # The merge is committed, but a read-only file keeps it from being
        # installed, as an editor with unsaved input does.
        files[0].chmod(stat.S_IREAD)
        assert call(0, code=1)["problems"] == {"notes.leo": "read-only local file"}
        files[0].chmod(stat.S_IREAD | stat.S_IWRITE)
        files[0].write_bytes(note("one\ntwo\nthree\n"))
        assert "edited during sync" in call(0, code=1)["problems"]["notes.leo"]
        status = call(0)
        assert not status["pending"] and not status["problems"], status
        call(1)
        merged = ET.fromstring(files[0].read_bytes())
        assert merged.find("tnodes/t[@tx='n']").text == "one\ntwo\nthree\n"
        assert [v.findtext("vh") for v in merged.find("vnodes")] == ["N", "renamed"]
        assert files[0].read_bytes() == files[1].read_bytes()
        # Later saves replace the cached copies instead of adding to them.
        for n in range(6):
            files[0].write_bytes(note("one\ntwo\nthree\n" + "more\n" * (n + 1), "renamed"))
            call(0)
        assert snapshots(0) == 1, snapshots(0)
        call(1)
        assert snapshots(1) == 1, snapshots(1)
        assert files[0].read_bytes() == files[1].read_bytes()
        print("Offline cache bounds, reconnect, continued edits and snapshot cleanup passed.")
    finally:
        stop(proc)


def check(server, client, temp):
    data = temp / "database"
    workspace = invoke(server, "init", data, "pim")["workspace_id"]
    devices = [invoke(server, "register", data, workspace, f"d{i}") for i in range(3)]
    roots = [temp / name for name in ("Office", "Home/工作区", "mac/documents/pim")]
    states = [temp / f"state-{i}" for i in range(3)]
    for path in roots + states:
        path.mkdir(parents=True)
    name = "笔记/项目.leo"
    files = [root / name for root in roots]
    files[0].parent.mkdir()
    files[0].write_bytes(document())
    tokens = [d["token"] for d in devices]
    proc, addr = start(server, data, "127.0.0.1:0")
    url = f"http://{addr}"
    opener = build_opener(ProxyHandler({}))

    def call(i, action="sync", code=0):
        return invoke(client, action, states[i], token=tokens[i], exit_code=code)

    def api(route, token=tokens[0], payload=None, code=200):
        body = json.dumps(payload).encode() if payload is not None else None
        req = Request(url + "/v1/" + route, data=body, headers={
            "Authorization": "Bearer " + token, "Content-Type": "application/json",
        })
        try:
            with opener.open(req, timeout=10) as response:
                assert response.status == code, (route, response.status, code)
                return json.load(response)
        except HTTPError as err:
            with err:
                assert err.code == code, (route, err.code, err.read())
                return json.load(err)

    try:
        assert "not configured" in call(0, code=2)
        assert not list(states[0].iterdir())
        assert invoke(client, "preview", roots[0], url, workspace, token=tokens[0]) == {name: "upload"}
        assert not api("manifest")["files"]
        for i in range(3):
            invoke(client, "enable", states[i], roots[i], url, workspace, token=tokens[i])
            call(i)
        assert len({f.read_bytes() for f in files}) == 1
        initial = api("manifest")["files"][0]
        history = "history/" + initial["file_id"]
        assert len(api(history)) == 1
        stop(proc)
        for i in range(3):
            files[i].write_bytes(document(f"b{i+1}"))
            call(i, code=2)  # connection refused, the local snapshot must survive
            assert call(i, "status")["pending"] == [name]
        proc, same = start(server, data, addr)
        assert same == addr
        for i in (1, 0, 2, 0, 1, 2):
            assert call(i)["pending"] == []
        assert len(api(history)) == 4
        assert len({f.read_bytes() for f in files}) == 1
        for file in files:
            assert [n.get("t") for n in ET.parse(file).findall("./vnodes/v/v")] == ["b2", "b1", "b3"]
        print("Three offline roots converged in commit order, including server and client restarts.")

        # Race three writers from the same base. The server revision order,
        # not the machine label or a local timestamp, orders sibling inserts.
        race = [root / "race.leo" for root in roots]
        race[0].write_bytes(document())
        for i in range(3):
            call(i)
        for i, path in enumerate(race):
            path.write_bytes(document(f"race-{i}"))
        with ThreadPoolExecutor(max_workers=3) as pool:
            list(pool.map(call, range(3)))
        for i in range(3):
            call(i)
        item = next(x for x in api("manifest")["files"] if x["path"] == "race.leo")
        revisions = list(reversed(api("history/" + item["file_id"])))
        labels = {d["device_id"]: f"race-{i}" for i, d in enumerate(devices)}
        expected = [labels[v["device_id"]] for v in revisions[1:]]
        assert len(set(expected)) == len(expected) == 3
        for path in race:
            assert [n.get("t") for n in ET.parse(path).findall("./vnodes/v/v")] == expected
        print("Three concurrent clients preserved all inserts in server revision order.")

        # Size limits must never look like a deletion or stall other files.
        saved = race[0].read_bytes()
        with race[0].open("wb") as oversized:
            oversized.truncate(128 * 1024 * 1024 + 1)
        (roots[0] / "small.leo").write_bytes(document("small"))
        assert "128 MiB" in call(0, code=1)["problems"]["race.leo"]
        call(1)
        assert (roots[1] / "small.leo").read_bytes() == document("small")
        assert race[1].read_bytes() == saved
        assert race[0].stat().st_size == 128 * 1024 * 1024 + 1
        race[0].write_bytes(saved)
        assert not call(0, "scan")["problems"]
        call(0)
        assert len(api("history/" + item["file_id"])) == 4
        print("Oversized outline stayed local without blocking other files or triggering a deletion.")

        # The foreground watcher should receive a live notification without
        # a manual sync on B, and release its state lock between passes.
        watch = subprocess.Popen([client, "watch", states[1]], stdout=subprocess.PIPE,
                                 env=dict(os.environ, LEO_SYNC_TOKEN=tokens[1]))
        try:
            assert json.loads(watch.stdout.readline())["enabled"]
            (roots[0]/"live.leo").write_bytes(document("live"))
            call(0)
            until = time.monotonic() + 12
            while not (roots[1]/"live.leo").exists() and time.monotonic() < until:
                time.sleep(0.05)
            assert (roots[1]/"live.leo").read_bytes() == document("live")
            time.sleep(0.2)
            call(1, "disable")
            assert watch.wait(timeout=12) == 0
        finally:
            stop(watch)
        call(1, "resume")
        print("Watch received an update and stopped on disable.")

        # Stale CAS, replay of an acknowledged commit after another device
        # advanced the head, and arbitrary bytes the service must not parse.
        blob = b"\0\xffopaque"
        def commit(path, content):
            return dict(file_id=str(uuid.uuid4()), path=path, request_id=str(uuid.uuid4()),
                        expected=0, content=base64.b64encode(content).decode(),
                        digest=hashlib.sha256(content).hexdigest(), delete=False)

        first = commit("binary.bin", blob)
        receipt = api("commit", payload=first)
        follow = commit("binary.bin", b"another")
        follow.update(expected=receipt["revision"], file_id=receipt["file_id"])
        head = api("commit", tokens[1], follow)
        assert api("commit", payload=first) == receipt
        stale = dict(first, request_id=str(uuid.uuid4()))
        assert api("commit", payload=stale, code=409)["current"] == head["revision"]
        assert api("commit", payload=dict(first, path="x"), code=409)["error"] == "request_id_reused"
        assert len(api("history/" + first["file_id"])) == 2
        api("commit", payload=commit("../outside", b"oops"), code=400)
        api("commit", payload=commit("BINARY.bin", blob), code=409)
        api("commit", payload=dict(commit("hash", b"data"), digest="bad"), code=400)
        api("manifest", token="bad", code=401)
        other = invoke(server, "init", data, "other")["workspace_id"]
        outsider = invoke(server, "register", data, other, "another")["token"]
        assert not api("manifest", outsider)["files"]
        api("revisions/" + str(receipt["revision"]), outsider, code=404)
        assert not api(history, outsider)
        invoke(client, "sync", states[0], token=outsider, exit_code=2)
        print("Request replay, revision checks, opaque payloads, path and workspace isolation passed.")

        call(2, "disable")
        files[0].write_bytes(document("b2", "b1", "b3", text="A"))
        files[1].write_bytes(document("b2", "b1", "b3", text="B"))
        original_b = files[1].read_bytes()
        other_file = roots[1] / "independent.leo"
        other_file.write_bytes(document())
        call(0)
        assert "Body" in call(1, code=1)["problems"][name]
        assert files[1].read_bytes() == original_b
        call(0)
        assert (roots[0]/"independent.leo").read_bytes() == other_file.read_bytes()
        assert "disabled" in call(2, code=2)
        assert not (roots[2]/"independent.leo").exists()
        call(2, "resume")
        call(2)
        assert files[2].read_bytes() == files[0].read_bytes()
        files[1].write_bytes(files[0].read_bytes())
        call(1)
        print("Per-file conflict isolation, explicit disable and resume passed.")

        # Joining a nonempty directory is not permission to overwrite a
        # different document of the same name. External data stays local.
        extra = temp / "existing"
        client_state = temp / "new-state"
        (extra/"笔记").mkdir(parents=True)
        client_state.mkdir()
        (extra/name).write_bytes(document(text="unrelated"))
        (extra/"external.leo").write_bytes(document().replace("项目".encode(), b"@file missing.py"))
        (extra/"mySettings.leo").write_bytes(document())
        (extra/"brochure.pdf").write_bytes(b"private")
        join = invoke(server, "register", data, workspace, "fourth")["token"]
        invoke(client, "enable", client_state, extra, url, workspace, token=join)
        issues = invoke(client, "sync", client_state, token=join, exit_code=1)["problems"]
        assert "no common" in issues[name] and "ExternalFiles" in issues["external.leo"]
        assert (extra/name).read_bytes() == document(text="unrelated")
        assert not {"external.leo", "mySettings.leo", "brochure.pdf"} & {
            entry["path"] for entry in api("manifest")["files"]
        }
        print("Unknown base, external dependencies and excluded files stayed local.")

        files[0].unlink()
        files[2].write_bytes(document(text="modified offline"))
        call(0)
        call(1)
        assert not files[1].exists()
        assert "delete" in call(2, code=1)["problems"][name]
        assert files[2].read_bytes() == document(text="modified offline")
        assert api(history)[0]["digest"] is None
        invoke(server, "revoke", data, devices[2]["device_id"])
        api("manifest", tokens[2], code=401)
        call(2, code=2)
        print("Tombstone propagation, delete/edit conflict and device revocation passed.")
        lost_reply(server, client, data, addr, temp)
        lost_reply(server, client, data, addr, temp, grouped=True)
    finally:
        stop(proc)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path)
    parser.add_argument("client", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="leo-sync-test-") as work:
        check(args.server.resolve(), args.client.resolve(), Path(work))
        watch_reconnect(args.server.resolve(), args.client.resolve(), Path(work))
        continued_edit(args.server.resolve(), args.client.resolve(), Path(work))
