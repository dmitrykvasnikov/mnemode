"""Small monochrome terminals, interrupted edits and safe return to full size."""
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
from terminal_smoke import cli, editor, FIND, SAVE, QUIT
from workspace_smoke import FOCUS, ESCAPE, PALETTE, command


def narrow(args):
    with editor(args, env={"NO_COLOR": "1"}) as term:
        term.expect_screen("Clean")
        term.resize(7, 24)
        term.expect_screen("Ctrl+Q Quit")
        term.send(PALETTE)
        term.expect_screen("Command palette")
        term.expect_screen("Esc Return")
        term.send(ESCAPE)
        term.expect_screen("Ctrl+Q Quit")
        text = "Первая e\u0301 中\n" + "строка\n" * 8 + "конец"
        term.paste(text)
        term.expect_screen("конец")
        term.expect_screen("Modified")
        term.send(SAVE)
        term.expect_screen("Saved")
        assert cli(args, "show") == text.encode()
        term.send(FIND)
        term.expect_screen("Esc")
        term.paste("Первая")
        term.expect_screen("Первая e\u0301 中")
        term.send(ESCAPE)
        term.expect_screen("конец")
        term.resize(10, 40)
        command(term, "Toggle navigation sidebar")
        term.send(FOCUS)
        term.expect_screen("Focus: Navigation")
        assert "конец" not in term.screen_text()
        term.send(FOCUS)
        term.expect_screen("конец")
        term.paste(" ещё")
        term.expect_screen("Modified")
        cli(args, "capture", "Внешний текст")
        term.expect_screen("Conflict")
        term.resize(8, 32)
        term.expect_screen("Ctrl+Q Keep")
        term.send(b"\t")
        term.expect_screen("Disk")
        term.resize(24, 80)
        term.expect_screen("Внешний текст")
        term.send(QUIT)
        term.finish()
    with editor(args) as term:
        term.expect_screen("Conflict")
        term.expect_screen("конец ещё")
        term.send(b"\x0e")
        term.expect_screen("Copied")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show").count("Внешний текст".encode()) == 1
    ids = [row.split(b"\t")[0] for row in cli(args, "list").splitlines()]
    assert len(ids) == 2 and (text + " ещё").encode() in [cli(args, "show", i) for i in ids]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mnemode-narrow-") as directory:
        args = [str(Path(sys.argv[1]).resolve()), "--library", str(Path(directory) / "library")]
        cli(args, "library", "create")
        narrow(args)
        print("Narrow terminal, focus, Unicode paste, find, conflict and recovery passed.")
