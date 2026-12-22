#!/usr/bin/env python3
"""Fail the docs build if the *published artifact* breaks its static, local-only design.

This is a regression check for this trusted, reviewed handbook, not a sanitizer
for untrusted HTML, CSS, JS or binary media. It never requests an external URL.
"""
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import sys
from urllib.parse import unquote, urlsplit

# Explicit publication boundary: never accidentally ship workspace files,
# spreadsheets, a student submission, a temporary script or a credentials file.
PAGES = {x + ".html" for x in ("index", "404", "search", "start", "architecture", "checking", "journal", "platform")}
ASSETS = {"site.css", "lab.css", "media.css", "site.js", "theme.js", "lab.js", "media.js", "search-data.js", "mark.svg"}
ASSETS.update(f"{family}-{script}-wght-normal.woff2"
              for family in ("bitter", "golos-text") for script in ("latin", "cyrillic"))
ASSETS.update({"bitter-OFL.txt", "golos-text-OFL.txt"})
ASSETS.update("media/" + n for n in ("check.png", "stats.png", "journal.png", "journal-practice.gif", "journal-export.gif"))
FILES = PAGES | {".nojekyll"} | {"assets/" + n for n in ASSETS}
LOCAL_SCRIPTS = {"assets/" + n for n in ASSETS if n.endswith(".js")}
REQUIRED_CSP = {s: "'none'" for s in ("default-src", "connect-src", "object-src", "frame-src", "worker-src", "form-action")}
REQUIRED_CSP.update({s: "'self'" for s in ("script-src", "style-src", "img-src", "font-src", "base-uri")})
CSS_URL = re.compile(r"""url\(\s*["']?([^\s"')]+)["']?\s*\)""", re.I)


def local(value, source, root):
    """URLs must resolve to a file in this project, not another same-origin Pages site."""
    parts = urlsplit(value)
    path = unquote(parts.path)
    if (not value or parts.scheme or parts.netloc or value.startswith("/")
            or "\\" in unquote(value) or re.search(r"[\x00-\x1f\x7f]", unquote(value))
            or path.startswith("/") or ".." in path.split("/")):
        return False
    file = (source.parent / path).resolve() if path else source.resolve()
    return file.is_relative_to(root) and file.is_file()


class Page(HTMLParser):
    def __init__(self, path, root, svg=False):
        super().__init__(convert_charrefs=True)
        self.path, self.root, self.svg = path, root, svg
        self.errors = []
        self.head = self.script = False
        self.csp = self.referrer = self.base = 0

    def error(self, msg):
        self.errors.append(f"{self.path.name}:{self.getpos()[0]}: {msg}")

    def url(self, val, allow_link=False):
        parsed = urlsplit(val)
        if allow_link and parsed.scheme == "https" and parsed.hostname and not parsed.username and not parsed.password:
            if val != val.strip() or "\\" in val or re.search(r"[\x00-\x1f\x7f]", val):
                self.error("malformed navigation URL")
        elif not local(val, self.path, self.root):
            self.error(f"not a project-local URL: {val!r}")

    def handle_starttag(self, tag, attrs):
        a = {k: v or "" for k, v in attrs}
        if len(a) != len(attrs):
            self.error("duplicate attribute")
        if tag == "head":
            self.head = True
        if tag == "meta":
            key = a.get("http-equiv", "").lower()
            if key == "content-security-policy":
                self.csp += 1
                policy = {}
                for chunk in a.get("content", "").split(";"):
                    parts = chunk.split()
                    if parts:
                        if parts[0] in policy:
                            self.error("duplicate CSP directive")
                        policy[parts[0]] = " ".join(parts[1:])
                if not self.head or policy != REQUIRED_CSP:
                    self.error("expected strict project CSP in head")
            elif key:
                self.error("unexpected http-equiv directive")
            if a.get("name", "").lower() == "referrer":
                self.referrer += 1
                if not self.head or a.get("content", "").lower() != "no-referrer":
                    self.error("expected no-referrer in head")
        elif not self.svg and tag not in {"html", "head", "title"} and not self.csp:
            self.error("CSP must precede content, base, and resources")
        if tag == "base":
            self.base += 1
            if (self.path.name != "404.html" or self.base != 1 or not self.head or
                    a != {"href": "/Proverka-Zadaniy/"}):
                self.error("unexpected base")
        if tag in {"style", "iframe", "frame", "frameset", "object", "embed", "foreignobject"}:
            self.error(f"unsupported <{tag}>")
        if tag == "script":
            self.script = True
            if self.svg or a.get("src") not in LOCAL_SCRIPTS:
                self.error("script must refer to an explicitly published project script")
        if tag == "form" and (a.get("method", "").lower() != "dialog" or "action" in a):
            self.error("only local dialog close forms are supported")
        if tag == "a" and a.get("target", "").lower() == "_blank" and "noopener" not in a.get("rel", "").lower().split():
            self.error("new browsing context must use rel=noopener")
        for key, val in a.items():
            if key.startswith("on") or key in {"style", "srcdoc", "srcset", "imagesrcset", "ping", "action", "formaction", "xml:base"}:
                self.error(f"unsupported attribute {key}")
            if key in {"src", "href", "xlink:href", "poster", "background"} and tag != "base":
                self.url(val, allow_link=(tag == "a" and not self.svg))
            if key in {"fill", "stroke", "filter", "clip-path", "mask", "marker-start", "marker-end", "marker-mid", "cursor"}:
                for target in CSS_URL.findall(val):
                    self.url(target)

    def handle_endtag(self, tag):
        if tag == "head":
            self.head = False
        if tag == "script":
            self.script = False

    def handle_data(self, data):
        if self.script and data.strip():
            self.error("inline script is not allowed")

    def finish(self):
        self.close()
        if not self.svg and (self.csp, self.referrer) != (1, 1):
            self.error("expected one CSP and one referrer policy")
        return self.errors


def check(root):
    errors = []
    present = set()
    for path in sorted(root.rglob("*")):
        rel = path.relative_to(root).as_posix()
        if path.is_symlink():
            errors.append(f"{rel}: cannot publish symlinks")
            continue
        if path.is_dir():
            continue
        present.add(rel)
        if rel not in FILES:
            errors.append(f"{rel}: not in publication allowlist")
            continue
        if path.suffix in {".html", ".svg"}:
            page = Page(path, root, svg=path.suffix == ".svg")
            page.feed(path.read_text(encoding="utf-8"))
            errors.extend(page.finish())
        elif path.suffix == ".css":
            css = re.sub(r"/\*.*?\*/", "", path.read_text(encoding="utf-8"), flags=re.S)
            if re.search(r"@import\b", css, re.I):
                errors.append(f"{rel}: @import isn't used by the handbook")
            for target in CSS_URL.findall(css):
                if not local(target, path, root):
                    errors.append(f"{rel}: non-local CSS URL {target!r}")
        elif rel == "assets/search-data.js":
            raw = path.read_text(encoding="utf-8")
            match = re.fullmatch(r"window\.BOOK_SEARCH=(.*);\s*", raw, re.S)
            if not match or "<" in raw:
                errors.append(f"{rel}: unexpected search index wrapper")
            else:
                records = json.loads(match[1])
                for row in records:
                    target = row["u"]
                    if urlsplit(target).path not in PAGES or not local(target, root / "index.html", root):
                        errors.append(f"{rel}: search result must point to a handbook page")
    for rel in sorted(FILES - present):
        errors.append(f"missing artifact file: {rel}")
    return errors


if __name__ == "__main__":
    root = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).parent / "site").resolve()
    issues = check(root)
    if issues:
        print("\n".join(issues), file=sys.stderr)
        sys.exit(1)
    print(f"OK: {len(FILES)} approved publication files, strict CSP on all pages, local resources and local search targets.")
