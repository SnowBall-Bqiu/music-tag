"""Offline acceptance test of the actual archive, as an unprivileged Linux user."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import wave


def test_bundle(work, archive, tak_fixture):
    subprocess.run(["tar", "-xzf", archive, "-C", work], check=True)
    package = work / "MusicTag-Linux-x64"
    exe = package / "music-tag-cli"
    state = work / "数据目录"
    assert (package / "skills/riffden/SKILL.md").is_file()
    assert (package / "skills/riffden/references/usage.md").is_file()
    for path in (exe, package / "libmusic_tag_native.so"):
        dependencies = subprocess.check_output(["ldd", path], text=True)
        assert "not found" not in dependencies, dependencies
        print(path.name, dependencies)

    def run(*args, payload=None, code=0):
        command = [exe, "--data-dir", state, *args]
        if payload is not None:
            command.extend(["--input", "-"])
        result = subprocess.run(
            command, cwd=work, input=json.dumps(payload, ensure_ascii=False) if payload else "",
            text=True, capture_output=True, timeout=30,
        )
        assert result.returncode == code, (command, result.stdout, result.stderr)
        return json.loads(result.stdout)

    schema = {cmd["command"]: cmd for cmd in run("schema")["commands"]}
    assert schema["tags set"]["available"] and not schema["list selected"]["available"]
    assert run("info")["mode"] == "headless"
    assert run("list", "selected", code=4)["error"]["code"] == "desktop_required"
    song = work / "伴奏 A.wav"
    other = work / "伴奏 a.wav"
    samples = bytes(range(256)) * 250
    with wave.open(str(song), "wb") as out:
        out.setparams((1, 2, 8000, 0, "NONE", ""))
        out.writeframes(samples)
    original = song.read_bytes()
    other.write_bytes(original)
    task = run("task", "begin")["data"]["task_id"]
    active = ["--task", task]
    assert len(run(*active, "scan", song, other)["data"]["files"]) == 2
    lyrics = "[00:00.25]启航\n[00:02.00]第二句"
    lines = run(*active, "lyrics", "timeline", payload={"text": lyrics})["data"]["lines"]
    assert [line["time_ms"] for line in lines] == [250, 2000]
    saved = run(*active, "tags", "set", payload={
        "paths": [str(song)], "updates": {"LYRICS": [lyrics], "TITLE": ["启航"]},
    })["data"]
    assert saved["succeeded"][0]["tag_saved"] and not saved["summary"]["unreported"]
    tags = run(*active, "tags", "read", song)["data"]["tags"]
    assert tags["LYRICS"] == [lyrics] and tags["TITLE"] == ["启航"]
    with wave.open(str(song), "rb") as audio:
        assert audio.readframes(audio.getnframes()) == samples
    assert other.read_bytes() == original
    run(*active, "tags", "undo", song)
    assert song.read_bytes() == original
    run("task", "cancel", task)
    assert run(*active, "tags", "set", song, "--set", "TITLE=stop", code=130)["status"] == "cancelled"
    assert song.read_bytes() == original and not (package / "MusicTag.db").exists()

    tak = work / "双声道.tak"
    tak_original = tak_fixture.read_bytes()
    tak.write_bytes(tak_original)
    assert "tak" in run("info")["data"]["supported_extensions"]
    found, = run("scan", tak)["data"]["files"]
    assert found["format"] == "TAK" and found["sample_rate"] == 44100 and found["channels"] == 2
    assert run("tags", "read", tak)["data"]["tags"] == {}
    tak_edit = run("tags", "set", tak, "--set", "TITLE=起航", "--set", "ARTIST=合唱")["data"]
    assert tak_edit["succeeded"][0]["tag_saved"]
    updated = run("tags", "read", tak)["data"]
    assert updated["tag_formats"] == ["APEv2"]
    assert updated["tags"] == {"TITLE": ["起航"], "ARTIST": ["合唱"]}
    assert tak.read_bytes().startswith(tak_original)
    run("tags", "clear", tak, "--tag", "TITLE")
    assert run("tags", "read", tak)["data"]["tags"] == {"ARTIST": ["合唱"]}
    run("tags", "clear", tak)
    assert run("tags", "read", tak)["data"]["tags"] == {}
    assert tak.read_bytes() == tak_original
    fake = work / "wrong-format.tak"
    fake.write_bytes(original)
    assert run("tags", "read", fake, code=1)["error"]["code"] == "taglib"
    print("Linux archive verified: discovery, tasks, tags, LRC, PCM, undo, cancellation and TAK.")


if __name__ == "__main__":
    fixture = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else (
        Path(__file__).resolve().parents[1] / "crates/music-tag-taglib/tests/fixtures/synthetic.tak"
    )
    with tempfile.TemporaryDirectory() as directory:
        test_bundle(Path(directory), Path(sys.argv[1]).resolve(), fixture)
