"""Task 26 keyboard merge, folder demotion and grouped undo."""
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
from knowledge_smoke import field, select, switch
from terminal_smoke import QUIT, cli, editor
from transfer_smoke import undo
from workspace_smoke import ESCAPE, command


def exercise(args):
    def run(*command_args):
        return cli(args, *command_args).decode()

    run("library", "create")
    run("folder", "create", "Ветка")
    run("folder", "create", "Приёмник")
    run("folder", "create", "Дети", "--parent", "/Ветка")
    source = run("note", "new", "Тема", "--folder", "/Ветка", "--text",
                 "## Законы {#b2d8}\n\nПервый текст").strip()
    dest = run("note", "new", "Тема", "--text",
               "## Правила {#b2d8}\n\nВторой текст").strip()
    run("folder", "overview", "/Ветка", source)
    run("property", "define", "этап", "text")
    run("property", "set", source, "этап", '"Черновик"')
    run("property", "set", dest, "этап", '"Готово"')
    before = run("tree")
    with editor(args, home=True) as term:
        switch(term, source, "Тема")
        for cancel in (True, False):
            command(term, "Merge note")
            term.expect_screen("Merge into:")
            term.paste(dest)
            select(term, "/Inbox · Тема")
            term.expect_screen("Choose a value for every conflicting field")
            select(term, 'Use Source · "Черновик"')
            term.expect_screen("property:этап · source selected")
            select(term, "Make destination the folder overview")
            term.expect_screen("Selected · Make destination the folder overview")
            if cancel:
                term.send(ESCAPE)
                term.expect_screen("Styled edit  |  Clean")
                assert run("tree") == before
            else:
                select(term, "Apply reviewed merge")
                term.expect_screen("Merge saved")
        assert "Первый текст" in run("show", dest)
        assert f"overview\t{dest}" in run("tree", "/Inbox")
        undo(term)
        assert run("tree") == before
        command(term, "Browse folders")
        select(term, "/Ветка")
        select(term, "Folder actions")
        select(term, "Demote folder")
        field(term, "Move notes and children to folder", "/Inbox")
        term.expect_screen('conflicts in "/Inbox"')
        field(term, "Move notes and children to folder", "/Приёмник", replace=True)
        select(term, "Apply reviewed folder change")
        term.expect_screen("Saved folder change")
        assert "/Приёмник/Дети" in run("tree")
        assert f"note\t{source}" in run("tree", "/Приёмник")
        undo(term)
        assert run("tree") == before
        term.send(QUIT)
        term.finish()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mnemode-26-smoke-") as root:
        exercise([str(Path(sys.argv[1]).resolve()), "--library", str(Path(root) / "library")])
    print("Task 26 merge and demotion smoke passed.")
