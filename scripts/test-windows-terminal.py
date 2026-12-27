"""Check the extracted Windows CLI's interactive first run on the Windows Actions runner.

Usage: python -u scripts/test-windows-terminal.py <path-to-music-tag-cli.exe>
Only Python's standard library and the Windows pseudoconsole API are needed.
"""

import argparse
from contextlib import ExitStack, contextmanager
import ctypes as ct
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import threading
import time


if sys.platform != "win32":
    raise SystemExit("This check requires Windows with ConPTY support.")


class CheckFailed(Exception):
    """Only fixed diagnostics and counters are safe to put in the Actions log."""


def require(condition, message):
    if not condition:
        raise CheckFailed(message)


class Coord(ct.Structure):
    _fields_ = [("x", ct.c_short), ("y", ct.c_short)]


class StartupInfoEx(ct.Structure):
    # STARTUPINFOEXW embeds STARTUPINFOW followed by the attribute list.
    _fields_ = [
        ("cb", wt.DWORD),
        ("lpReserved", wt.LPWSTR), ("lpDesktop", wt.LPWSTR), ("lpTitle", wt.LPWSTR),
        ("dwX", wt.DWORD), ("dwY", wt.DWORD),
        ("dwXSize", wt.DWORD), ("dwYSize", wt.DWORD),
        ("dwXCountChars", wt.DWORD), ("dwYCountChars", wt.DWORD),
        ("dwFillAttribute", wt.DWORD), ("dwFlags", wt.DWORD),
        ("wShowWindow", wt.WORD), ("cbReserved2", wt.WORD), ("lpReserved2", ct.c_void_p),
        ("hStdInput", wt.HANDLE), ("hStdOutput", wt.HANDLE), ("hStdError", wt.HANDLE),
        ("attributes", ct.c_void_p),
    ]


class ProcessInfo(ct.Structure):
    _fields_ = [
        ("process", wt.HANDLE), ("thread", wt.HANDLE),
        ("process_id", wt.DWORD), ("thread_id", wt.DWORD),
    ]


KERNEL = ct.WinDLL("kernel32", use_last_error=True)
EXTENDED_STARTUPINFO_PRESENT = 0x00080000
CREATE_UNICODE_ENVIRONMENT = 0x00000400
PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE = 0x00020016
WAIT_TIMEOUT = 258
STD_HANDLES = (-10, -11, -12)


def api(name, return_type, *arguments):
    function = getattr(KERNEL, name)
    function.restype = return_type
    function.argtypes = arguments
    return function


handle_ptr = ct.POINTER(wt.HANDLE)
create_pipe = api("CreatePipe", wt.BOOL, handle_ptr, handle_ptr, ct.c_void_p, wt.DWORD)
create_pty = api("CreatePseudoConsole", ct.c_long, Coord, wt.HANDLE, wt.HANDLE, wt.DWORD, handle_ptr)
close_pty = api("ClosePseudoConsole", None, wt.HANDLE)
close_handle = api("CloseHandle", wt.BOOL, wt.HANDLE)
read_file = api("ReadFile", wt.BOOL, wt.HANDLE, ct.c_void_p, wt.DWORD, wt.LPDWORD, ct.c_void_p)
write_file = api("WriteFile", wt.BOOL, wt.HANDLE, ct.c_void_p, wt.DWORD, wt.LPDWORD, ct.c_void_p)
get_std = api("GetStdHandle", wt.HANDLE, wt.DWORD)
set_std = api("SetStdHandle", wt.BOOL, wt.DWORD, wt.HANDLE)
init_attributes = api("InitializeProcThreadAttributeList", wt.BOOL, ct.c_void_p,
                      wt.DWORD, wt.DWORD, ct.POINTER(ct.c_size_t))
set_attribute = api("UpdateProcThreadAttribute", wt.BOOL, ct.c_void_p, wt.DWORD, ct.c_size_t,
                    ct.c_void_p, ct.c_size_t, ct.c_void_p, ct.c_void_p)
delete_attributes = api("DeleteProcThreadAttributeList", None, ct.c_void_p)
create_process = api("CreateProcessW", wt.BOOL, wt.LPCWSTR, wt.LPWSTR, ct.c_void_p, ct.c_void_p,
                     wt.BOOL, wt.DWORD, ct.c_void_p, wt.LPCWSTR,
                     ct.POINTER(StartupInfoEx), ct.POINTER(ProcessInfo))
wait = api("WaitForSingleObject", wt.DWORD, wt.HANDLE, wt.DWORD)
terminate = api("TerminateProcess", wt.BOOL, wt.HANDLE, wt.UINT)
get_exit_code = api("GetExitCodeProcess", wt.BOOL, wt.HANDLE, wt.LPDWORD)


def checked(ok):
    if not ok:
        raise ct.WinError(ct.get_last_error())


def pipe(read_owner, write_owner):
    reader, writer = wt.HANDLE(), wt.HANDLE()
    checked(create_pipe(ct.byref(reader), ct.byref(writer), None, 0))
    read_owner.callback(close_handle, reader)
    write_owner.callback(close_handle, writer)
    return reader, writer


class Transcript:
    # ConPTY emits VT sequences, including an OSC window title that can contain a path.
    controls = re.compile(r"\x1b\].*?(?:\a|\x1b\\)|\x1b\[[0-9;:?]*[ !-/]*[@-~]", re.DOTALL)

    def __init__(self, handle):
        self.chunks = []
        self.error = None
        self.reader = threading.Thread(target=self.drain, args=(handle,), daemon=True)
        self.reader.start()

    def drain(self, handle):
        size = wt.DWORD()
        buffer = ct.create_string_buffer(16384)
        while read_file(handle, buffer, len(buffer), ct.byref(size), None):
            if size.value == 0:
                return
            self.chunks.append(buffer.raw[:size.value])
        error = ct.get_last_error()
        if error not in (109, 232):  # ERROR_BROKEN_PIPE, ERROR_NO_DATA
            self.error = error

    def text(self):
        # A partial final UTF-8 character will be decoded on the next poll.
        return self.controls.sub("", b"".join(self.chunks).decode("utf-8", "ignore"))

    def finish(self):
        self.reader.join(timeout=5)
        require(not self.reader.is_alive(), "ConPTY output did not close")
        require(self.error is None, f"ConPTY read failed with Windows error {self.error}")


@contextmanager
def console():
    with ExitStack() as parent:
        input_owner = parent.enter_context(ExitStack())
        with ExitStack() as child:
            input_pipe, sender = pipe(child, input_owner)
            receiver, output_pipe = pipe(parent, child)
            handle = wt.HANDLE()
            hr = create_pty(Coord(148, 40), input_pipe, output_pipe, 0, ct.byref(handle))
            require(hr == 0, f"CreatePseudoConsole failed with HRESULT {hr:#x}")
        # Keep reading during ClosePseudoConsole so the console can flush without
        # blocking. ExitStack closes the console before joining the reader.
        try:
            transcript = Transcript(receiver)
            parent.callback(transcript.finish)
            yield handle, sender, transcript
        finally:
            input_owner.close()
            close_pty(handle)


def child_environment(root, locale):
    # Do not inherit workflow secrets, app credentials or an existing user profile.
    system = os.environ["SystemRoot"]
    variables = {
        "SystemRoot": system, "WINDIR": system, "PATH": str(Path(system) / "System32"),
        "TEMP": str(root), "TMP": str(root), "HOME": str(root), "USERPROFILE": str(root),
        "LOCALAPPDATA": str(root), "APPDATA": str(root), "LC_ALL": locale,
        "RIFFDEN_CREDENTIAL_DIR": str(root / "credentials"),
    }
    entries = sorted(variables.items(), key=lambda item: item[0].upper())
    # create_unicode_buffer supplies the second terminating NUL.
    return ct.create_unicode_buffer("".join(f"{key}={value}\0" for key, value in entries))


@contextmanager
def launch(cli, profile, words, locale, pty):
    size = ct.c_size_t()
    init_attributes(None, 1, 0, ct.byref(size))  # Query the required size.
    require(size.value > 0, "Cannot allocate a pseudoconsole attribute list")
    attributes = ct.create_string_buffer(size.value)
    checked(init_attributes(attributes, 1, 0, ct.byref(size)))
    process = ProcessInfo()
    try:
        checked(set_attribute(attributes, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                              pty, ct.sizeof(wt.HANDLE), None, None))
        startup = StartupInfoEx()
        startup.cb = ct.sizeof(startup)
        startup.attributes = ct.cast(attributes, ct.c_void_p)
        arguments = [str(cli), "--mode", "headless", "--data-dir", str(profile), *words]
        command = ct.create_unicode_buffer(subprocess.list2cmdline(arguments))
        environment = child_environment(profile.parent, locale)
        flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT
        # PowerShell redirects its handles on Actions. Detach them in this test
        # process only for CreateProcessW, so all three child streams use ConPTY.
        previous = {key: get_std(key) for key in STD_HANDLES}
        try:
            for key in STD_HANDLES:
                checked(set_std(key, None))
            checked(create_process(str(cli), command, None, None, False, flags, environment,
                                   str(profile.parent), ct.byref(startup), ct.byref(process)))
        finally:
            for key, handle in previous.items():
                checked(set_std(key, handle))
        yield process.process
    finally:
        if process.process:
            if wait(process.process, 0) == WAIT_TIMEOUT:
                terminate(process.process, 130)
                wait(process.process, 3000)
            close_handle(process.thread)
            close_handle(process.process)
        delete_attributes(attributes)


def send_line(sender, answer):
    data = (answer + "\r").encode("utf-8")
    written = wt.DWORD()
    checked(write_file(sender, data, len(data), ct.byref(written), None))
    require(written.value == len(data), "Incomplete ConPTY reply")


def check_notice(cli, locale, output):
    name = "COPYRIGHT.md" if locale.startswith("zh") else "COPYRIGHT.en.md"
    notice = (cli.parent / name).read_text(encoding="utf-8-sig")
    contact = re.search(r"mailto:([^\s)]+)", notice)
    require(contact is not None, f"{name} has no complaint address")
    title = "第三方内容声明" if locale.startswith("zh") else "third-party content notice"
    markers = (title, "vinlxc", "AGPL-3.0-only", "Cover Art Archive", "Last.fm", "VGMdb", contact[1])
    visible = "".join(output.partition("Continue [y]")[0].split())
    for number, marker in enumerate(markers, 1):
        require("".join(marker.split()) in visible, f"{name} missing notice marker {number}")
    require("Local [l]" in output, "Local mode was not offered")


def run(cli, profile, words, *, choice=None, early=None, expected=0, locale="en_US.UTF-8"):
    pages = answers = 0
    with console() as (pty, sender, transcript):
        with launch(cli, profile, words, locale, pty) as process:
            deadline = time.monotonic() + 40
            while True:
                status = wait(process, 55)
                if status == 0:
                    break
                require(status == WAIT_TIMEOUT, f"Unexpected wait status {status}")
                require(time.monotonic() < deadline,
                        f"{words[0]} timed out after {pages} page turns and {answers} confirmations")
                output = transcript.text()
                if output.count("Next [Enter]") > pages:
                    require(choice is not None or (early is not None and pages == 0),
                            "Unexpected notice page")
                    require("Riffden" in output and "Continue [y]" not in output,
                            "Confirmation offered before the notice was read")
                    send_line(sender, early or "")
                    pages += 1
                if output.count("Exit [Enter]") > answers:
                    require(pages > 2 and choice is not None and answers == 0,
                            "Premature or repeated confirmation")
                    check_notice(cli, locale, output)
                    send_line(sender, choice)
                    answers += 1
            result = wt.DWORD()
            checked(get_exit_code(process, ct.byref(result)))
            require(result.value == expected,
                    f"{words[0]} exited with {result.value}, expected {expected} after {pages} page turns")
    output = transcript.text()
    if early is not None:
        require(pages == 1 and answers == 0 and "Continue [y]" not in output,
                "An early response did not exit on the first page")
    elif choice is None:
        require("Next [Enter]" not in output and "Continue [y]" not in output,
                "Unexpected first-run prompt")
    else:
        require(pages > 2 and answers == 1, "First-run confirmation was skipped")
    return output, pages + 1


def main(cli):
    require(cli.is_file() and cli.name.lower() == "music-tag-cli.exe", "Expected the extracted CLI")
    with tempfile.TemporaryDirectory(prefix="riffden-terminal-") as temporary:
        root = Path(temporary).resolve()
        local = root / "local"
        run(cli, local, ["--help"])
        run(cli, local, ["schema", "info"])
        require(not local.exists(), "Documentation created a profile")
        for answer in ("y", "l", "q"):
            run(cli, local, ["info"], early=answer, expected=130)
            require(not local.exists(), "An early answer created a profile")
        for answer in ("", "n", "no"):
            run(cli, local, ["info"], choice=answer, expected=130)
            require(not local.exists(), "A declined answer created a profile")
        print("PASS Windows ConPTY documentation, pagination and rejection before profile creation")

        for mode, locale, answer in [("local", "zh_CN.UTF-8", "l"), ("online", "en_US.UTF-8", "y")]:
            profile = root / mode
            _, pages = run(cli, profile, ["info"], choice=answer, locale=locale)
            settings = profile / "MusicTag.settings.json"
            original = settings.read_bytes()
            require(json.loads(original)["network_choice"] == mode, "Incorrect choice saved")
            run(cli, profile, ["info"])
            require(settings.read_bytes() == original, "Second launch rewrote the saved choice")
            print(f"PASS Windows ConPTY {locale} notice, {pages} pages, persisted {mode} choice")

        output, _ = run(cli, local, ["update", "check"], expected=1)
        require("local_only" in output, "Missing local-only refusal")
        print("PASS Windows ConPTY local-only update refusal")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    arguments = parser.parse_args()
    try:
        main(arguments.cli.resolve(strict=True))
    except CheckFailed as error:
        raise SystemExit(f"Windows terminal check failed: {error}") from None
    except OSError as error:
        code = getattr(error, "winerror", None) or error.errno
        raise SystemExit(f"Windows terminal I/O error {code}") from None
    except (KeyError, ValueError) as error:
        raise SystemExit(f"Invalid terminal test input or settings ({type(error).__name__})") from None
