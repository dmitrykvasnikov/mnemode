"""Verify global tasks and source navigation in a disposable Linux library."""

import json
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
from knowledge_smoke import CLEAR, select
from terminal_smoke import OPEN_LIBRARY, QUIT, SAVE, cli, editor
from workspace_smoke import BACK, DOWN, ENTER, FORWARD, command

TAB = b"\t"


def tasks_view(args):
    cli(args, "library", "create")
    cli(args, "folder", "create", "Работа")
    body = "Вступление\n\n## TODO Проверка\n\n- [ ] Локальный шаг\n"
    note = cli(args, "note", "new", "План", "--folder", "/Работа", "--text", body).decode().strip()
    cli(args, "tag", "add", note, "Срочно")
    cli(args, "capture", "--task", "Другое дело")
    cli(args, "search", "save", "Работа открыта", "folder:Работа has:open-tasks")
    path = next(Path(args[-1]).glob(f"notes/*--{note}.md"))

    with editor(args, home=True) as term:
        term.expect_screen("> Inbox")
        term.send(DOWN * 2)
        term.expect_screen("> Tasks")
        term.send(ENTER)
        term.expect_screen("Tasks · open")
        term.expect_screen("Проверка")
        term.expect_screen("Другое дело")
        assert "Локальный шаг" not in term.screen_text()

        command(term, "Search library")
        term.expect_screen("Search library:")
        term.paste("has:open")
        term.send(TAB)
        select(term, "has:open-tasks")
        term.send(ENTER)
        term.expect_screen('Results · has:"open-tasks"')
        command(term, "Saved searches")
        select(term, "Работа открыта")
        term.expect_screen("Results · Saved search")
        term.expect_screen("/Работа · План")

        command(term, "Open Tasks")
        term.expect_screen("Tasks · open")
        term.send(b"f")
        term.expect_screen("> Folder (with descendants)")
        term.paste("/работа")
        term.send(TAB)
        term.expect_screen("> Note ID or prefix")
        term.paste(note)
        term.send(TAB)
        term.expect_screen("> Tag")
        term.paste("срочно")
        term.send(TAB)
        term.expect_screen("> State")
        term.send(ENTER)
        term.expect_screen("> TODO")
        assert "Другое дело" not in term.screen_text()
        term.send(ENTER)
        term.expect_screen(f"План [{note}]")
        command(term, "Raw edit")
        term.expect_screen("Raw edit  |  Clean")
        term.paste("Ж")
        term.expect_screen("## ЖTODO Проверка")
        term.send(CLEAR)
        term.expect_screen("## TODO Проверка")
        term.send(SAVE)
        term.send(BACK)
        term.expect_screen("Tasks · open")
        assert cli(args, "show", note) == body.encode()

        changed = body.replace("Вступление", "Передвинуть позицию")
        path.write_bytes(path.read_bytes().replace(body.encode(), changed.encode()))
        term.send(ENTER)
        term.expect_screen("changed since the selection")
        term.send(b" ")
        term.expect_screen("changed since the selection")
        assert cli(args, "show", note) == changed.encode()
        term.send(b"r")
        term.expect_screen("> TODO")
        term.send(b" ")
        term.expect_screen("Task completed")
        term.expect_screen("No entries")
        assert cli(args, "show", note) == changed.replace("## TODO", "## DONE").encode()
        term.send(BACK)
        term.expect_screen("No matching notes")
        term.send(FORWARD)
        term.expect_screen("Tasks · open")
        term.send(b"c")
        term.expect_screen("Tasks · all")
        term.expect_screen("> DONE")
        term.send(b" ")
        term.expect_screen("Task reopened")
        term.send(BACK)
        term.expect_screen("/Работа · План")
        assert cli(args, "show", note) == changed.encode()

        command(term, "Open Tasks")
        term.expect_screen("Другое дело")
        term.send(b"\x1b3")
        term.expect_screen("Capture as task")
        term.paste("Задача из терминала")
        term.send(ENTER)
        term.expect_screen("Capture preview")
        term.send(ENTER)
        term.expect_screen("Captured in")
        term.send(BACK)
        term.expect_screen("Tasks · open")
        term.expect_screen("Задача из терминала")

        other = str(Path(args[-1]).parent / "other")
        cli([args[0], "--library", other], "library", "create")
        term.send(OPEN_LIBRARY)
        term.expect_screen("Open library:")
        term.paste(other)
        term.send(ENTER)
        term.expect_screen("Switched library")
        command(term, "Open Tasks")
        term.expect_screen("No entries")
        assert "Задача из терминала" not in term.screen_text()
        term.send(QUIT)
        term.finish()

    records = json.loads(cli(args, "tasks", "list", "--json"))
    assert {row["label"] for row in records} == {"Проверка", "Другое дело", "Задача из терминала"}


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="mnemode-tasks-") as directory:
        tasks_view([binary, "--library", str(Path(directory) / "library")])
    print("Task view smoke passed")
