"""Riffden 审计复现器。只操作临时静音 WAV、图片、LRC 和合成旧配置。"""
import argparse
from contextlib import closing, nullcontext
from datetime import datetime, timedelta, timezone
import hashlib
from html import escape
import json
import os
from pathlib import Path
import sqlite3
import struct
import subprocess
import sys
import tempfile
import time
import wave
import zlib


def image_bytes():
    def chunk(key, value):
        return (struct.pack(">I", len(value)) + key + value
                + struct.pack(">I", zlib.crc32(key + value)))

    head = struct.pack(">2I5B", 64, 48, 8, 2, 0, 0, 0)
    data = (b"\x00" + b"\x00\x80\xaf" * 64) * 48
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head)
            + chunk(b"IDAT", zlib.compress(data)) + chunk(b"IEND", b""))


def syncsafe(size):
    return bytes((size >> shift) & 127 for shift in (21, 14, 7, 0))


def int_from_syncsafe(data):
    return sum(n << shift for n, shift in zip(data, (21, 14, 7, 0)))


class Probe:
    def __init__(self, executable, root):
        self.executable = executable
        self.root = root
        self.state = root / "state"
        self.observations = []
        self.state.mkdir()
        info = self.data("info")
        if not self.state.samefile(info["data_directory"]):
            raise RuntimeError("CLI 没有使用隔离数据目录，已中止。")

    def call(self, command, *args, payload=None):
        cmd = [self.executable, "--mode", "headless", "--data-dir", self.state,
               *command.split(), *map(str, args)]
        if payload is not None:
            cmd.extend(["--input", "-"])
        result = subprocess.run(cmd, cwd=self.root, timeout=45, capture_output=True,
                                encoding="utf-8", input=json.dumps(payload) if payload is not None else "")
        if result.returncode not in (0, 1, 2, 3, 4, 5, 130):
            raise RuntimeError(f"{command} 异常退出 {result.returncode}")
        reply = json.loads(result.stdout)
        reply["exit"] = result.returncode
        return reply

    def data(self, command, *args, payload=None):
        result = self.call(command, *args, payload=payload)
        if result["exit"] or not result.get("ok"):
            raise RuntimeError(f"{command} 前置步骤失败。{str(result)[:480]}")
        return result["data"]

    def save(self, file, **updates):
        return self.data("tags set", file, payload={"updates": {k: [v] for k, v in updates.items()}})

    def read(self, file):
        return self.data("tags read", file)["tags"]

    def settings(self, **changes):
        self.data("settings set", payload={"settings": changes})

    def sample(self, name):
        file = self.root / (name + ".wav")
        file.parent.mkdir(exist_ok=True, parents=True)
        with wave.open(str(file), "wb") as out:
            out.setparams((1, 2, 8000, 0, "NONE", ""))
            out.writeframes(bytes(16000))
        return file

    def observe(self, case, issue, **evidence):
        self.observations.append({"case": case, "reproduced": bool(issue), "observed": evidence})

    def external_files(self):
        track = self.sample("F01")
        self.save(track, TITLE="sample")
        side = track.with_suffix(".lrc")
        side.write_bytes(b"independent text")
        self.settings(save_sidecar_lyrics=True)
        result = self.call("tags clear", track)
        after = side.read_bytes() if side.exists() else None
        if result["exit"] == 0 and result["data"].get("operation_id"):
            self.data("batch undo", result["data"]["operation_id"])
        restored = side.exists() and side.read_bytes() == b"independent text"
        self.observe("F01", after != b"independent text", exit=result["exit"],
                     size_after=len(after) if after is not None else None, kept_after_undo=restored)
        self.settings(save_sidecar_lyrics=False)

        img = self.root / "picture.png"
        img.write_bytes(image_bytes())
        picture = self.data("cover import", img)
        for kind, payload in [("lyrics", {"text": "test"}), ("cover", {"picture": picture})]:
            target = self.sample("F02-" + kind)
            before = target.read_bytes()
            reply = self.call(kind + " export", target, payload=payload)
            after = target.read_bytes() if target.exists() else b""
            self.observe("F02/" + kind, before != after, exit=reply["exit"],
                         before_bytes=len(before), after_bytes=len(after), header=after[:4].hex())

        first, second = self.sample("first/test"), self.sample("second/test")
        self.save(first, LYRICS="FIRST")
        self.save(second, LYRICS="SECOND")
        out = self.root / "output"
        self.settings(save_sidecar_lyrics=True, lyrics_directory=str(out))
        changes = self.data("tags transform", first, second, "--field", "LYRICS", "--operation", "lower")
        result = self.call("tags apply", payload={"items": changes})
        outputs = sorted(p.read_text("utf-8-sig") for p in out.glob("*.lrc"))
        self.observe("F03", result["exit"] == 0 and len(outputs) == 1,
                     exit=result["exit"], outputs=outputs)
        self.settings(save_sidecar_lyrics=False, lyrics_directory="")

        track = self.sample("F04")
        self.save(track, LYRICS="keep")
        track.with_suffix(".lrc").write_bytes(b"")
        report = self.call("batch preview", track, "--operation", "lyrics_import")
        items = report.get("data", {}).get("items", [])
        if items:
            self.call("batch apply", payload={"operation": "lyrics_import", "items": items})
        current = self.read(track).get("LYRICS")
        self.observe("F04", current != ["keep"], preview_rows=len(items), lyrics=current)
        return picture

    def history(self):
        a = self.sample("F05-before")
        b = a.with_name("F05-after.wav")
        original = a.read_bytes()
        plan = self.data("rename preview", a, "--pattern", b.stem)
        move = self.data("rename apply", payload={"items": plan})
        previous = b.stat()
        # 模拟 Linux 其他读取者仍打开旧文件，避免旧 inode 恰好立即被复用。
        with b.open("rb") if sys.platform == "linux" else nullcontext():
            change = self.save(b, TITLE="change")
            self.data("batch undo", change["operation_id"])
        same = b.read_bytes() == original
        current = b.stat()
        undo = self.call("batch undo", move["operation_id"])
        self.observe("F05", same and not a.exists(), audio_restored=same,
                     identity_changed=not os.path.samestat(previous, current),
                     mtime_restored=previous.st_mtime_ns == current.st_mtime_ns,
                     rename_undo=undo["status"], original_name_exists=a.exists())

        track = self.sample("F07")
        save = self.save(track, TITLE="portable")
        old = self.state
        self.state = self.state.rename(self.root / "state-moved")
        result = self.call("batch undo", save["operation_id"])
        self.state = self.state.rename(old)
        second = None
        if result["exit"]:
            second = self.call("batch undo", save["operation_id"])["status"]
        self.observe("F07", result["exit"] and second == "success",
                     moved=result["status"], moved_back=second)

        track = self.sample("F12")
        self.save(track, TITLE="A")
        stamp = track.stat().st_mtime_ns
        with track.open("r+b") as f:
            f.seek(48)
            old_byte = f.read(1)[0]
            f.seek(48)
            f.write(bytes([old_byte ^ 1]))
        os.utime(track, ns=(stamp, stamp))
        may_undo = self.data("tags history", track)[0]["can_undo"]
        actual = self.call("tags undo", track)["status"]
        self.observe("F12", may_undo and actual != "success", can_undo=may_undo, outcome=actual)

        track = self.sample("F14")
        legacy = self.root / "history"
        legacy.mkdir()
        future = datetime.now(timezone.utc).replace(tzinfo=None) + timedelta(hours=1)
        with closing(sqlite3.connect(legacy / "MusicTag.db")) as db:
            db.execute("CREATE TABLE tagshistory(serial TEXT PRIMARY KEY, filepath TEXT,"
                       "createtime DATETIME, title TEXT)")
            db.execute("INSERT INTO tagshistory VALUES (?,?,?,?)",
                       ("1", str(track), future.isoformat(sep=" ", timespec="milliseconds"), "old"))
            db.commit()
        imported = self.call("migration import", legacy)
        self.settings(history_limit=1, backup_enabled=True)
        save = self.save(track, TITLE="new")
        outcome = self.call("batch undo", save["operation_id"])
        self.observe("F14", outcome["exit"] != 0, undo=outcome["status"],
                     imported=imported.get("data", {}).get("history_imported"))
        self.settings(history_limit=20)

    def parameter_handling(self):
        for name, args, payload in [
            ("F08", ["--tag", "TITLE"], {"clear": True}),
            ("S09/fields", [], {"fields": ["COMMENT"]}),
            ("S09/empty", [], {"updates": {}}),
        ]:
            track = self.sample(name)
            self.save(track, TITLE="title", ARTIST="keep", COMMENT="note")
            reply = self.call("tags clear", track, *args, payload=payload)
            fields = self.read(track)
            self.observe(name, "ARTIST" not in fields, exit=reply["exit"], remaining=sorted(fields))

        track = self.sample("F09")
        self.save(track, TITLE="old")
        outcome = self.call("tags set", track, "--set", "TITLE=new", "--fill-empty-fields", "title")
        value = self.read(track)["TITLE"]
        self.observe("F09", value != ["old"], exit=outcome["exit"], title=value)

        track = self.sample("F10")
        config = self.call("settings set", payload={"settings": {
            "save_sidecar_lyrics": True, "lyrics_filename_pattern": "{unknown}"}})
        saved = self.call("tags set", track, "--set", "LYRICS=test")
        rows = saved.get("data", {}).get("succeeded", [])
        warning = bool(rows and rows[0].get("warnings"))
        self.observe("F10", config["exit"] == saved["exit"] == 0 and warning,
                     config_exit=config["exit"], save_exit=saved["exit"], warning=warning)
        self.settings(save_sidecar_lyrics=False, lyrics_filename_pattern="{filename}")

        track = self.sample("F11")
        result = self.call("tags set", track, track, "--set", "TITLE=once")
        rows = result.get("data", {}).get("succeeded", [])
        written = sum(bool(r.get("tag_saved")) for r in rows)
        self.observe("F11", len(rows) > written, successes=len(rows), writes=written)

    def during_write(self):
        """第一项已提交时，由另一个进程在正常路径改写尚未处理的最后一项。"""
        for kind in ("tags", "rename", "batch"):
            paths = [self.sample(f"R02/{kind}/song-{i:02}") for i in range(32)]
            self.data("tags set", *paths, payload={"updates": {
                "TITLE": ["BEFORE"], "LYRICS": ["[00:01.00]BEFORE"]}})
            alternate = self.sample("alternate-" + kind)
            self.save(alternate, TITLE="EXTERNAL", LYRICS="[00:01.00]EXTERNAL")
            new_bytes = alternate.read_bytes()
            if kind == "tags":
                rows = self.data("tags transform", *paths, "--field", "TITLE", "--operation", "lower")
                plan = {"items": rows}
            elif kind == "rename":
                rows = self.data("rename preview", *paths, "--pattern", "renamed-{filename}")
                plan = {"items": rows}
            else:
                opts = {"operation": "lyrics_transform", "operations": ["remove_timestamps"]}
                rows = self.data("batch preview", *paths, payload=opts)["items"]
                plan = {**opts, "items": rows}
            if len(rows) != len(paths) or not all(row.get("source_version") for row in rows):
                raise RuntimeError(f"{kind} 预览缺少有效版本，未执行并发检查")
            key = "from" if kind == "rename" else "path"
            first, last = Path(rows[0][key]), Path(rows[-1][key])
            if first not in paths or last not in paths or first == last:
                raise RuntimeError("预览返回了不属于本次测试的输入路径")
            original = first.stat()
            old_last = last.stat()
            plan_file = self.root / "plan.json"
            plan_file.write_text(json.dumps(plan), encoding="utf-8")
            command = [self.executable, "--mode", "headless", "--data-dir", self.state,
                       kind, "apply", "--input", plan_file]
            observed = False
            result_file = self.root / "response.json"
            with result_file.open("wb") as output, subprocess.Popen(
                command, cwd=self.root, stdin=subprocess.DEVNULL, stdout=output,
                stderr=subprocess.PIPE, encoding="utf-8"
            ) as child:
                start = time.monotonic()
                try:
                    while child.poll() is None and time.monotonic() - start < 15:
                        try:
                            done = not os.path.samestat(original, first.stat())
                        except FileNotFoundError:
                            done = True
                        if done:
                            # 不创建缺失文件，只对仍为原始实例的临时文件做模拟修改。
                            try:
                                with last.open("r+b") as target:
                                    if os.path.samestat(old_last, os.fstat(target.fileno())):
                                        target.write(new_bytes)
                                        target.truncate()
                                        observed = True
                            except (PermissionError, FileNotFoundError):
                                pass
                            break
                        time.sleep(0.001)
                    child.communicate(timeout=60)
                except BaseException:
                    child.kill()
                    child.wait()
                    raise
            if not observed:
                raise RuntimeError(f"{kind} 未能在最后一项提交前写入测试数据，无法判定")
            reply = json.loads(result_file.read_bytes())
            summary = reply.get("data", {}).get("summary", {})
            changed = not last.exists() or last.read_bytes() != new_bytes
            label = "control/batch" if kind == "batch" else "R02/" + kind
            self.observe(label, changed, outcome=reply["status"], last_file_changed=changed,
                         succeeded=summary.get("succeeded"), failed=summary.get("failed"))

    def preview(self):
        a = self.sample("R01")
        self.save(a, TITLE="BEFORE")
        items = self.data("tags transform", a, "--field", "TITLE", "--operation", "lower")
        self.save(a, TITLE="CHANGED")
        guarded = self.call("tags apply", payload={"items": items})
        for row in items:
            row.pop("source_version", None)
        unguarded = self.call("tags apply", payload={"items": items})
        value = self.read(a)["TITLE"]
        self.observe("R01", unguarded["exit"] == 0 and value != ["CHANGED"],
                     with_version=guarded["status"], without_version=unguarded["status"], title=value)

        a = self.sample("R03")
        plan = self.data("rename preview", a, "--pattern", "R03-later", "--sidecars")
        a.with_suffix(".lrc").write_bytes(b"new since preview")
        outcome = self.call("rename apply", "--sidecars", payload={"items": plan})
        moved = (a.parent / "R03-later.lrc").exists()
        self.observe("R03", moved, outcome=outcome["status"], added_file_moved=moved)

        a = self.sample("R04")
        sidecar = a.with_suffix(".lrc")
        prefix = b"[00:02.00]" + b"p" * 250
        sidecar.write_bytes(prefix + b"ONE")
        plan = self.data("batch preview", a, "--operation", "lyrics_import")
        stamp = sidecar.stat().st_mtime_ns
        sidecar.write_bytes(prefix + b"TWO")
        os.utime(sidecar, ns=(stamp, stamp))
        result = self.call("batch apply", payload={"operation": "lyrics_import", "items": plan["items"]})
        tail = self.read(a).get("LYRICS", [""])[0][-3:]
        self.observe("R04", tail == "TWO", outcome=result["status"], tail=tail)

        a = self.sample("R07")
        preview = self.call("rename preview", a, "--pattern", "{ext} - {filename}")
        items = preview.get("data", [])
        applied = None
        if preview["exit"] == 0 and items and not items[0].get("error"):
            applied = self.call("rename apply", payload={"items": items})["status"]
        self.observe("R07", applied is not None and applied != "success",
                     preview=preview["status"], apply=applied)

    def media(self, picture):
        track = self.sample("M04")
        self.data("tags set", track, payload={"pictures": [picture]})
        args = {"operation": "cover_resize", "format": "jpeg", "max_dimension": 48, "quality": 81}
        preview = self.data("batch preview", track, payload=args)
        self.settings(cover_write_format="png", cover_max_dimension=32)
        out = self.call("batch apply", payload={**args, "items": preview["items"]})
        current = self.data("tags read", track)["pictures"][0]
        mime = current["mime_type"]
        size = struct.unpack(">II", bytes(current["data"][16:24])) if mime == "image/png" else None
        self.observe("M04", out["exit"] == 0 and mime != "image/jpeg",
                     requested="jpeg", mime=mime, png_size=size, exit=out["exit"])
        self.settings(cover_write_format="auto", cover_max_dimension=1600)

        track = self.sample("M05")
        wrong = dict(picture, mime_type="image/jpeg")
        outcome = self.call("tags set", track, payload={"pictures": [wrong]})
        images = self.data("tags read", track)["pictures"]
        mismatched = bool(images and images[0]["mime_type"] == "image/jpeg"
                          and bytes(images[0]["data"]).startswith(b"\x89PNG"))
        self.observe("M05", mismatched, exit=outcome["exit"], png_declared_jpeg=mismatched)

        invalid = self.call("cover resize", "--quality", "257", payload={"picture": picture})
        self.observe("M06", invalid["exit"] == 0, quality=257, exit=invalid["exit"])

        path = self.root / "M09.lrc"
        text = "\n[00:01.00]test"
        path.write_bytes(text.encode("utf-16le"))
        result = self.call("lyrics import", path)
        contains_nul = "\0" in result.get("data", {}).get("text", "")
        self.observe("M09", contains_nul, exit=result["exit"], contains_nul=contains_nul)

        result = self.call("lyrics transform", payload={
            "text": "[１２:３４.５６]test", "operation": "normalize_timestamps"})
        text = result.get("data", {}).get("text", "")
        self.observe("M10", text.startswith("[00:00"), output=text)
        result = self.call("lyrics merge", payload={
            "mode": "same_line", "original": "[offset:1000]\n[00:02.00]A",
            "translation": "[00:01.00]B"})
        text = result.get("data", {}).get("text", "")
        self.observe("M11", "[00:01.000]B" in text and "[00:02.000]A" in text, output=text)
        result = self.call("lyrics merge", payload={
            "mode": "delayed_translation", "original": "[00:01.00][00:05.00]X\n[00:03.00]A",
            "translation": "[00:01.00]Y\n[00:05.00]Z\n[00:03.00]B"})
        text = result.get("data", {}).get("text", "")
        self.observe("M12", "[00:05.000]X\n[00:02.990]Z" in text, output=text)

    def tag_containers(self, tak_path, mp3_path):
        # 仅使用项目测试中同一对夹具。源文件只读，不接收个人曲库。
        tak_audio = tak_path.read_bytes()
        mp3_audio = mp3_path.read_bytes()
        if (hashlib.sha256(tak_audio).hexdigest() !=
                "ee7b2aa03736943d30cfc38bb098f3eb018117949e4b8a4a9d5d53e17f70e353"
                or hashlib.sha256(mp3_audio).hexdigest() !=
                "100a0519f0edcc1caf6a1105444cc9e28cf1da235619fc7e66e02b6490cdbe54"):
            raise ValueError("需要项目原始 synthetic.tak 和 TagLib 2.3.2 的 lame_cbr.mp3 夹具")

        def ape_title(value):
            item = struct.pack("<II", len(value), 0) + b"Title\0" + value

            def marker(flags):
                return b"APETAGEX" + struct.pack("<4I8x", 2000, 32 + len(item), 1, flags)

            return marker(0xa0000000) + item + marker(0x80000000)

        tak = self.root / "fixture.tak"
        lengths = []
        for n in (52, 53, 54):
            tak.write_bytes(tak_audio + ape_title(b"x" * n))
            lengths.append(len(self.read(tak).get("TITLE", [""])[0]))
        self.observe("M15", lengths != [52, 53, 54], title_lengths=lengths)

        if mp3_audio.startswith(b"ID3"):
            mp3_audio = mp3_audio[10 + int_from_syncsafe(mp3_audio[6:10]):]
        if mp3_audio[-128:-125] == b"TAG":
            mp3_audio = mp3_audio[:-128]
        mp3 = self.root / "fixture.mp3"

        def frame(name, value):
            return name + syncsafe(len(value)) + b"\0\0" + value

        def make_track(*frames, tail=b""):
            body = frame(b"TIT2", b"\x03Primary") + b"".join(frames)
            mp3.write_bytes(b"ID3\x04\0\0" + syncsafe(len(body)) + body + mp3_audio + tail)

        v1 = (b"TAG" + b"secondary".ljust(30) + b"SampleArtist".ljust(30)
              + b"Album".ljust(30) + b"2000" + b"Comment".ljust(30) + b"\xff")
        make_track(tail=v1)
        result = self.call("tags set", mp3, "--set", "GENRE=folk", "--id3v2-version", "4")
        has_artist = b"SampleArtist" in mp3.read_bytes()[-128:]
        self.observe("M16", result["exit"] == 0 and not has_artist,
                     exit=result["exit"], id3v1_artist_retained=has_artist)

        make_track(frame(b"USLT", b"\x03eng\0sample-a"), frame(b"USLT", b"\x03zho\0sample-b"))
        result = self.call("tags set", mp3, "--set", "TITLE=changed", "--id3v2-version", "4")
        content = mp3.read_bytes()
        id3 = content[10:10 + int_from_syncsafe(content[6:10])]
        self.observe("M17", result["exit"] == 0 and id3.count(b"USLT") != 2,
                     exit=result["exit"], uslt_count=id3.count(b"USLT"), txxx_count=id3.count(b"TXXX"))

        make_track(frame(b"TPE1", b"\x03Artist"), tail=ape_title(b"alternate"))
        result = self.call("tags clear", mp3, "--tag", "TITLE")
        secondary_title = b"Title\0alternate" in mp3.read_bytes()
        self.observe("M18", result["exit"] == 0 and secondary_title,
                     exit=result["exit"], title_read=self.read(mp3).get("TITLE"),
                     alternate_present=secondary_title)

    def migration(self):
        self.settings(online_search_limit=15, check_updates_on_startup=False)
        old = self.root / "legacy"
        old.mkdir()
        config = {
            "CheckForUpdatesOnStartup": "True",
            "WebSearchItemsLimit": "9",
            "LyricDownload_DownloadTrans_Enable": "True",
            "LyricDownload_DownloadTrans_LyricFormat": "2",
        }
        for kind, active, limit in [("CombTags", False, 2), ("Lyric", True, 9), ("Picture", True, 5)]:
            config[kind + "Info_SourceItemList"] = json.dumps([
                {"Src": 0, "Enabled": active, "Seq": 1, "WebSearchItemsLimit": limit}])
        text = "".join(f'<setting name="{k}"><value>{escape(v)}</value></setting>'
                       for k, v in config.items())
        (old / "MusicTag.config").write_text(
            "<configuration><userSettings><MusicTag>" + text
            + "</MusicTag></userSettings></configuration>", encoding="utf-8")
        imported = self.data("migration import", old)
        current = self.data("settings get")
        limit = current["online_search_limit"]
        startup = current["check_updates_on_startup"]
        self.observe("S01", limit != 15 or startup, search_limit=limit, startup=startup)
        modes = [current.get(group, {}).get("lyric_translation_mode")
                 for group in ("online_application_options", "auto_match_options")]
        top = current["lyric_translation_mode"]
        self.observe("S02", top == "delayed_translation" and "original" in modes,
                     global_mode=top, nested_modes=modes)
        provider = current.get("online_provider_search_limits", {}).get("netease")
        self.observe("S17", provider == 2, disabled_limit=2, enabled_limits=[9, 5],
                     applied=provider, warnings=len(imported.get("warnings", [])))

        bad = self.root / "bad"
        bad.mkdir()
        (bad / "MusicTag.config").write_text("<broken>", encoding="utf-8")
        result = self.call("migration import", bad)
        self.observe("S07", result["exit"] == 0 and not result.get("data", {}).get("settings_imported"),
                     exit=result["exit"], warnings=len(result.get("data", {}).get("warnings", [])))

        result = self.call("settings set", payload={"settings": {"column_widths": {"name": "wrong"}}})
        stored = self.data("settings get").get("column_widths", {}).get("name")
        self.observe("S04", stored == "wrong", exit=result["exit"], stored=stored)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path, help="待测的 music-tag-cli 可执行文件")
    parser.add_argument("--strict", action="store_true", help="仍能复现任意问题时返回 1")
    parser.add_argument("--during-write", action="store_true",
                        help="另测三组 32 首的批次，在第一项完成后改动最后一项")
    parser.add_argument("--fixtures", nargs=2, type=Path, metavar=("TAK", "MP3"),
                        help="另测项目的 synthetic.tak 与 TagLib 的 lame_cbr.mp3 夹具副本")
    args = parser.parse_args()
    exe = args.cli.expanduser().resolve(strict=True)
    if not exe.is_file():
        parser.error("请指定 CLI 可执行文件")
    with tempfile.TemporaryDirectory(prefix="riffden-audit-") as folder:
        probe = Probe(exe, Path(folder).resolve())
        picture = probe.external_files()
        probe.history()
        probe.parameter_handling()
        probe.preview()
        probe.media(picture)
        if args.during_write:
            probe.during_write()
        if args.fixtures:
            probe.tag_containers(*args.fixtures)
        probe.migration()
    count = sum(item["reproduced"] for item in probe.observations)
    print(json.dumps({"cli_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
                      "platform": sys.platform, "checks": len(probe.observations),
                      "reproduced": count, "items": probe.observations},
                     ensure_ascii=False, indent=2))
    return int(args.strict and count > 0)


if __name__ == "__main__":
    sys.exit(main())
