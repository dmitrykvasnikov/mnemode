"""Single-note W11 scenarios for Linux. Use a disposable PTY and state root."""
from pathlib import Path
import hashlib
import json
import shutil
import sys
import tempfile
import time

sys.dont_write_bytecode = True
from terminal_smoke import cli, editor, QUIT, SAVE


def drafts(args):
    return sorted((Path(args[-1]).parent / "state").glob("mnemode/*/drafts/*/*/draft.json"))


def note(args):
    return next((Path(args[-1]) / "notes").glob("*.md"))


def check_checkpoint(path, before, proposal):
    info = json.loads(path.read_bytes())
    for name, data in [("base", before), ("proposed", proposal)]:
        assert (path.parent / f"{name}.md").read_bytes() == data
        assert info[name] == hashlib.sha256(data).hexdigest()
    assert info["session"] == path.parents[1].name
    assert info["note_id"] == path.parent.name
    assert info["format"] == 1
    assert path.stat().st_mode & 0o077 == 0


def idle_and_flush(args):
    with editor(args) as term:
        term.expect_screen("Quit")
        term.paste("Слово")
        term.expect_screen("Modified")
        time.sleep(1.2)
        term.paste(" и ещё")
        time.sleep(1.1)
        assert not cli(args, "show"), "saved before two idle seconds"
        term.expect(b"Saved")
        assert cli(args, "show") == "Слово и ещё".encode()
        assert not drafts(args)
        term.paste("!")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show") == "Слово и ещё!".encode()
    assert not drafts(args)


def idle_history(args):
    with editor(args) as term:
        term.expect_screen("Quit")
        for text in ["Начало", " фразы"]:
            since = len(term.output)
            term.paste(text)
            term.expect(b"Modified", since)
            term.expect(b"Saved", since)
        row, = cli(args, "history", "list").splitlines()
        op, _, kind, note_id = row.split(b"\t")
        assert kind == b"idle"
        assert cli(args, "history", "show", op, note_id).endswith("Начало фразы".encode())
        assert cli(args, "history", "show", op, note_id, "--before").endswith(b"---\n")
        since = len(term.output)
        term.paste("!")
        term.send(SAVE)
        term.expect(b"Saved", since)
        term.paste(" Ещё")
        term.send(QUIT)
        term.finish()
    rows = cli(args, "history", "list").splitlines()
    assert [row.split(b"\t")[2] for row in rows] == [b"save", b"save", b"idle"]
    assert cli(args, "show") == "Начало фразы! Ещё".encode()


def clean_external_then_dirty_capture(args):
    path = note(args)
    with editor(args) as term:
        term.expect_screen("Quit")
        before = path.read_bytes() + "Внешний текст".encode()
        path.write_bytes(before)
        term.expect_screen("Reloaded")
        term.expect("текст".encode())
        term.paste("Мой ")
        term.expect_screen("Modified")
        cli(args, "capture", "Другое изменение")
        disk = path.read_bytes()
        term.expect_screen("Conflict")
        term.expect(b"Tab")
        # A conflict may appear while the user is still typing. Plain
        # letters must never copy the draft or confirm a discard.
        term.send(b"add copy")
        term.send(b"\t")
        term.expect_screen("Disk")
        term.expect("изменение".encode())
        term.send(SAVE)
        time.sleep(2.2)
        assert path.read_bytes() == disk
        term.send(QUIT)
        term.finish()
    assert disk.count("Другое изменение".encode()) == 1
    assert cli(args, "show").startswith("Внешний текст\n\n## ".encode())
    draft, = drafts(args)
    proposal = before.replace("Внешний".encode(), "Мой Внешний".encode())
    check_checkpoint(draft, before, proposal)
    for _ in range(2):
        with editor(args) as term:
            term.expect_screen("Conflict")
            term.send(b"r" + SAVE + QUIT)
            term.finish()
        assert path.read_bytes() == disk
        check_checkpoint(draft, before, proposal)
    with editor(args) as term:
        term.expect_screen("Conflict")
        term.send(b"\x0e")  # Ctrl+N
        term.expect_screen("Copied")
        term.send(QUIT)
        term.finish()
    ids = [row.split(b"\t")[0] for row in cli(args, "list").splitlines()]
    assert len(ids) == 2
    assert "Мой Внешний текст".encode() in [cli(args, "show", i) for i in ids]
    assert path.read_bytes() == disk
    assert not drafts(args)


def killed_editor(args):
    path = note(args)
    before = path.read_bytes()
    text = "Черновик\nещё e\u0301 中"
    with editor(args) as term:
        term.expect_screen("Quit")
        term.paste(text)
        term.expect_screen("Modified")
        term.process.kill()
        term.process.wait(timeout=5)
    draft, = drafts(args)
    check_checkpoint(draft, before, before + text.encode())
    # Same library ID at a different root cannot claim this checkpoint.
    copy = Path(args[-1]).with_name("copy")
    shutil.copytree(args[-1], copy)
    with editor([*args[:-1], str(copy)]) as term:
        term.expect_screen("Clean")
        term.send(QUIT)
        term.finish()
    for _ in range(2):
        with editor(args) as term:
            term.expect_screen("Recovered")
            term.expect("ещё".encode())
            term.send(QUIT)
            term.finish()
        assert path.read_bytes() == before
        check_checkpoint(draft, before, before + text.encode())
    with editor(args) as term:
        term.expect_screen("Recovered")
        term.send(b"r")
        term.expect_screen("Modified")
        term.send(SAVE)
        term.expect(b"Saved")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show") == text.encode()
    assert not drafts(args)


def two_dirty_sessions(args):
    before = note(args).read_bytes()
    with editor(args) as first:
        first.expect_screen("Quit")
        first.paste("Первый")
        first.expect_screen("Modified")
        with editor(args) as second:
            second.expect_screen("Clean")
            second.paste("Второй")
            second.expect_screen("Modified")
            assert len(drafts(args)) == 2
            first.send(SAVE)
            first.expect(b"Saved")
            second.send(SAVE)
            second.expect_screen("Conflict")
            second.send(QUIT)
            second.finish()
        first.send(QUIT)
        first.finish()
    draft, = drafts(args)
    disk = note(args).read_bytes()
    history = cli(args, "history", "list")
    assert len(history.splitlines()) == 1
    for _ in range(2):
        with editor(args) as term:
            term.expect_screen("Conflict")
            term.expect_screen("Второй")
            term.send(b"\t")
            term.expect_screen("Первый")
            term.send(QUIT)
            term.finish()
        assert note(args).read_bytes() == disk
        assert cli(args, "history", "list") == history
        check_checkpoint(draft, before, before + "Второй".encode())
    with editor(args) as term:
        term.expect_screen("Conflict")
        term.send(b"\x0e")  # Keep both.
        term.expect_screen("Copied")
        term.send(QUIT)
        term.finish()
    assert not drafts(args)
    assert cli(args, "show") == "Первый".encode()
    ids = [row.split(b"\t")[0] for row in cli(args, "list").splitlines()]
    assert sorted(cli(args, "show", i) for i in ids) == ["Второй".encode(), "Первый".encode()]


def failed_exit_flush(args):
    with editor(args) as term:
        term.expect_screen("Quit")
        path = note(args)
        before = path.read_bytes()
        term.paste("Сохранить позже")
        term.expect_screen("Modified")
        path.write_bytes(b"bad header")
        term.send(QUIT)
        term.expect_screen("Unsaved")
        term.expect_screen("failed")
        term.expect_screen("Keep")
        term.send(b"k")
        term.finish()
    assert path.read_bytes() == b"bad header"
    draft, = drafts(args)
    check_checkpoint(draft, before, before + "Сохранить позже".encode())
    path.write_bytes(before)
    with editor(args) as term:
        term.expect_screen("Recovered")
        term.send(b"r" + QUIT)
        term.finish()
    assert cli(args, "show") == "Сохранить позже".encode()
    assert not drafts(args)


def damaged_checkpoint(args):
    with editor(args) as term:
        term.expect_screen("Quit")
        term.paste("Редактирую")
        term.expect_screen("Modified")
        draft, = drafts(args)
        altered = draft.parent / "proposed.md"
        altered.write_bytes(b"changed externally")
        path = note(args)
        disk = path.read_bytes() + "Третий текст".encode()
        path.write_bytes(disk)
        term.expect_screen("Conflict")
        term.send(QUIT)
        term.expect_screen("Unprotected")
        assert term.process.poll() is None
        term.send(b"\x0e")  # Ctrl+N
        term.expect_screen("Copied")
        term.send(QUIT)
        term.finish()
    assert altered.read_bytes() == b"changed externally"
    assert path.read_bytes() == disk
    assert any(p.read_bytes().endswith("Редактирую".encode()) for p in path.parent.glob("*.md"))
    with editor(args) as term:
        term.expect_screen("Unprotected")
        term.send(QUIT)
        term.finish()
    assert altered.read_bytes() == b"changed externally"


def unavailable_private_storage(args):
    # A symlink in the state path must not redirect private writes.
    state = Path(args[-1]).parent / "state"
    state.symlink_to(args[-1], target_is_directory=True)
    with editor(args) as term:
        term.expect_screen("Unprotected")
        term.paste("Явное сохранение")
        term.send(SAVE)
        term.expect(b"Saved")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show") == "Явное сохранение".encode()
    assert not (Path(args[-1]) / "mnemode").exists()


def main(binary):
    for case in [idle_and_flush, idle_history, killed_editor, clean_external_then_dirty_capture,
                 two_dirty_sessions, failed_exit_flush, damaged_checkpoint,
                 unavailable_private_storage]:
        with tempfile.TemporaryDirectory(prefix="mnemode-07-") as root:
            args = [str(Path(binary).resolve()), "--library", str(Path(root) / "library")]
            cli(args, "library", "create")
            case(args)
            print(f"{case.__name__} passed")


if __name__ == "__main__":
    main(sys.argv[1])
