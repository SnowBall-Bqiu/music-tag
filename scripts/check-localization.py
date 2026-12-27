"""Check all static Chinese WinUI keys, including dynamic controls and column titles."""
from html import unescape
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "apps/MusicTag.WinUI"
CHINESE = re.compile(r"[\u3400-\u9fff]")
SLOT = re.compile(r"\{[^{}]*\}")
# These are probes for received diagnostics, never UI templates.
PROBES = {"技术详情：", "技術詳情：", "超时"}
problems = []
seen = set()


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            problems.append(f"Duplicate English template for {key!r}")
        if not isinstance(value, str) or not value.strip() or CHINESE.search(value.replace("伴奏", "").replace("纯音乐", "")):
            # The two Chinese terms are literal keywords used for instrumental tracks.
            problems.append(f"Missing translation for {key!r}")
        elif sorted(SLOT.findall(key)) != sorted(SLOT.findall(value)):
            problems.append(f"Placeholders changed in {key!r}")
        result[key] = value
    return result


english = json.loads((APP / "L10n.en.json").read_text(encoding="utf-8-sig"), object_pairs_hook=unique)


def check(source, number, key):
    if not CHINESE.search(key) or (source.name == "LocalizedErrors.cs" and key in PROBES):
        return
    seen.add(key)
    if key not in english:
        problems.append(f"{source.name}:{number} missing {key!r}")


for path in sorted(APP.glob("*.xaml")):
    for n, line in enumerate(path.read_text(encoding="utf-8-sig").splitlines(), 1):
        for name, raw in re.findall(r'([\w.:]+)="([^"]+)"', line):
            value = unescape(raw)
            if CHINESE.search(value) and ":L10n." not in name and name != "Title":
                problems.append(f"{path.name}:{n} untranslated XAML attribute {name}")
            check(path, n, value)

for path in sorted(APP.glob("*.cs")):
    for n, line in enumerate(path.read_text(encoding="utf-8-sig").splitlines(), 1):
        if line.lstrip().startswith("//"):
            continue
        for match in re.finditer(r'"((?:[^"\\]|\\.)*)"', line):
            if "<DataTemplate " in match[1] or "xmlns" in match[1]:
                for value in re.findall(r"(?:Content|Text|Header)='([^']+)'", match[1]):
                    check(path, n, unescape(value))
                continue
            try:
                value = json.loads(match[0])
            except json.JSONDecodeError:
                value = match[1]
            prefix = line[:match.start()]
            if CHINESE.search(value) and (prefix.endswith("$") or
                    re.search(r"\b(?:Content|Text|Header|Title|PlaceholderText)\s*=\s*$", prefix)):
                problems.append(f"{path.name}:{n} use L10n.T / L10n.F for the displayed value")
            check(path, n, value)

columns = ROOT / "crates/music-tag-core/src/columns.json"
for i, item in enumerate(json.loads(columns.read_text(encoding="utf8")), 1):
    check(columns, i, item["title"])

if problems:
    sys.exit("\n".join(problems))
print(f"WinUI localization checked {len(seen)} distinct source keys and {len(english)} English templates.")
