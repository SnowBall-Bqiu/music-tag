"""Positive contracts for the Riffden audit. No network or user files required.

Run against an extracted Windows/Linux release. Keep the original reproducer
independent so that reproducing none of the old bugs is a second acceptance gate.
"""
from contextlib import closing
import json
import os
from pathlib import Path
import runpy
import sqlite3
import stat
import subprocess
import sys
import tempfile

import receipt_schema

audit = runpy.run_path(str(Path(__file__).resolve().parents[1] / "docs/riffden-audit-repro.py"))


class Release(audit["Probe"]):
    def __init__(self, executable, root):
        self.calls = 0
        self.commands = {}
        self.checked = set()
        super().__init__(executable, root)
        commands = self.call("schema")["commands"]
        self.commands = receipt_schema.catalog(commands)
        for name, flag in [("tags read", "--versioned-preview"), ("tags clear", "--clear-all"),
                           ("online preview", "--source-version"), ("batch preview", "--max-bytes"),
                           ("lyrics export", "--overwrite"), ("scan", "--no-use-preferences")]:
            flags = {f.get("flag", "") for f in self.commands[name]["arguments"]}
            assert flag.replace("--no-", "--") in flags, (name, flags)

    def call(self, command, *args, payload=None):
        self.calls += 1
        reply = super().call(command, *args, payload=payload)
        if self.commands and command != "schema":
            name = command.split(maxsplit=2)[2] if command.startswith("--task ") else command
            receipt_schema.validate(self.commands[name], reply, self.checked)
        return reply

    def expect(self, exit_code, command, *args, payload=None):
        reply = self.call(command, *args, payload=payload)
        assert reply["exit"] == exit_code, (command, args, str(reply)[:1000])
        return reply["data"] if reply.get("data") is not None else reply

    def blocked(self, command, *args, payload=None):
        reply = self.call(command, *args, payload=payload)
        assert reply["exit"] in (1, 2, 4), (command, args, str(reply)[:1000])
        return reply["data"] if reply.get("data") is not None else reply

    def db(self):
        path = self.state / "MusicTag.db"
        assert path.is_file()
        return closing(sqlite3.connect(path, timeout=2))

    @staticmethod
    def counts(result, **expected):
        summary = result["summary"]
        assert summary["succeeded"] == summary["written"], result
        assert summary["total"] == sum(expected.values()), result
        assert {k: v for k, v in summary.items() if v and k not in ("total", "succeeded")} == expected, result

    def output_contract(self):
        track = self.sample("清空范围")
        side = track.with_suffix(".lrc")
        original = b"independent"
        side.write_bytes(original)
        for flag in (["--tag", "LYRICS"], ["--clear-all"], []):
            self.settings(save_sidecar_lyrics=False)
            self.save(track, LYRICS="embedded", TITLE="keep")
            self.settings(save_sidecar_lyrics=True)
            old = track.read_bytes()
            plan = self.data("tags clear", track, *flag)
            self.counts(plan, written=1)
            assert self.read(track) == ({"TITLE": ["keep"]} if len(flag) == 2 else {})
            assert side.read_bytes() == original
            self.data("batch undo", plan["operation_id"])
            assert track.read_bytes() == old and side.read_bytes() == original
        for args, changes in [
            (["--tag", "LYRICS", "--clear-all"], None), ([], {"tags": []}),
            ([], {"fields": ["COMMENT"]}), ([], {"updates": {}}),
            (["--tag", "TITLE"], {"clear": True}), ([], {"udpates": {"TITLE": None}}),
        ]:
            self.expect(2, "tags clear", track, *args, payload=changes)
            assert track.read_bytes() == old and side.read_bytes() == original
        for key in ("TITLE", "tItLe", "title"):
            result = self.data("tags set", track, "--set", "TITLE=bad", "--fill-empty-fields", key)
            self.counts(result, unchanged=1)
            assert not result.get("operation_id") and track.read_bytes() == old
        self.expect(2, "tags set", track, "--set", "TITLE=bad", "--fill-empty-fields", "ARTIST")
        assert track.read_bytes() == old
        self.settings(save_sidecar_lyrics=False)
        self.data("tags set", track, "--clear", "LYRICS")
        assert self.read(track) == {"TITLE": ["keep"]}

        image = self.root / "art.png"
        image.write_bytes(audit["image_bytes"]())
        picture = self.data("cover import", image)
        for kind, payload, suffix in [
            ("lyrics", {"text": "ok"}, ".lrc"), ("cover", {"picture": picture}, ".png"),
        ]:
            hidden = (self.root / "disguised").with_suffix(suffix)
            hidden.write_bytes(old)
            for target in (track, hidden):
                before = target.read_bytes()
                self.blocked(kind + " export", target, "--overwrite", payload=payload)
                assert target.read_bytes() == before
            good = side if kind == "lyrics" else image
            before = good.read_bytes()
            self.blocked(kind + " export", good, payload=payload)
            assert good.read_bytes() == before
            self.data(kind + " export", good, "--overwrite", payload=payload)
            if kind == "lyrics":
                assert good.read_text("utf-8-sig") == "ok"
                self.blocked("lyrics export", good, "--overwrite", payload={"text": "  "})
                assert good.read_text("utf-8-sig") == "ok"
            else:
                assert good.read_bytes() == before
        hidden = self.root / "padded.lrc"
        for bad in (b"A" * 512 + b"\0\1", b"\xff\xfe" + b"\0\0" * 120, b"x" * 1024 + b"\x1a\x08"):
            hidden.write_bytes(bad)
            self.blocked("lyrics export", hidden, "--overwrite", payload={"text": "ok"})
            assert hidden.read_bytes() == bad
        hidden.write_bytes("[00:01]旧歌词".encode("utf-16le"))
        self.data("lyrics export", hidden, "--overwrite", payload={"text": "ok"})
        assert hidden.read_text("utf-8-sig") == "ok"
        self.blocked("cover export", image.with_suffix(".jpg"), payload={"picture": picture})
        assert not image.with_suffix(".jpg").exists()

        self.settings(save_sidecar_lyrics=True)
        args = [track, "--set", "LYRICS=sidecar"]
        plan = self.data("tags preview", *args)
        assert plan["items"][0]["exports"][0]["action"] == "conflict"
        current = track.read_bytes()
        side.unlink()
        self.expect(4, "tags set", *args, "--preview-id", plan["preview_id"])
        assert track.read_bytes() == current and not side.exists()
        plan = self.data("tags preview", *args)
        assert plan["items"][0]["exports"][0]["action"] == "create"
        self.settings(history_limit=12)
        self.expect(4, "tags set", *args, "--preview-id", plan["preview_id"])
        assert track.read_bytes() == current and not side.exists()
        side.write_bytes(original)
        plan = self.data("tags preview", *args)
        partial = self.expect(3, "tags set", *args, "--preview-id", plan["preview_id"])
        self.counts(partial, partial=1)
        row, = partial["succeeded"]
        assert row["tag_saved"] and row["exports"][0]["status"] == "failed"
        assert side.read_bytes() == original and self.read(track)["LYRICS"] == ["sidecar"]
        before_retry = track.stat(), track.read_bytes(), self.data("tags history", track)
        side.unlink()
        retried = self.data("batch retry", payload={"items": [row["retry"]]})
        self.counts(retried, written=1)
        assert not retried["succeeded"][0]["tag_saved"] and not retried.get("operation_id")
        assert side.read_text("utf-8-sig") == "sidecar"
        assert os.path.samestat(track.stat(), before_retry[0]) and track.read_bytes() == before_retry[1]
        assert self.data("tags history", track) == before_retry[2]
        self.save(track, TITLE="changed")
        side.unlink()
        self.blocked("batch retry", payload={"items": [row["retry"]]})
        assert not side.exists()
        one, two = (self.sample(f"duplicate/{x}/same") for x in ("a", "b"))
        out = self.root / "outputs"
        self.settings(lyrics_directory=str(out))
        pair = [one.read_bytes(), two.read_bytes()]
        self.blocked("tags preview", one, two, "--set", "LYRICS=hold")
        self.blocked("tags set", one, two, "--set", "LYRICS=hold")
        assert pair == [one.read_bytes(), two.read_bytes()] and not (out / "same.lrc").exists()
        self.settings(lyrics_directory="", save_sidecar_lyrics=False)
        for text in (b"", b"  \n"):
            side.write_bytes(text)
            self.expect(1, "batch preview", track, "--operation", "lyrics_import")
            assert self.read(track)["LYRICS"] == ["sidecar"]
        self.blocked("settings set", payload={"settings": {"lyrics_filename_pattern": "{bogus}"}})
        result = self.data("tags set", one, one, "--set", "TITLE=once")
        self.counts(result, duplicate=1, written=1)
        assert result["skipped"][0]["code"] == "duplicate" and len(result["succeeded"]) == 1
        failed = self.expect(3, "tags set", one, two, self.root / "missing.wav", "--set", "TITLE=once")
        self.counts(failed, written=1, unchanged=1, failed=1)

    def command_contracts(self):
        assert self.data("desktop instances")["instances"] == []
        track = self.sample("額外/張三 - 音樂")
        old = track.read_bytes()
        listing = self.data("text encodings")
        assert listing["encodings"] and listing["presets"]
        converted = self.data("text redecode", "--text", "Ã©", "--from-encoding", "latin1", "--to-encoding", "utf-8")
        assert converted["text"] == "é"
        parsed = self.data("tags from-filename", track, "--pattern", "{artist} - {title}")
        assert parsed[0]["updates"] == {"ARTIST": ["張三"], "TITLE": ["音樂"]}
        by_regex = self.data("tags from-filename", track, "--pattern", r"^(.+) - (.+)$", "--regex",
                             payload={"groups": {"1": "ARTIST", "2": "TITLE"}})
        assert by_regex[0]["updates"] == parsed[0]["updates"]
        saved = self.data("tags apply", payload={"items": by_regex})
        assert self.read(track) == parsed[0]["updates"]
        moved = self.data("rename transform", track, "--operation", "simplified")
        assert Path(moved[0]["to"]).stem == "张三 - 音乐", moved
        done = self.data("rename apply", payload={"items": moved})
        assert self.read(moved[0]["to"]) == parsed[0]["updates"]
        self.data("batch undo", done["operation_id"])
        self.data("batch undo", saved["operation_id"])
        assert track.read_bytes() == old
        text = "[00:00.00]First\n[00:01.00]Middle\n[00:02.00]Last"
        replace = self.data("lyrics replace-lines", payload={
            "target": text, "source": text.replace("First", "A").replace("Middle", "B").replace("Last", "C"),
            "selected_indices": [0, 2]})
        assert replace["replaced_count"] == 2 and "Middle" in replace["text"] and "]C" in replace["text"]
        chosen = {"provider": "itunes", "id": "sample", "title": "Source", "artists": ["Test"],
                  "lyrics": "[00:00.00]One", "translated_lyrics": "[00:00.00]Two"}
        merge = self.data("online compose", payload={"selected": [chosen], "providers": ["itunes"], "include_cover": False,
                          "lyric_translation_mode": "translation", "lyric_cleanup": {"remove_timestamps": True},
                          "existing": {"ARTIST": ["Local"]}, "expand_selected": True})
        assert "ARTIST" not in merge["updates"] and merge["updates"]["LYRICS"][0].strip() == "Two"
        assert merge["field_sources"]["LYRICS"]["id"] == chosen["id"]
        assert not self.data("settings get")["lastfm_key_configured"]
        # Absent credentials must produce per-provider diagnostics, even offline.
        for cmd, subject in [("online search", "test"), ("cover search", "test"), ("match preview", track)]:
            response = self.call(cmd, subject, "--provider", "lastfm")
            assert response.get("data", {}).get("errors"), (cmd, response)
            assert response["data"]["errors"][0]["provider"] == "lastfm", response
            assert response["exit"] in (1, 3), response
        assert track.read_bytes() == old

    def history_changes(self):
        old_state = self.state
        self.state = self.root / "history-upgrade"
        self.state.mkdir()
        try:
            path = self.sample("historical")
            self.save(path, TITLE="First", COMMENT="remove", ARTIST="Artist", ALBUM="Album")
            source = path.read_bytes()
            # Simulate the previous local schema without post-save values.
            with self.db() as db:
                db.execute("ALTER TABLE history DROP COLUMN tag_changes")
                db.execute("PRAGMA user_version=3")
                db.commit()
            before, = self.data("tags history", path)
            assert before["tag_changes"] is None and before["backup_status"] == "verified"
            second = self.data("tags set", path, "--set", "TITLE=Second", "--untag", "COMMENT")
            middle = path.read_bytes()
            third = self.save(path, TITLE="Third")
            newest, earlier, original = self.data("tags history", path)
            assert newest["tags"]["TITLE"] == ["Second"] and newest["tag_changes"] == {"TITLE": ["Third"]}
            assert earlier["tags"]["TITLE"] == ["First"] and earlier["tags"]["COMMENT"] == ["remove"]
            assert earlier["tag_changes"] == {"TITLE": ["Second"], "COMMENT": None}
            assert "ARTIST" not in earlier["tag_changes"] and original["tag_changes"] is None
            assert Path(earlier["backup"]).read_bytes() == source and Path(newest["backup"]).read_bytes() == middle
            self.data("batch undo", third["operation_id"])
            assert path.read_bytes() == middle and self.data("tags history", path)[0]["tag_changes"] == earlier["tag_changes"]
            self.data("batch undo", second["operation_id"])
            assert path.read_bytes() == source and self.data("tags history", path)[0]["can_undo"]
            assert self.read(path)["COMMENT"] == ["remove"]
        finally:
            self.state = old_state

    def recovery(self):
        from itertools import product
        for size in (2, 3):
            for sequence in product("sr", repeat=size):
                path = self.sample("undo/" + "".join(sequence) + "/original")
                path.with_suffix(".lrc").write_bytes(b"independent")
                stages = []
                for n, action in enumerate(sequence):
                    before = path, path.read_bytes()
                    if action == "s":
                        receipt = self.save(path, TITLE=f"round{n}")
                    else:
                        preview = self.data("rename preview", path, "--pattern", str(n), "--sidecars")
                        receipt = self.data("rename apply", "--sidecars", payload={"items": preview})
                        path = Path(preview[0]["to"])
                    stages.append((*before, receipt["operation_id"]))
                for expected, data, batch in reversed(stages):
                    check = self.data("batch check", batch)
                    assert check["verified"] == 1 and not check["blocked"], (sequence, check)
                    receipt = self.data("batch undo", batch)
                    self.counts(receipt, written=1)
                    assert expected.read_bytes() == data and expected.with_suffix(".lrc").read_bytes() == b"independent"
                    assert self.data("batch check", batch)["restored"] == 1

        self.settings(history_limit=1)
        path = self.sample("recovery")
        original = path.read_bytes()
        batch = self.save(path, TITLE="now")["operation_id"]
        current = path.read_bytes()
        first, = self.data("tags history", path)
        assert first["can_undo"] and first["backup_status"] == "verified"
        copy = Path(first["backup"])
        assert copy.read_bytes() == original
        with self.db() as db:
            db.execute("BEGIN IMMEDIATE")
            assert self.data("info")["version"]
            assert self.data("scan", path)["totals"]["count"] == 1
            assert self.read(path)["TITLE"] == ["now"]
            assert self.data("tags history", path) == [first]
            db.rollback()
            name, = db.execute("SELECT backup_path FROM history WHERE id=?", (first["id"],)).fetchone()
            assert not Path(name).is_absolute() and (self.state / name).samefile(copy)
        for phase, expected in [("pending", "saved"), ("undo_pending", "not_restored")]:
            with self.db() as db:
                db.execute("UPDATE history SET operation_state=? WHERE id=?", (phase, first["id"]))
                db.commit()
            record, = self.data("files pending")
            assert record["phase"] == phase and record["observed"] == "written"
            assert self.data("info")["pending_writes"][0]["history_id"] == first["id"]
            assert not self.data("tags history", path)[0]["can_undo"]
            assert batch not in self.data("batch cleanup", "--keep", 0)["operation_ids"]
            self.blocked("tags set", path, "--set", "TITLE=forbidden")
            move = self.data("rename preview", path, "--pattern", "forbidden")
            self.blocked("rename apply", payload={"items": move})
            assert copy.read_bytes() == original and path.read_bytes() == current
            args = ["files confirm", path, "--history-id", first["id"], "--source-version"]
            self.expect(4, *args, "stale")
            ack = self.data(*args, record["source_version"])
            assert ack["status"] == expected and not ack["file_modified"]
            assert not self.data("files pending") and path.read_bytes() == current
        with self.db() as db:
            db.execute("UPDATE history SET backup_path=? WHERE id=?", (str(copy), first["id"]))
            db.commit()
        self.state = self.state.rename(self.root / "moved data")
        moved_copy = self.state / "backups" / copy.name
        assert self.data("tags history", path)[0]["can_undo"]
        moved_copy.unlink()
        assert self.data("tags history", path)[0]["backup_status"] == "missing"
        moved_copy.write_bytes(b"unexpected")
        assert self.data("tags history", path)[0]["backup_status"] == "backup_changed"
        assert self.data("batch check", batch)["blocked"] == 1
        self.expect(1, "batch undo", batch)
        assert path.read_bytes() == current and moved_copy.read_bytes() == b"unexpected"
        moved_copy.write_bytes(original)
        self.data("batch undo", batch)
        assert path.read_bytes() == original

        path = self.sample("clock")
        self.save(path, TITLE="first")
        with self.db() as db:
            db.execute("UPDATE history SET created_at='2999-01-01T00:00:00Z' WHERE path=?", (str(path),))
            db.commit()
        latest = self.save(path, TITLE="second")["operation_id"]
        only, = self.data("tags history", path)
        assert only["tags"]["TITLE"] == ["first"] and only["can_undo"]
        page = self.data("batch history", "--limit", 1)
        assert page["has_more"] and page["next_offset"] == 1 and page["operations"][0]["operation_id"] == latest
        next_page = self.data("batch history", "--limit", 1, "--offset", 1)
        assert next_page["operations"][0]["operation_id"] != latest
        dry = self.data("batch cleanup", "--keep", 0)
        assert dry["eligible"] >= 29 and not dry["removed"] and not dry["applied"]
        assert batch in dry["operation_ids"] and latest not in dry["operation_ids"]
        applied = self.data("batch cleanup", "--keep", 0, "--apply")
        assert applied["removed"] == dry["eligible"] and not self.data("batch cleanup", "--keep", 0)["eligible"]
        self.data("batch undo", latest)
        assert self.read(path)["TITLE"] == ["first"]
        self.settings(history_limit=20)

    def task_lifetime(self):
        parent = self.state / "cache" / "cli-tasks"
        # Create actual cross-process tasks, age only their marker times.
        closed, stopped, active, recent, extra = [self.data("task begin")["task_id"] for _ in range(5)]
        for task in (closed, recent, extra):
            assert self.data("task end", task)["state"] == "closed"
        assert self.data("task cancel", stopped)["state"] == "stopped"
        import time
        old = time.time() - 8 * 86400
        for task, marker in ((closed, "closed"), (stopped, "stopped"), (extra, "closed")):
            os.utime(parent / task / marker, times=(old, old))
        os.utime(parent / active, times=(old, old))
        private = parent / extra / "user.txt"
        private.write_text("keep", encoding="utf-8")
        live = self.data("task begin")["task_id"]
        for task in (active, live):
            assert self.data("task status", task)["state"] == "active"
        for task in (extra, recent):
            assert self.data("task status", task)["state"] == "closed"
        assert private.read_text(encoding="utf-8") == "keep"
        for task in (closed, stopped):
            assert not (parent / task).exists()
            assert self.expect(4, "task status", task)["error"]["code"] == "task_unknown"
            blocked = self.expect(4, "--task " + task + " lyrics export", "late.lrc", "--text", "late")
            assert blocked["error"]["code"] == "task_unknown" and not (self.root / "late.lrc").exists()
        for task in (active, live):
            self.data("task end", task)

    def file_identity(self):
        path = self.sample("links")
        link = path.with_name("alias.wav")
        os.link(path, link)
        before = path.read_bytes()
        skipped = self.data("tags set", path, "--set", "TITLE=skipped", "--skip-hardlinks")
        self.counts(skipped, skipped=1)
        assert skipped["skipped"][0]["code"] == "hardlink_skipped" and os.path.samefile(path, link)
        result = self.save(path, TITLE="here")
        assert result["succeeded"][0]["warnings"] and not os.path.samefile(path, link)
        assert link.read_bytes() == before and self.read(path)["TITLE"] == ["here"]
        path = self.sample("stream")
        if os.name == "nt":
            def put(file, data):
                Path(str(file) + ":Audit").write_bytes(data)

            def get(file):
                return Path(str(file) + ":Audit").read_bytes()
        else:
            def put(file, data):
                os.setxattr(file, b"user.riffden", data)

            def get(file):
                return os.getxattr(file, b"user.riffden")
        put(path, b"original")
        receipt = self.save(path, TITLE="stream")
        batch = receipt["operation_id"]
        backup = self.data("tags history", path)[0]["backup"]
        assert get(path) == get(backup) == b"original"
        # Writing an NTFS stream also advances the unnamed file's mtime.
        # Restore the precise timestamp so the stream is the only difference.
        stamp = path.stat()
        put(path, b"external")
        os.utime(path, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
        assert self.data("batch check", batch)["blocked"] == 1
        self.expect(1, "batch undo", batch)
        assert get(path) == b"external" and self.read(path)["TITLE"] == ["stream"]
        put(path, b"original")
        os.utime(path, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
        self.data("batch undo", batch)
        assert get(path) == b"original" and not self.read(path)

        dest = self.root / "shared"
        dest.mkdir()
        self.settings(lyrics_directory=str(dest), save_sidecar_lyrics=True)
        if os.name == "nt":
            from ctypes import WinDLL, c_void_p, c_wchar_p, c_int
            from hashlib import sha256
            kernel = WinDLL("kernel32", use_last_error=True)
            kernel.CreateMutexW.argtypes = (c_void_p, c_int, c_wchar_p)
            kernel.CreateMutexW.restype = c_void_p
            kernel.CloseHandle.argtypes = (c_void_p,)
            key = sha256(str(dest.resolve()).lower().encode()).hexdigest()
            handle = kernel.CreateMutexW(None, 0, "Local\\Riffden.Writer." + key)
            assert handle
            close_lock = kernel.CloseHandle
        else:
            import fcntl
            handle = os.open(dest, os.O_RDONLY | os.O_DIRECTORY)
            fcntl.flock(handle, fcntl.LOCK_EX)
            close_lock = os.close
        try:
            busy = self.expect(4, "tags set", path, "--set", "LYRICS=busy")
            assert busy["error"]["code"] == "busy"
            assert not self.read(path) and not list(dest.iterdir())
        finally:
            close_lock(handle)
        self.save(path, LYRICS="ready")
        assert (dest / "stream.lrc").read_text("utf-8-sig") == "ready"
        output = dest / "stream.lrc"
        put(output, b"existing sidecar metadata")
        self.data("lyrics export", output, "--overwrite", payload={"text": "updated"})
        assert output.read_text("utf-8-sig") == "updated" and get(output) == b"existing sidecar metadata"
        self.settings(lyrics_directory="", save_sidecar_lyrics=False)
        # Try a different real volume without writing next to the executable.
        other_root = Path("/dev/shm") if sys.platform == "linux" else Path.cwd()
        if other_root.is_dir() and other_root.stat().st_dev != path.stat().st_dev:
            with tempfile.TemporaryDirectory(dir=other_root, prefix="riffden-volume-") as other:
                side = path.with_suffix(".lrc")
                side.write_bytes(b"lyric contents")
                put(side, b"lyric metadata")
                contents = path.read_bytes()
                rows = self.data("organize preview", path, "--destination", other, "--pattern", "volume/{filename}", "--include-sidecars")
                moved = self.data("organize apply", payload={"items": rows})
                assert not moved["succeeded"][0]["undo_supported"] and not path.exists() and not side.exists()
                target = Path(rows[0]["to"])
                assert get(target) == b"original" and target.read_bytes() == contents
                assert target.with_suffix(".lrc").read_bytes() == b"lyric contents"
                assert get(target.with_suffix(".lrc")) == b"lyric metadata"
                assert not self.data("files pending")
                print("PASS cross-device audio + lyric contents and named streams / xattrs", flush=True)
        else:
            print("SKIP cross-device test (temporary and working directories on same volume)", flush=True)

    def moves(self, tak):
        track = self.sample("moves/Alpha")
        self.settings(artist_connector=" & ")
        self.data("tags set", track, payload={"updates": {"ARTIST": ["First", "Second"], "TITLE": ["UPPER"]}})
        original = track.read_bytes()
        side = track.with_suffix(".LRC")
        output = track.with_name("Beta.wav")
        dest = self.root / "destination"
        dest.mkdir()

        def preview(pattern="Beta", *flags):
            return self.data("rename preview", track, "--pattern", pattern, *flags)

        def archive(*flags):
            return self.data("organize preview", track, "--destination", dest, "--pattern", "folder/{filename}", *flags)

        for pattern in ("{ext} - {filename}", "{wrong}", "abc{", "{track:bad}", "{artist:02}", "{artist}}"):
            self.blocked("rename preview", track, "--pattern", pattern)
        assert Path(preview("{artist}")[0]["to"]).name == "First & Second.wav"
        assert Path(preview("{first_artist}")[0]["to"]).name == "First.wav"
        self.blocked("rename apply", payload={"items": [{"from": str(track), "to": str(output)}]})
        rows = preview()
        assert rows[0]["source_version"] and rows[0]["plan_id"] and rows[0]["sidecars"] == []
        side.write_bytes(b"abc")
        self.blocked("rename apply", payload={"items": rows})
        rows = preview()
        assert Path(rows[0]["sidecars"][0]["to"]).name == "Beta.LRC"
        self.blocked("rename apply", "--no-sidecars", payload={"items": rows})
        side.unlink()
        self.blocked("rename apply", payload={"items": rows})
        side.write_bytes(b"abc")
        rows = preview()
        mtime = side.stat().st_mtime_ns
        side.write_bytes(b"xyz")
        os.utime(side, ns=(mtime, mtime))
        self.blocked("rename apply", payload={"items": rows})
        assert track.read_bytes() == original and not output.exists() and side.read_bytes() == b"xyz"
        if sys.platform == "linux":
            lower = side.with_suffix(".lrc")
            lower.write_bytes(b"collision")
            self.expect(1, "rename preview", track, "--pattern", "invalid")
            lower.unlink()
        rows = preview()
        self.blocked("rename apply", payload={"items": [{**rows[0], "to": str(track.with_name("other.wav"))}]})
        self.blocked("rename apply", payload={"items": rows * 2})
        output.with_suffix(".LRC").write_bytes(b"taken")
        self.blocked("rename apply", payload={"items": rows})
        assert Path(preview("Beta", "--number-conflicts")[0]["to"]).name == "Beta (2).wav"
        output.with_suffix(".LRC").unlink()

        media = self.data("batch preview", track, "--operation", "lyrics_import")["items"]
        assert media[0]["sidecar_version"] and media[0]["details"]["new_length"] == 3
        stamp = side.stat().st_mtime_ns
        side.write_bytes(b"123")
        os.utime(side, ns=(stamp, stamp))
        self.blocked("batch apply", payload={"items": media, "operation": "lyrics_import"})
        assert track.read_bytes() == original
        rows = self.data("tags transform", track, "--field", "TITLE", "--operation", "lower")
        assert rows[0]["source_version"]
        rows[0].pop("source_version")
        self.blocked("tags apply", payload={"items": rows})
        assert self.read(track)["TITLE"] == ["UPPER"]

        shared = track.with_suffix(".tak")
        shared.write_bytes(tak.read_bytes())
        for command, args in (("rename preview", ()), ("organize preview", ("--destination", dest))):
            result = self.expect(1, command, track, shared, "--pattern", "shared", *args)
            assert all(item["error"] for item in result)
        assert not preview("Beta", "--no-sidecars")[0]["sidecars"]
        assert not archive("--no-include-sidecars")[0]["sidecars"]
        shared.unlink()
        other = track.with_name("Other.tak")
        other.write_bytes(tak.read_bytes())
        other.with_suffix(".LRC").write_bytes(b"other")
        result = self.expect(1, "rename preview", track, other, "--pattern", "Pair")
        assert len(result) == 2 and all(row["error"] for row in result)
        self.blocked("rename apply", payload={"items": result})
        numbered = self.data("rename preview", track, other, "--pattern", "Pair", "--number-conflicts")
        assert len({row["sidecars"][0]["to"] for row in numbered}) == 2
        receipt = self.data("rename apply", payload={"items": numbered[:1]})
        assert other.exists() and other.with_suffix(".LRC").read_bytes() == b"other"
        self.data("batch undo", receipt["operation_id"])
        assert track.read_bytes() == original and side.read_bytes() == b"123"

        rows = preview("alpha")
        receipt = self.data("rename apply", payload={"items": rows})
        names = {f.name for f in track.parent.iterdir()}
        assert "alpha.wav" in names and "alpha.LRC" in names and "Alpha.wav" not in names
        self.data("batch undo", receipt["operation_id"])
        assert "Alpha.wav" in {f.name for f in track.parent.iterdir()}
        bad = track.with_suffix(".bin")
        bad.write_bytes(original)
        self.blocked("rename preview", bad, "--pattern", "bad")
        self.blocked("rename apply", payload={"items": [{"from": str(bad), "to": str(bad.with_name("bad.bin"))}]})
        if os.name == "nt":
            self.blocked("files recycle", bad)
            assert bad.read_bytes() == original
        allowed = archive()
        track.chmod(stat.S_IREAD)
        try:
            self.expect(1, "rename preview", track, "--pattern", "wrong")
            self.blocked("organize apply", payload={"items": allowed})
            if os.name == "nt":
                self.blocked("files recycle", track)
            assert track.read_bytes() == original
        finally:
            track.chmod(stat.S_IWRITE | stat.S_IREAD)
        if sys.platform == "linux":
            outside = self.root / "outside"
            outside.mkdir()
            link = dest / "folder"
            rows = archive()
            link.symlink_to(outside, target_is_directory=True)
            self.blocked("organize apply", payload={"items": rows})
            assert not list(outside.iterdir()) and track.exists()
            link.unlink()
        planned = archive()
        assert not planned[0]["undo_supported"]
        receipt = self.data("organize apply", payload={"items": planned})
        assert not receipt["succeeded"][0]["undo_supported"] and not receipt.get("operation_id")
        assert not track.exists() and (dest / "folder/Alpha.LRC").read_bytes() == b"123"
        assert (dest / "folder/Alpha.wav").read_bytes() == original

    def preferences(self, tak):
        from html import escape

        def config(folder, fields):
            folder.mkdir(exist_ok=True)
            body = "".join(
                f'<setting name="{key}"><value>{escape(value if isinstance(value, str) else json.dumps(value))}</value></setting>'
                for key, value in fields.items()
            )
            (folder / "MusicTag.config").write_text(
                "<configuration><userSettings><MusicTag>" + body + "</MusicTag></userSettings></configuration>",
                encoding="utf-8",
            )

        self.state = self.root / "migration-state"
        self.state.mkdir()
        legacy = self.root / "v1"
        sources = lambda src, count, active=True: [{"Src": src, "Enabled": active, "Seq": 1, "WebSearchItemsLimit": count}]
        defaults = {
            "Language": "en", "LyricDownload_DownloadTrans_Enable": True,
            "LyricDownload_DownloadTrans_DontDownloadOrigLyric": False,
            "LyricDownload_DownloadTrans_LyricFormat": 0, "LyricDownload_DownloadTrans_ChineseConvMode": 0,
            "LyricDownload_ReformatTimetag": False, "LyricDownload_RemoveTimetag": True,
            "LyricDownload_DeleteLinesOfBlankText": True, "LyricDownload_DeleteHeadTag": True,
            "SearchCondition_UseOnlyFilename": True, "SearchCondition_UseArtist": False, "SearchCondition_UseAlbum": False,
            "PictureSizeLimitsKB": 2000, "SaveLrcFileDefaultEncoding": "UTF-8", "ID3v2Version": 4,
            "LyricInfo_SourceItemList": sources(0, 9), "PictureInfo_SourceItemList": sources(0, 5),
            "CombTagsInfo_SourceItemList": sources(0, 2, False) + sources(1, 8), "ItunesSearchParams_Country": "jp",
            "ListviewColumnHeader": [
                {"Name": "title", "width": 123, "displayIndex": 1},
                {"Name": "artist", "width": 90, "displayIndex": 0},
                {"Name": "year", "width": 95, "isShow": False},
            ],
            "OverwritePictureboxPicture": False, "SortSetting": {"Column": 8, "SortOrder": 2},
            "FileFilterByDuration": 2, "FileFilterIgnoreVideoFile": True,
            "MainFormPosSizeInfo": {"Location": {"X": 20, "Y": 40}, "Size": {"Width": 1120, "Height": 780}},
            "CombTagsSearchOverwriteOptions": {"title": False, "album": True}, "SaveTagsKeepUpdateTime": True,
            "WebSearchItemsLimit": 9, "SaveLrcWhileSaveTags": False, "AutoMatchTagsWebSearchThreadCount": 6,
            "LastVersionCode": 10, "SaveLrcDirectory": str(legacy), "SaveLrcFilenameFormat": "SameAsSongFileName",
            "ConnectorsLyricAndTLyric": " & ", "FilenameCustomPattern": "@5 @1", "RestrictFileExts": ".wav;.mp3;",
            "IgnoreCheckSpecAppVersion": "1.2.0", "CheckForUpdatesOnStartup": True, "PictureFormatLimits": "JPG",
            "AutoMatchTagsCondition": {
                "title": {"Item1": "SaveToTag", "Item2": False},
                "lyrics": {"Item1": "SaveToTagAndFile", "Item2": True},
            },
            "DatabaseVersion": 2,
            "FilenameRelCondition": {"pattern": "@2 - @1", "is_change_tags_mode": True, "is_rename_with_extra": False},
            "FilterListViewType": "FileName", "FilterListViewKeyword": "example",
            "FilenameRelRegexCondition": {"regex": "^(.+) - (.+)$", "match_group_map": {"1": 2, "2": 1}},
            "FilenameRelSelectedTab": "tabRegex", "ConnectorsArtists": " + ",
            "DontDownloadLyricWithInstrumentInTitle": True, "PictureResolutionLimits": 800,
            "AlwaysShowIconInNofiArea": True, "MinimizeToNotiArea": True, "CommentTagWrite163Key": True,
        }
        assert len(defaults) == 52
        self.settings(online_search_limit=15, check_updates_on_startup=False)
        config(legacy, defaults)
        preview = self.data("migration preview", legacy)
        assert preview["preview"] and preview["changes"] and preview["migration_status"] == "preview"
        assert {d["source"] for d in preview["decisions"]} == set(defaults)
        assert self.data("settings get")["language"] == "zh-CN"
        config(legacy, {**defaults, "Language": "zh-CHT"})
        self.expect(4, "migration import", legacy, "--preview-id", preview["preview_id"])
        config(legacy, defaults)
        preview = self.data("migration preview", legacy)
        result = self.data("migration import", legacy, "--preview-id", preview["preview_id"])
        assert result["migration_status"] == "imported" and result["settings_imported"] > 0
        assert result["decisions"] == preview["decisions"]
        by_name = {d["source"]: d["status"] for d in result["decisions"]}
        assert by_name["LastVersionCode"] == by_name["DatabaseVersion"] == "archived"
        assert by_name["CommentTagWrite163Key"] == "unsupported"
        assert by_name["CheckForUpdatesOnStartup"] == by_name["WebSearchItemsLimit"] == "preserved"
        assert "invalid" not in by_name.values()
        again = self.data("migration import", legacy)
        assert again["migration_status"] == "unchanged" and again["settings_imported"] == 0
        assert {d["source"] for d in again["decisions"]} == set(defaults)
        saved = self.data("settings get")
        assert saved["online_search_limit"] == 15 and not saved["check_updates_on_startup"]
        assert saved["language"] == "en-US" and saved["id3v2_version"] == 4 and saved["itunes_country"] == "JP"
        assert saved["visible_columns"] == ["artist", "title"] and saved["column_widths"]["title"] == 123
        assert saved["file_sort_key"] == "track" and saved["file_sort_descending"]
        assert saved["minimum_duration_seconds"] == 2 and saved["file_filter_ignore_video"]
        assert saved["filename_workspace"] == "regex" and saved["filename_custom_pattern"] == "{track:02} {title}"
        assert saved["filename_tags_template"] == "{artist} - {title}" and not saved["rename_sidecars"]
        assert saved["filename_tags_groups"] == "1=ARTIST\n2=TITLE"
        assert saved["online_provider_search_limits"] == {"netease": 9, "qq": 8}
        assert any("netease" in warning and "9" in warning and "5" in warning for warning in result["warnings"])
        assert len(saved["source_field_priority"]) == 10 and saved["source_field_priority"]["COMMENT"] == ["qq"]
        assert all(saved[k]["lyric_translation_mode"] == "same_line" for k in ("auto_match_options", "online_application_options"))
        assert saved["auto_match_options"]["network_concurrency"] == 6
        assert saved["auto_match_options"]["field_options"]["LYRICS"]["write_mode"] == "both"
        assert saved["online_application_options"]["field_options"]["ALBUM"]["overwrite"]
        assert saved["picture_add_mode"] == "append" and saved["cover_max_dimension"] == 800
        assert saved["max_cover_bytes"] == 2000 * 1024 and saved["cover_write_format"] == "jpeg"
        assert saved["window_placement"]["Width"] == 1120 and saved["always_show_tray_icon"] and saved["minimize_to_tray"]
        print("PASS disposition of 52 settings, preview drift, conflict priority and repeat import", flush=True)

        short = self.sample("short")
        foreign = short.with_suffix(".tak")
        foreign.write_bytes(tak.read_bytes())
        filtered = self.data("scan", short, foreign)
        assert filtered["filtered_duration"] == filtered["filtered_extension"] == 1
        assert not filtered["files"] and filtered["use_preferences"]
        unfiltered = self.data("scan", short, foreign, "--no-use-preferences")
        assert len(unfiltered["files"]) == 2 and not unfiltered["use_preferences"]
        self.settings(online_application_options={"lyric_translation_mode": "translation"})
        self.settings(lyric_translation_mode="interleave")
        options = self.data("settings get")
        assert options["auto_match_options"]["lyric_translation_mode"] == "interleave"
        assert options["online_application_options"]["lyric_translation_mode"] == "translation"
        self.settings(online_application_options={"lyric_translation_mode": "inherit"})
        assert self.data("settings get")["online_application_options"]["lyric_translation_mode"] == "interleave"

        missing = self.root / "no-source"
        missing.mkdir()
        assert self.expect(1, "migration import", missing)["migration_status"] == "no_source"
        (missing / "MusicTag.config").write_text("<broken>", encoding="utf-8")
        assert self.expect(1, "migration import", missing)["migration_status"] == "failed"
        config(missing, {"Language": "zh-CHT", "FileFilterByDuration": "invalid"})
        partial = self.expect(3, "migration import", missing)
        assert partial["migration_status"] == "partial" and any(v["status"] == "invalid" for v in partial["decisions"])

        file = self.state / "MusicTag.settings.json"
        before = file.read_bytes()
        for k, v in [
            ("online_search_limit", 0), ("providers", ["unknown"]), ("language", 2), ("recursive", "no"),
            ("column_widths", {"title": 42}), ("theme", "moon"), ("id3v2_version", 5),
            ("cover_write_quality", 257), ("auto_match_options", {"network_concurrency": -1}),
        ]:
            self.blocked("settings set", payload={"settings": {k: v}})
            assert file.read_bytes() == before, k
        raw = json.loads(before)
        raw.update({"recursive": "broken", "column_widths": {"artist": 201, "title": 2}})
        raw["auto_match_options"].update({"future_key": {"enabled": "later"}, "network_concurrency": 0})
        file.write_text(json.dumps(raw), encoding="utf-8")
        problem = file.read_bytes()
        corrected = self.data("settings get")
        assert corrected["_settings_warnings"] and corrected["recursive"] is True
        assert corrected["column_widths"] == {"artist": 201} and file.read_bytes() == problem
        assert corrected["auto_match_options"]["network_concurrency"] > 0
        self.settings(auto_match_options={"combine_sources": True})
        self.data("settings set", payload={"expected": corrected, "settings": {"auto_match_options": {"network_concurrency": 7}}})
        merged = self.data("settings get")["auto_match_options"]
        assert merged["combine_sources"] and merged["future_key"]["enabled"] == "later" and merged["network_concurrency"] == 7
        self.expect(4, "settings set", payload={"expected": corrected, "settings": {"auto_match_options": {"network_concurrency": 8}}})
        assert self.data("settings get")["auto_match_options"] == merged

        secret = "private-test-value-only"
        cred = Path(os.environ["RIFFDEN_CREDENTIAL_DIR"])
        receipt = self.data("settings set", payload={"settings": {"lastfm_api_key": secret}})
        client = self.data("settings get")
        assert client["lastfm_key_configured"] and secret not in str(client) + str(receipt)
        assert secret.encode() not in file.read_bytes()
        legacy = subprocess.run([self.executable, "--data-dir", self.state], input=b'{"command":"settings_get"}',
                                cwd=self.root, timeout=15, capture_output=True, check=True)
        assert secret.encode() not in legacy.stdout + legacy.stderr
        response = json.loads(legacy.stdout)
        assert response["ok"] and response["data"]["lastfm_key_configured"]
        credential, = list(cred.glob("*.key"))
        if sys.platform == "linux":
            assert stat.S_IMODE(cred.stat().st_mode) == 0o700 and stat.S_IMODE(credential.stat().st_mode) == 0o600
        elif os.name == "nt":
            assert secret.encode() not in credential.read_bytes()
        self.settings(lastfm_api_key="")
        assert not self.data("settings get")["lastfm_key_configured"] and not credential.exists()

    def reviewed(self):
        self.state = self.root / "offline-match"
        self.state.mkdir()
        track = self.sample("review/track")
        self.save(track, TITLE="Local", COMMENT="kept; exactly")
        candidate = {"provider": "itunes", "id": "static", "title": "Remote", "artists": ["A", "B"], "album": "Sample",
                     "lyrics": "[00:01.00]source", "translated_lyrics": "[00:01.00]translation"}
        yes = {"enabled": True, "write_mode": "tag", "overwrite": True}
        auto = {"TITLE": {**yes, "overwrite": False}, "ARTIST": yes, "LYRICS": yes}
        self.settings(
            lyric_translation_mode="same_line",
            online_application_options={"field_options": {"LYRICS": yes}, "lyric_cleanup": {"remove_timestamps": True}},
            auto_match_options={"field_options": auto, "lyric_translation_mode": "translation",
                                "lyric_cleanup": {"remove_timestamps": True}},
        )
        basic = {"candidate": candidate}
        spec = self.commands["online preview"]
        assert {"when": {"present": ["path"]}, "required": ["source_version"]} in spec["requirements"]
        for extra in ({"path": str(track)}, {"path": str(track), "source_version": ""}, {"source_version": "unused"}):
            failure = self.blocked("online preview", payload={**basic, **extra})
            assert failure["error"]["code"] in {"argument", "stale_preview", "invalid_argument"}, failure
        assert self.data("online preview", payload=basic)["updates"] == {"LYRICS": ["source / translation"]}
        override = self.data("online preview", payload={**basic, "lyric_translation_mode": "original"})
        assert override["updates"] == {"LYRICS": ["source"]}
        for extra in ({"local_title": "No lyrics (instrumental)"}, {"existing": {"TITLE": ["伴奏"]}},
                      {"candidate": {**candidate, "title": "纯音乐"}}):
            skipped = self.data("online preview", payload={**basic, **extra})
            assert not skipped["updates"] and skipped["warnings"]

        version = self.data("tags read", track, "--versioned-preview")["source_version"]
        row = {"candidate": candidate, "path": str(track), "source_version": version}
        plan = self.data("online preview", payload={**row, "existing": self.read(track)})
        assert plan["review_id"] and plan["updates"] == {"ARTIST": ["A", "B"], "LYRICS": ["translation"]}
        item = {**row, "reviewed": plan, "reviewed_lyrics": "edited by reviewer"}
        initial = track.read_bytes()
        for altered in [
            {**item, "candidate": {**candidate, "title": "changed"}},
            {**item, "source_version": "missing"},
            {**item, "reviewed": {**plan, "updates": {"TITLE": ["different"]}}},
        ]:
            self.expect(1, "match apply", payload={"matches": [altered]})
            assert track.read_bytes() == initial
        file_policy = {"field_options": {"LYRICS": {**yes, "write_mode": "both"}}}
        lrc = track.with_suffix(".lrc")
        for present in (False, True):
            if present:
                lrc.write_text("before review", encoding="utf8")
            reviewed = self.data("online preview", payload={**row, **file_policy, "existing": self.read(track)})
            lrc.write_text("after review", encoding="utf8")
            outcome = self.expect(1, "match apply", payload={**file_policy, "matches": [{**row, "reviewed": reviewed}]})
            assert "stale_preview" in str(outcome), outcome
            assert track.read_bytes() == initial and lrc.read_text(encoding="utf8") == "after review"
            lrc.unlink()
        alias = os.path.join(str(track.parent), "..", track.parent.name, track.name)
        self.blocked("match apply", payload={"matches": [item, {**item, "path": alias}]})
        self.settings(lyrics_encoding="utf-16le")
        self.expect(1, "match apply", payload={"matches": [item]})
        assert track.read_bytes() == initial
        self.settings(lyrics_encoding="utf-8")
        result = self.data("match apply", payload={"matches": [item]})
        self.counts(result, written=1)
        assert self.read(track) == {"TITLE": ["Local"], "COMMENT": ["kept; exactly"], "ARTIST": ["A", "B"],
                                    "LYRICS": ["edited by reviewer"]}
        self.expect(1, "match apply", payload={"matches": [item]})
        self.save(track, RIFFDEN_TRACK_REFERENCE="broken")
        old = self.data("online reference", track)
        assert old["reference_error"] and old["invalid_values"] == ["broken"] and old["reference"] is None
        self.blocked("online reference-set", track, "--clear", "--source-version", "stale")
        assert self.read(track)["RIFFDEN_TRACK_REFERENCE"] == ["broken"]
        self.data("online reference-set", track, "--clear", "--source-version", old["source_version"])
        clean = self.read(track)
        assert "RIFFDEN_TRACK_REFERENCE" not in clean and clean["COMMENT"] == ["kept; exactly"]

    def lyrics(self):
        track = self.sample("encoding/sample")
        side = track.with_suffix(".lrc")
        text = " \n  [00:01.00]文本"
        for encoding in ("utf-16le", "utf-16be"):
            side.write_bytes(text.encode(encoding))
            decoded = self.data("lyrics import", side)
            assert decoded["confidence"] == "structure" and decoded["text"] == text and not decoded["requires_confirmation"]
        side.write_bytes(b"bad\x00bytes")
        self.blocked("lyrics import", side)
        side.write_bytes(text.encode("gb18030"))
        decoded = self.data("lyrics import", side)
        assert decoded["requires_confirmation"] and decoded["suspicious_lines"] and decoded["candidates"]
        rows = self.data("batch preview", track, "--operation", "lyrics_import")["items"]
        assert rows[0]["details"]["requires_confirmation"] and not rows[0]["details"]["deletes"]
        self.expect(1, "batch apply", payload={"operation": "lyrics_import", "items": rows})
        assert not self.read(track)
        approved = {"operation": "lyrics_import", "encoding": "gb18030"}
        preview = self.data("batch preview", track, payload=approved)
        self.data("batch apply", payload={**approved, "items": preview["items"]})
        assert self.read(track)["LYRICS"] == [text]

        def timeline(value):
            return self.data("lyrics timeline", payload={"text": value})["lines"]

        def merge(first, second, mode):
            return self.data("lyrics merge", payload={"original": first, "translation": second, "mode": mode})["text"]

        for malformed in ("[00:99.00]bad", "[００:０１.00]bad", "[offset:no]\n[00:02]bad"):
            for command, args in (
                ("lyrics timeline", {"text": malformed}),
                ("lyrics transform", {"text": malformed, "operation": "normalize_timestamps"}),
                ("lyrics merge", {"original": malformed, "translation": "[00:02]x", "mode": "same_line"}),
            ):
                result = self.call(command, payload=args)
                if result["exit"] == 0:
                    assert "bad" in str(result["data"]) and "[00:00.00]bad" not in str(result["data"])
                else:
                    assert result["exit"] == 1
        a, b = "[offset:1000]\n[00:02.00]A", "[offset:-500]\n[00:00.50]B"
        combined, = timeline(merge(a, b, "same_line"))
        assert combined["time_ms"] == 1000 and combined["text"] == "A / B"
        cleaned = self.data("lyrics transform", payload={"text": a, "operation": "remove_headers"})
        assert "offset" not in cleaned["text"] and timeline(cleaned["text"])[0]["time_ms"] == 1000
        first = "[00:03][00:01]A\n[00:01]B\n[00:01.005]C"
        second = "[00:01]X\n[00:01.005]Y\n[00:03]Z"
        lines = timeline(merge(first, second, "delayed_translation"))
        times = [row["time_ms"] for row in lines]
        assert times == sorted(times) and 1000 < next(r["time_ms"] for r in lines if r["text"] == "X") < 1005
        assert sum(row["text"] == "A" for row in lines) == 2 and [r["text"] for r in lines].count("X") == 1
        request = {"text": "🎶x" * 10002, "find": "x"}
        page = self.data("lyrics find", payload=request)
        assert len(page["matches"]) == page["next_index"] == 10000 and page["total"] == 10002 and page["truncated"]
        end = self.data("lyrics find", "--start-index", page["next_index"], payload=request)
        assert [m["start_utf16"] for m in end["matches"]] == [30002, 30005] and not end["truncated"]
        changed = self.data("lyrics transform", payload={**request, "operation": "replace", "replacement": "end", "match_index": 10001})
        assert changed["text"] == request["text"][:-1] + "end"

    def pictures(self):
        import base64
        import hashlib
        self.state = self.root / "media-state"
        self.state.mkdir()
        path = self.sample("pictures/a")
        image = path.with_suffix(".png")
        image.write_bytes(audit["image_bytes"]())
        picture = self.data("cover import", image)
        wrong = {**picture, "mime_type": "image/jpeg"}
        back = {**picture, "description": "back", "picture_type": 4}
        self.data("tags set", path, payload={"pictures": [wrong, back]})
        actual = self.data("tags read", path)["pictures"]
        assert actual == [picture, back]
        self.data("tags set", path, "--picture-mode", "replace_front", payload={"pictures": [{**picture, "description": "new"}]})
        actual = self.data("tags read", path)["pictures"]
        assert len(actual) == 2 and actual[0]["description"] == "new" and actual[1] == back
        self.data("tags set", path, "--picture-mode", "append", payload={"pictures": [{**picture, "picture_type": 8}]})
        actual = self.data("tags read", path)["pictures"]
        assert len(actual) == 3 and actual[2]["picture_type"] == 8
        compact = self.data("tags read", path, "--compact-pictures")["pictures"]
        assert all(base64.b64decode(item["data"]) == image.read_bytes() for item in compact)
        self.data("tags set", path, "--picture-mode", "replace_all", payload={"pictures": compact[:1]})
        assert len(self.data("tags read", path)["pictures"]) == 1
        gif = path.with_suffix(".gif")
        gif.write_bytes(base64.b64decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="))
        gif_data = self.data("cover import", gif)
        assert gif_data["mime_type"] == "image/gif"
        target = gif.with_name("round.gif")
        self.data("cover export", target, payload={"picture": gif_data})
        assert target.read_bytes() == gif.read_bytes()
        for key, bad in [("quality", 257), ("quality", 0), ("max_dimension", 4294967344), ("max_dimension", -1),
                         ("max_bytes", 104857601), ("max_bytes", -1), ("quality", "70"), ("format", "wrong")]:
            self.expect(2, "cover resize", payload={"picture": picture, key: bad})
            self.blocked("batch preview", path, payload={"operation": "cover_resize", key: bad})
        self.settings(cover_max_dimension=32, cover_write_format="jpeg", cover_write_quality=72)
        request = {"operation": "cover_resize", "max_dimension": 256}
        rows = self.data("batch preview", path, payload=request)["items"]
        info, = rows[0]["details"]["pictures"]
        assert info["width"] == 32 and info["height"] == 24 and info["mime_type"] == "image/jpeg"
        before = path.read_bytes()
        self.settings(cover_write_quality=85)
        self.blocked("batch apply", payload={**request, "items": rows})
        assert path.read_bytes() == before
        self.settings(cover_write_quality=72)
        result = self.data("batch apply", payload={**request, "items": rows})
        self.counts(result, written=1)
        saved, = self.data("tags read", path)["pictures"]
        assert hashlib.sha256(bytes(saved["data"])).hexdigest() == info["sha256"]
        self.data("batch undo", result["operation_id"])
        assert path.read_bytes() == before

    def original_bytes(self, mp3_path):
        audio = mp3_path.read_bytes()
        if audio.startswith(b"ID3"):
            audio = audio[10 + audit["int_from_syncsafe"](audio[6:10]):]
        if audio[-128:-125] == b"TAG":
            audio = audio[:-128]
        encoded = "编码测试".encode("gb18030")
        track = self.root / "original.mp3"
        self.state = self.root / "byte-recovery"
        self.state.mkdir()

        def preview(fields):
            row, = self.data("tags redecode", track, "--original-bytes", "--to-encoding", "gb18030",
                             payload={"fields": list(fields)})
            return row

        def repair(initial, source, expected, correct_key, correct_value):
            track.write_bytes(initial)
            before = self.read(track)
            assert before.get("TITLE") != ["编码测试"] and before[correct_key] == [correct_value]
            row = preview(expected)
            assert row["tag_source"] == source and not row["skipped_fields"], row
            assert row["updates"] == {k: ["编码测试"] for k in expected if k != correct_key}, row
            assert track.read_bytes() == initial
            item = preview(["TITLE"])
            assert item["updates"] == {"TITLE": ["编码测试"]}
            receipt = self.data("tags apply", payload={"items": [item]})
            self.counts(receipt, written=1)
            actual = self.read(track)
            assert actual == {**before, "TITLE": ["编码测试"]}, (source, actual, before)
            assert audio in track.read_bytes()
            self.data("batch undo", receipt["operation_id"])
            assert track.read_bytes() == initial

        tail = b"TAG" + encoded.ljust(30) * 3 + b"2001" + encoded.ljust(30) + b"\xff"
        repair(audio + tail, "id3v1", ("TITLE", "ARTIST", "ALBUM", "DATE", "COMMENT"), "DATE", "2001")
        for version in (3, 4):
            def frame(key, data):
                size = audit["syncsafe"](len(data)) if version == 4 else len(data).to_bytes(4, "big")
                return key + size + b"\0\0" + data

            def tag(frames):
                return b"ID3" + bytes([version, 0, 0]) + audit["syncsafe"](len(frames)) + frames

            encoding = b"\x03" if version == 4 else b"\x00"
            fields = {
                b"TIT2": "TITLE", b"TPE1": "ARTIST", b"TALB": "ALBUM", b"TPE2": "ALBUMARTIST",
                b"TCOM": "COMPOSER", b"TPE3": "CONDUCTOR", b"TCON": "GENRE", b"TCOP": "COPYRIGHT",
                b"TPUB": "LABEL", b"TEXT": "LYRICIST", b"COMM": "COMMENT", b"USLT": "LYRICS",
            }
            blobs = b"".join(frame(key, encoding + (b"eng\0" if key in (b"COMM", b"USLT") else b"") + encoded)
                             for key in fields)
            blobs += frame(b"TDRC" if version == 4 else b"TYER", encoding + b"2001")
            repair(tag(blobs) + audio, "id3v2" + str(version), (*fields.values(), "DATE"), "DATE", "2001")
            wide = b"\x01\xff\xfe" + "宽字".encode("utf-16-le")
            complex_frames = (frame(b"TIT2", encoding + encoded) + frame(b"TIT2", wide) +
                              frame(b"TALB", wide) + frame(b"COMM", encoding + b"engdesc\0" + encoded) +
                              frame(b"TPE1", encoding + b"Artist") + frame(b"TRCK", encoding + b"1/3") +
                              frame(b"TPOS", encoding + b"2/4"))
            initial = tag(complex_frames) + audio
            track.write_bytes(initial)
            row = preview(["TITLE", "ALBUM", "COMMENT", "ARTIST", "TRACKNUMBER", "DISCNUMBER", "MISSING"])
            assert not row["updates"] and {r["field"] for r in row["skipped_fields"] if r["reason"]} == {
                "TITLE", "ALBUM", "COMMENT", "MISSING"}, row
            assert track.read_bytes() == initial
        print("PASS A02 ID3v1, 2.3, 2.4 original bytes, selected title write, undo and complex-frame skips")

    def layers(self, tak_path, mp3_path):
        import struct

        def ape(fields):
            body = b"".join(struct.pack("<II", len(v), 0) + k + b"\0" + v for k, v in fields)
            def marker(flags):
                return b"APETAGEX" + struct.pack("<4I8x", 2000, 32 + len(body), len(fields), flags)
            return marker(0xa0000000) + body + marker(0x80000000)

        v1 = (b"TAG" + b"secondary".ljust(30) + b"SampleArtist".ljust(30) + b"Album".ljust(30)
              + b"2000" + b"Comment".ljust(30) + b"\xff")
        original = tak_path.read_bytes()
        for n in (52, 53, 54):
            value = b"x" * n
            tag = ape([(b"Title", value)])
            assert len(tag) == n + 78
            for old in (b"", v1):
                track = self.root / f"tak-{n}-{len(old)}.tak"
                track.write_bytes(original + tag + old)
                assert self.read(track)["TITLE"] == [value.decode()]
                result = self.save(track, ARTIST="Added")
                self.counts(result, written=1)
                blob = track.read_bytes()
                assert blob.startswith(original) and blob.count(b"APETAGEX") == 2
                assert not old or (blob.endswith(old) and result["succeeded"][0]["warnings"])
                assert self.read(track)["TITLE"] == [value.decode()]
                self.data("tags clear", track, "--clear-all")
                assert track.read_bytes() == original and not self.read(track)
                self.data("tags undo", track)
                assert track.read_bytes() == blob
        mp3 = self.root / "layers.mp3"
        audio = mp3_path.read_bytes()
        if audio.startswith(b"ID3"):
            audio = audio[10 + audit["int_from_syncsafe"](audio[6:10]):]
        if audio[-128:-125] == b"TAG":
            audio = audio[:-128]

        def frame(key, data):
            return key + audit["syncsafe"](len(data)) + b"\0\0" + data

        extra = [kind + lang for kind in (b"COMM", b"USLT") for lang in (b"eng", b"zho")]
        frames = frame(b"TIT2", b"\x03Primary") + frame(b"TPE1", b"\x03Artist")
        for pair in extra:
            frames += frame(pair[:4], b"\x03" + pair[4:] + b"desc\0" + pair)
        beginning = b"ID3\x04\0\0" + audit["syncsafe"](len(frames)) + frames
        secondary = ape([(b"Title", b"Alternate"), (b"Private", b"unrelated")])
        for scope in ("primary", "sync", "remove_legacy"):
            initial = beginning + audio + secondary + v1
            mp3.write_bytes(initial)
            args = [mp3, "--set", "TITLE=Changed", "--mp3-layers", scope, "--id3v2-version", "4"]
            plan = self.data("tags preview", *args)
            assert plan["items"][0]["warnings"]
            conflicts = plan["items"][0]["layer_conflicts"]
            assert {row["family"] for row in conflicts if row["field"] == "TITLE"} == {"ID3v1", "APEv2"}, conflicts
            actual = self.data("tags read", mp3)["tag_layers"]
            assert actual["ID3v2"]["TITLE"] == ["Primary"] and actual["APEv2"]["TITLE"] == ["Alternate"]
            result = self.data("tags set", *args, "--preview-id", plan["preview_id"])
            self.counts(result, written=1)
            current = mp3.read_bytes()
            assert audio in current and self.read(mp3)["TITLE"] == ["Changed"]
            data = current[10:10 + audit["int_from_syncsafe"](current[6:10])]
            assert all(key[4:] + b"desc\0" + key in data for key in extra)
            if scope == "primary":
                assert current.endswith(secondary + v1)
            elif scope == "sync":
                assert current.endswith(v1[33:]) and current[-128:].startswith(b"TAGChanged")
                assert b"Alternate" not in current and b"unrelated" in current and b"Title\0Changed" in current
            else:
                assert current.endswith(audio) and b"APETAGEX" not in current
            self.data("batch undo", result["operation_id"])
            assert mp3.read_bytes() == initial
        for has_track in (False, True):
            tail = v1 if not has_track else v1[:125] + b"\0\x07\xff"
            mp3.write_bytes(beginning + audio + tail)
            new_comment = "x" * (28 if has_track else 30)
            self.save(mp3, COMMENT=new_comment)
            current = mp3.read_bytes()
            assert current[-128:-31] == tail[:97] and current[-31:-1].startswith(new_comment.encode())
            assert current[-1:] == tail[-1:] and (not has_track or current[-3:] == tail[-3:])
        mp3.write_bytes(beginning + audio)
        self.save(mp3, TITLE="no legacy")
        assert mp3.read_bytes().endswith(audio)


def main(executable, tak, mp3):
    assert __debug__, "Run without -O so that assertions are enabled"
    with tempfile.TemporaryDirectory(prefix="riffden-protection-") as temp:
        folder = Path(temp).resolve()
        os.environ["RIFFDEN_CREDENTIAL_DIR"] = str(folder / "private")
        test = Release(executable, folder)
        suites = [
            (test.output_contract, ()), (test.command_contracts, ()), (test.history_changes, ()), (test.recovery, ()), (test.task_lifetime, ()), (test.file_identity, ()),
            (test.moves, (tak,)), (test.preferences, (tak,)), (test.reviewed, ()),
            (test.lyrics, ()), (test.pictures, ()), (test.original_bytes, (mp3,)), (test.layers, (tak, mp3)),
        ]
        for suite, args in suites:
            before = test.calls
            suite(*args)
            print(f"PASS {suite.__name__}: {test.calls - before} invocations", flush=True)
        receipt_schema.report(test.checked)
        print(f"PASS {sys.platform}: {test.calls} invocations, {len(test.checked)} command result contracts", flush=True)


if __name__ == "__main__":
    main(*(Path(arg).resolve(strict=True) for arg in sys.argv[1:]))
