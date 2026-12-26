"""Opt-in connectivity probes. Print counts and diagnostics only. No user library or account."""
import argparse
import base64
from collections import Counter
import json
import os
from pathlib import Path
import subprocess
import tempfile
import wave

import receipt_schema


def main(exe):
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

        specs = receipt_schema.catalog(call("schema", required=True)["commands"])
        info = call("info", required=True)["data"]
        if not state.samefile(info["data_directory"]):
            raise RuntimeError("The app did not select the test profile")
        sources = [item["id"] for item in info["providers"]]
        assert not call("settings", "get", required=True)["data"]["lastfm_key_configured"]
        call("settings", "set", body={"settings": {"online_search_limit": 4,
             "online_provider_search_limits": {"itunes": 2}, "providers": sources}}, required=True)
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
            query = "Piano" if kind == "song" else "Mozart"
            reply = call("cover", "search", query, "--kind", kind, body={"providers": ["itunes", "musicbrainz", "netease", "qq"]})
            data = reply.get("data", {})
            rows = data.get("results", [])
            counts = Counter(row["provider"] for row in rows)
            assert len(rows) == len({row["cover_url"] for row in rows})
            opened = "none"
            for row in rows[:3]:
                # The CLI artwork endpoint permits image responses only.
                cover = call("cover", "download", row["cover_url"])
                if cover.get("ok"):
                    value = cover["data"]
                    assert value["mime_type"].startswith("image/") and base64.b64decode(value["data"], validate=True)
                    opened = row["provider"]
                    break
            print(json.dumps({"kind": kind, "status": reply["status"], "counts": dict(counts),
                              "modes": data.get("search_modes"), "image_checked": opened,
                              "errors": data.get("errors", reply.get("error"))}, ensure_ascii=False), flush=True)
        update = call("update", "check")
        detail = update.get("data") or {}
        print(json.dumps({"update_check": update["status"], "status": detail.get("status"),
                          "current_version": detail.get("current_version"), "available": detail.get("available"),
                          "error": update.get("error"), "checked": sorted(checked)}, ensure_ascii=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    arguments = parser.parse_args()
    main(arguments.cli.resolve(strict=True))
