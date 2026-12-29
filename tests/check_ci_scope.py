#!/usr/bin/env python3
"""Check CI selection against real Git tree diffs, including moves and modes."""

import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("scope", ROOT / ".github/scripts/ci-scope.py")
scope = importlib.util.module_from_spec(spec)
spec.loader.exec_module(scope)

CONTENT = [
    "docs/DESIGN.md", "site/docs/index.html", "site/guides/index.html", "site/index.html",
    "site/llms-full.txt", "site/llms.txt", "site/privacy/index.html", "site/story/index.html",
    "site/use-cases/index.html",
    *[f"site/guides/{name}/index.html" for name in (
        "currency", "founders", "omarchy-calculator", "percentages", "time-zones", "unit-conversion",
    )],
    *[f"site/tools/pages/{name}.html" for name in ("guides", "privacy", "time-zones", "use-cases")],
    *[f"site/tools/pages/sheets/{name}.txt" for name in ("monthly", "mural", "workshop")],
]
SITE_CODE = [
    "site/css/site.css", "site/js/site.js", "site/tools/gen.py", "site/tools/story.py",
    "tests/check_site_pages.py", "tests/e2e/site-discovery.spec.mjs",
]
RELEASE = [
    "Cargo.toml", "Cargo.lock", "CHANGELOG.md", "site/app/index.html",
    "site/app/version.js", "site/app/version.json", "site/app/sw.js",
]


class Scope(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(work.name)
        subprocess.run(["git", "init", "-q"], check=True)

    def tree(self, paths=(), text="example"):
        for name in paths:
            path = Path(name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        subprocess.run(["git", "add", "-A"], check=True)
        return subprocess.check_output(["git", "write-tree"], text=True).strip()

    def test_public_pages_and_mixed_revisions(self):
        base = self.tree(CONTENT[:-3], "old")
        pages = self.tree(CONTENT)
        self.assertTrue(scope.public_diff(base, pages))
        site = self.tree(SITE_CODE)
        self.assertFalse(scope.public_diff(base, site))
        release = self.tree(RELEASE)
        self.assertFalse(scope.public_diff(site, release))
        self.assertFalse(scope.public_diff(base, release))
        self.assertFalse(scope.public_diff(base, base))

    def test_any_non_content_path_requires_native(self):
        for name in SITE_CODE + RELEASE + [
            "site/app/app.js", "site/bridge/index.html", "site/css/tokens.css", "site/_headers",
            "site/tools/editor/package-lock.json", "site/tools/build-web.sh", "site/tools/updates.py",
            "site/guides/a/extra.html", "site/index.html\nsite/docs/index.html", "site/unknown/index.html",
            "docs/ops/cloudflare-headers.json", "README.md", "src/main.rs", "engine/src/lib.rs",
            "install.sh", "package.json", ".github/workflows/ci.yml", ".github/scripts/ci-scope.py",
        ]:
            with self.subTest(name=name):
                self.assertFalse(scope.public_file(name))

    def test_no_path_limit(self):
        base = self.tree()
        guides = [f"site/guides/topic-{i}/index.html" for i in range(305)]
        self.assertTrue(scope.public_diff(base, self.tree(guides)))
        self.assertFalse(scope.public_diff(base, self.tree(["src/main.rs"])))

    def test_deletion_rename_symlink_and_mode_change(self):
        home = Path("site/index.html")
        app = Path("site/app/index.html")
        base = self.tree([app])
        app.rename(home)
        pages = self.tree()
        self.assertFalse(scope.public_diff(base, pages))
        home.chmod(0o755)
        self.assertFalse(scope.public_diff(pages, self.tree()))
        home.unlink()
        self.assertFalse(scope.public_diff(pages, self.tree()))
        home.symlink_to(app.absolute())
        self.assertFalse(scope.public_diff(pages, self.tree()))

    def test_only_exact_pr_merge_or_single_main_push(self):
        pr = {"pull_request": {"base": {"ref": "main", "sha": "base"}, "head": {"ref": "topic", "sha": "tip"}}}
        merge = ["merge", "base", "tip"]
        self.assertTrue(scope.matches_event("pull_request", pr, "merge", merge))
        for revision in (["merge"], ["merge", "other", "tip"], ["merge", "base", "other"]):
            self.assertFalse(scope.matches_event("pull_request", pr, "merge", revision))
        pr["pull_request"]["head"]["ref"] = "release/v1.2.3"
        self.assertFalse(scope.matches_event("pull_request", pr, "merge", merge))
        push = {"ref": "refs/heads/main", "before": "base", "after": "tip", "forced": False}
        revision = ["tip", "base"]
        self.assertTrue(scope.matches_event("push", push, "tip", revision))
        self.assertFalse(scope.matches_event("push", push, "tip", ["tip", "intermediate"]))
        self.assertFalse(scope.matches_event("push", {**push, "forced": True}, "tip", revision))
        self.assertFalse(scope.matches_event("workflow_call", push, "tip", revision))


if __name__ == "__main__":
    unittest.main()
