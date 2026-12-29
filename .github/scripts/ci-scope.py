"""Only regular public page and documentation edits can omit desktop runners."""

import json
import os
import re
import subprocess


def public_file(path):
    return path in {
        "docs/DESIGN.md",
        "site/404.html",
        "site/index.html",
        "site/llms.txt",
        "site/llms-full.txt",
        "site/robots.txt",
        "site/sitemap.xml",
        "site/updates/feed.xml",
    } or any(re.fullmatch(pattern, path) for pattern in (
        r"docs/design/(?:[a-z0-9-]+/)*[a-z0-9.-]+\.(?:png|webp)",
        r"site/(?:deb|docs|download|github|issues|linux|mac|privacy|releases|rpm|story|sync|updates|use-cases|windows)/index\.html",
        r"site/guides(?:/[a-z0-9-]+)?/index\.html",
        r"site/tools/pages/[a-z0-9-]+\.html",
        r"site/tools/(?:pages/sheets|demo)/[a-z0-9-]+\.txt",
    ))


def public_diff(base, head):
    raw = subprocess.check_output([
        "git", "diff", "--raw", "--no-renames", "--ignore-submodules=none", "-z", base, head, "--",
    ])
    fields = raw.split(b"\0")
    if fields.pop() or not fields or len(fields) % 2:
        return False
    for entry, path in zip(fields[::2], fields[1::2]):
        if not re.fullmatch(rb":(?:000000|100644) 100644 [0-9a-f]+ [0-9a-f]+ [AM]", entry):
            return False
        if not public_file(os.fsdecode(path)):
            return False
    return True


def matches_event(event, payload, sha, revision):
    if event == "pull_request":
        pr = payload["pull_request"]
        return (
            pr["base"]["ref"] == "main"
            and not pr["head"]["ref"].startswith("release/")
            and revision == [sha, pr["base"]["sha"], pr["head"]["sha"]]
        )
    return (
        event == "push"
        and payload["ref"] == "refs/heads/main"
        and payload["forced"] is False
        and payload["after"] == sha
        and revision == [sha, payload["before"]]
    )


def main():
    try:
        with open(os.environ["GITHUB_EVENT_PATH"]) as event_file:
            payload = json.load(event_file)
        revision = subprocess.check_output(["git", "rev-list", "--parents", "-1", "HEAD"], text=True).split()
        public = matches_event(os.environ["GITHUB_EVENT_NAME"], payload, os.environ["GITHUB_SHA"], revision)
        public = public and public_diff("HEAD^1", "HEAD")
    except (KeyError, OSError, TypeError, ValueError, subprocess.CalledProcessError):
        public = False
    if public:
        print("Public content only: running Ubuntu and wasm, without Windows or macOS.")
        with open(os.environ["GITHUB_OUTPUT"], "a") as output:
            print("public_only=true", file=output)
    else:
        print("Running the full suite.")


if __name__ == "__main__":
    main()
