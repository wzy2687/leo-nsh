"""Optional interoperability test using Leo Editor's own reader (no GUI)."""

from pathlib import Path
import argparse
import json
import subprocess
from tempfile import TemporaryDirectory
import xml.etree.ElementTree as ET

from leo.core import leoTest2

ROOT = Path(__file__).resolve().parents[1]


def check(executable: Path, folder: Path) -> None:
    leoTest2.create_app(gui_name="null")
    from leo.core import leoCommands, leoFileCommands, leoGlobals as g

    def reopen(path: Path):
        c = leoCommands.Commands(fileName="", gui=g.app.gui)
        c.hiddenRootNode = leoFileCommands.FastRead(c, {}).readFileFromClipboard(path.read_bytes())
        assert c.hiddenRootNode and c.checkOutline() == 0
        return c

    def run(*paths, status=0):
        result = subprocess.run([executable, *paths], capture_output=True)
        assert result.returncode == status, result.stderr.decode("utf-8", errors="replace")
        return result.stderr

    base = ROOT / "docs" / "md-ex.leo"
    a, b, out = (folder / name for name in ("A.leo", "B.leo", "merged.leo"))
    shared = "mdex.20261227090000.25"
    left, right = ET.parse(base), ET.parse(base)
    left.find(f".//v[@t='{shared}']/vh").text = "标题 A"
    right.find(f".//t[@tx='{shared}']").text = "正文 B\n"
    left.write(a, encoding="utf-8")
    right.write(b, encoding="utf-8")
    before = [path.read_bytes() for path in (base, a, b)]
    run(base, a, b, out)
    c = reopen(out)
    refs = [p for p in c.all_positions() if p.gnx == shared]
    assert len(refs) == 2 and refs[0].v is refs[1].v
    assert {p.parent().h for p in refs} == {"编辑计划", "发布清单"}
    assert refs[0].h == "标题 A" and refs[0].b == "正文 B\n"
    # Even a successful merge must never replace an existing destination.
    run(base, a, b, a, status=2)
    assert [path.read_bytes() for path in (base, a, b)] == before

    right.find(f".//v[@t='{shared}']/vh").text = "标题 B"
    right.write(b, encoding="utf-8")
    rejected = folder / "conflict.leo"
    report = json.loads(run(base, a, b, rejected, status=1))
    assert report["conflicts"] == [{"kind": "Field", "gnx": shared, "field": "Headline"}]
    assert not rejected.exists()

    for path, title in [(a, "X"), (b, "Y")]:
        path.write_text(
            f'<leo_file><vnodes><v t="id-{title}"><vh>{title}</vh></v></vnodes>'
            f'<tnodes><t tx="id-{title}">{title} body</t></tnodes></leo_file>',
            encoding="utf-8",
        )
    roots = folder / "roots.leo"
    run("--empty-base", b, a, roots)
    c = reopen(roots)
    assert [(p.gnx, p.h, p.b) for p in c.all_positions()] == [
        ("id-X", "X", "X body"), ("id-Y", "Y", "Y body")
    ]
    print("Leo FastRead and checkOutline passed for merged clones and independent roots.")
    print("Conflict report and input protection passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path, help="Path to the compiled leo-merge example")
    args = parser.parse_args()
    with TemporaryDirectory(prefix="leo-merge-") as tmp:
        check(args.executable.resolve(), Path(tmp))
