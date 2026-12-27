"""Anonymous hosted diagnostics for the extracted CLI. No audio or lyric requests.

Run with an optional --release-log containing the same job's test-live-metadata.py
--release-check --archive-sample stdout. Only fixed labels, counts and outcomes
are published. Every CLI profile, image and synthetic silent WAV is temporary.
"""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time
import traceback
from urllib.parse import urlsplit
import wave

import receipt_schema


verify_picture = runpy.run_path(str(Path(__file__).with_name("test-live-metadata.py")))["verify_picture"]
SOURCES = ("itunes", "musicbrainz", "netease", "qq", "kuwo", "kugou", "vgmdb", "lastfm")
# KuGou's legacy detail response can include lyrics and playback data.
DETAILS = ("itunes", "musicbrainz", "netease", "qq", "kuwo", "vgmdb")
KINDS = ("song", "album", "artist")
PROBES = ("search", "details", *KINDS)
COOLDOWN = {"itunes": 3.2, "musicbrainz": 1.2, "vgmdb": 1.2, "archive": 1.2}
LIMIT = {name: 2 if name == "itunes" else 4 for name in SOURCES}
STOP = {"credentials_required", "access_denied", "rate_limited", "http_401", "http_403", "http_429",
        "region_or_opaque", "certificate", "certificate_name"}


def reason(message):
    # No server-controlled text, URLs, usernames or CLI exception strings in CI.
    assert isinstance(message, str) and message.strip()
    if match := re.search(r"HTTP ([1-5][0-9]{2})\b", message):
        return "http_" + match[1]
    if match := re.search(r"错误码 (-?[0-9]{1,8})\b", message):
        return "provider_" + match[1]
    for label, marker in [
        ("credentials_required", "需要应用 API key"),
        ("certificate_name", "证书与主机名"),
        ("certificate", "证书"),
        ("region_or_opaque", "未返回可读列表"),
        ("archive_connection", "无法连接封面档案服务"),
        ("timeout", "超时"),
        ("rate_limited", "过于频繁|要求稍后重试"),
        ("access_denied", "拒绝匿名|拒绝请求"),
        ("connection", "无法连接|连接被拒绝|连接在响应|网络请求失败|网络响应不完整"),
        ("invalid_json", "有效 JSON"),
        ("invalid_image", "封面响应不是支持"),
        ("response_limit", "响应超过"),
        ("redirect", "重定向"),
        ("missing_record", "未找到|没有可读取的曲目表"),
        ("response_shape", "未返回|响应缺少|接口可能|结构可能|缺少有效|缺少标题|与请求不符"),
    ]:
        if re.search(marker, message):
            return label
    return "unclassified"


def result(status, reasons=(), **counts):
    return {"status": status, **counts, "reasons": sorted(set(reasons))}


class Probe:
    def __init__(self, cli, root):
        self.root = root
        self.state = root / "profile"
        self.state.mkdir()
        self.cmd = [cli, "--mode", "headless", "--data-dir", self.state, "--compact-pictures"]
        # Never pass runner tokens, provider keys, proxy credentials or an existing profile.
        self.env = {k: v for k, v in os.environ.items() if k.upper() in {
            "PATH", "SYSTEMROOT", "WINDIR", "TEMP", "TMP", "TMPDIR", "LANG", "LC_ALL"
        }}
        self.env.update(HOME=str(root), USERPROFILE=str(root), RIFFDEN_CREDENTIAL_DIR=str(root / "keys"))
        self.specs = {}
        self.checked = set()
        self.next_request = {}
        self.images = {}
        self.blocked = {}
        self.rows = {source: {} for source in SOURCES}
        self.stage = "start"

    def call(self, *words, body=None, required=False, active=()):
        self.stage = " ".join(words[:1] if words[0] in {"schema", "info"} else words[:2])
        if self.stage == "online details":
            assert words[2] in DETAILS and words[-1] == "--no-include-lyrics"
        if active:
            time.sleep(max(0, max(self.next_request.get(p, 0) for p in active) - time.monotonic()))
        cmd = self.cmd + list(words)
        if body is not None:
            cmd += ["--input", "-"]
        proc = subprocess.run(cmd, cwd=self.root, env=self.env, capture_output=True, timeout=125,
                              input=b"" if body is None else json.dumps(body).encode())
        for name in active:
            self.next_request[name] = time.monotonic() + COOLDOWN.get(name, 0.55)
        reply = json.loads(proc.stdout)
        if self.stage == "schema":
            assert proc.returncode == 0
            return reply
        assert proc.returncode in (0, 1, 3)
        assert reply["status"] == {0: "success", 1: "failed", 3: "partial"}[proc.returncode]
        assert reply["ok"] is (proc.returncode == 0)
        assert not required or reply["ok"]
        spec = self.specs[self.stage]
        assert reply["mode"] == "headless" and reply["command"] == spec["operation"]
        receipt_schema.validate(spec, reply, self.checked)
        return reply

    def setup(self):
        self.specs = receipt_schema.catalog(self.call("schema")["commands"])
        info = self.call("info", required=True)["data"]
        assert self.state.samefile(info["data_directory"])
        assert sorted(p["id"] for p in info["providers"]) == sorted(SOURCES)
        assert self.call("settings", "get", required=True)["data"]["lastfm_key_configured"] is False
        self.call("settings", "set", required=True, body={"settings": {
            "providers": SOURCES, "online_search_limit": 4, "online_provider_search_limits": {"itunes": 2}
        }})

    def reuse(self, path):
        self.stage = "release_log"
        for line in path.read_text(encoding="utf-8-sig").splitlines():
            if not line.strip():
                continue
            doc = json.loads(line)
            if "archive_sample" in doc:
                assert re.fullmatch(r"[0-9a-f-]{36}", doc["archive_sample"])
                url = "https://coverartarchive.org/release/" + doc["archive_sample"] + "/front-500"
                if doc["verified"]:
                    assert doc["verified"]["round_trip"] is True and doc["status"] == "success"
                    self.images[url] = None
                else:
                    self.images[url] = reason(doc["error"]["message"])
            if doc.get("kind") != "album":
                continue
            (source,) = doc["requested"]
            assert source in {"itunes", "musicbrainz"} and "album" not in self.rows[source]
            count = doc["counts"].get(source, 0)
            mode = doc["modes"].get(source)
            assert mode in {None, "album", "song_filter"} and 0 <= count <= LIMIT[source]
            failures = [reason(e["message"]) for e in doc["errors"]]
            if STOP.intersection(failures):
                self.blocked[source] = STOP.intersection(failures)
            attempts = [reason(e["error"]["message"]) for e in doc["failed_downloads"]]
            if doc["verified"]:
                assert doc["verified"]["round_trip"] is True and doc["verified"]["provider"] == source
                assert doc["verified"]["mode"] == mode == "album" and doc["direct_candidates"] == count > 0
                status = "verified"
            elif attempts:
                status = "download_failed"
            elif failures:
                status = "search_failed"
            else:
                assert doc["direct_candidates"] == 0
                status = "no_direct_art"
            self.rows[source]["album"] = result(status, failures + attempts, mode=mode, count=count,
                                                 failed_downloads=len(attempts), reused=True)
        assert any("album" in entry for entry in self.rows.values())
        # The earlier job step has its own CLI rate-limit clock.
        self.next_request.update({source: time.monotonic() + wait for source, wait in COOLDOWN.items()})

    def search(self, sources, query, kind=None):
        command = ("cover", "search", query, "--kind", kind) if kind else ("online", "search", query)
        reply = self.call(*command, body={"providers": sources}, active=sources)
        data = reply["data"]
        hits = {name: [] for name in sources}
        issues = {name: [] for name in sources}
        for error in data["errors"]:
            issues[error["provider"]].append(reason(error["message"]))
        modes = data["search_modes"] if kind else {}
        assert set(modes) <= set(sources)
        assert reply["status"] == ("success" if not data["errors"] else "partial" if data["results"] else "failed")
        for name in sources:
            if STOP.intersection(issues[name]):
                self.blocked[name] = STOP.intersection(issues[name])
            if kind:
                expected = ("artist_albums" if kind == "artist" and name in {"itunes", "musicbrainz"} else kind)
                if name not in modes:
                    assert issues[name]
                elif name == "vgmdb" and kind != "song" or name == "kugou" and kind == "artist":
                    assert modes[name] == "song_filter"
                else:
                    assert modes[name] == expected or (kind != "song" and modes[name] == "song_filter")
        urls = set()
        for row in data["results"]:
            name = row["provider"]
            assert row["title"].strip() and row["id"] and not row.get("lyrics") and not row.get("translated_lyrics")
            if kind:
                mode = modes[name]
                assert row["id"].startswith(f"artwork:{kind}:") is (mode not in {"song", "song_filter"})
                assert row["cover_url"] not in urls
                urls.add(row["cover_url"])
            else:
                assert re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9:_-]{0,127}", row["id"])
            hits[name].append(row)
            assert len(hits[name]) <= LIMIT[name]
            for notice in row.get("warnings", []):
                if "公开联想" in notice:
                    issues[name].append("suggestions")
                elif "完整搜索未成功" in notice or "仅保留联想" in notice or "无法展开" in notice:
                    issues[name].append(reason(notice))
        return hits, issues, modes

    def metadata(self):
        active = [source for source in SOURCES if source not in self.blocked]
        hits, issues, _ = self.search(active, "Beethoven")
        for name in self.blocked.keys() - hits.keys():
            hits[name], issues[name] = [], list(self.blocked[name])
        assert not hits["lastfm"] and issues["lastfm"] == ["credentials_required"]
        assert any(hits.values()) or any(issues[p] for p in DETAILS)
        for name, rows in hits.items():
            status = "limited" if rows and issues[name] else "ok" if rows else "unavailable" if issues[name] else "empty"
            self.rows[name]["search"] = result(status, issues[name], count=len(rows))
            if name not in DETAILS or not rows:
                cause = {"kugou": "mixed_lyric_payload", "lastfm": "credentials_required"}.get(name, "no_candidate")
                self.rows[name]["details"] = result("skipped", [cause])
                continue
            ident = rows[0]["id"]
            reply = self.call("online", "details", name, ident, "--no-include-lyrics", active=[name])
            self.rows[name]["details"] = detail_outcome(reply, name, ident)
            if block := STOP.intersection(self.rows[name]["details"]["reasons"]):
                self.blocked[name] = block
        return hits

    def reference(self, hits):
        for name in DETAILS:
            if self.rows[name]["details"]["status"] != "verified":
                continue
            ident = hits[name][-1]["id"]
            track = self.root / "silence.wav"
            with wave.open(str(track), "wb") as output:
                output.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
                output.writeframes(bytes(16000))
            self.call("online", "reference-set", track, "--provider", name, "--id", ident, required=True)
            stored = self.call("online", "reference", track, required=True)["data"]["reference"]
            assert stored == {"provider": name, "id": ident}
            resolved = self.call("online", "reference-resolve", track, active=[name])
            outcome = detail_outcome(resolved, name, ident, reference=True)
            if block := STOP.intersection(outcome["reasons"]):
                self.blocked[name] = block
            return dict(outcome, source=name, stored=True)
        return result("skipped", ["no_verified_details"])

    def image(self, name, url):
        self.stage = "image_url"
        parsed = urlsplit(url)
        assert parsed.scheme == "https" and parsed.hostname and not parsed.username and not parsed.password
        assert parsed.port in (443, None)
        if name == "musicbrainz":
            assert parsed.hostname == "coverartarchive.org" and re.fullmatch(r"/release/[a-fA-F0-9-]{36}/front-500", parsed.path)
        else:
            assert parsed.path.lower().endswith((".jpg", ".jpeg", ".gif", ".png", ".webp", ".jfif"))
        if url not in self.images:
            group = "archive" if name == "musicbrainz" else "cdn-" + name
            reply = self.call("cover", "download", url, active=[group])
            if reply["ok"]:
                with tempfile.TemporaryDirectory(dir=self.root) as folder:
                    checked = verify_picture(self.call, Path(folder), "sample", reply["data"])
                    assert checked["round_trip"] is True
                self.images[url] = None
            else:
                failure = reply["error"]
                assert failure["code"] in {"download", "image"}
                self.images[url] = "invalid_image" if failure["code"] == "image" else reason(failure["message"])
        return self.images[url]

    def artwork(self, kind):
        active = []
        for name, row in self.rows.items():
            if kind in row:
                continue
            block = self.blocked.get(name)
            if block or (name == "vgmdb" and row["search"]["status"] == "unavailable"):
                row[kind] = result("skipped", block or row["search"]["reasons"])
            elif name == "vgmdb" and kind == "artist":
                row[kind] = result("unsupported", ["no_track_artist"])
            else:
                active.append(name)
        if not active:
            return
        hits, issues, modes = self.search(active, "Piano" if kind == "song" else "Mozart", kind)
        for name, candidates in hits.items():
            mode = modes.get(name)
            failures = []
            status = "search_failed" if issues[name] else "empty"
            for candidate in candidates:
                error = self.image(name, candidate["cover_url"])
                if error is None:
                    status = "fallback" if mode == "song_filter" else "verified"
                    break
                failures.append(error)
                status = "download_failed"
                if error in STOP or error in {"archive_connection", "connection", "timeout", "http_503"}:
                    break
            self.rows[name][kind] = result(status, issues[name] + failures, count=len(candidates),
                                           mode=mode, failed_downloads=len(failures))


def detail_outcome(reply, name, ident, reference=False):
    if not reply["ok"]:
        assert reply["error"]["code"] == "provider"
        return result("unavailable", [reason(reply["error"]["message"])])
    row = reply["data"]
    if reference:
        assert row["reference"] == {"provider": name, "id": ident}
        row = row["track"]
    assert row["provider"] == name and row["id"] == ident and row["title"].strip()
    assert not row.get("lyrics") and not row.get("translated_lyrics")
    return result("verified")


def describe(entry):
    parts = [entry["status"]]
    if entry.get("mode"):
        parts.append(entry["mode"])
    if "count" in entry:
        parts.append(str(entry["count"]))
    return " · ".join(parts + entry["reasons"])


def report(rows, reference):
    table = ["## Public metadata and artwork", "", "| Source | Search | Details | Song | Album | Artist |",
             "|---|---|---|---|---|---|"]
    totals = Counter()
    for name, row in rows.items():
        assert set(row) == set(PROBES)
        print(json.dumps({"source": name, **row}), flush=True)
        totals.update(row[k]["status"] for k in PROBES)
        table.append("| " + " | ".join([name] + [describe(row[k]) for k in PROBES]) + " |")
    print(json.dumps({"source_checks": totals, "reference": reference}), flush=True)
    table.extend(["", "Every verified image passed export and byte-identical reimport. "
                  "Song-filter fallback and artist albums are labelled separately from direct artwork.",
                  "", f"Reference round trip · {reference.get('source', 'none')} · {describe(reference)}", ""])
    if target := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(target, "a", encoding="utf-8") as stream:
            stream.write("\n".join(table))
    # Known remote outages are diagnostics. Unknown failures must be reviewed.
    outcomes = [entry for row in rows.values() for entry in row.values()] + [reference]
    assert not any("unclassified" in entry["reasons"] for entry in outcomes)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--release-log", type=Path, help="Same-run JSON lines from the strict release step")
    args = parser.parse_args()
    if not __debug__:
        raise SystemExit("Run the diagnostics with Python assertions enabled.")
    probe = None
    try:
        with tempfile.TemporaryDirectory(prefix="riffden-sources-") as folder:
            probe = Probe(args.cli.resolve(strict=True), Path(folder).resolve())
            probe.setup()
            if args.release_log:
                probe.reuse(args.release_log)
            hits = probe.metadata()
            reference = probe.reference(hits)
            print(json.dumps({"completed": "metadata", "sources": len(hits),
                              "with_candidates": sum(bool(values) for values in hits.values())}), flush=True)
            for kind in KINDS:
                probe.artwork(kind)
                print(json.dumps({"completed": kind, "states": Counter(
                    row[kind]["status"] for row in probe.rows.values())}), flush=True)
            probe.stage = "summary"
            report(probe.rows, reference)
    except Exception as exc:
        # Exception messages may contain command arguments, paths or raw service responses.
        lines = [frame.lineno for frame in traceback.extract_tb(exc.__traceback__)
                 if Path(frame.filename).name == Path(__file__).name]
        print(json.dumps({"source_probe": "failed", "stage": probe.stage if probe else "setup",
                          "failure": type(exc).__name__, "lines": lines}), flush=True)
        raise SystemExit(1) from None


if __name__ == "__main__":
    main()
