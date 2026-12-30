"""Exercise the real resource staging step without compiling a desktop release."""
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest.mock import patch
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import package


class PackageDocs(unittest.TestCase):
    def test_source_archive_and_missing_target(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            resources = repo / "bundle"
            guide = resources / "leo-nsh-sync/README.md"
            guide.parent.mkdir(parents=True)
            guide.write_text("[module](../sample.rs#L4)", encoding="utf-8")
            (resources / "README.md").write_text("[bad](missing.md)", encoding="utf-8")
            (repo / "sample.rs").touch()
            with patch.object(package, "ROOT", repo):
                with self.assertRaisesRegex(ValueError, "missing.md"):
                    package.update_doc_links(resources)
                (resources / "README.md").write_text("[guide](leo-nsh-sync/README.md)", encoding="utf-8")
                package.update_doc_links(resources)
            self.assertIn("/blob/main/sample.rs#L4", guide.read_text(encoding="utf-8"))

    def check_links(self, resources):
        for doc in resources.rglob("*.md"):
            text = doc.read_text(encoding="utf-8")
            # Examples such as an inline Markdown image aren't distributed files.
            prose = re.sub(r"~~~.*?~~~|```.*?```|`[^`\n]*`", "", text, flags=re.S)
            for link in re.findall(r"\]\(([^()\s]+)\)", prose):
                url = urlsplit(link)
                with self.subTest(doc=doc.name, link=link):
                    if url.scheme:
                        if url.hostname == "github.com" and url.path.startswith("/wzy2687/leo-nsh/"):
                            _, _, _, kind, ref, path = url.path.split("/", 5)
                            self.assertRegex(ref, r"^(main|[0-9a-f]{40})$")
                            source = ROOT / unquote(path)
                            self.assertTrue(source.exists())
                            self.assertEqual(kind, "tree" if source.is_dir() else "blob")
                        continue
                    target = (doc.parent / unquote(url.path)).resolve() if url.path else doc
                    self.assertIn(resources, target.parents)
                    self.assertTrue(target.exists(), target)
                    if url.fragment:
                        headings = re.findall(r"^#+ (.+)$", target.read_text(encoding="utf-8"), re.M)
                        anchors = {re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings}
                        self.assertIn(unquote(url.fragment), anchors)

    def test_staged_documentation(self):
        original = (ROOT / "README.md").read_bytes()
        for platform in ("windows", "linux", "macos"):
            with self.subTest(platform=platform), tempfile.TemporaryDirectory() as tmp:
                app = Path(tmp).resolve() / "LeoNSH"
                cli = app.parent / "test-cli"
                cli.write_bytes(b"cli fixture")
                package.stage_support(app, cli, platform)
                resources = app / "Contents/Resources" if platform == "macos" else app
                self.assertTrue((resources / "leo-nsh-sync/README.md").is_file())
                self.assertEqual((resources / "docs/to_md.js").read_bytes(),
                                 (ROOT / "ext/leonsh-native/scripts/to_md.js").read_bytes())
                readme = (resources / "README.md").read_text(encoding="utf-8")
                self.assertIn("](docs/to_md.js)", readme)
                self.assertIn("](to_md.js)", (resources / "docs/commands.md").read_text(encoding="utf-8"))
                self.assertIn("](third-party-licenses/browser-preview.txt)", readme)
                self.assertIn("![Map](images/route.png)", readme)
                self.assertIn("https://github.com/wzy2687/leo-nsh/blob/", readme)
                self.assertIn("](leo-nsh-sync/README.md#跨机器连接)", readme)
                self.assertEqual((resources / "docs/ai-leo.md").read_bytes(), (ROOT / "docs/ai-leo.md").read_bytes())
                self.check_links(resources)
        self.assertEqual((ROOT / "README.md").read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
