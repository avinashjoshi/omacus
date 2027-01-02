#!/usr/bin/env python3
"""Check the public pages, navigation and machine-readable answers."""

import json
import os
import re
import subprocess
import sys
import tempfile
import textwrap
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / ".github" / "scripts"))
sys.path.insert(0, str(ROOT / "site" / "tools"))
import gen  # noqa: E402
import release_notes  # noqa: E402
import updates  # noqa: E402

SITE = ROOT / "site"
ALT = "Omacus Sync: pages encrypted on your device. The notepad needs no sign-up. Sync is invite-only."
SENTENCE = "The <strong>Turn on sync</strong> button in the sidebar explains sync, then sets it up in that window."
FAQ = "The notepad needs no sign-up, no email, no password, no ads and no tracking. Sync is invite-only."


@unittest.skipUnless(sys.platform == "linux", "Site runs on Linux with GNU sed")
class HomepageVersion(unittest.TestCase):
    def setUp(self):
        downloads = (SITE / "download/index.html").read_text()
        self.latest = {
            "tag_name": "v2.0.9", "draft": False, "prerelease": False, "published_at": "2026-01-01T00:00:00Z",
            "assets": [{"name": name, "state": "uploaded", "size": 10}
                       for name in re.findall(r'/releases/latest/download/([^"]+)', downloads)],
        }

    def render(self, latest, expect=""):
        workflow = (ROOT / ".github/workflows/site.yml").read_text()
        step = workflow.split("- name: Fill in version and dates", 1)[1].split("\n      - ", 1)[0]
        script = textwrap.dedent(step.split("run: |\n", 1)[1])
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            (work / "site").symlink_to(SITE)
            (work / "Cargo.toml").write_text('version = "2.1.0"\n')
            out = work / "_site"
            (out / "download").mkdir(parents=True)
            for name in ("index.html", "download/index.html"):
                (out / name).write_text((SITE / name).read_text())
            gh = work / "gh"
            gh.write_text('#!/bin/sh\n[ "$*" = "api repos/avinashjoshi/omacus/releases/latest" ] || exit 1\n'
                          '[ -n "$LATEST" ] || exit 1\nprintf "%s" "$LATEST"\n')
            gh.chmod(0o755)
            subprocess.run(
                ["bash", "-e", "-c", "git() { echo 2026-01-02; }\n" + script], cwd=work, check=True,
                capture_output=True, text=True,
                env={"PATH": f"{work}:{os.environ['PATH']}", "LATEST": json.dumps(latest) if latest else "",
                     "OMACUS_EXPECT_VERSION": expect, "OMACUS_EXPECT_WAIT": "0"},
            )
            page = (out / "index.html").read_text()
            graph = json.loads(page.split('<script type="application/ld+json">')[1].split("</script>")[0])
            app = next(node for node in graph["@graph"] if node["@type"] == "SoftwareApplication")
            self.assertEqual(app["dateModified"], "2026-01-02")
            self.assertEqual(app["downloadUrl"], "https://github.com/avinashjoshi/omacus/releases/latest")
            return re.findall(r"data-version>(.*?)<", page), app.get("softwareVersion")

    def test_homepage_follows_downloads_before_and_after_publication(self):
        self.assertEqual(self.render(self.latest), (["v2.0.9"], "2.0.9"))
        self.latest["tag_name"] = "v2.1.0"
        self.assertEqual(self.render(self.latest, "2.1.0"), (["v2.1.0"], "2.1.0"))

    def test_ordinary_push_omits_both_versions_if_downloads_are_unverified(self):
        self.assertEqual(self.render(None), ([], None))
        for change in ({"draft": True}, {"prerelease": True}, {"tag_name": "v2.1.0-beta"},
                       {"published_at": None}, {"assets": self.latest["assets"][1:]}):
            with self.subTest(change=change):
                self.assertEqual(self.render(self.latest | change), ([], None))

    def test_release_deploy_refuses_stale_downloads_but_never_rolls_back(self):
        with self.assertRaises(subprocess.CalledProcessError) as error:
            self.render(self.latest, "v2.1.0")
        self.assertIn("not available for download", error.exception.stderr)
        self.assertEqual(self.render(self.latest, "v2.0.8"), (["v2.0.9"], "2.0.9"))


class SitePages(unittest.TestCase):
    def test_public_answers_match_the_visible_questions(self):
        for page in SITE.rglob("index.html"):
            text = page.read_text()
            for block in re.findall(r'<script type="application/ld\+json">(.*?)</script>', text, re.S):
                for node in json.loads(block).get("@graph", []):
                    if node["@type"] != "FAQPage":
                        continue
                    pairs = re.findall(r"<h3>(.*?)</h3>\s*<p>(.*?)</p>", text.split("<body", 1)[1], re.S)
                    visible = {gen.H(q): " ".join(gen.H(a).split()) for q, a in pairs}
                    for question in node["mainEntity"]:
                        with self.subTest(page=page, question=question["name"]):
                            self.assertEqual(question["acceptedAnswer"]["text"], visible[question["name"]])

    def test_discovery_links_point_to_canonical_pages_and_sections(self):
        urls = [node.text for node in ET.parse(SITE / "sitemap.xml").findall("{*}url/{*}loc")]
        examples = ["/use-cases/#quote", "/use-cases/#event", "/use-cases/#budget"]
        for page in (SITE / "index.html", SITE / "guides/index.html", SITE / "docs/index.html"):
            text = page.read_text()
            for path in examples:
                self.assertIn(f'href="{path}"', text, page)
        index = (SITE / "llms.txt").read_text()
        full = (SITE / "llms-full.txt").read_text()
        for path in examples:
            self.assertIn("https://omacus.com" + path, index)
            self.assertIn("https://omacus.com" + path, full)
        for link in re.findall(r"\]\((https://omacus\.com/[^)]+)\)", index):
            url = urlsplit(link)
            if url.path.endswith(".txt"):
                self.assertTrue((SITE / url.path[1:]).is_file())
                continue
            with self.subTest(link=link):
                canonical = link.split("#")[0]
                self.assertEqual(urls.count(canonical), 1)
                text = (SITE / url.path[1:] / "index.html").read_text()
                self.assertIn(f'rel="canonical" href="{canonical}"', text)
                self.assertIn(f'property="og:url" content="{canonical}"', text)
                if url.fragment:
                    self.assertIn(f'id="{url.fragment}"', text)

    def test_published_guides_match_their_sources_and_sitemap(self):
        sources = {gen.front_matter(f.read_text())[0]["path"] for f in gen.PAGES.glob("*.html")}
        guides = {p for p in sources if p.startswith("/guides/")}
        outputs = {f"/{f.parent.relative_to(SITE).as_posix()}/" for f in (SITE / "guides").rglob("index.html")}
        urls = [node.text for node in ET.parse(SITE / "sitemap.xml").findall("{*}url/{*}loc")]
        self.assertEqual(guides, outputs)
        self.assertEqual(guides, {urlsplit(url).path for url in urls if urlsplit(url).path.startswith("/guides/")})
        index = (SITE / "guides/index.html").read_text()
        reference = (SITE / "llms.txt").read_text()
        for path in guides - {"/guides/"}:
            self.assertIn(f'href="{path}"', index)
            self.assertIn(f"](https://omacus.com{path})", reference)

    def test_sync_availability_in_both_text_resources_and_the_story(self):
        for name in ("llms.txt", "llms-full.txt", "story/index.html"):
            text = (SITE / name).read_text()
            self.assertIn("invite-only", text, name)
            self.assertNotIn("does not upload pages yet", text, name)
            self.assertNotIn("not out yet", text, name)

    def test_time_zone_examples_do_not_promise_a_single_pacific_offset(self):
        home = (SITE / "index.html").read_text()
        self.assertIn("6pm UTC in Tokyo", home)
        self.assertIn("3:00 AM JST (next day)", home)
        guide = (SITE / "guides/time-zones/index.html").read_text()
        lead = guide.split('<p class="lead">', 1)[1].split("</p>", 1)[0]
        self.assertIn("11am", lead)
        self.assertIn("10am", lead)

    def test_sync_is_in_the_top_menu(self):
        pages = [p for p in SITE.rglob("*.html") if 'id="site-nav"' in p.read_text()]
        self.assertGreaterEqual(len(pages), 15)
        for path in pages:
            text = path.read_text()
            header = text.split('<header class="site-header">', 1)[1].split("</header>", 1)[0]
            self.assertIn('<a href="/sync/">Sync</a>' if path != SITE / "sync" / "index.html"
                          else '<a href="/sync/" aria-current="page">Sync</a>', header, path)
            self.assertIn('href="/story/"', header, path)
            self.assertIn(">Learn ", header, path)
            self.assertIn("Open the web app", header, path)
            self.assertIn(">Open app</a>", header, path)
            self.assertIn("nav-github-label", header, path)
            self.assertIn(">Use cases</a>", header, path)
            self.assertIn(">Guides</a>", header, path)
            self.assertIn(">Updates</a>", header, path)
            self.assertNotIn(">Web app</a>", header, path)

    def test_the_sync_page_waits_for_a_real_video(self):
        text = (SITE / "sync" / "index.html").read_text()
        self.assertNotIn("sync-video", text)
        self.assertNotIn('href="#video"', text)
        self.assertNotIn("Nothing plays there yet", text)
        self.assertIn('<a href="https://app.omacus.com">Turn on sync in the web app</a>', text)
        self.assertIn(SENTENCE, text)
        self.assertIn(f'content="https://omacus.com/img/og-sync.png?v=2"', text)
        self.assertIn(f'content="{ALT}"', text)
        image = (SITE / "img" / "og-sync.png").read_bytes()
        self.assertTrue(image.startswith(b"\x89PNG"))
        self.assertEqual(int.from_bytes(image[16:20], "big"), 1200)
        self.assertEqual(int.from_bytes(image[20:24], "big"), 630)

    def test_privacy_uses_the_same_sentence(self):
        for path in (SITE / "privacy" / "index.html", SITE / "tools" / "pages" / "privacy.html"):
            self.assertIn(SENTENCE, path.read_text(), path)
            self.assertNotIn("Turn on sync in the sidebar explains sync and continues", path.read_text())

    def test_apple_privacy_destination(self):
        page = (SITE / "privacy" / "index.html").read_text()
        self.assertIn('<h2 id="ios">', page)
        section = page.split('<h2 id="ios">')[1].split("<h2")[0]
        for topic in ("Quick calculation", "Sync", "TestFlight"):
            self.assertIn(topic, section)
        self.assertIn("https://omacus.com/privacy/#ios", (ROOT / "apple/Omacus/NotebookView.swift").read_text())

    def test_the_mac_download_says_how_to_open_it(self):
        note = "signed and notarized starting with Omacus 1.0.25"
        older = "The Open Anyway instructions were for earlier versions."
        download = (SITE / "download" / "index.html").read_text()
        docs = (SITE / "docs" / "index.html").read_text()
        markdown = (SITE / "llms-full.txt").read_text()
        for text in (download, docs, markdown, (SITE.parent / "README.md").read_text()):
            self.assertIn("drag Omacus to Applications, then open Omacus from Applications", text)
            self.assertIn(note, text)
            self.assertNotIn("Open Anyway", text.replace(older, ""))
            self.assertNotIn("right-click the app and choose Open", text)
        self.assertNotIn("Open Anyway", download)
        self.assertEqual(docs.count(older), 2)
        self.assertIn(older, markdown)

    def test_the_home_faq_names_what_you_do_not_make(self):
        text = (SITE / "index.html").read_text()
        self.assertEqual(text.count(FAQ), 2)
        self.assertNotIn("The app has no account", text)

    def test_the_1_0_notes_are_ready_to_publish(self):
        self.assertIsNone(updates.upcoming_notes())
        body = release_notes.section((ROOT / "CHANGELOG.md").read_text(), "1.0.0")
        self.assertEqual(release_notes.problems(body), [])
        self.assertIn("/sync/", body)
        self.assertIn("/privacy/", body)
        self.assertNotIn("upcoming", body)
        page = (SITE / "updates" / "index.html").read_text()
        feed = (SITE / "updates" / "feed.xml").read_text()
        self.assertNotIn(">Coming<", page)
        self.assertNotIn("Sync is in the web app", page)
        self.assertNotIn("upcoming 1.0 release", page)
        self.assertIn("<h2>Sync is here</h2>", page)
        self.assertIn("invite-only for now", page)
        self.assertIn('datetime="2026-10-26"', page)
        self.assertIn("v1.0.0 — Sync is here", feed)
        self.assertNotIn("Sync is in the web app", feed)

if __name__ == "__main__":
    unittest.main()
