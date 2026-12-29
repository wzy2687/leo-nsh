"""Integration checks for grouped files, attachments and recovery on a real loopback server."""
import json
import os
from pathlib import Path
import stat
import sys
import tempfile

from sync_e2e import invoke, start, stop


def outline(title):
    return (f'<leo_file><vnodes><v t="root"><vh>{title}</vh>'
            '<v t="auto"><vh>@auto-md z.md</vh></v><v t="edit"><vh>@edit note.txt</vh></v>'
            '</v></vnodes><tnodes><t tx="root">@path ../sources</t></tnodes></leo_file>').encode()


def graph(title, body):
    return json.dumps(dict(leoHeader=dict(fileFormat=2), vnodes=[dict(gnx="x", vh=title)], tnodes=dict(x=body)))


def run(server, client, tmp):
    db = tmp / "db"
    ws = invoke(server, "init", db, "pim")["workspace_id"]
    a, b, offline = [tmp / x for x in ("office", "home", "travelling")]
    keys = {}
    states = {}
    for root in (a, b, offline):
        root.mkdir()
        states[root] = tmp / (root.name + "-state")
        states[root].mkdir()
        keys[root] = invoke(server, "register", db, ws, root.name)["token"]
    os.environ["LEO_SYNC_EXCLUDE"] = "private/, exports.md"
    process, address = start(server, db, "127.0.0.1:0")
    url = "http://" + address

    def cmd(root, action="sync", *args, code=0):
        return invoke(client, action, states[root], *map(str, args), token=keys[root], exit_code=code)

    try:
        book, md, note = "docs/book.leo", "sources/z.md", "sources/note.txt"
        for name in ("docs", "sources", "private"):
            (a / name).mkdir()
        (a / book).write_bytes(outline("Book"))
        (a / md).write_bytes(b"# Start\none\n# End\ntwo\n")
        (a / note).write_bytes(b"plain\n")
        (a / "outline.leojs").write_text(graph("title", "body"))
        (a / "image.png").write_bytes(b"\x89PNG\x00")
        (a / "plain.txt").write_bytes(b"a\nb\nc\n")
        for file in ("private/unlisted.pdf", "exports.md", ".local.txt", "mySettings.leo"):
            (a / file).write_bytes(b"never send")
        listing = invoke(client, "preview-all", a, url, ws, token=keys[a])
        assert set(listing) == {book, md, note, "image.png", "plain.txt", "outline.leojs"}, listing
        assert set(listing.values()) == {"upload"}, listing
        for root in (a, b, offline):
            cmd(root, "enable-all", root, url, ws)
            assert not cmd(root)["pending"]
            for path in listing:
                assert (root / path).read_bytes() == (a / path).read_bytes()
        first = cmd(a, "history", book)["head"]
        (a / md).write_bytes(b"# Start\nA\n# End\ntwo\n")
        (b / md).write_bytes(b"# Start\none\n# End\nB\n")
        (a / "plain.txt").write_bytes(b"A\nb\nc\n")
        (b / "plain.txt").write_bytes(b"a\nb\nC\n")
        (a / "outline.leojs").write_text(graph("new title", "body"))
        (b / "outline.leojs").write_text(graph("title", "new body"))
        (a / "image.png").write_bytes(b"\xffA")
        (b / "image.png").write_bytes(b"\xffB")
        cmd(a)
        cmd(b)
        cmd(b)
        cmd(a)
        for root in (a, b):
            assert (root / md).read_bytes() == b"# Start\nA\n# End\nB\n"
            assert (root / "plain.txt").read_bytes() == b"A\nb\nC\n"
            assert json.loads((root / "outline.leojs").read_text()) == json.loads(graph("new title", "new body"))
            assert (root / "image.png").read_bytes() == b"\xffA"
            copy, = root.glob("image (local *).png")
            assert copy.read_bytes() == b"\xffB"
        print("Sources, JSON outlines, independent line edits and both binary copies converged.")

        (a / book).write_bytes(outline("New title"))
        (a / md).write_bytes(b"# New\nchanged\n")
        (a / note).write_bytes(b"new note\n")
        cmd(a)
        # Last write fails. Earlier replacements must roll back as a unit.
        (b / md).chmod(stat.S_IREAD)
        try:
            assert book in cmd(b, code=1)["problems"]
            assert (b / book).read_bytes() == outline("Book")
            assert (b / note).read_bytes() == b"plain\n"
        finally:
            (b / md).chmod(stat.S_IWRITE | stat.S_IREAD)
        cmd(b)
        assert (b / book).read_bytes() == outline("New title")
        assert (b / note).read_bytes() == b"new note\n"
        assert (b / md).read_bytes() == b"# New\nchanged\n"
        print("Read-only group member rolled back earlier replacements. Restart completed the same operation.")

        history = cmd(b, "history", book, first)
        assert {m["path"] for m in history["members"]} == {book, md, note}
        assert "New title" in history["members"][0]["diff"]
        before = history["head"]
        (b / note).write_bytes(b"unsynced\n")
        assert "save and sync" in cmd(b, "restore", book, first, before, code=2)
        (b / note).write_bytes(b"new note\n")
        cmd(b, "restore", book, first, before)
        assert (b / book).read_bytes() == outline("Book")
        assert (b / note).read_bytes() == b"plain\n"
        assert "recheck" in cmd(a, "restore", book, first, before, code=2)
        after = cmd(b, "history", book)["head"]
        assert after > before
        cmd(b, "restore", book, before, after)
        assert (b / md).read_bytes() == b"# New\nchanged\n"
        cmd(a)
        pic = "image.png"
        old = cmd(a, "history", pic)["head"]
        (a / pic).unlink()
        cmd(a)
        cmd(offline)
        assert not (offline / pic).exists()
        deleted = cmd(a, "history", pic)["head"]
        cmd(a, "restore", pic, old, deleted)
        cmd(offline)
        assert (offline / pic).read_bytes() == b"\xffA"
        (a / "sources/extra.txt").write_bytes(b"added later\n")
        (a / book).write_bytes(outline("Expanded").replace(
            b"</v></vnodes>", b'<v t="extra"><vh>@edit extra.txt</vh></v></v></vnodes>'
        ))
        cmd(a)
        expanded = cmd(a, "history", book, first)
        assert len(expanded["members"]) == 4
        cmd(a, "restore", book, first, expanded["head"])
        assert (a / "sources/extra.txt").read_bytes() == b"added later\n"
        assert (a / book).read_bytes() == outline("Book")
        cmd(b)
        (a / note).write_bytes(b"new note\n")
        cmd(a)
        cmd(b)
        print("History protected unsynced work, rejected stale restore, reversed a restore and recovered a deletion.")

        last = cmd(a, "history", book)["head"]
        (a / note).unlink()
        assert book in cmd(a, code=1)["problems"]
        assert cmd(a, "history", book)["head"] == last
        (a / note).write_bytes(b"new note\n")
        (a / "escape.leo").write_bytes(outline("Outside"))
        (a / "plain.txt").write_bytes(b"office\n")
        (b / "plain.txt").write_bytes(b"home\n")
        assert "escape.leo" in cmd(a, code=1)["problems"]
        assert "overlapping" in cmd(b, code=1)["problems"]["plain.txt"]
        assert (b / "plain.txt").read_bytes() == b"home\n"
        assert not (b / "escape.leo").exists()
        print("Exclusions, unsafe dependencies, missing sources and overlapping edits stayed isolated.")
    finally:
        stop(process)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="leo-group-sync-") as folder:
        run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), Path(folder))
