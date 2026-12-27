"""Exercise the Linux terminal, persisted choices and non-interactive JSON transport."""
import errno
import json
import os
from pathlib import Path
import pty
import select
import subprocess
import sys
import tempfile
import time


def main(cli):
    with tempfile.TemporaryDirectory(prefix="riffden-terminal-") as directory:
        root = Path(directory)
        state = root / "profile"
        env = dict(os.environ, HOME=str(root), RIFFDEN_CREDENTIAL_DIR=str(root / "empty"))
        prefix = [cli, "--data-dir", state]
        prompt = b"Exit [Enter] "
        page_prompt = b"Next [Enter] "

        def terminal(words, replies=(), expected=0, *, early=None, language="en_US.UTF-8"):
            master, child = pty.openpty()
            output = bytearray()
            try:
                process = subprocess.Popen(prefix + words, stdin=child, stdout=child, stderr=child,
                                           env=dict(env, LC_ALL=language), cwd=root)
            except BaseException:
                os.close(master)
                raise
            finally:
                os.close(child)
            try:
                sent = advanced = 0
                limit = time.monotonic() + 20
                while True:
                    if time.monotonic() > limit:
                        raise TimeoutError("CLI did not complete its terminal prompt")
                    if not select.select([master], [], [], 0.25)[0]:
                        continue
                    try:
                        data = os.read(master, 65536)
                    except OSError as exc:
                        if exc.errno == errno.EIO:
                            break
                        raise
                    if not data:
                        break
                    output.extend(data)
                    if output.count(page_prompt) > advanced:
                        assert not sent and prompt not in output
                        assert not (early is not None and advanced), "Accepted early answer"
                        os.write(master, ((early or "") + "\n").encode())
                        advanced += 1
                    if output.count(prompt) > sent:
                        assert advanced > 2, "Confirmation available before all pages"
                        assert (b"report@bqiu.net" in output and b"vinlxc" in output and
                                b"AGPL-3.0-only" in output and b"Cover Art Archive" in output)
                        assert sent < len(replies), "Unexpected or repeated confirmation"
                        os.write(master, (replies[sent] + "\n").encode())
                        sent += 1
                assert process.wait(timeout=5) == expected, (words, process.returncode)
                assert sent == len(replies)
                if not replies and early is None:
                    assert advanced == 0, "Repeated a saved notice"
                if early is not None:
                    assert advanced == 1, "Early exit did not stop on page one"
                return output.decode("utf-8").replace("\r\n", "\n")
            finally:
                os.close(master)
                if process.poll() is None:
                    process.kill()
                    process.wait()

        def piped(words, body=None, code=0):
            result = subprocess.run(prefix + words, input=json.dumps(body).encode() if body else b"",
                                    cwd=root, env=env, capture_output=True, timeout=15)
            assert result.returncode == code and prompt not in result.stderr and page_prompt not in result.stderr
            return json.loads(result.stdout)

        terminal(["--help"])
        terminal(["schema", "info"])
        assert not state.exists()
        for answer in ("y", "l", "q"):
            first = terminal(["info"], expected=130, early=answer)
            assert "Riffden copyright" in first and "Continue [y]" not in first
            assert not state.exists()
        for answer in ("", "n", "no"):
            assert "report@bqiu.net" in terminal(["info"], [answer], 130)
            assert not state.exists()

        def check_all_lines(text, name):
            expected_notice = (cli.parent / name).read_text(encoding="utf-8-sig")
            position = 0
            for line in expected_notice.splitlines():
                position = text.index(line, position) + len(line)
            assert position < text.index("Continue [y]")

        viewed = terminal(["info"], ["l"], language="zh_CN.UTF-8")
        check_all_lines(viewed, "COPYRIGHT.md")
        assert piped(["settings", "get"])["data"]["network_choice"] == "local"
        assert "local_only" in terminal(["update", "check"], expected=1)
        terminal(["info"])
        assert piped(["update", "check"], code=1)["error"]["code"] == "local_only"
        piped(["settings", "set", "--input", "-"], {"settings": {"network_choice": "ask"}})
        assert piped(["settings", "get"])["data"]["network_choice"] == "ask"
        check_all_lines(terminal(["info"], ["y"]), "COPYRIGHT.en.md")
        terminal(["info"])
        assert piped(["settings", "get"])["data"]["network_choice"] == "online"
        print("PASS terminal notice: both full documents, early exit, all pages, local, block, reset, online, persistence and pipes")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(strict=True))
