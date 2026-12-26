"""Release matrix. Arguments: CLI, TagLib 2.3.2 tests/data, synthetic.tak.

Run --independent with Mutagen 1.47.0 to verify raw frames in addition to
Riffden's own readback. Only fixture copies in a new directory are modified.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import runpy
import sys
import tempfile

here = Path(__file__).resolve().parent
Release = runpy.run_path(str(here / "test-protection.py"))["Release"]
png = runpy.run_path(str(here / "test-portable.py"))["png"]
SAMPLES = [
    "lame_cbr.mp3", "empty1s.aac", "no-tags.flac", "empty.ogg", "correctness_gain_silent_output.opus",
    "no-tags.m4a", "mac-399.ape", "click.wv", "click.mpc", "silence-1.wma", "empty10ms.dsf", "empty10ms.dff",
    "empty.tta", "empty.aiff", "empty.wav", "synthetic.tak", "noise.aif", "alaw.aifc", "no-tags.mp4",
]


def samples(test):
    def picture(color, role, description):
        image = test.root / "source.png"
        image.write_bytes(png(color))
        return dict(test.data("cover import", image), picture_type=role, description=description)

    single = picture(b"\0\0\xff", 3, "")
    front = picture(b"\0\xaf\x02", 3, "正面")
    back = picture(b"\xff\0\0", 4, "背面")
    return {
        "twelve": {"updates": {"TITLE": ["测试"], "ARTIST": ["甲", "乙"], "ALBUM": ["示例"], "DATE": ["2020"],
                              "TRACKNUMBER": ["7"], "DISCNUMBER": ["2"], "GENRE": ["Pop"], "COMMENT": ["foo; bar"],
                              "ALBUMARTIST": ["团体"], "COMPOSER": ["作曲"], "LYRICIST": ["作词"], "LYRICS": ["一\n二"]}},
        "lyrics": {"updates": {"LYRICS": ["一\n二"]}},
        "artist": {"updates": {"ARTIST": ["甲", "乙"]}},
        "reference": {"updates": {"RIFFDEN_TRACK_REFERENCE": ['{"provider":"itunes","id":"1234"}']}},
        "cover": {"pictures": [single]},
        "title": {"updates": {"TITLE": ["标题"]}},
        "date": {"updates": {"DATE": ["2024-03-17"]}},
        "track": {"updates": {"TRACKNUMBER": ["03/12"], "DISCNUMBER": ["01/02"]}},
        "slash": {"updates": {"ARTIST": ["A/B"], "TITLE": ["demo / song"]}},
        "unicode": {"updates": {"TITLE": ["标记 🥁 かきくけこ "], "COMMENT": ["a;b\nline2"]}},
        "pictures": {"pictures": [front, back]},
        "untyped": {"pictures": [dict(front, description=""), dict(back, description="")]},
        "multi": {"updates": {"ALBUMARTIST": ["Artist 1", "Artist 2"], "GENRE": ["Pop", "Folk"],
                              "COMPOSER": ["A", "B"], "LYRICIST": ["X", "Y"]}},
    }


def release_matrix(test, sources, tak):
    cases = samples(test)
    expected = sorted(test.data("info")["supported_extensions"])
    assert sorted(name.split(".")[-1] for name in SAMPLES) == expected
    failures = []
    for name in SAMPLES:
        track = test.root / name
        mp4 = track.suffix in (".mp4", ".m4a")
        source = tak if track.suffix == ".tak" else sources / ("no-tags.m4a" if name == "no-tags.mp4" else name)
        original = source.read_bytes()
        before = sha256(original).digest()
        completed = 0
        for group, payload in cases.items():
            track.write_bytes(original)
            updates = payload.get("updates", {})
            if mp4 and group == "track":
                row, = test.data("tags preview", track, payload=payload)["items"]
                updates = {"TRACKNUMBER": ["3/12"], "DISCNUMBER": ["1/2"]}
                assert row["updates"] == updates and len(row["warnings"]) >= 2
                assert set(row["capabilities"]["numeric_pairs"]) == set(updates)
            result = test.call("tags set", track, payload=payload)
            if result["exit"]:
                assert sha256(track.read_bytes()).digest() == before, (group, name, "failed and changed source")
                failures.append((name, group, (result.get("data", {}).get("failed") or [result.get("error")])[0]))
                continue
            data = result["data"]
            assert data["succeeded"][0]["tag_saved"] and data["undo_available"], (group, name)
            saved = test.data("tags read", track)
            assert "capabilities" in saved, name
            for key, values in updates.items():
                assert saved["tags"].get(key) == values, (name, group, key, saved["tags"].get(key))
            if "pictures" in payload:
                assert len(saved["pictures"]) == len(payload["pictures"]), (group, name)
                for actual, expected_pic in zip(saved["pictures"], payload["pictures"]):
                    assert actual["mime_type"] == "image/png" and actual["data"] == expected_pic["data"]
                    if not mp4:
                        assert actual["picture_type"] == expected_pic["picture_type"]
                        assert actual["description"] == expected_pic["description"]
            if group == "reference":
                assert test.data("online reference", track)["reference"] == {"provider": "itunes", "id": "1234"}
            if group == "cover" and track.suffix in (".ape", ".wv", ".mpc", ".tak"):
                rows = test.data("batch preview", track, "--operation", "cover_export")["items"]
                test.data("batch apply", payload={"operation": "cover_export", "items": rows})
                image = track.with_suffix(".png")
                assert test.data("cover import", image)["data"] == payload["pictures"][0]["data"]
                image.unlink()
            test.data("batch undo", data["operation_id"])
            assert sha256(track.read_bytes()).digest() == before, (group, name, "undo differs")
            completed += 1
        assert sha256(source.read_bytes()).digest() == before
        print(f"Matrix {track.suffix}: {completed}/{len(cases)} written, reread and restored", flush=True)
    if failures:
        for failure in failures:
            print("FAIL", failure, file=sys.stderr)
        raise AssertionError(f"{len(failures)} format cases failed")
    print(f"PASS matrix {len(SAMPLES) * len(cases)} cases on {sys.platform}", flush=True)


def independent(test, sources, tak):
    import mutagen
    from mutagen.apev2 import APEv2
    from mutagen.asf import ASF
    from mutagen.id3 import ID3, COMM, USLT, POPM, PRIV, UFID, TXXX, TIT2, delete
    from mutagen.mp4 import MP4

    def extras(tags):
        return sorted((key, frame.pprint()) for key, frame in tags.items() if key != "TIT2")

    track = test.root / "independent.mp3"
    total = 0
    for version in (3, 4):
        for amount in (1, 2):
            for described in (False, True):
                track.write_bytes((sources / "lame_cbr.mp3").read_bytes())
                delete(track)
                tags = ID3()
                tags.add(TIT2(encoding=1, text=["original"]))
                tags.add(PRIV(owner="test", data=b"private-metadata"))
                tags.add(UFID(owner="fixture", data=b"unique-source-7"))
                tags.add(POPM(email="a@example.invalid", rating=201, count=12))
                tags.add(TXXX(encoding=1, desc="custom", text=["private value"]))
                for i, language in enumerate(("eng", "zho")[:amount]):
                    desc = f"variant {i}" if described else ""
                    tags.add(COMM(encoding=1, lang=language, desc=desc, text=["comment " + language]))
                    tags.add(USLT(encoding=1, lang=language, desc=desc, text="test " + language))
                tags.save(track, v2_version=version, v1=0)
                before = track.read_bytes()
                reference = ID3(track, translate=False, load_v1=False)
                receipt = test.data("tags set", track, "--id3v2-version", version, "--set", "TITLE=new")
                saved = ID3(track, translate=False, load_v1=False)
                assert saved["TIT2"].text == ["new"] and saved.version[1] == version
                assert extras(saved) == extras(reference), (version, amount, extras(saved), extras(reference))
                assert track.read_bytes()[-128:-125] != b"TAG"
                test.data("batch undo", receipt["operation_id"])
                assert track.read_bytes() == before
                total += 1
    for scope in ("primary", "sync", "remove_legacy"):
        track.write_bytes((sources / "lame_cbr.mp3").read_bytes())
        delete(track)
        tags = ID3()
        tags.add(TIT2(encoding=3, text=["first"]))
        tags.save(track, v2_version=4, v1=0)
        ape = APEv2()
        ape["Title"] = "second"
        ape["Unrelated"] = "keep"
        ape.save(track)
        test.data("tags set", track, "--set", "TITLE=new", "--mp3-layers", scope)
        assert ID3(track)["TIT2"].text == ["new"]
        if scope == "remove_legacy":
            assert b"APETAGEX" not in track.read_bytes()
        else:
            tagged = APEv2(track)
            assert str(tagged["Title"]) == ("second" if scope == "primary" else "new")
            assert str(tagged["Unrelated"]) == "keep"
            test.data("tags clear", track, "--tag", "TITLE", "--mp3-layers", "sync")
            assert "Title" not in APEv2(track) and str(APEv2(track)["Unrelated"]) == "keep"
        total += 1
    for length in (52, 53, 54):
        track = test.root / f"case{length}.tak"
        track.write_bytes(tak.read_bytes())
        initial = APEv2()
        initial["Title"] = "x" * length
        initial.save(track)
        assert len(track.read_bytes()) - tak.stat().st_size == length + 78
        test.save(track, ARTIST="other")
        assert str(APEv2(track)["Title"]) == "x" * length and str(APEv2(track)["Artist"]) == "other"
        test.data("tags clear", track, "--clear-all")
        assert track.read_bytes() == tak.read_bytes()
        total += 1
    track = test.root / "numeric.m4a"
    track.write_bytes((sources / "no-tags.m4a").read_bytes())
    test.save(track, TRACKNUMBER="03/12", DISCNUMBER="02/4")
    saved = MP4(track)
    assert saved["trkn"] == [(3, 12)] and saved["disk"] == [(2, 4)]
    total += 1
    track = test.root / "values.wma"
    track.write_bytes((sources / "silence-1.wma").read_bytes())
    test.data("tags set", track, payload={"updates": {"ARTIST": ["A", "B", "C"], "COMPOSER": ["X", "Y"]}})
    test.data("online reference-set", track, "--provider", "itunes", "--id", "12345")
    saved = ASF(track)
    assert sorted(str(v) for v in saved["Author"]) == ["A", "B", "C"]
    assert sorted(str(v) for v in saved["WM/Composer"]) == ["X", "Y"]
    assert json.loads(str(saved["RIFFDEN_TRACK_REFERENCE"][0])) == {"provider": "itunes", "id": "12345"}
    assert test.read(track)["ARTIST"] == ["A", "B", "C"]
    total += 1
    print(f"PASS {total} independent checks with Mutagen {mutagen.version_string}", flush=True)


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run without -O. The checks require Python assertions.")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("sources", type=Path)
    parser.add_argument("tak", type=Path)
    parser.add_argument("--independent", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="riffden-matrix-") as directory:
        root = Path(directory).resolve()
        os.environ["RIFFDEN_CREDENTIAL_DIR"] = str(root / "private")
        probe = Release(args.cli.resolve(strict=True), root)
        check = independent if args.independent else release_matrix
        check(probe, args.sources.resolve(strict=True), args.tak.resolve(strict=True))
