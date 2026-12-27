"""Verify a packaged CLI on four FLAC copies and the synthetic v1 settings.

Usage: python -u scripts/test-release-fixtures.py CLI synthetic.tak TAGLIB_TEST_DATA
Uses only fixtures in the checkout and temporary copies. No network calls.
"""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
Release = runpy.run_path(str(HERE / "test-protection.py"))["Release"]
png = runpy.run_path(str(HERE / "test-portable.py"))["png"]


def checkout_path(path):
    resolved = Path(path).resolve(strict=True)
    if not resolved.is_relative_to(ROOT):
        raise ValueError("Release checks require inputs inside the checkout")
    return resolved


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


class FixtureProbe(Release):
    migration = None

    def data(self, command, *args, payload=None):
        result = super().data(command, *args, payload=payload)
        if command == "migration import" and result["migration_status"] == "imported":
            # One setting can expand into several destinations. Count the
            # original keys once and never log their values or local paths.
            assert self.migration is None
            decisions = {}
            for row in result["decisions"]:
                source, status = row["source"], row["status"]
                assert re.fullmatch(r"[A-Za-z][A-Za-z0-9_]+", source)
                assert not row.get("target") or re.fullmatch(r"[A-Za-z0-9_.]+", row["target"])
                entries = decisions.setdefault(source, [])
                assert all(entry["status"] == status for entry in entries), source
                entries.append({k: row[k] for k in ("status", "target") if row.get(k) is not None})
            counts = Counter(entries[0]["status"] for entries in decisions.values())
            assert len(decisions) == 52
            assert counts == {"adopted": 47, "preserved": 2, "archived": 2, "unsupported": 1}, counts
            self.migration = {"counts": counts, "decisions": decisions}
        return result


def audio_frames(path):
    """Hash the stream after the FLAC metadata blocks independently of TagLib."""
    with path.open("rb") as stream:
        assert stream.read(4) == b"fLaC", path.name
        for _ in range(10000):
            header = stream.read(4)
            assert len(header) == 4, path.name
            stream.seek(int.from_bytes(header[1:], "big"), os.SEEK_CUR)
            if header[0] & 0x80:
                assert stream.tell() < path.stat().st_size, path.name
                return hashlib.file_digest(stream, "sha256").hexdigest()
    raise AssertionError("Missing end of FLAC metadata")


def four_copies(test, sources):
    # The pinned TagLib suite has an untagged file, a sine wave and silence
    # with a one-pixel cover. Create the fourth input on a fresh copy only.
    originals = [checkout_path(sources / name)
                 for name in ("no-tags.flac", "sinewave.flac", "silence-44-s.flac")]
    assert all(p.is_file() and p.parent == sources for p in originals)
    before = [digest(p) for p in originals]
    seed = test.root / "seed.flac"
    shutil.copyfile(originals[0], seed)
    image = test.root / "generated.png"
    image.write_bytes(png(b"\x07\x80\xaf"))
    cover = test.data("cover import", image)
    fields = {"TITLE": ["Before"], "ARTIST": ["甲", "乙"], "ALBUM": ["Fixture"]}
    test.data("tags set", seed, payload={"updates": fields, "pictures": [cover]})
    seeded = test.data("tags read", seed)
    assert all(seeded["tags"][key] == values for key, values in fields.items())
    assert len(seeded["pictures"]) == 1 and seeded["pictures"][0]["data"] == cover["data"]
    assert audio_frames(seed) == audio_frames(originals[0])
    originals.append(seed)
    before.append(digest(seed))
    assert len(set(before)) == 4

    folder = test.root / "副本 测试"
    folder.mkdir()
    copies = []
    for index, source in enumerate(originals):
        copy = folder / f"样本 {index + 1}.flac"
        shutil.copyfile(source, copy)
        assert digest(copy) == before[index] and not copy.samefile(source)
        copies.append(copy)

    def scan(paths, expected):
        result = test.data("scan", *paths, "--recursive")
        assert not result["errors"] and len(result["files"]) == len(expected)
        for path in expected:
            assert sum(path.samefile(item["path"]) for item in result["files"]) == 1, path.name

    for copy in copies:
        scan([copy], [copy])
    scan([folder], copies)
    scan([folder, folder, copies[0]], copies)

    properties = ("format", "duration_ms", "bitrate", "sample_rate", "channels", "bits_per_sample")
    report = []
    for index, copy in enumerate(copies):
        initial = test.data("tags read", copy)
        frames = audio_frames(copy)
        title = f"Riffden regression 中文 🎵 {index + 1}"
        saved = test.save(copy, TITLE=title)
        assert not saved["failed"] and not saved["uncertain"] and saved["undo_available"]
        assert len(saved["succeeded"]) == 1 and saved["succeeded"][0]["tag_saved"]
        edited = test.data("tags read", copy)
        assert edited["tags"]["TITLE"] == [title] and digest(copy) != before[index]
        assert all(edited["tags"].get(k) == v for k, v in initial["tags"].items() if k != "TITLE")
        assert all(edited[k] == initial[k] for k in properties)
        assert edited["pictures"] == initial["pictures"] and audio_frames(copy) == frames
        test.data("tags undo", copy)
        restored = test.data("tags read", copy)
        assert all(restored[k] == initial[k] for k in (*properties, "tags", "pictures"))
        assert digest(copy) == before[index] and copy.read_bytes() == originals[index].read_bytes()
        report.append({"index": index + 1, "properties_preserved": True, "pictures_preserved": True,
                       "audio_frames_preserved": True, "audio_frames_sha256": frames,
                       "source_sha256": before[index], "restored_sha256": digest(copy), "restored": True})
    assert [digest(path) for path in originals] == before
    return report


def main(cli, tak, sources):
    assert cli.is_file() and tak.is_file() and tak.name == "synthetic.tak" and sources.is_dir()
    with tempfile.TemporaryDirectory(prefix="riffden-fixtures-", dir=ROOT) as temp:
        work = Path(temp)
        os.environ["RIFFDEN_CREDENTIAL_DIR"] = str(work / "credentials")
        os.environ.pop("MUSIC_TAG_NATIVE_PATH", None)
        test = FixtureProbe(cli, work)
        test.settings(network_choice="local")
        copies = four_copies(test, sources)
        print("PASS four FLAC copies, scan deduplication, metadata, audio frames and byte-exact undo", flush=True)
        # Reuse the migration suite including preview drift, repeated imports,
        # persisted setting values, invalid inputs and credential isolation.
        test.preferences(tak)
        assert test.migration is not None
        print(json.dumps({"cli_sha256": digest(cli), "fixture_type": "taglib_and_synthetic",
                          "copies": copies, "originals_unchanged": True, "single_files": len(copies),
                          "deduplicated_scan": len(copies), "legacy_migration": test.migration,
                          "calls": test.calls}, sort_keys=True, separators=(",", ":")), flush=True)


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run without -O. The checks require Python assertions.")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=checkout_path)
    parser.add_argument("tak", type=checkout_path)
    parser.add_argument("sources", type=checkout_path)
    args = parser.parse_args()
    main(args.cli, args.tak, args.sources)
