"""Real socket tests. Optional --tailscale-ip binds only the local device on a random port."""
import argparse
from http.client import HTTPConnection
from ipaddress import IPv4Address, IPv4Network
import json
from pathlib import Path
import subprocess
import tempfile

from sync_e2e import document, invoke, stop


def start_configured(server, data, config):
    (data / "limits.json").write_text(json.dumps(config), encoding="utf-8-sig")
    proc = subprocess.Popen([server, "serve", data], stdout=subprocess.PIPE)
    try:
        first = proc.stdout.readline()
        assert first, "configured listener failed to start"
        return proc, json.loads(first)
    except BaseException:
        stop(proc)
        raise


def request(address, route, status, token=None, post=False, headers=None):
    conn = HTTPConnection(address, timeout=10)
    try:
        fields = dict(headers or {})
        if token is not None:
            fields["Authorization"] = "Bearer " + token
        conn.request("POST" if post else "GET", "/v1/" + route, b"not-json" if post else None, fields)
        res = conn.getresponse()
        assert res.status == status, (route, res.status, status)
        return json.loads(res.read())
    finally:
        conn.close()


def check(server, client, folder, local):
    data = folder / "data"
    ws = invoke(server, "init", data, "private")["workspace_id"]
    a, b = [invoke(server, "register", data, ws, name) for name in ("first", "second")]
    if local == "127.0.0.1":
        private = {"listen": "100.64.0.1:0", "allowed_ips": ["100.64.0.2"]}
        invalid = [
            {"listen": "100.64.0.1:0"}, {"allowed_ips": []}, {"listen": None}, {"allowed_ips": None},
            dict(private, allowed_ips=[]), dict(private, allowed_ips=None),
            dict(private, allowed_ips=["*"]), dict(private, allowed_ips=["100.64.0.0/10"]),
            dict(private, allowed_ips=["100.64.0.2", "10.0.0.1"]),
            dict(private, allowed_ips=["100.64.0.2", "127.0.0.1"]),
            dict(private, allowed_ips=["not-a-host"]),
            {"listen": "0.0.0.0:0"}, {"listen": "[::]:0"}, {"listen": "localhost:0"},
            {"listen": "192.168.1.2:0"}, {"listen": "1.1.1.1:0"}, {"listen": "127.0.0.1:65536"},
            {"listen": "127.0.0.1:0", "allowed_ip": ["127.0.0.1"]},
        ]
        for config in invalid:
            (data / "limits.json").write_text(json.dumps(config))
            res = subprocess.run([server, "serve", data], capture_output=True, timeout=8)
            assert res.returncode and b"limits.json" in res.stderr, config
        (data / "limits.json").write_text("{}")
        res = subprocess.run([server, "serve", data, "100.64.0.1:0"], capture_output=True, timeout=8)
        assert res.returncode and b"allowed_ips" in res.stderr
        print("Invalid listeners, missing or invalid allowlists and CLI bypass rejected.")

    listen = local + ":0"
    excluded = "127.0.0.2" if local == "127.0.0.1" else ("100.64.0.2" if local != "100.64.0.2" else "100.64.0.3")
    config = dict(listen=listen, allowed_ips=[excluded], max_file_mib=2, max_group_mib=4)
    proc, info = start_configured(server, data, config)
    try:
        addr = info["listening"]
        forged = {"X-Forwarded-For": excluded, "Forwarded": "for=" + excluded, "X-Real-IP": excluded}
        for path in ["identity", "manifest", "events", "history/" + ws, "revisions/1", "revisions/1/chunks", "groups/1"]:
            result = request(addr, path, 403, a["token"], headers=forged)
            assert result == {"error": "ip_not_allowed"}
        for path in ["commit", "batch", "chunks/missing", "chunks/upload", "chunks/fetch"]:
            request(addr, path, 403, a["token"], post=True, headers=forged)
        request(addr, "identity", 403)
        print("Unlisted socket peer denied on every endpoint, even with a token and spoofed headers.")
    finally:
        stop(proc)

    config["allowed_ips"] = [local]
    proc, info = start_configured(server, data, config)
    try:
        addr = info["listening"]
        assert addr.startswith(local + ":")
        url = "http://" + addr
        request(addr, "identity", 401)
        request(addr, "identity", 401, "0" * 64)
        request(addr, "chunks/upload", 401, post=True)
        for d in (a, b):
            identity = request(addr, "identity", 200, d["token"])
            assert identity["device_id"] == d["device_id"]
            assert identity["limits"] == dict(max_file_mib=2, max_group_mib=4)
            assert "allowed_ips" not in identity and "listen" not in identity

        for i, d in enumerate((a, b)):
            root, state = folder / f"files{i}", folder / f"state{i}"
            root.mkdir()
            state.mkdir()
            if i == 0:
                (root / "draft.leo").write_bytes(document("node"))
            invoke(client, "preview", root, url, ws, token=d["token"])
            invoke(client, "enable", state, root, url, ws, token=d["token"])
            assert not invoke(client, "sync", state, token=d["token"])["problems"]
        assert (folder / "files1" / "draft.leo").read_bytes() == document("node")
        invoke(server, "revoke", data, a["device_id"])
        request(addr, "manifest", 401, a["token"])
        assert len(request(addr, "manifest", 200, b["token"])["files"]) == 1
        print(f"{local}: allowlisted peer still needs a token. Two clients synced and revocation stayed independent.")
    finally:
        stop(proc)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path)
    parser.add_argument("client", type=Path)
    parser.add_argument("--tailscale-ip", type=IPv4Address)
    args = parser.parse_args()
    if args.tailscale_ip and args.tailscale_ip not in IPv4Network("100.64.0.0/10"):
        parser.error("expected a local Tailscale IPv4 address")
    with tempfile.TemporaryDirectory(prefix="leo-sync-access-") as tmp:
        check(args.server.resolve(), args.client.resolve(), Path(tmp), str(args.tailscale_ip or "127.0.0.1"))
