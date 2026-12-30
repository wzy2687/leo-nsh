"""Measure real sync traffic and interrupt both transfer directions on loopback."""
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import random
import sqlite3
import sys
import tempfile
import threading

from sync_e2e import document, invoke, start, stop


def frames(packet):
    result = []
    while packet:
        digest = packet[:64].decode()
        size = int.from_bytes(packet[65:69], "big")
        assert 0 < size <= 256 * 1024 and packet[64] in (0, 1) and 69 + size <= len(packet)
        result.append((digest, packet[64]))
        packet = packet[69 + size:]
    return result


class Relay(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        state = self.server
        upstream = HTTPConnection(state.addr, timeout=20)
        try:
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            headers = {"Authorization": self.headers["Authorization"]}
            if "Content-Type" in self.headers:
                headers["Content-Type"] = self.headers["Content-Type"]
            upstream.request(self.command, self.path, body, headers)
            response = upstream.getresponse()
            data = response.read()
            state.request_bytes += len(body)
            state.response_bytes += len(data)
            if state.legacy and self.path == "/v1/manifest":
                m = json.loads(data)
                del m["chunk_protocol"]
                data = json.dumps(m).encode()
            if self.path.endswith("/upload") and response.status == 204:
                state.sent += frames(body)
                state.sent_bytes += len(body)
                if state.fault == "lost_ack":
                    # The packet reached durable storage, but the client never got a reply.
                    state.fault = None
                    self.close_connection = True
                    return
            if self.path in ("/v1/batch", "/v1/commit"):
                state.commits.append(json.loads(body))
            if self.path.endswith("/fetch") and response.status == 200:
                parts = frames(data)
                if state.fault == "disconnect" and state.received:
                    state.fault = None
                    self.send_response(200)
                    self.send_header("Content-Length", str(len(data)))
                    self.end_headers()
                    self.wfile.write(data[:len(data) // 2])
                    self.close_connection = True
                    return
                if state.fault == "corrupt":
                    state.fault = None
                    data = data[:-1] + bytes([data[-1] ^ 1])
                state.received += parts
                state.received_bytes += len(data)
            self.send_response(response.status)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        finally:
            upstream.close()

    do_POST = do_GET


def reset(proxy):
    proxy.sent = []
    proxy.received = []
    proxy.sent_bytes = proxy.received_bytes = 0
    proxy.request_bytes = proxy.response_bytes = 0
    proxy.commits = []
    proxy.fault = None
    proxy.legacy = False


def check(server, client, folder):
    db = folder / "db"
    ws = invoke(server, "init", db, "chunks")["workspace_id"]
    tokens = [invoke(server, "register", db, ws, d)["token"] for d in ("A", "B")]
    roots = [folder / "a", folder / "b"]
    states = [folder / "client-a", folder / "client-b"]
    for directory in roots + states:
        directory.mkdir()

    def sync(i, code=0):
        return invoke(client, "sync", states[i], token=tokens[i], exit_code=code)

    with HTTPServer(("127.0.0.1", 0), Relay) as proxy:
        proc, proxy.addr = start(server, db, "127.0.0.1:0")
        reset(proxy)
        worker = threading.Thread(target=proxy.serve_forever, daemon=True)
        worker.start()
        try:
            url = f"http://127.0.0.1:{proxy.server_port}"
            for i in range(2):
                invoke(client, "enable-all", states[i], roots[i], url, ws, token=tokens[i])
            first, second = (r / "book.leo" for r in roots)
            text = "".join(f"chapter {i:07d} | the same paragraph with different numbers\n"
                           for i in range(73000))
            original = document(text=text)
            first.write_bytes(original)
            proxy.fault = "lost_ack"
            assert "book.leo" in sync(0, 1)["pending"]
            assert proxy.sent and not proxy.commits and not sync(1)["pending"] and not second.exists()
            stop(proc)
            proc, _ = start(server, db, proxy.addr)
            assert not sync(0)["pending"]
            ids = [key for key, _ in proxy.sent]
            assert len(ids) > 8 and len(set(ids)) == len(ids)
            assert any(zstd for _, zstd in proxy.sent)
            assert proxy.sent_bytes < len(original) // 2
            commit, = proxy.commits
            assert commit["content"] is None and {b["digest"] for b in commit["chunks"]} == set(ids)
            print(f"Upload resumed after lost ACK and server restart. {len(original)} bytes -> "
                  f"{proxy.sent_bytes} packet bytes, {len(ids)} distinct chunks.")

            proxy.fault = "disconnect"
            assert sync(1, 1)["problems"] and proxy.received and not second.exists()
            stop(proc)
            proc, _ = start(server, db, proxy.addr)
            assert not sync(1)["pending"] and first.read_bytes() == second.read_bytes()
            assert sorted(ids) == sorted(key for key, _ in proxy.received)
            print("Download resumed after a truncated packet and restart, no completed packet repeated.")

            # Simulate old databases containing full snapshots and no block index.
            stop(proc)
            for path in [db / "sync.db", *(s / "client.db" for s in states)]:
                conn = sqlite3.connect(path)
                try:
                    conn.executescript("DROP TABLE sync_chunks; DROP TABLE sync_layouts; "
                                       "DROP TABLE IF EXISTS sync_chunk_refs;")
                finally:
                    conn.close()
            proc, _ = start(server, db, proxy.addr)
            reset(proxy)
            edited = document(text="new first line\n" + text)
            first.write_bytes(edited)
            sync(0)
            upload = proxy.request_bytes
            before_download = proxy.response_bytes
            sync(1)
            download = proxy.response_bytes - before_download
            assert 0 < upload < len(edited) // 10 and 0 < download < len(edited) // 10
            assert first.read_bytes() == second.read_bytes() == edited
            assert 0 < len(proxy.sent) <= 4 and proxy.sent == proxy.received
            assert 0 < proxy.sent_bytes < len(original) // 10
            assert set(ids).isdisjoint(key for key, _ in proxy.sent)
            print(f"First insertion after upgrading old snapshots. Changed chunks: {len(proxy.sent)}. "
                  f"Packet bytes: {proxy.sent_bytes} up, {proxy.received_bytes} down. "
                  f"Including JSON: {upload} bytes A to server, {download} bytes server to B.")
            reset(proxy)
            sync(0)
            sync(1)
            assert not proxy.sent and not proxy.received and not proxy.commits

            # Keep a valid local copy until the entire new revision is verified.
            first.write_bytes(document(text="third version"))
            sync(0)
            proxy.fault = "corrupt"
            assert sync(1, 1)["problems"] and second.read_bytes() == edited
            assert not sync(1)["problems"] and second.read_bytes() == first.read_bytes()
            print("Corrupt payload rejected, old file preserved, clean retry succeeded.")

            reset(proxy)
            book = document("external").replace(b"<vh>external</vh>", b"<vh>@edit note.txt</vh>")
            (roots[0] / "group.leo").write_bytes(book)
            (roots[0] / "note.txt").write_text(text, encoding="utf8")
            sync(0)
            sync(1)
            reset(proxy)
            (roots[0] / "group.leo").write_bytes(book.replace(b"original", b"modified"))
            sync(0)
            sync(1)
            batch, = proxy.commits
            assert len(batch) == 2 and len(proxy.sent) == len(proxy.received) == 1
            assert (roots[0] / "note.txt").read_bytes() == (roots[1] / "note.txt").read_bytes()
            assert (roots[0] / "group.leo").read_bytes() == (roots[1] / "group.leo").read_bytes()
            print("Atomic group committed without resending the unchanged 4 MiB source.")

            reset(proxy)
            binary = random.Random(21).randbytes(900_000)
            (roots[0] / "zip.bin").write_bytes(binary)
            sync(0)
            sync(1)
            assert proxy.sent and not any(flag for _, flag in proxy.sent)
            assert (roots[1] / "zip.bin").read_bytes() == binary
            reset(proxy)
            (roots[0] / "copy.bin").write_bytes(binary)
            sync(0)
            sync(1)
            assert not proxy.sent and not proxy.received and (roots[1] / "copy.bin").read_bytes() == binary
            print("Incompressible payload sent raw and reused across paths without retransmitting.")

            reset(proxy)
            proxy.legacy = True
            first.write_bytes(document(text="legacy"))
            sync(0)
            sync(1)
            commit, = proxy.commits
            assert commit["content"] and "chunks" not in commit and not proxy.sent and not proxy.received
            assert first.read_bytes() == second.read_bytes()
            print("Legacy manifest negotiated a compatible full-file transfer.")
        finally:
            proxy.shutdown()
            worker.join()
            stop(proc)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="leo-chunk-test-") as tmp:
        check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), Path(tmp))
