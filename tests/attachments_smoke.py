"""Exercise attachment operations and search at 80×24 on a disposable library."""

import json
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
from knowledge_smoke import select
from terminal_smoke import QUIT, cli, editor
from workspace_smoke import DOWN, ENTER, ESCAPE, command


def attachments(args):
    root = Path(args[-1])
    cli(args, "library", "create")
    body = "Материал для заметки\n"
    note = cli(args, "capture", body).decode().strip()
    first = root.parent / "Таблица.data"
    second = root.parent / "Копия.bin"
    for path in (first, second):
        path.write_bytes(b"\xfforiginal\x00\n")
    other = cli(args, "note", "new", "Копия", "--text", "Другая заметка").decode().strip()
    cli(args, "attachment", "import", other, str(second))
    with editor(args) as term:
        command(term, "Attachments")
        term.expect_screen("> Import attachment file")
        term.send(ENTER)
        term.expect_screen("> File path")
        term.paste(str(first))
        term.send(b"\t")
        term.paste("Первый файл")
        term.send(b"\t")
        term.paste("Описание")
        term.send(ENTER)
        term.expect_screen("Attachment saved")
        term.expect_screen("Первый файл (Таблица.data) [managed]  Описание")
        term.send(DOWN + ENTER)
        term.expect_screen("> File path")
        term.paste(str(second))
        term.send(ENTER)
        term.expect_screen("Копия.bin [external]")
        second.unlink()
        term.send(ESCAPE)
        term.expect_screen("F1 Commands")
        command(term, "Attachments")
        term.expect_screen("Копия.bin [external] [missing]")
        term.send(DOWN * 4 + ENTER)
        term.expect_screen("missing external attachment")
        command(term, "Attachments")
        term.send(DOWN * 2 + ENTER)
        term.expect_screen("Paste image from clipboard")
        term.send(ENTER)
        term.expect_screen("Image clipboard unavailable")
        term.send(ESCAPE)
        term.expect_screen("F1 Commands")
        command(term, "Search library")
        term.expect_screen("Search library:")
        term.paste("has:external-attach")
        term.send(b"\t")
        select(term, "has:external-attachments")
        term.send(ENTER)
        term.expect_screen("Inbox")
        term.send(QUIT)
        term.finish()

    rows = json.loads(cli(args, "attachment", "list", note, "--json"))
    other_rows = json.loads(cli(args, "attachment", "list", other, "--json"))
    assert len(rows) == 2
    assert rows[0]["attachment"]["sha256"] == other_rows[0]["attachment"]["sha256"]
    files = list((root / "files").iterdir())
    assert len(files) == 1 and files[0].read_bytes() == first.read_bytes()
    assert rows[1]["status"] == "missing"
    assert not second.exists()
    assert cli(args, "show", note).endswith(body.encode())

    key = rows[0]["attachment"]["sha256"]
    cli(args, "attachment", "detach", other, "1")
    with editor(args) as term:
        command(term, "Attachments")
        select(term, "Detach 1. Таблица.data")
        select(term, "Confirm detach")
        term.expect_screen("Attachment detached")
        assert (root / "trash" / "files" / key).read_bytes() == first.read_bytes()
        assert not files[0].exists()
        select(term, "File Trash")
        select(term, key[:24])
        select(term, "Restore to this note")
        term.expect_screen("> Basename")
        term.paste("Восстановлено.data")
        term.send(ENTER)
        term.expect_screen("Attachment restored")
        term.expect_screen("Восстановлено.data [managed]")
        term.send(ESCAPE)
        term.expect_screen("F1 Commands")
        term.send(QUIT)
        term.finish()
    assert files[0].read_bytes() == first.read_bytes()
    assert not (root / "trash" / "files" / key).exists()
    assert not second.exists()


def removal(args):
    root = Path(args[-1])
    cli(args, "library", "create")
    note = cli(args, "capture", "Проверка").decode().strip()
    path = root.parent / "Источник"
    path.write_bytes(b"original")
    cli(args, "attachment", "import", note, str(path))
    op = cli(args, "attachment", "detach", note, "1", "--revision-limit", "1").decode().strip()
    key = json.loads(cli(args, "attachment", "trash"))[0]["sha256"]
    trash = root / "trash" / "files" / key
    with editor(args) as term:
        command(term, "Attachments")
        for stage in ("expire", "purge"):
            select(term, "File Trash")
            select(term, key[:24])
            select(term, "Review permanent removal")
            term.expect_screen("Permanently delete the file")
            if stage == "expire":
                term.expect_screen("Blocked until")
                select(term, "Review expiry of " + op)
                term.expect_screen("Permanently lose undo and restore")
                term.expect_screen("Revision note " + note)
            select(term, "Continue to confirmation")
            term.expect_screen("> Type ID above")
            term.send(ENTER)
            term.expect_screen("Type the full displayed ID")
            assert trash.read_bytes() == path.read_bytes()
            term.paste(op if stage == "expire" else key)
            term.send(ENTER)
            if stage == "expire":
                term.expect_screen("Revision expired")
                assert trash.is_file()
            else:
                term.expect_screen("File permanently removed")
                assert not trash.exists()
        term.send(ESCAPE)
        term.expect_screen("F1 Commands")
        term.send(QUIT)
        term.finish()
    assert path.read_bytes() == b"original"


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="mnemode-attachments-") as directory:
        attachments([binary, "--library", str(Path(directory) / "library")])
    with tempfile.TemporaryDirectory(prefix="mnemode-removal-") as directory:
        removal([binary, "--library", str(Path(directory) / "library")])
    print("Attachment keyboard smoke passed")
