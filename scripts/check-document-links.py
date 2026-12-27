"""Check relative links in the repository or an extracted Riffden package.

    python scripts/check-document-links.py --self-test
    python scripts/check-document-links.py --navigation
    python scripts/check-document-links.py --package <extracted-root>

Uses the standard library only. External URLs are never requested.
"""
import argparse
import html
from html.parser import HTMLParser
import os
from pathlib import Path
import re
import string
import sys
import unicodedata
from urllib.parse import unquote, urlsplit


READMES = ("README.md", "README.en.md")
SHARED = (
    "COPYRIGHT.md", "COPYRIGHT.en.md", "PRIVACY.md",
    "skills/riffden/SKILL.md", "skills/riffden/references/usage.md",
)
LINUX = "scripts/linux-usage.md"
CODE = re.compile(r"(?<![`\\])(`+)(?!`)(.+?)(?<!`)\1(?!`)")
ESCAPED = re.compile(r"\\([" + re.escape(string.punctuation) + r"])")
HEADING = re.compile(r"^ {0,3}(#{1,6})(?:[ \t]+(.*)|$)")
DEFINITION = re.compile(r"^ {0,3}\[([^\]]+)\]:\s*(?:<([^>]+)>|(\S+))")
DESTINATION = re.compile(
    r"""\s*(?:<([^>]+)>|((?:\\.|[^\s()\\]|\((?:\\.|[^()\\])*\))*))"""
    r"""\s*(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\([^)]*\))?\s*\)"""
)


def unescape(value):
    return html.unescape(ESCAPED.sub(r"\1", value))


def slug(label):
    """GitHub-style heading IDs for the Markdown used by these guides."""
    spans = []

    def protect(match):
        spans.append(match[2].strip())
        return f"\x00{len(spans)-1}\x00"

    label = CODE.sub(protect, label)
    label = re.sub(r"<[/!]?[A-Za-z][^>]*>", "", label)
    label = re.sub(r"!?\[([^\]]*)\](?:\([^)]*\)|\[[^\]]*\])", r"\1", label)
    label = re.sub(r"(?<![\w\\])(_{1,3})(\S(?:.*?\S)?)\1(?!\w)", r"\2", label)
    label = re.sub(r"\x00(\d+)\x00", lambda m: spans[int(m[1])], unescape(label))
    # Remove punctuation before converting each space, including repeated spaces.
    return "".join(
        "-" if c == " " else c for c in label.strip().lower()
        if c in " -_" or unicodedata.category(c)[0] in "LMN" or unicodedata.category(c) == "Pc"
    )


def visible_lines(text):
    """Preserve line numbers while excluding front matter, fences and comments."""
    lines = text.splitlines()
    if lines and lines[0] == "---":
        end = next((i for i, s in enumerate(lines[1:], 2) if s in ("---", "...")), 0)
        lines[:end] = [""] * end
    fence = None
    comment = False
    for line in lines:
        line = re.sub(r"^(?: {0,3}>[ \t]?)+", "", line)
        if fence:
            if fence.fullmatch(line):
                fence = None
            yield ""
            continue
        if not comment and (match := re.match(r"^ {0,3}(`{3,}|~{3,})", line)):
            chars = match[1]
            fence = re.compile(r" {0,3}" + chars[0] + "{" + str(len(chars)) + r",}\s*")
            yield ""
            continue
        if not comment and line.startswith(("    ", "\t")):
            yield ""
            continue
        visible = ""
        while line:
            if comment:
                _, end, line = line.partition("-->")
                comment = not end
            else:
                part, start, line = line.partition("<!--")
                visible += part
                comment = bool(start)
        yield visible


class Document(HTMLParser):
    def __init__(self, text):
        super().__init__()
        self.anchors = set()
        self.sections = []
        self.links = []
        self.problems = []
        self.lines = list(visible_lines(text))
        previous = ""
        masked = []
        for n, line in enumerate(self.lines, 1):
            header = HEADING.match(line)
            underline = previous.strip() and re.fullmatch(r" {0,3}(=+|-+)\s*", line)
            if header or underline:
                if header:
                    level = len(header[1])
                    name = re.sub(r"[ \t]+#+[ \t]*$", "", header[2] or "")
                else:
                    level, name = (1 if "=" in line else 2), previous
                base = key = slug(name)
                suffix = 0
                while key in self.anchors:
                    suffix += 1
                    key = f"{base}-{suffix}"
                self.anchors.add(key)
                if level == 2:
                    self.sections.append((n if header else n-1, key))
                previous = ""
            else:
                previous = line
            masked.append(CODE.sub(lambda m: " " * len(m[0]), line))
        self.feed("\n".join(masked))
        self.close()
        for n, line in enumerate(masked, 1):
            if ref := DEFINITION.match(line):
                self.links.append((n, False, unescape(ref[2] or ref[3])))
            else:
                self.markdown(n, line)
        self.links.sort(key=lambda item: item[0])

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if anchor := attrs.get("id") or (tag == "a" and attrs.get("name")):
            self.anchors.add(anchor)
        if tag in ("a", "img", "source"):
            url = attrs.get("href" if tag == "a" else "src")
            if url is not None:
                self.links.append((self.getpos()[0], tag != "a", url))

    def markdown(self, n, line):
        # A linked image has two targets. Preserve the outer opening bracket.
        stack = []
        i = 0
        while i < len(line):
            if line[i] == "\\":
                i += 2
                continue
            if line[i] == "[":
                stack.append(i)
            if line[i] == "]" and stack:
                start = stack.pop()
                if line.startswith("(", i+1):
                    if match := DESTINATION.match(line, i+2):
                        image = start > 0 and line[start-1] == "!"
                        self.links.append((n, image, unescape(match[1] or match[2])))
                        i = match.end()
                        continue
                    self.problems.append((n, "malformed or multiline link destination"))
            i += 1


class Check:
    def __init__(self, root, package):
        self.root = root.resolve()
        self.package = package
        self.cache = {}
        self.errors = []
        self.count = dict(documents=0, local_links=0, images=0, fragments=0, external_skipped=0)

    def exact(self, path):
        if not path.resolve().is_relative_to(self.root):
            raise ValueError("outside document root")
        # Check spelling even when running on case-insensitive Windows volumes.
        cur = self.root
        for part in path.relative_to(self.root).parts:
            if not cur.is_dir() or not any(p.name == part for p in cur.iterdir()):
                raise ValueError(f"missing path or incorrect case at {part!r}")
            cur /= part
        return cur

    def document(self, path):
        if path not in self.cache:
            self.cache[path] = Document(path.read_text(encoding="utf-8-sig"))
        return self.cache[path]

    def resolve(self, path, raw):
        if not raw.strip() or raw == "#":
            raise ValueError("empty destination")
        url = urlsplit(raw)
        if url.scheme in ("https", "http", "mailto", "tel", "data") or raw.startswith("//"):
            return None
        if url.scheme or url.netloc:
            raise ValueError("unsupported or absolute local URI")
        rel = unquote(url.path, errors="strict")
        frag = unquote(url.fragment, errors="strict")
        if any(c in rel for c in ("\\", ":", "\x00")):
            raise ValueError("not a portable relative path")
        # The Linux build copies this guide and its notices to the package root.
        linux = not self.package and path == self.root / LINUX
        base = self.root if linux or rel.startswith("/") else path.parent
        target = Path(os.path.normpath(base / rel.lstrip("/"))) if rel else path
        if linux and target == self.root / "README.md":
            target = self.root / LINUX
        if linux and target == self.root / "THIRD-PARTY-NOTICES.txt":
            target = self.root / "scripts/THIRD-PARTY-NOTICES.txt"
        target = self.exact(target)
        if frag:
            if target.is_dir():
                target = self.exact(target / "README.md")
            if target.suffix.lower() in (".md", ".markdown"):
                if frag not in self.document(target).anchors:
                    raise ValueError(f"missing heading or HTML anchor #{frag}")
            elif not re.fullmatch(r"L\d+(?:-L\d+)?", frag):
                raise ValueError("fragment on a non-Markdown target")
        return target, frag

    def check(self, name, navigation):
        path = self.root / name
        try:
            doc = self.document(self.exact(path))
        except (OSError, ValueError) as exc:
            self.errors.append(f"{name}:1: {exc}")
            return
        self.count["documents"] += 1
        self.errors.extend(f"{name}:{n}: {err}" for n, err in doc.problems)
        local = []
        for n, image, raw in doc.links:
            try:
                result = self.resolve(path, raw)
                if result is None:
                    self.count["external_skipped"] += 1
                    continue
                target, frag = result
                if image and not target.is_file():
                    raise ValueError("image does not point to a file")
                self.count["local_links"] += 1
                self.count["images"] += int(image)
                self.count["fragments"] += int(bool(frag))
                local.append((n, image, target, frag))
            except (OSError, ValueError) as exc:
                self.errors.append(f"{name}:{n}: {raw[:180]} -> {exc}")
        if navigation and name in READMES:
            self.navigation(name, doc, local)

    def navigation(self, name, doc, local):
        stop = doc.sections[0][0] if doc.sections else len(doc.lines)+1
        banner = next((n for n, image, _, _ in local if image and n < stop), None)
        if banner is None:
            self.errors.append(f"{name}:1: missing local banner above first section")
            return
        nav = [(n, dest, frag) for n, img, dest, frag in local if not img and banner < n < stop]
        first = next((n for n in range(banner+1, stop) if doc.lines[n-1].strip()), None)
        other = self.root / READMES[1-READMES.index(name)]
        if not any(n == first and dest == other and not frag for n, dest, frag in nav):
            self.errors.append(f"{name}:{banner}: missing language switch directly below banner")
        index = [(n, dest) for n, dest, _ in nav if dest.parent != self.root or dest.name not in READMES]
        contents = [(n, frag) for n, dest, frag in nav if dest == self.root/name and frag]
        if len({dest for _, dest in index}) < 2:
            self.errors.append(f"{name}:{banner}: missing file index")
        if not contents or not doc.sections:
            self.errors.append(f"{name}:{banner}: missing chapter links or level-two sections")
        if index and contents and index[-1][0] >= contents[0][0]:
            self.errors.append(f"{name}:{banner}: expected file index before chapter links")
        linked = {frag for _, frag in contents}
        for n, key in doc.sections:
            if key not in linked:
                self.errors.append(f"{name}:{n}: missing chapter link #{key}")


def self_test():
    doc = Document("""---
title: [Skip](ignored.md)
---
# Héllo，世界！ · `A_B` / 中文
## Same!
## Same?
## Same-1
## [x](local.md) _Test_
<a name="custom-名"></a><span id="id2"></span>
## 两种（标点）&amp;文字
Setext!
----
````md
## Ignored
```
[fake](bad.md)
````
~~~
[bad](bad)
~~~
<!-- [hidden](ignored.md) -->
`[ignored](ignore)` [![alt](pic.png)](doc.md#duplicate-1 "title")
<a href="g.md#abc">Link</a><img src="test/图.png">
[real](<a b.md#%E4%B8%AD%E6%96%87>) [a](a(b).md)
[ref]: chapter.md
""")
    assert doc.anchors == {"héllo世界--a_b--中文", "same", "same-1", "same-1-1",
                           "x-test", "custom-名", "id2", "两种标点文字", "setext"}, doc.anchors
    assert [x[2] for x in doc.links] == [
        "local.md", "pic.png", "doc.md#duplicate-1", "g.md#abc", "test/图.png",
        "a b.md#%E4%B8%AD%E6%96%87", "a(b).md", "chapter.md",
    ], doc.links
    assert not doc.problems, doc.problems
    print("PASS document parser")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="run in-memory parser tests only")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--navigation", action="store_true", help="also check both README navigation blocks")
    mode.add_argument("--package", type=Path, help="check an extracted Windows or Linux package")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    root = args.package or Path(__file__).resolve().parents[1]
    scanner = Check(root, args.package is not None)
    if args.package:
        if (root / "music-tag-cli").is_file():
            docs = (*SHARED, "README.md")
        elif (root / "music-tag-cli.exe").is_file():
            docs = SHARED
        else:
            parser.error("expected the directory containing the extracted CLI")
    else:
        notes = sorted(p.relative_to(root).as_posix() for p in (root / "docs/releases").glob("*.md"))
        docs = (*READMES, *SHARED, LINUX, "TESTING.md", *notes,
                "docs/riffden-audit-2026-12-26.md", "docs/riffden-fixes-2026-12-27.md",
                "docs/riffden-release-recheck-2026-12-27.md")
    for name in docs:
        scanner.check(name, args.navigation)
    stats = dict(scanner.count, errors=len(scanner.errors))
    print(("FAIL " if scanner.errors else "PASS ") + " ".join(f"{k}={v}" for k, v in stats.items()))
    for message in scanner.errors:
        print(message)
    return int(bool(scanner.errors))


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    raise SystemExit(main())
