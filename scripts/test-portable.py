"""Offline end-to-end checks shared by the Windows and Linux x64 releases."""
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import wave
import zlib

import receipt_schema


def png(color):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">2I5B", 64, 48, 8, 2, 0, 0, 0)
    pixels = (b"\0" + color * 64) * 48
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b"")


def test_release(work, exe, tak_fixture, mp3_fixture):
    # Canonical text from https://www.gnu.org/licenses/agpl-3.0.txt
    license_text = (exe.parent / "LICENSE").read_bytes().replace(b"\r\n", b"\n")
    assert hashlib.sha256(license_text).hexdigest() == "0d96a4ff68ad6d4b6f1f30f713b18d5184912ba8dd389f86aa7710db079abcb0"
    notices = (exe.parent / "THIRD-PARTY-NOTICES.txt").read_text(encoding="utf-8")
    assert "AGPL-3.0-only" in notices and "music-tag-taglib" in notices
    for filename in ("COPYRIGHT.md", "COPYRIGHT.en.md", "PRIVACY.md"):
        text = (exe.parent / filename).read_text(encoding="utf-8-sig")
        assert "mailto:report@bqiu.net" in text
        if filename.startswith("COPYRIGHT"):
            assert "AGPL-3.0-only" in text and "vinlxc" in text and "11347744.html" in text
    assert "report@bqiu.net" in notices
    skill = (exe.parent / "skills/riffden/SKILL.md").read_text(encoding="utf-8-sig")
    assert "report@bqiu.net" in skill and "先告知用户" in skill
    print("PASS AGPL-3.0-only license and component notices, third-party content and contact", flush=True)
    specs = {}
    checked = set()

    def run(*args, payload=None, code=0):
        command = [exe, "--mode", "headless", "--data-dir", work / "状态", *args]
        if payload is not None:
            command.extend(["--input", "-"])
        result = subprocess.run(command, cwd=work, input=json.dumps(payload) if payload else "",
                                capture_output=True, encoding="utf-8", timeout=30)
        assert result.returncode == code, (args, result.returncode, result.stdout[:1000], result.stderr[:300])
        reply = json.loads(result.stdout)
        if specs:
            name = args[0] if args[0] in specs else " ".join(args[:2])
            receipt_schema.validate(specs[name], reply, checked)
        return reply.get("data", reply)

    schema = run("schema")["commands"]
    specs = receipt_schema.catalog(schema)
    print("Commands", len(schema), "available", sum(c.get("available", True) for c in schema), flush=True)
    for name in ("batch apply", "rename apply", "online reference-resolve", "cover search", "tags redecode"):
        assert next(c.get("available", True) for c in schema if c["command"] == name)
    legacy = work / "旧版"
    legacy.mkdir()
    (legacy / "MusicTag.config").write_text(
        '<configuration><userSettings><MusicTag>'
        '<setting name="ConnectorsArtists"><value> &amp; </value></setting>'
        '<setting name="LyricDownload_DeleteHeadTag"><value>True</value></setting>'
        '</MusicTag></userSettings></configuration>', encoding="utf-8")
    assert run("migration", "import", legacy)["settings_imported"] > 0
    assert run("migration", "import", legacy)["settings_imported"] == 0
    run("settings", "set", payload={"settings": {"online_search_limit": 3, "online_provider_search_limits": {"itunes": 2}}})
    settings = run("settings", "get")
    assert settings["artist_connector"] == " & "
    assert settings["online_search_limit"] == 3 and settings["online_provider_search_limits"]["itunes"] == 2
    assert settings["auto_match_options"]["lyric_cleanup"]["remove_headers"]
    songs = [work / f"样本 {i}.wav" for i in range(3)]
    for path in songs:
        with wave.open(str(path), "wb") as out:
            out.setparams((1, 2, 8000, 0, "NONE", ""))
            out.writeframes(bytes(range(250)) * 64)
    original = songs[0].read_bytes()
    saved = run("tags", "set", *songs, "--set", "TITLE=共同标题")
    songs[-1].write_bytes(original + b"outside")
    partial = run("batch", "undo", saved["operation_id"], code=3)
    assert len(partial["succeeded"]) == 2 and len(partial["failed"]) == 1 and partial["failed"][0]["message"]
    assert songs[-1].read_bytes() == original + b"outside"
    assert all(path.read_bytes() == original for path in songs[:2])
    untouched = work / "未配对.wav"
    untouched.write_bytes(original)
    songs = songs[:2]
    images = [png(b"\xff\0\0"), png(b"\0\0\xff")]
    pictures = []
    for i, path in enumerate(songs):
        path.with_suffix(".png").write_bytes(images[i])
        pictures.append(run("cover", "import", path.with_suffix(".png")))
        path.with_suffix(".lrc").write_bytes(f"[ar:A]\n\n[00:01.00]歌词{i}".encode(["utf-8-sig", "utf-16le"][i]))
        run("tags", "set", path, payload={"updates": {
            "TITLE": ["过滤" if i else "标题"], "ARTIST": ["过滤" if not i else "乙", "丙"],
            "ALBUMARTIST": ["专辑作者"], "TRACKNUMBER": ["7"], "COMMENT": ["备注"]},
            "pictures": [pictures[i]]})
    total = run("scan", *songs, "--file-field", "artist", "--query", "过滤")["totals"]
    assert total == {"scanned": 2, "count": 1, "duration_ms": 1000, "file_size_bytes": songs[0].stat().st_size}, total
    assert run("scan", *songs, "--query", "过滤")["totals"]["count"] == 2
    assert run("tags", "read", songs[0])["tags"]["ARTIST"] == ["过滤", "丙"]
    artist_name = run("rename", "preview", songs[0], "--pattern", "{artist}")[0]
    assert Path(artist_name["to"]).stem == "过滤 & 丙", artist_name
    missing = run("batch", "preview", *songs, untouched, "--operation", "lyrics_import", code=3)
    assert len(missing["items"]) == 2 and missing["failed"][0]["code"] == "lyrics_not_found"
    assert run("batch", "preview", untouched, "--operation", "cover_export", code=1)["failed"]
    bad = untouched.with_suffix(".lrc")
    bad.write_bytes(b"\xffinvalid")
    assert run("batch", "preview", untouched, "--operation", "lyrics_import", "--encoding", "utf-8", code=1)["failed"]
    bad.write_bytes("[00:01.00]汉字".encode("gb18030"))
    assert run("lyrics", "import", bad, "--encoding", "gb18030")["text"] == "[00:01.00]汉字"
    if sys.platform == "linux":
        bad.with_suffix(".LRC").write_bytes(bad.read_bytes())
        ambiguous = run("batch", "preview", untouched, "--operation", "lyrics_import", code=1)
        assert ambiguous["failed"][0]["code"] == "ambiguous_lyrics"
    picture = {"picture": pictures[0]}
    full = work / "原图.png"
    run("cover", "export", full, payload=picture)
    assert full.read_bytes() == images[0]
    scaled = run("cover", "resize", "--format", "auto", "--max-dimension", "32", payload=picture)
    assert scaled["mime_type"] == "image/png" and struct.unpack(">II", bytes(scaled["data"][16:24])) == (32, 24)
    run("cover", "resize", "--max-bytes", "1", payload=picture, code=1)
    assert full.read_bytes() == images[0]
    back = {**pictures[1], "picture_type": 4, "description": "back"}
    run("tags", "set", untouched, payload={"pictures": [pictures[0], back]})
    multiple = run("tags", "read", untouched)["pictures"]
    assert len(multiple) == 2 and multiple[1] == back
    resize_one = {"operation": "cover_resize", "picture_index": 0, "max_dimension": 32, "format": "jpeg"}
    preview = run("batch", "preview", untouched, payload=resize_one)
    run("batch", "apply", payload={**resize_one, "items": preview["items"]})
    multiple = run("tags", "read", untouched)["pictures"]
    assert multiple[0]["mime_type"] == "image/jpeg" and multiple[1] == back
    print("PASS indexed cover resize preserves the unselected back cover", flush=True)

    def media(operation, **options):
        request = {"operation": operation, **options}
        before = [p.read_bytes() for p in songs]
        preview = run("batch", "preview", *songs, payload=request)
        assert not preview["failed"] and len(preview["items"]) == 2, preview
        assert [p.read_bytes() for p in songs] == before
        result = run("batch", "apply", payload={**request, "items": preview["items"]})
        assert len(result["succeeded"]) == 2 and not result["failed"], result
        return result

    media("lyrics_import")
    media("lyrics_transform", operations=["remove_headers", "remove_timestamps", "remove_blank_lines"])
    export = work / "导出"
    export.mkdir()
    media("lyrics_export", directory=str(export), encoding="utf-8")
    media("cover_export", directory=str(export))
    for operation in ("lyrics_export", "cover_export"):
        occupied = run("batch", "preview", *songs, "--operation", operation, "--directory", export, code=1)
        assert len(occupied["failed"]) == 2 and not occupied["items"]
    for i, path in enumerate(songs):
        assert (export / path.with_suffix(".lrc").name).read_text(encoding="utf-8-sig").strip() == f"歌词{i}"
        assert (export / path.with_suffix(".png").name).read_bytes() == images[i]
    resized = media("cover_resize", max_dimension=32, format="jpeg", quality=80)
    output = [run("tags", "read", p)["pictures"][0] for p in songs]
    assert output[0]["data"] != output[1]["data"] and all(p["mime_type"] == "image/jpeg" for p in output)
    assert len(run("batch", "undo", resized["operation_id"])["succeeded"]) == 2
    assert len(run("batch", "undo", resized["operation_id"])["skipped"]) == 2
    assert len(run("tags", "history", songs[0])) >= 2
    for i, path in enumerate(songs):
        assert run("tags", "read", path)["pictures"][0]["data"] == pictures[i]["data"]
    print("PASS settings, migration, filtering, statistics, conflicts, history, per-track lyrics and artwork", flush=True)

    template = "{track:02} {albumartist} {comment}"
    occupied = work / "07 专辑作者 备注.wav"
    occupied.write_bytes(b"taken")
    for flag, move in [("--no-sidecars", False), ("--sidecars", True)]:
        preview = run("rename", "preview", *songs, "--pattern", template, "--number-conflicts", flag)
        targets = [Path(row["to"]) for row in preview]
        assert len(set(targets)) == 2 and all(t.name.startswith(occupied.stem) and t != occupied for t in targets), targets
        operation = run("rename", "apply", flag, payload={"items": preview})["operation_id"]
        for old, new in zip(songs, targets):
            assert new.exists() and not old.exists()
            for suffix in [".lrc", ".png"]:
                assert new.with_suffix(suffix).exists() == move and old.with_suffix(suffix).exists() != move
        if move:
            songs[0].write_bytes(b"protected")
            partial = run("batch", "undo", operation, code=3)
            assert len(partial["failed"]) == len(partial["succeeded"]) == 1
            assert songs[0].read_bytes() == b"protected" and songs[1].is_file()
            songs[0].unlink()
        undo = run("batch", "undo", operation)
        assert not undo["failed"] and not undo["remaining"]
        assert all(p.is_file() and p.with_suffix(".lrc").is_file() and p.with_suffix(".png").is_file() for p in songs)
        assert occupied.read_bytes() == b"taken"
    run("online", "reference-set", songs[0], "--provider", "itunes", "--id", "123")
    assert run("online", "reference", songs[0])["reference"]["id"] == "123"
    run("online", "reference-set", songs[0], "--clear")
    assert run("online", "reference", songs[0])["reference"] is None
    assert run("tags", "read", songs[0])["tags"]["COMMENT"] == ["备注"]
    match = {"text": "🎶歌 Song song", "find": "song", "case_sensitive": False}
    assert [m["start_utf16"] for m in run("lyrics", "find", payload=match)["matches"]] == [4, 9]
    assert run("lyrics", "transform", payload={**match, "operation": "replace", "replacement": "词", "match_index": 1})["text"] == "🎶歌 Song 词"
    candidate = {"provider": "itunes", "id": "fixture", "title": "歌", "artists": ["甲"], "album": "专辑",
                 "lyrics": "[ar:A]\n[00:01.10]后台\n", "translated_lyrics": "[00:01.10]汉字"}
    plan = run("online", "preview", payload={"candidate": candidate, "lyric_translation_mode": "same_line",
        "field_options": {"LYRICS": {"enabled": True, "write_mode": "tag", "overwrite": True}},
        "lyric_cleanup": {"translation_script": "traditional", "remove_timestamps": True, "remove_headers": True, "remove_blank_lines": True}})
    assert plan["updates"]["LYRICS"] == ["后台 / 漢字"], plan
    print("PASS rename templates, numbering, sidecars on/off, retry, references, lyrics and translation", flush=True)

    tak = work / "样本.tak"
    data = tak_fixture.read_bytes()
    tak.write_bytes(data)
    assert run("tags", "read", tak)["tags"] == {}
    run("tags", "set", tak, payload={"updates": {"TITLE": ["启航"], "ARTIST": ["保留"]}, "pictures": [pictures[0]]})
    assert run("tags", "read", tak)["tags"]["TITLE"] == ["启航"]
    run("tags", "clear", tak, "--tag", "TITLE")
    read = run("tags", "read", tak)
    assert read["tags"] == {"ARTIST": ["保留"]} and read["pictures"][0]["data"] == pictures[0]["data"]
    assert tak.read_bytes().startswith(data) and images[0] in tak.read_bytes()[len(data):]
    run("tags", "clear", tak)
    assert not run("tags", "read", tak)["tags"] and tak.read_bytes() == data
    for invalid in (data[:len(data)//2], original):
        tak.write_bytes(invalid)
        run("tags", "read", tak, code=1)
        assert tak.read_bytes() == invalid
    mp3 = work / "修复.mp3"
    audio = mp3_fixture.read_bytes()
    if audio.startswith(b"ID3"):
        audio = audio[10 + sum(n << shift for n, shift in zip(audio[6:10], (21, 14, 7, 0))):]
    frames = b"".join(key + struct.pack(">I", len(value)) + b"\0\0" + value for key, value in
                      [(b"TIT2", b"\x03" + "启航".encode("gb18030")), (b"TPE1", b"\x03Artist")])
    mp3.write_bytes(b"ID3\x04\0\0\0\0\0" + bytes([len(frames)]) + frames + audio)
    assert run("tags", "read", mp3)["tags"].get("TITLE") != ["启航"]
    items = run("tags", "redecode", mp3, "--field", "TITLE", "--original-bytes", "--to-encoding", "gb18030")
    assert items[0]["updates"] == {"TITLE": ["启航"]}
    run("tags", "apply", payload={"items": items})
    tags = run("tags", "read", mp3)["tags"]
    assert tags["TITLE"] == ["启航"] and tags["ARTIST"] == ["Artist"]
    receipt_schema.report(checked)
    print("PASS TAK tags, artwork, encoded payload, malformed inputs and MP3 original-byte repair")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        test_release(Path(directory), *(Path(arg).resolve() for arg in sys.argv[1:]))
