"""Read-only release checks for GitHub Actions. This script never publishes anything."""
from collections import Counter
from hashlib import file_digest
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import time
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]
VERSION = PACKAGE["version"]
TAG = f"v{VERSION}"
REPO = PACKAGE["repository"].removeprefix("https://github.com/")
WIN = f"Riffden-{VERSION}-win-x64.zip"
LINUX = "MusicTag-Linux-x64.tar.gz"
FILES = {f + suffix for f in (WIN, LINUX) for suffix in ("", ".sha256")}
DOCUMENTS = {
    "LICENSE": "LICENSE",
    "COPYRIGHT.md": "COPYRIGHT.md",
    "COPYRIGHT.en.md": "COPYRIGHT.en.md",
    "PRIVACY.md": "PRIVACY.md",
    "THIRD-PARTY-NOTICES.txt": "scripts/THIRD-PARTY-NOTICES.txt",
    "skills/riffden/SKILL.md": "skills/riffden/SKILL.md",
    "skills/riffden/references/usage.md": "skills/riffden/references/usage.md",
}


def digest(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def audit():
    assert PACKAGE["repository"] == "https://github.com/SnowBall-Bqiu/riffden"
    baseline = (ROOT / "docs/riffden-audit-2026-12-26.md").read_text(encoding="utf-8")
    report = (ROOT / "docs/riffden-fixes-2026-12-27.md").read_text(encoding="utf-8")
    original = re.findall(r"^\| ([FRUMSD]\d{2}) \| (P\d)\b", baseline, re.M)
    repaired = re.findall(r"^\| ([FRUMSD]\d{2}) \|", report, re.M)
    planned = re.findall(r"^\| ([ABC]\d{2}) \|", report, re.M)
    assert len(original) == len(repaired) == len(set(repaired)) == 95
    assert {k for k, _ in original} == set(repaired)
    assert Counter(p for _, p in original) == {"P0": 3, "P1": 37, "P2": 48, "P3": 7}
    assert len(planned) == len(set(planned)) == 31
    assert set(planned) == {f"{group}{n:02d}" for group, size in zip("ABC", (8, 7, 16))
                            for n in range(1, size + 1)}
    print("PASS all 95 original IDs and 31 planned items have distinct records in the resolution table")
    notes = (ROOT / f"docs/releases/{TAG}.md").read_text(encoding="utf-8")
    for name in FILES:
        assert f"https://github.com/{REPO}/releases/download/{TAG}/{name})" in notes, name
    for term in ("vinlxc", "mailto:report@bqiu.net", "AGPL-3.0-only", "COPYRIGHT.md", "COPYRIGHT.en.md"):
        assert term in notes, term
    print(f"PASS bilingual release links for {TAG}")


def documents(read, linux):
    files = DOCUMENTS.copy()
    if linux:
        files["README.md"] = "scripts/linux-usage.md"
    for name, source in files.items():
        assert read(name) == (ROOT / source).read_bytes(), name
    assert read("DEPENDENCIES.txt").startswith(b"Rust dependencies")
    for component in ("TagLib/COPYING.LGPL", "TagLib/COPYING.MPL", "utfcpp/LICENSE",
                      "zlib/LICENSE", "OpenCC/THIRD_PARTY_NOTICES.md"):
        assert read("licenses/" + component).strip(), component


def bundles(folder):
    assert {file.name for file in folder.iterdir()} == FILES
    summary = ["| Asset | Bytes | SHA-256 |", "| --- | ---: | --- |"]
    for name in sorted(FILES):
        path = folder / name
        value = digest(path)
        record = {"asset": name, "bytes": path.stat().st_size, "sha256": value}
        print(json.dumps(record), flush=True)
        summary.append(f"| `{name}` | {path.stat().st_size} | `{value}` |")
        if name in (WIN, LINUX):
            assert (folder / f"{name}.sha256").read_text(encoding="ascii").split() == [value, name]
    with zipfile.ZipFile(folder / WIN) as archive:
        assert archive.testzip() is None
        documents(archive.read, False)
        for executable in ("MusicTag.WinUI.exe", "music-tag-cli.exe", "music_tag_core.dll", "music_tag_native.dll"):
            assert archive.getinfo(executable).file_size > 0
        print("Windows ZIP files:", len(archive.namelist()))
    with tarfile.open(folder / LINUX, "r:gz") as archive:
        root = "MusicTag-Linux-x64/"
        documents(lambda name: archive.extractfile(root + name).read(), True)
        assert archive.getmember(root + "music-tag-cli").mode & 0o111
        assert archive.getmember(root + "libmusic_tag_native.so").size > 0
        print("Linux archive files:", sum(item.isfile() for item in archive))
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
            out.write("\n".join(summary) + "\n")
    print("PASS both checksums, package entry points, notices, component licenses and Skill documents")


def published(folder):
    """Verify a release after the tag is updated. Only query GitHub and fetch public bytes."""
    assert os.environ["GITHUB_REF"] == "refs/tags/" + TAG
    assert os.environ["GITHUB_REPOSITORY"] == REPO
    sha = os.environ["GITHUB_SHA"]
    assert re.fullmatch("[0-9a-f]{40}", sha)
    folder.mkdir()
    # Keep the read-only API token in gh. Asset downloads are anonymous.
    def api(route):
        return json.loads(subprocess.check_output(["gh", "api", f"repos/{REPO}/{route}"]))

    def check_release():
        ref = api("git/ref/tags/" + TAG)["object"]
        assert ref["type"] == "commit" and ref["sha"] == sha, "Unexpected release commit"
        release = api("releases/latest")
        assert release["tag_name"] == TAG and not release["draft"] and not release["prerelease"]
        assert f"/commit/{sha}" in release["body"]
        assets = {a["name"]: a for a in release["assets"]}
        assert set(assets) == FILES and len(release["assets"]) == len(FILES)
        return release, assets

    for attempt in range(8):
        try:
            data, assets = check_release()
            break
        except (AssertionError, subprocess.CalledProcessError):
            if attempt == 7:
                raise
            time.sleep(10)
    for name in sorted(FILES):
        meta = assets[name]
        link = f"https://github.com/{REPO}/releases/download/{TAG}/{name}"
        assert meta["state"] == "uploaded" and meta["browser_download_url"] == link
        assert link in data["body"] and 0 < meta["size"] < 300 * 1024 * 1024
        path = folder / name
        for attempt in range(4):
            try:
                subprocess.run(
                    ["curl", "--proto", "=https", "--proto-redir", "=https", "--fail", "--silent",
                     "--show-error", "--location", "--max-time", "90", "--output", path, link],
                    env={k: v for k, v in os.environ.items() if k != "GH_TOKEN"}, check=True,
                )
                assert path.stat().st_size == meta["size"] and "sha256:" + digest(path) == meta["digest"], name
                break
            except (AssertionError, subprocess.CalledProcessError):
                if attempt == 3:
                    raise
                time.sleep(10)
        if name in (WIN, LINUX):
            assert digest(path) in data["body"], "Public checksum differs from the CI package"
    print(f"PASS {TAG} release commit {sha} and four public asset digests")


if __name__ == "__main__":
    if not __debug__ or not re.fullmatch(r"\d+\.\d+\.\d+", VERSION):
        raise SystemExit("Enable assertions and use a three-part workspace version")
    if sys.argv[1:] == ["audit"]:
        audit()
    elif len(sys.argv) == 3 and sys.argv[1] in ("bundles", "published"):
        path = Path(sys.argv[2])
        if sys.argv[1] == "published":
            published(path)
        bundles(path)
    else:
        raise SystemExit("Use audit, bundles FOLDER or published FOLDER")
