"""Build the local desktop app and bundle the matching CLI, Skill and notices."""
import argparse
import gzip
import os
import posixpath
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CLI = ROOT / "ext/leonsh-ai"
SKILL = Path("ai/skill/leonsh/SKILL.md")
SERVER_GUIDE = Path("leo-nsh-sync/README.md")
# Match the inline destinations used by the guides, skipping fenced and inline code.
DOC_LINK = re.compile(r"```.*?```|~~~.*?~~~|`[^`\n]*`|(?<=\]\()([^()\s]+)(?=\))", re.S)


def source_revision():
    # Source archives can be built without Git metadata.
    if (ROOT / ".git").exists():
        try:
            return subprocess.check_output(["git", "rev-parse", "--verify", "HEAD"], cwd=ROOT,
                                           stderr=subprocess.DEVNULL, text=True).strip()
        except (OSError, subprocess.CalledProcessError):
            pass
    return "main"


def update_doc_links(resources: Path):
    """Keep guides and installed resources offline. Link source files to the build revision."""
    revision = source_revision()
    moved = {
        "ext/leonsh-native/scripts/to_md.js": "docs/to_md.js",
        "preview/dist/licenses.txt.gz": "third-party-licenses/browser-preview.txt",
    }

    def destination(match):
        href = match.group(1)
        if not href or href.startswith(("#", "/")) or ":" in href:
            return match.group()
        path, anchor, fragment = href.partition("#")
        source = posixpath.normpath(posixpath.join(directory, path))
        if source.startswith("../"):
            raise ValueError(f"Link outside repository in {doc}: {href}")
        local = moved.get(source, source)
        if (resources / local).exists():
            return posixpath.relpath(local, directory) + anchor + fragment
        if not (ROOT / source).exists():
            raise ValueError(f"Missing documentation target in {doc}: {href}")
        kind = "tree" if (ROOT / source).is_dir() else "blob"
        return f"https://github.com/wzy2687/leo-nsh/{kind}/{revision}/{source}{anchor}{fragment}"

    for doc in (resources / "README.md", resources / SERVER_GUIDE, *(resources / "docs").rglob("*.md")):
        directory = doc.parent.relative_to(resources).as_posix()
        original = doc.read_bytes().decode("utf-8")
        updated = DOC_LINK.sub(destination, original)
        if updated != original:
            doc.write_bytes(updated.encode("utf-8"))


def stage_support(app: Path, cli: Path, platform: str) -> Path:
    mac = platform == "macos"
    resources = app / "Contents/Resources" if mac else app
    helpers = app / "Contents/Helpers" if mac else app / "ai/bin"
    helpers.mkdir(parents=True, exist_ok=True)
    binary = helpers / ("leonsh.exe" if platform == "windows" else "leonsh")
    shutil.copy2(cli, binary)
    for rel in (SKILL, SERVER_GUIDE, Path("ai-read.md"), Path("README.md"), Path("assets/app-icon.png")):
        (resources / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / rel, resources / rel)
    for directory in ("docs", "third-party-licenses"):
        shutil.copytree(ROOT / directory, resources / directory, dirs_exist_ok=True)
    shutil.copy2(ROOT / "ext/leonsh-native/scripts/to_md.js", resources / "docs/to_md.js")
    notices = resources / "third-party-licenses/browser-preview.txt"
    notices.write_bytes(gzip.decompress((ROOT / "preview/dist/licenses.txt.gz").read_bytes()))
    update_doc_links(resources)
    if (resources / SKILL).read_text(encoding="utf-8").count("{{LEONSH_CLI}}") != 1:
        raise ValueError("Invalid CLI placeholder in LeoNSH Skill")
    return binary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nsh", default="nsh", help="NSH executable")
    args = parser.parse_args()
    platform = {"win32": "windows", "darwin": "macos", "linux": "linux"}[sys.platform]
    target = ROOT / "target"
    target.mkdir(exist_ok=True)
    # NSH replaces its output. Never use an existing installation as staging.
    out = Path(tempfile.mkdtemp(prefix="desktop-", dir=target))
    env = os.environ.copy()
    build = ["cargo", "build", "--release", "--locked", "--manifest-path", str(CLI / "Cargo.toml"),
             "--bin", "leonsh", "--target-dir", str(CLI / "target")]
    release = CLI / "target/release"
    if platform == "windows":
        # The portable CLI should work without a separate VC runtime install.
        rust = subprocess.check_output(["rustc", "-vV"], text=True)
        host = next(line.split()[1] for line in rust.splitlines() if line.startswith("host:"))
        build.extend(["--target", host])
        env["RUSTFLAGS"] = env.get("RUSTFLAGS", "") + " -Ctarget-feature=+crt-static"
        release = CLI / "target" / host / "release"
    subprocess.run(build, cwd=ROOT, env=env, check=True)
    subprocess.run([args.nsh, "package", ".", "--target", platform, "--name", "LeoNSH",
                    "--out", str(out)], cwd=ROOT, check=True)
    # Discover the actual folder name (the Linux runner may use a lowercase name).
    apps = [d for d in out.iterdir() if d.is_dir() and
            (d / ("Contents/MacOS" if platform == "macos" else "nsh")).is_dir()]
    if len(apps) != 1:
        raise RuntimeError(f"Unexpected NSH output in {out}")
    app = apps[0]
    cli = stage_support(app, release / ("leonsh.exe" if platform == "windows" else "leonsh"), platform)
    if platform == "macos":
        # Sign nested code first. Distribution identities and notarization are separate.
        for item in (cli, app):
            subprocess.run(["codesign", "--force", "--sign", "-", str(item)], check=True)
    resources = app / "Contents/Resources" if platform == "macos" else app
    guide = subprocess.check_output([str(cli), "guide"], encoding="utf-8")
    if guide != (resources / "docs/ai-leo.md").read_text(encoding="utf-8"):
        raise ValueError("The bundled CLI and the Leo file guide are out of sync")
    if platform != "macos":
        # Replace the archive NSH made before the extra files were added.
        fmt = "zip" if platform == "windows" else "gztar"
        archive = shutil.make_archive(str(out / app.name), fmt, root_dir=out, base_dir=app.name)
        print(archive)
    print(app)


if __name__ == "__main__":
    main()
