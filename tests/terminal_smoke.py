"""Run Task 06's Inbox smoke test on Linux with Python 3.11+ and a built binary."""

import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import shutil
import subprocess
import sys
import tempfile
import termios
import time
import unicodedata
from contextlib import contextmanager


TIMEOUT = 5
ENTER_SCREEN = b"\x1b[?1049h"
LEAVE_SCREEN = b"\x1b[?1049l"
SHOW_CURSOR = b"\x1b[?25h"
END_PASTE_MODE = b"\x1b[?2004l"
SAVE = b"\x13"
QUIT = b"\x11"
FIND = b"\x06"
OPEN_LIBRARY = b"\x0c"


def local_paths(args):
    root = Path(args[-1]).parent
    return {
        "XDG_CONFIG_HOME": str(root / "config"),
        "XDG_STATE_HOME": str(root / "state"),
        "XDG_CACHE_HOME": str(root / "cache"),
    }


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
        self.start = 0
        self.rows, self.columns = 24, 80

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
        while self.output.find(data, max(self.start, since)) == -1:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not self.read(remaining):
                raise AssertionError(f"Missing {data!r} in terminal output: {self.output!r}")

    def screen_text(self):
        # Cursor moves can split a displayed word across updates. Replay the
        # active frame after a resize clears the terminal.
        grid = [[" "] * self.columns for _ in range(self.rows)]
        row = col = 0
        active = self.output.decode("utf-8", "ignore").rsplit("\x1b[2J", 1)[-1]
        active = re.sub(r"\x1b\].*?(?:\x07|\x1b\\)", "", active)
        parts = re.split(r"(\x1b\[[0-?]*[ -/]*[@-~])", active)
        for part in parts:
            if part.startswith("\x1b["):
                cursor = re.fullmatch(r"\x1b\[(\d+);(\d+)H", part)
                if cursor:
                    row, col = (int(value) - 1 for value in cursor.groups())
            else:
                for ch in part:
                    if unicodedata.combining(ch) and 0 <= row < self.rows and 0 < col <= self.columns:
                        previous = col - 1
                        while previous > 0 and not grid[row][previous]:
                            previous -= 1
                        grid[row][previous] += ch
                        continue
                    if ch.isprintable() and 0 <= row < self.rows and 0 <= col < self.columns:
                        grid[row][col] = ch
                        col += 1
                        if unicodedata.east_asian_width(ch) in ("W", "F") and col < self.columns:
                            grid[row][col] = ""
                            col += 1
        return "\n".join("".join(line) for line in grid)

    def expect_screen(self, text):
        deadline = time.monotonic() + TIMEOUT
        while text not in (screen := self.screen_text()):
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not self.read(remaining):
                raise AssertionError(f"Missing {text!r} on screen:\n{screen}")

    def resize(self, rows, columns):
        since = len(self.output)
        self.rows, self.columns = rows, columns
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
def editor(args, *command, home=False, without_library=False, env=None):
    def claim_terminal():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)

    master, slave = pty.openpty()
    try:
        termios.tcsetwinsize(slave, (24, 80))
        modes = termios.tcgetattr(slave)
        with subprocess.Popen(
            [*(args[:1] if without_library else args), *command], stdin=slave, stdout=slave, stderr=slave,
            preexec_fn=claim_terminal,
            env={"TERM": "xterm-256color", "LANG": "C.UTF-8", **local_paths(args), **(env or {})},
        ) as process:
            try:
                term = Terminal(process, master, slave, modes)
                if not command and not home:
                    term.expect_screen("Home")
                    term.start = len(term.output)
                    term.send(b"\r")  # Inbox is the first Home entry.
                    term.expect_screen("Inbox [")
                yield term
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
        term.expect_screen(f"Inbox [{note_id}]")
        term.expect("вторая".encode())
        term.expect("e\u0301".encode())
        term.expect("中".encode())
        term.expect(b"\x1b[24;1H")
        term.expect_screen("Quit")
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
        term.expect_screen("Modified")
        assert cli(args, "show", note_id) == before
        term.send(SAVE)
        term.expect_screen("Saved")
        term.send(QUIT)
        term.finish()

    expected = before.replace("текст".encode(), "слово".encode(), 1)
    assert cli(args, "show", note_id) == cli(args, "show") == expected
    assert cli(args, "list").split(b"\t", 1)[0].decode() == note_id
    assert b"index\tstale\n" in cli(args, "index", "status")
    with editor(args) as term:
        term.expect_screen(f"Inbox [{note_id}]")
        term.expect("[слово]".encode())
        term.send(QUIT)
        term.finish()
    assert b"index\tcurrent\n" in cli(args, "index", "status")


def reject_stale_save(args):
    with editor(args) as term:
        term.expect_screen("Quit")
        term.paste("Мой черновик")
        term.expect_screen("Modified")
        cli(args, "capture", "Другое изменение")
        disk = cli(args, "show")
        term.send(SAVE)
        term.expect_screen("Conflict")
        assert cli(args, "show") == disk
        term.send(b"\x04")  # Ctrl+D
        term.expect_screen("Unsaved")
        term.send(b"d")
        term.finish()
    assert cli(args, "show") == disk


def check_crlf(args):
    cli(args, "library", "create")
    cli(args, "capture", input_bytes="Первая\r\nвторая\r\nпоследняя".encode())
    before = cli(args, "show")
    with editor(args) as term:
        term.expect_screen("Quit")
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
        term.expect_screen("Saved")
        term.send(QUIT)
        term.finish()
    actual = cli(args, "show")
    expected = before.replace("Первая\r\nвторая\r\n".encode(), "Первая!вторая".encode())
    assert actual == expected, actual


def refresh_link_labels(args):
    cli(args, "library", "create")
    target = cli(args, "note", "new", "Старое", "--text", "").strip().decode()
    cli(args, "capture", f"[[{target}:Старое]] [[{target}|Моя подпись]]")
    cli(args, "note", "rename", target, "Новый заголовок")
    before = cli(args, "show")
    with editor(args) as term:
        term.expect_screen("Quit")
        term.send(FIND)
        term.expect(b"Find:")
        term.paste("подпись")
        term.send(b"\r")
        term.expect(b"Match")
        term.send(b"\x1b[F")
        term.paste("!")
        term.send(SAVE)
        term.expect(b"Saved")
        term.expect_screen("Новый заголовок")
        term.paste("?")
        term.send(SAVE)
        term.expect_screen("!?")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show") == before.replace("Старое".encode(), "Новый заголовок".encode()) + b"!?"


def switch_libraries(args):
    root = Path(args[-1]).parent
    other = [*args[:-1], str(root / "Вторая")]
    cli(args, "library", "create")
    shutil.copytree(args[-1], other[-1], ignore=shutil.ignore_patterns(".mnemode"))
    assert cli(args, "capture", "Первый текст") == cli(other, "capture", "Второй текст")
    assert cli(args, "index", "list", "--phrase", "Первый")
    assert cli(other, "index", "list", "--phrase", "Второй")

    def open_path(term, path):
        term.send(OPEN_LIBRARY)
        term.expect_screen("Open library:")
        term.paste(path)
        term.send(b"\r")

    with editor(args) as term:
        term.expect_screen("Первый текст")
        term.send(FIND)
        term.expect_screen("Find:")
        term.paste("Первый")
        term.send(b"\r")
        term.expect_screen("Match")
        open_path(term, str(root / "missing"))
        term.expect_screen("Open failed.")
        term.paste(" правка")
        term.expect_screen("Modified")
        open_path(term, other[-1])
        term.expect_screen("Switched library")
        term.send(b"\r")
        term.expect_screen("Второй текст")
        term.send(b"\x1bOR")  # F3
        term.expect_screen("enter a find query")
        assert "Modified" not in term.screen_text()
        assert "правка".encode() in cli(args, "show")
        assert "правка".encode() not in cli(other, "show")
        assert cli(args, "index", "list", "--phrase", "Второй") == b""
        assert cli(other, "index", "list", "--phrase", "Первый") == b""

        open_path(term, args[-1])
        term.expect_screen("Switched library")
        term.send(b"\r")
        term.expect_screen("Первый текст")
        term.paste("Мой черновик")
        term.expect_screen("Modified")
        cli(args, "capture", "Конкурирующий текст")
        term.expect_screen("Conflict")
        disk = cli(args, "show")
        open_path(term, other[-1])
        term.expect_screen("Switch paused.")
        term.send(b"\x1b")
        term.expect_screen("Conflict")
        open_path(term, other[-1])
        term.expect_screen("Switch paused.")
        term.send(b"k")
        term.expect_screen("Switched library")
        assert "Conflict" not in term.screen_text()
        open_path(term, args[-1])
        term.expect_screen("Switched library")
        term.send(b"\r")
        term.expect_screen("Conflict")
        term.expect_screen("черновик")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show") == disk
    assert "черновик".encode() not in cli(other, "show")


def related_choices(args):
    cli(args, "library", "create")
    source = cli(args, "note", "new", "Источник").decode().strip()
    target = cli(args, "note", "new", "Цель").decode().strip()

    def related(note):
        return json.loads(cli(args, "related", "list", note))

    with editor(args, "related", "add", source, target) as term:
        term.expect('Also add "Источник" to "Цель"'.encode())
        term.send(b"n\n")
        term.expect(b"Remember this answer")
        term.send(b"y\n")
        term.finish(entered=False)
    assert related(source) == [target] and related(target) == []

    with editor(args, "related", "remove", source, target) as term:
        term.finish(entered=False)
        assert b"[y/n]" not in term.output
    assert related(source) == [] and related(target) == []
    cli(args, "related", "add", source, target)
    assert related(source) == [target] and related(target) == []
    cli(args, "related", "add", source, target, "--reciprocal")

    with editor(args, "related", "remove", source, target) as term:
        term.expect('Also remove "Источник" from "Цель"'.encode())
        term.send(b"y\n")
        term.expect(b"Remember this answer")
        term.send(b"n\n")
        term.finish(entered=False)
    assert related(source) == [] and related(target) == []


def trash_choices(args):
    cli(args, "library", "create")
    note = cli(args, "note", "new", "Обзор", "--text", "Проверка").decode().strip()
    with editor(args, "trash", "move", note) as term:
        term.expect(b"Move this note to Trash?")
        term.send(b"n\n")
        term.finish(code=130, entered=False)
    assert cli(args, "show", note) == "Проверка".encode()
    with editor(args, "trash", "move", note) as term:
        term.expect(b"Move this note to Trash?")
        term.send(b"y\n")
        term.finish(entered=False)
    original = json.loads(cli(args, "trash", "list"))
    assert [row["id"] for row in original] == [note]
    with editor(args, "trash", "purge", note) as term:
        term.expect(b"Type purge to confirm")
        term.send(b"y\n")
        term.finish(code=130, entered=False)
    assert json.loads(cli(args, "trash", "list")) == original
    with editor(args, "trash", "purge", note) as term:
        term.expect(b"Type purge to confirm")
        term.send(b"purge\n")
        term.finish(entered=False)
    assert json.loads(cli(args, "trash", "list")) == []


def main(binary):
    with tempfile.TemporaryDirectory(prefix="mnemode-06-smoke-") as root:
        base = [str(Path(binary).resolve()), "--library"]
        args = [*base, str(Path(root) / "library")]
        capture_edit_reopen(args)
        reject_stale_save(args)
        check_crlf([*base, str(Path(root) / "crlf")])
        refresh_link_labels([*base, str(Path(root) / "links")])
        related_choices([*base, str(Path(root) / "related")])
        trash_choices([*base, str(Path(root) / "trash")])
        switch_libraries([*base, str(Path(root) / "Первая")])
        with editor([*base, str(Path(root) / "missing")], home=True) as term:
            term.finish(code=3, entered=False)
            assert b"mnemode:" in term.output and b"missing" in term.output
    print("W1 passed. Verified 80x24, resize, exact CLI bytes, CRLF, terminal restoration and index reconciliation on reopen.")
    print("Library switching passed with copied IDs, isolated find and index results, dirty saves and a retained conflict draft.")
    print("Link fallback refresh passed with Cyrillic labels, a fixed label and continued editing at the same cursor.")

    print("Trash confirmation passed with cancellation and successful move and purge in a terminal.")
    print("Related notes passed with both terminal answers, a remembered choice, an explicit override and prompt-free one-way removal.")


if __name__ == "__main__":
    main(sys.argv[1])
