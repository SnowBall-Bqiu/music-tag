"""Opt-in connectivity probes. Print counts and diagnostics only. No user library or account."""
import argparse
import base64
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import wave

import receipt_schema


def artwork_probe(call, root, kind, providers):
    query = "Piano" if kind == "song" else "Mozart"
    reply = call("cover", "search", query, "--kind", kind, body={"providers": providers})
    data = reply.get("data") or {}
    rows = data.get("results", [])
    modes = data.get("search_modes", {})
    counts = Counter(row["provider"] for row in rows)
    assert len(rows) == len({row["cover_url"] for row in rows})
    accepted = {"song": {"song"}, "album": {"album"}, "artist": {"artist", "artist_albums"}}[kind]
    # A song-filter fallback is useful in the app, but cannot verify a direct lookup.
    direct = [row for row in rows if modes.get(row["provider"]) in accepted]
    attempts = []
    verified = None
    extensions = {"image/jpeg": "jpg", "image/png": "png", "image/webp": "webp", "image/gif": "gif"}
    for row in direct:
        provider = row["provider"]
        assert provider in providers
        if kind != "song":
            assert row["id"].startswith(f"artwork:{kind}:")
        cover = call("cover", "download", row["cover_url"])
        if not cover.get("ok"):
            attempts.append({"provider": provider, "error": cover.get("error")})
            continue
        picture = cover["data"]
        mime = picture["mime_type"]
        blob = base64.b64decode(picture["data"], validate=True)
        assert blob
        image = root / f"{kind}.{extensions[mime]}"
        call("cover", "export", image, body={"picture": picture}, required=True)
        assert image.read_bytes() == blob
        decoded = call("cover", "import", image, required=True)["data"]
        assert decoded["mime_type"] == mime and base64.b64decode(decoded["data"], validate=True) == blob
        verified = {"provider": provider, "mode": modes[provider], "mime_type": mime, "bytes": len(blob),
                    "sha256": hashlib.sha256(blob).hexdigest(), "round_trip": True}
        break
    print(json.dumps({"kind": kind, "status": reply["status"], "counts": dict(counts),
                      "modes": modes, "direct_candidates": len(direct), "failed_downloads": attempts,
                      "image_checked": verified["provider"] if verified else "none", "verified": verified,
                      "errors": data.get("errors", reply.get("error"))}, ensure_ascii=False), flush=True)
    return verified is not None


def update_probe(call, version, checked):
    update = call("update", "check")
    detail = update.get("data") or {}
    print(json.dumps({"update_check": update["status"], "status": detail.get("status"),
                      "current_version": detail.get("current_version"), "available": detail.get("available"),
                      "error": update.get("error"), "checked": sorted(checked)}, ensure_ascii=False), flush=True)
    if not update.get("ok"):
        return False
    assert detail["current_version"] == version
    assert detail["available"] is (detail["status"] == "update_available")
    assert detail["url"].startswith("https://github.com/SnowBall-Bqiu/music-tag/releases")
    return detail["status"] in {"no_release", "up_to_date", "update_available"}


def main(exe, release_check):
    with tempfile.TemporaryDirectory(prefix="riffden-metadata-") as directory:
        root = Path(directory).resolve()
        state = root / "app"
        state.mkdir()
        env = {**os.environ, "RIFFDEN_CREDENTIAL_DIR": str(root / "credentials")}

        specs = {}
        checked = set()

        def call(*words, body=None, required=False):
            cmd = [exe, "--mode", "headless", "--data-dir", state, "--compact-pictures", *words]
            if body is not None:
                cmd.extend(["--input", "-"])
            outcome = subprocess.run(cmd, env=env, cwd=root, capture_output=True, timeout=125,
                                     input=b"" if body is None else json.dumps(body).encode())
            if outcome.returncode not in (0, 1, 3, 4):
                raise RuntimeError(f"{words[0]} protocol failure {outcome.returncode}")
            report = json.loads(outcome.stdout)
            if required and outcome.returncode:
                raise RuntimeError(report.get("error", {}).get("code", words[0]))
            if specs:
                name = words[0] if words[0] in specs else " ".join(words[:2])
                receipt_schema.validate(specs[name], report, checked)
            return report

        schema = call("schema", required=True)
        version = schema["capabilities"]["version"]
        specs = receipt_schema.catalog(schema["commands"])
        info = call("info", required=True)["data"]
        if not state.samefile(info["data_directory"]):
            raise RuntimeError("The app did not select the test profile")
        sources = [item["id"] for item in info["providers"]]
        assert not call("settings", "get", required=True)["data"]["lastfm_key_configured"]
        call("settings", "set", body={"settings": {"online_search_limit": 4,
             "online_provider_search_limits": {"itunes": 2}, "providers": sources}}, required=True)
        if release_check:
            # One successful direct provider suffices. Do not query other services unnecessarily.
            album = any(artwork_probe(call, root, "album", [source]) for source in ("itunes", "musicbrainz"))
            updated = update_probe(call, version, checked)
            if not (album and updated):
                raise SystemExit(f"Live release verification failed (album={album}, update={updated})")
            return

        track = root / "blank.wav"
        with wave.open(str(track), "wb") as stream:
            stream.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
            stream.writeframes(bytes(16000))
        candidate = None
        for query in ("Mozart", "Beethoven"):
            reply = call("online", "search", query)
            result = reply.get("data", {})
            counts = Counter(row["provider"] for row in result.get("results", []))
            for provider, count in counts.items():
                assert provider in sources and count <= (2 if provider == "itunes" else 4)
            print(json.dumps({"query": query, "status": reply["status"], "counts": dict(counts),
                              "errors": result.get("errors", reply.get("error"))}, ensure_ascii=False), flush=True)
            if candidate is None:
                items = result.get("results", [])
                candidate = next((r for provider in ("itunes", "musicbrainz", "netease") for r in items
                                  if r["provider"] == provider and r.get("id")), None)

        if candidate:
            provider, ident = candidate["provider"], candidate["id"]
            details = call("online", "details", provider, ident, "--no-include-lyrics")
            if details.get("ok"):
                assert str(details["data"]["id"]) == ident and not details["data"].get("lyrics")
            print(json.dumps({"details": provider, "status": details.get("status"),
                              "error": details.get("error")}, ensure_ascii=False), flush=True)
            call("online", "reference-set", track, "--provider", provider, "--id", ident, required=True)
            assert call("online", "reference", track, required=True)["data"]["reference"] == {
                "provider": provider, "id": ident}
            reply = call("online", "reference-resolve", track)
            if reply.get("ok"):
                assert str(reply["data"]["track"]["id"]) == ident and reply["data"]["track"]["provider"] == provider
            print(json.dumps({"reference": provider, "same_id": reply.get("ok"), "error": reply.get("error")},
                             ensure_ascii=False), flush=True)

        for kind in ("song", "album", "artist"):
            artwork_probe(call, root, kind, ["itunes", "musicbrainz", "netease", "qq"])
        update_probe(call, version, checked)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--release-check", action="store_true",
                        help="Require a real GitHub response and a direct album image round trip")
    arguments = parser.parse_args()
    main(arguments.cli.resolve(strict=True), arguments.release_check)
