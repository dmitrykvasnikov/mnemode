"""Task 25 keyboard transfers on a disposable Linux pseudo-terminal."""
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
from editor_smoke import SHIFT_RIGHT, find
from knowledge_smoke import select, switch
from terminal_smoke import QUIT, cli, editor
from workspace_smoke import DOWN, ENTER, ESCAPE, command


def undo(term):
    command(term, "Undo last transfer")
    select(term, "Undo entire transfer")
    term.expect_screen("Transfer undone")


def exercise(args):
    cli(args, "library", "create")
    source = cli(args, "note", "new", "Источник", "--text",
                 "Начало\n\n## Законы {#b2d8}\n\nтекст\n\n### Дочерняя\n\nконец\n").strip().decode()
    dest = cli(args, "note", "new", "Мастерская", "--text",
               "## Повтор {#b2d8}\n\n## Повтор\n\nвторой\n\n## Дальше\n").strip().decode()
    before = [cli(args, "show", n) for n in (source, dest)]
    with editor(args, home=True) as term:
        switch(term, source, "Источник")
        find(term, "Законы")
        for cancel in (True, False):
            command(term, "Refile section")
            term.expect_screen("Refile into:")
            term.paste("мстрск")
            select(term, "Мастерская")
            select(term, "Line 3 · Повтор")
            select(term, "Leave a link")
            term.expect_screen("Review transfer")
            term.expect_screen("#b2d8 → #")
            term.expect_screen("#### Дочерняя")
            if cancel:
                term.send(ESCAPE)
                term.expect_screen("Ctrl+Q Quit")
                assert before == [cli(args, "show", n) for n in (source, dest)]
            else:
                term.send(ENTER)
                term.expect_screen("Transfer saved")
        moved = cli(args, "show", dest).decode()
        assert moved.index("второй") < moved.index("### Законы") < moved.index("## Дальше")
        assert f"[[{dest}#" in cli(args, "show", source).decode()
        command(term, "Extract section")
        term.expect_screen("Note title:")
        term.paste("Выводы")
        term.send(ENTER)
        select(term, "Apply reviewed transfer")
        term.expect_screen("Выводы [")
        command(term, "Promote note to folder")
        term.expect_screen("Folder name: Выводы")
        term.send(ENTER)
        select(term, "Apply reviewed transfer")
        term.expect_screen("Transfer saved")
        assert "overview" in cli(args, "tree", "/Inbox/Выводы").decode()
        for _ in range(3):
            undo(term)
        assert before == [cli(args, "show", n) for n in (source, dest)]
        switch(term, source, "Источник")
        find(term, "текст")
        term.send(SHIFT_RIGHT * 5)
        command(term, "Extract selection")
        term.expect_screen("Note title:")
        term.paste("Цитата")
        term.send(b"\t\ty\ty" + ENTER)
        term.expect_screen("Create folder and set overview")
        select(term, "Apply reviewed transfer")
        term.expect_screen("Цитата [")
        assert "overview" in cli(args, "tree", "/Inbox/Цитата").decode()
        assert "текст" not in cli(args, "show", source).decode()
        undo(term)
        assert cli(args, "show", source) == before[0]
        term.send(QUIT)
        term.finish()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mnemode-25-smoke-") as root:
        exercise([str(Path(sys.argv[1]).resolve()), "--library", str(Path(root) / "library")])
    print("Task 25 transfer smoke passed.")
