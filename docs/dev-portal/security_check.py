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
PAGES = {x + ".html" for x in ("index", "404", "search", "start", "architecture", "checking", "journal", "platform", "handbook")}
ASSETS = {"site.css", "home.css", "lab.css", "media.css", "demo.css", "chapter-media.css", "site.js", "theme.js",
          "lab.js", "media.js", "demo.js", "chapter-media.js", "search-data.js", "mark.svg", "brand-book.css", "brand-book.js", "brand-home.css", "living-hero.css", "living-hero.js", "live-review.css", "live-review.js", "spatial.css", "spatial.js", "Lora.woff", "Lora-OFL.txt"}
ASSETS.update(f"{family}-{script}-wght-normal.woff2"
              for family in ("bitter", "golos-text", "jetbrains-mono") for script in ("latin", "cyrillic"))
ASSETS.update({"bitter-OFL.txt", "golos-text-OFL.txt", "jetbrains-mono-OFL.txt",
               "unbounded-display.woff2", "unbounded-OFL.txt"})
# Curated, already published screenshots of fictional data; no directory globs.
SCREENSHOTS = {"works", "check", "docview", "report", "journal", "attendance", "stats",
               "competencies", "tasks", "report-dark", "report-teacher", "subject-checks", "model", "look", "settings", "generator", "passport", "mcplog", "task-photo", "model-checkers", "drawio-preview", "legacy-doc", "legacy-xls", "legacy-ppt", "open-rtf", "open-ods", "open-odp", "export-result", "visio-preview", "xmind-preview", "ai-assistant-entry", "ai-assistant-workspace", "ai-assistant-conversation", "provider-wizard", "first-run-dialog", "journal-storage-sqlite", "handwritten-photo-editor", "journal-student", "passport-intervals", "comparison-excel", "pptx-fidelity", "review-compact", "ppt-reference", "smartart-cache", "shape-paint"}
CLIPS = {"journal-export", "journal-practice", "task-creation", "work-intake", "model-diagnostics", "two-pass-setup", "task-editor-live", "journal-entry-live"}
MEDIA_FILES = {"assets/media/" + name + ".png" for name in SCREENSHOTS}
MEDIA_FILES.update("assets/media/" + name + ext for name in CLIPS for ext in (".gif", ".webm", "-poster.webp"))
MEDIA_FILES.update({"assets/media/journal-practice-missing.webp", "assets/media/journal-practice-review.webp"})
MEDIA_FILES.update('assets/media/' + name for name in ('style-notebook.webp', 'style-liquid.webp', 'style-glass.webp', 'style-fluent.webp', 'style-swiss.webp', 'style-soft.webp', 'style-brutal.webp', 'style-news.webp', 'style-terminal.webp', 'style-neon.webp', 'style-archive.webp', 'style-orbit.webp', 'style-draft.webp', 'styles-gallery.webp', 'settings-phone.webp', 'settings-wide.webp'))
LOCAL_VIDEOS = {n for n in MEDIA_FILES if n.endswith(".webm")}
LOCAL_POSTERS = {n for n in MEDIA_FILES if n.endswith((".png", ".webp"))}
FILES = PAGES | MEDIA_FILES | {".nojekyll"} | {"assets/" + n for n in ASSETS}
LOCAL_SCRIPTS = {"assets/" + n for n in ASSETS if n.endswith(".js")}
REQUIRED_CSP = {s: "'none'" for s in ("default-src", "connect-src", "object-src", "frame-src", "worker-src", "form-action")}
REQUIRED_CSP.update({s: "'self'" for s in ("script-src", "style-src", "img-src", "font-src", "media-src", "base-uri")})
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
        # These links also become image sources in the screen inspector.
        if tag == "a" and set(a.get("class", "").split()) & {"specimen-open", "tour-zoom", "tour-file", "tour-play"}:
            if a.get("href") not in MEDIA_FILES:
                self.error("gallery link must identify a curated local media file")
        if tag == "video":
            if "controls" not in a or "autoplay" in a or a.get("preload") != "none":
                self.error("demos must be reader-controlled with preload=none and no autoplay")
            if "src" in a and a["src"] not in LOCAL_VIDEOS:
                self.error("unexpected video resource")
            if "poster" in a and a["poster"] not in LOCAL_POSTERS:
                self.error("unexpected video poster")
        if tag == "source" and (a.get("src") not in LOCAL_VIDEOS or a.get("type", "video/webm") != "video/webm"):
            self.error("unexpected media source or type")
        if tag == "script":
            self.script = True
            if self.svg or a.get("src") not in LOCAL_SCRIPTS:
                self.error("script must refer to an explicitly published project script")
        if tag == "input" and a.get("type", "").lower() in {"file", "password"}:
            self.error("the public handbook must not request credentials or personal files")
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


def media_issue(path):
    # Simple format/size regression guards, not codec-level validation or a PII scan.
    if not 64 <= path.stat().st_size <= 2 * 1024 * 1024:
        return "unexpected media size (expected 64 bytes to 2 MiB)"
    with path.open("rb") as f:
        h = f.read(256)
    matches = {".png": h.startswith(b"\x89PNG\r\n\x1a\n"),
               ".gif": h.startswith((b"GIF87a", b"GIF89a")),
               ".webp": h.startswith(b"RIFF") and h[8:12] == b"WEBP",
               ".webm": h.startswith(b"\x1a\x45\xdf\xa3") and b"webm" in h}
    if not matches.get(path.suffix, False):
        return "unexpected media file header"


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
        if rel in MEDIA_FILES:
            issue = media_issue(path)
            if issue:
                errors.append(f"{rel}: {issue}")
        elif path.suffix in {".html", ".svg"}:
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
