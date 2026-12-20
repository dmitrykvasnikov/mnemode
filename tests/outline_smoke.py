"""Task 24 keyboard workflows on a disposable Linux pseudo-terminal."""

import json
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
from editor_smoke import UNDO, find
from terminal_smoke import QUIT, SAVE, cli, editor
from workspace_smoke import DOWN, END, ENTER, RIGHT, command, prompt


def heading_in_body(path, body, link):
    # The RFC 3339 modification timestamp can change the header's byte length.
    raw = path.read_bytes()
    assert raw.endswith(body)
    base = len(raw) - len(body)
    heading = link["heading"]
    start, end = heading["start"], heading["end"]
    assert raw[start:end] == "#### Потомок {#c123}\r\n".encode()
    return start - base, end - base


def exercise(args):
    cli(args, "library", "create")
    first = (
        "## Повтор {#a123}\r\n\r\nПервый текст\r\n\r\n"
        "~~~md\r\n### Выглядит как заголовок\r\n~~~\r\n\r\n"
        "#### Потомок {#c123}\r\n\r\nЕго текст\r\n\r\n"
    )
    second = "## Повтор {#b123}\r\n\r\nВторой текст\r\n\r\n"
    note_id = cli(args, "list").decode().split("\t", 1)[0]
    link = f"[[{note_id}#c123|Моя подпись]]"
    ref_id = cli(
        args, "note", "new", "Устаревшая подпись", "--text", link
    ).strip().decode()
    rest = (
        "# Сосед\r\n\r\n###### Предел\r\n\r\nФинальный текст\r\n"
        f"[[{ref_id}:Устаревшая подпись]]\r\n"
    )
    cli(args, "capture", input_bytes=(first + second + rest).encode())
    cli(args, "note", "rename", ref_id, "Входящая ссылка")
    before = cli(args, "show")
    assert "Устаревшая подпись".encode() in before
    ref_file, = Path(args[-1], "notes").glob(f"*--{ref_id}.md")
    ref_before = ref_file.read_bytes()
    target_file, = Path(args[-1], "notes").glob(f"*--{note_id}.md")
    outgoing_before = json.loads(cli(args, "link", "outgoing", ref_id))[0]
    original_heading = heading_in_body(target_file, before, outgoing_before)
    with editor(args) as term:
        term.expect_screen("Первый текст")
        term.send(b"\x1bo")  # Alt+O.
        term.expect_screen("Focus: Inspector")
        term.resize(14, 52)
        term.expect_screen("Потомок")
        outline = term.screen_text()
        assert outline.count("Повтор") == 2
        assert "Выглядит" not in outline
        term.resize(24, 80)
        # From the capture heading select the first duplicate, then its child.
        term.send(DOWN * 2 + ENTER)
        command(term, "Toggle inspector")
        command(term, "Jump to parent section")
        command(term, "Narrow to section")
        term.expect_screen("Narrowed")
        assert "Первый текст" in term.screen_text()
        assert "Второй текст" not in term.screen_text()
        command(term, "Move section down")
        term.expect_screen("Widen the note to move across sections")
        command(term, "Open Scratch")
        term.expect_screen("Scratch clean")
        command(term, "Open Inbox")
        term.expect_screen("Narrowed")
        command(term, "Widen note")
        term.expect_screen("Widened")
        term.expect_screen("Второй текст")
        command(term, "Fold section")
        term.expect_screen("[folded]")
        assert "Первый текст" not in term.screen_text()
        term.send(END + b"\x1b[3~")  # Delete cannot join across a fold.
        term.expect_screen("Edit crosses hidden text")
        command(term, "Unfold section")
        term.expect_screen("Первый текст")
        command(term, "Fold all sections")
        term.expect_screen("Folded sections")
        assert "Первый текст" not in term.screen_text()
        prompt(term, "Fold to heading depth", "2", "Heading depth (1–6)")
        term.expect_screen("[folded]")
        assert "Потомок" not in term.screen_text()
        assert "Предел" not in term.screen_text()  # The heading skips levels 2–5.
        command(term, "Unfold all sections")
        term.expect_screen("Потомок")
        command(term, "Jump to next sibling section")
        command(term, "Narrow to section")
        term.expect_screen("Narrowed")
        assert "Второй текст" in term.screen_text()
        assert "Первый текст" not in term.screen_text()
        command(term, "Jump to previous sibling section")
        term.expect_screen("Первый текст")
        assert "Narrowed" not in term.screen_text()
        command(term, "Move section down")
        term.expect_screen("Moved section")
        term.send(SAVE)
        term.expect_screen("Saved")
        moved = before.replace((first + second).encode(), (second + first).encode())
        assert cli(args, "show") == moved
        cli(args, "index", "rebuild")
        outgoing = json.loads(cli(args, "link", "outgoing", ref_id))[0]
        assert outgoing["status"] == "resolved" and outgoing["label"] == "Моя подпись"
        assert heading_in_body(target_file, moved, outgoing) != original_heading
        term.send(RIGHT * 3 + b"!")  # The cursor follows the moved duplicate.
        term.expect_screen("!Повтор")
        term.send(UNDO)
        term.expect_screen("Clean")
        command(term, "Move section up")
        term.expect_screen("Moved section")
        term.send(SAVE)
        term.expect_screen("Saved")
        assert cli(args, "show") == before
        term.send(UNDO)
        term.send(UNDO)
        term.send(SAVE)
        term.expect_screen("Saved")
        assert cli(args, "show") == before
        command(term, "Demote section")
        term.expect_screen("Demoted section")
        # Idle autosave must preserve the same source bytes as an explicit save.
        term.expect_screen("Saved")
        demoted = first.replace("## Повтор", "### Повтор").replace(
            "#### Потомок", "##### Потомок"
        )
        assert cli(args, "show") == before.replace(first.encode(), demoted.encode())
        command(term, "Promote section")
        term.expect_screen("Promoted section")
        term.send(SAVE)
        term.expect_screen("Saved")
        assert cli(args, "show") == before
        find(term, "Предел")
        command(term, "Read only")
        command(term, "Demote section")
        term.expect_screen("Read only. Choose Styled edit or Raw edit")
        command(term, "Raw edit")
        command(term, "Demote section")
        term.expect_screen("Heading depth must stay between 1 and 6")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show") == before
    assert ref_file.read_bytes() == ref_before
    outgoing_after = json.loads(cli(args, "link", "outgoing", ref_id))[0]
    assert heading_in_body(target_file, before, outgoing_after) == original_heading


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mnemode-24-smoke-") as root:
        exercise([str(Path(sys.argv[1]).resolve()), "--library", str(Path(root) / "library")])
    print("Task 24 outline smoke passed.")
