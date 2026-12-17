"""Task 19 editor flows in disposable Linux pseudo-terminals."""

import base64
import os
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
from terminal_smoke import FIND, QUIT, SAVE, cli, editor
from workspace_smoke import END, ENTER, RIGHT, command

UNDO = b"\x1a"
REDO = b"\x12"
NEXT = b"\x1bOR"
SHIFT_RIGHT = b"\x1b[1;2C"


def find(term, query):
    term.send(FIND)
    term.expect_screen("Find:")
    term.paste(query)
    term.expect_screen("1/")
    term.send(ENTER)
    term.expect_screen("Match")


def test_editor(args):
    cli(args, "library", "create")
    target = cli(args, "note", "new", "Старая цель").strip().decode()
    trashed = cli(args, "note", "new", "Удалённая цель").strip().decode()
    with editor(args, "trash", "move", trashed) as term:
        term.expect(b"Move this note to Trash?")
        term.send(b"y\n")
        term.finish(entered=False)
    fixture = Path(__file__).with_name("fixtures").joinpath("editor.md").read_text()
    body = fixture.replace("LINK", target) + f"[[{trashed}|Архив]] [[b2r3o4k5|Пропала]]\n"
    cli(args, "capture", input_bytes=body.encode())
    cli(args, "note", "rename", target, "Новая цель")
    before = cli(args, "show")
    with editor(args, env={"NO_COLOR": "1"}) as term:
        term.expect_screen("Новая цель")
        term.expect_screen("Styled edit")
        term.expect_screen("[Warning]")
        term.expect_screen('<div data-text="[[literal]]">HTML</div>')
        term.expect_screen("[Trashed]")
        term.expect_screen("[Broken]")
        assert target not in term.screen_text()
        command(term, "Raw edit")
        term.expect_screen("Raw edit  |")
        term.expect_screen(f"[[{target}|метка]]")
        term.send(SAVE)
        assert cli(args, "show") == before
        command(term, "Read only")
        term.expect_screen("Read only  |")
        term.paste("Недопустимый ввод")
        term.expect_screen("Read only.")
        command(term, "Styled edit")
        find(term, "метка")
        term.send(SHIFT_RIGHT * 5)
        term.paste("путь|中")
        term.expect_screen("Modified")
        command(term, "Raw edit")
        term.expect_screen(f"[[{target}|путь\\|中]]")
        term.send(UNDO)
        term.expect_screen(f"[[{target}|метка]]")
        assert cli(args, "show") == before
        term.send(REDO)
        term.expect_screen(f"[[{target}|путь\\|中]]")
        term.send(SAVE)
        term.expect_screen("Saved")
        term.send(UNDO)
        term.expect_screen(f"[[{target}|метка]]")
        term.send(SAVE)
        term.expect_screen("Saved")
        command(term, "Styled edit")
        find(term, "после")
        term.send(b"!")
        term.expect_screen("!после")
        find(term, "é")
        term.send(b"\x1b[3~")  # Delete the entire combining cluster.
        find(term, "Проверка сноски")
        term.send(RIGHT * len("Проверка сноски"))
        command(term, "Jump to footnote")
        term.expect_screen("Footnote definition")
        command(term, "Jump to footnote")
        term.expect_screen("Footnote reference")
        find(term, "let x")
        command(term, "Copy code block")
        term.expect_screen("In-app clipboard")
        term.resize(14, 52)
        term.expect_screen("Styled edit")
        term.resize(40, 120)
        term.send(b"\x1b[1;5F")  # Ctrl+End
        term.send(b"\x16")
        term.expect_screen("Pasted")
        term.send(SAVE)
        term.expect_screen("Saved")
        term.send(QUIT)
        term.finish()
        assert b"\x1b[38;" not in term.output and b"\x1b[48;" not in term.output
    expected = before.replace("Старая цель".encode(), "Новая цель".encode())
    expected = expected.replace(" после é".encode(), " !после ".encode())
    assert cli(args, "show") == expected + '  let x = "中";\n  // пример\n'.encode()


def test_replace(args):
    cli(args, "library", "create")
    cli(args, "capture", input_bytes="中 птица птица\nещё птица".encode())
    before = cli(args, "show")
    with editor(args) as term:
        command(term, "Replace in note")
        term.expect_screen("Find:")
        term.paste("птица")
        term.expect_screen("1/3")
        term.resize(14, 52)
        term.send(NEXT)
        term.expect_screen("2/3")
        term.send(ENTER)
        term.expect_screen("Replace with:")
        term.paste("猫")
        term.send(b"\x01")  # Ctrl+A replaces all matches in one undo step.
        term.expect_screen("Replaced 3")
        term.send(SAVE)
        term.expect_screen("Saved")
        assert cli(args, "show") == before.replace("птица".encode(), "猫".encode())
        term.send(UNDO)
        term.expect_screen("Modified")
        term.send(SAVE + QUIT)
        term.finish()
    assert cli(args, "show") == before
    with editor(args) as term:
        command(term, "Replace in note")
        term.expect_screen("Find:")
        term.paste("птица")
        term.expect_screen("1/3")
        term.send(ENTER)
        term.expect_screen("Replace with:")
        term.paste("ворона")
        term.send(ENTER)
        term.expect_screen("Replaced 1")
        term.send(b"\x1b")
        term.expect_screen("Ctrl+Q Quit")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show") == before.replace("птица".encode(), "ворона".encode(), 1)


def test_source_and_clipboard(args):
    cli(args, "library", "create")
    target = cli(args, "note", "new", "Встроенная цель").strip().decode()
    code = "  let строка = \"中\"; \r\n\t// пример\r\n\r\n"
    body = f"[[{target}]]\r\n\r\n```rust\r\n{code}```\r\n\r\nпоследняя"
    cli(args, "capture", input_bytes=body.encode())
    before = cli(args, "show")
    inbox, = Path(args[-1], "notes").glob("inbox--*.md")
    document = inbox.read_bytes()
    with editor(args, env={"MNEMODE_OSC52": "1"}) as term:
        command(term, "Raw edit")
        term.expect_screen(f"[[{target}]]")
        command(term, "Read only")
        term.expect_screen("Встроенная цель")
        term.resize(14, 52)
        term.send(SAVE)
        term.expect_screen("No changes to save")
        assert inbox.read_bytes() == document
        term.resize(24, 80)
        command(term, "Styled edit")
        command(term, "Replace in note")
        term.expect_screen("Find:")
        term.paste("Встроенная цель")
        term.expect_screen("1/1")
        term.send(ENTER)
        term.expect_screen("Replace with:")
        term.paste("неявная замена")
        term.send(b"\x01")
        term.expect_screen("Link syntax protected")
        assert inbox.read_bytes() == document
        find(term, "Встроенная цель")
        command(term, "Edit link label")
        term.expect_screen("Fixed link label:")
        term.send(b"\x15")  # Clear the prefilled label.
        term.paste("новая ] метка")
        term.send(ENTER)
        term.expect_screen("новая ] метка")
        command(term, "Raw edit")
        term.expect_screen(f"[[{target}|новая \\] метка]]")
        term.send(UNDO)
        term.expect_screen(f"[[{target}]]")
        find(term, "let строка")
        command(term, "Copy code block")
        term.expect(b"\x1b]52;c;" + base64.b64encode(code.encode()))
        term.expect_screen("Clipboard request sent")
        term.send(b"\x1b[1;5F")  # Ctrl+End
        term.send(b"\x16")
        term.expect_screen("Pasted")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show") == before + code.encode()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mnemode-19-smoke-") as root:
        args = [str(Path(sys.argv[1]).resolve()), "--library"]
        test_editor([*args, os.path.join(root, "render")])
        test_replace([*args, os.path.join(root, "replace")])
        test_source_and_clipboard([*args, os.path.join(root, "source")])
    print("Task 19 editor smoke passed.")
