"""Run Task 06's Inbox smoke test on Linux with Python 3.11+ and a built binary."""

import fcntl
import os
from pathlib import Path
import pty
import re
import select
import subprocess
import sys
import tempfile
import termios
import time
from contextlib import contextmanager


TIMEOUT = 5
ENTER_SCREEN = b"\x1b[?1049h"
LEAVE_SCREEN = b"\x1b[?1049l"
SHOW_CURSOR = b"\x1b[?25h"
END_PASTE_MODE = b"\x1b[?2004l"
SAVE = b"\x13"
QUIT = b"\x11"
FIND = b"\x06"


def local_paths(args):
    root = Path(args[-1]).parent
    return {"XDG_STATE_HOME": str(root / "state"), "XDG_CACHE_HOME": str(root / "cache")}


def cli(args, *command, input_bytes=None):
    return subprocess.run(
        [*args, *command],
        input=input_bytes,
        check=True,
        capture_output=True,
        timeout=TIMEOUT,
        env={**os.environ, **local_paths(args)},
    ).stdout


class Terminal:
    def __init__(self, process, master, slave, original_modes):
        self.process = process
        self.master = master
        self.slave = slave
        self.original_modes = original_modes
        self.output = bytearray()

    def send(self, data):
        os.write(self.master, data)

    def paste(self, text):
        self.send(b"\x1b[200~" + text.encode() + b"\x1b[201~")

    def read(self, timeout):
        if select.select([self.master], [], [], timeout)[0]:
            self.output.extend(os.read(self.master, 65536))
            return True
        return False

    def expect(self, data, since=0):
        deadline = time.monotonic() + TIMEOUT
        while self.output.find(data, since) == -1:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not self.read(remaining):
                raise AssertionError(f"Missing {data!r} in terminal output: {self.output!r}")

    def resize(self, rows, columns):
        since = len(self.output)
        termios.tcsetwinsize(self.slave, (rows, columns))
        self.expect(f"\x1b[{rows};1H".encode(), since)

    def finish(self, code=0, entered=True):
        assert self.process.wait(timeout=TIMEOUT) == code, self.output
        while self.read(0):
            pass
        assert termios.tcgetattr(self.slave) == self.original_modes
        assert (ENTER_SCREEN in self.output) == entered
        if entered:
            assert END_PASTE_MODE in self.output
            assert LEAVE_SCREEN in self.output
            assert SHOW_CURSOR in self.output[self.output.index(LEAVE_SCREEN):]


@contextmanager
def editor(args):
    def claim_terminal():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)

    master, slave = pty.openpty()
    try:
        termios.tcsetwinsize(slave, (24, 80))
        modes = termios.tcgetattr(slave)
        with subprocess.Popen(
            args, stdin=slave, stdout=slave, stderr=slave,
            preexec_fn=claim_terminal,
            env={"TERM": "xterm-256color", "LANG": "C.UTF-8", **local_paths(args)},
        ) as process:
            try:
                yield Terminal(process, master, slave, modes)
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=TIMEOUT)
    finally:
        os.close(slave)
        os.close(master)


def capture_edit_reopen(args):
    cli(args, "library", "create")
    original = "Первая строка [текст]\nвторая строка e\u0301 中\n".encode()
    note_id = cli(args, "capture", input_bytes=original).strip().decode()
    before = cli(args, "show", note_id)
    assert re.fullmatch(rb"## \d{4}-\d\d-\d\dT[^\n]+Z\n\n", before[:-len(original)])
    assert before.endswith(original)
    assert cli(args, "index", "list", "--phrase", "текст").startswith(note_id.encode())

    with editor(args) as term:
        term.expect(f"Inbox [{note_id}]".encode())
        term.expect("вторая".encode())
        term.expect("e\u0301".encode())
        term.expect("中".encode())
        term.expect(b"\x1b[24;1H")
        term.expect(b"Quit")
        assert termios.tcgetattr(term.slave) != term.original_modes
        term.send(FIND)
        term.expect(b"Find:")
        term.resize(40, 120)
        term.resize(24, 80)
        term.paste("[текст]")
        term.send(b"\r")
        term.expect(b"Match")
        term.send(b"\x1b[C" + b"\x1b[3~" * len("текст"))
        term.send("слово".encode())
        term.expect(b"Modified")
        assert cli(args, "show", note_id) == before
        term.send(SAVE)
        term.expect(b"Saved")
        term.send(QUIT)
        term.finish()

    expected = before.replace("текст".encode(), "слово".encode(), 1)
    assert cli(args, "show", note_id) == cli(args, "show") == expected
    assert cli(args, "list").split(b"\t", 1)[0].decode() == note_id
    assert b"index\tstale\n" in cli(args, "index", "status")
    with editor(args) as term:
        term.expect(f"Inbox [{note_id}]".encode())
        term.expect("[слово]".encode())
        term.send(QUIT)
        term.finish()
    assert b"index\tcurrent\n" in cli(args, "index", "status")


def reject_stale_save(args):
    with editor(args) as term:
        term.expect(b"Quit")
        term.paste("Мой черновик")
        term.expect(b"Modified")
        cli(args, "capture", "Другое изменение")
        disk = cli(args, "show")
        term.send(SAVE)
        term.expect(b"Conflict")
        assert cli(args, "show") == disk
        term.send(b"\x04")  # Ctrl+D
        term.expect(b"Unsaved")
        term.send(b"d")
        term.finish()
    assert cli(args, "show") == disk


def check_crlf(args):
    cli(args, "library", "create")
    cli(args, "capture", input_bytes="Первая\r\nвторая\r\nпоследняя".encode())
    before = cli(args, "show")
    with editor(args) as term:
        term.expect(b"Quit")
        term.send(FIND)
        term.expect(b"Find:")
        term.paste("Первая")
        term.send(b"\r")
        term.expect(b"Match")
        # End lands before CRLF. Delete at that boundary joins the next line.
        term.send(b"\x1b[F")
        term.paste("!")
        term.send(b"\x1b[3~")
        term.send(FIND)
        term.expect(b"Find:", term.output.index(b"Match"))
        term.paste("последняя")
        term.send(b"\r\x7f")  # Backspace at line start joins the remaining CRLF.
        term.send(SAVE)
        term.expect(b"Saved")
        term.send(QUIT)
        term.finish()
    actual = cli(args, "show")
    expected = before.replace("Первая\r\nвторая\r\n".encode(), "Первая!вторая".encode())
    assert actual == expected, actual


def main(binary):
    with tempfile.TemporaryDirectory(prefix="mnemode-06-smoke-") as root:
        base = [str(Path(binary).resolve()), "--library"]
        args = [*base, str(Path(root) / "library")]
        capture_edit_reopen(args)
        reject_stale_save(args)
        check_crlf([*base, str(Path(root) / "crlf")])
        with editor([*base, str(Path(root) / "missing")]) as term:
            term.finish(code=3, entered=False)
            assert b"mnemode:" in term.output and b"missing" in term.output
    print("W1 passed. Verified 80x24, resize, exact CLI bytes, CRLF, terminal restoration and index reconciliation on reopen.")


if __name__ == "__main__":
    main(sys.argv[1])
