"""Task 18 keyboard workflows on disposable Linux pseudo-terminals."""
import hashlib
import json
from pathlib import Path
import shutil
import sys
import tempfile

sys.dont_write_bytecode = True
from terminal_smoke import cli, editor, OPEN_LIBRARY, QUIT

PALETTE = b"\x1bOP"  # F1
BUFFERS = b"\x1bOQ"  # F2
BACK = b"\x1bOS"  # F4
FORWARD = b"\x1b[15~"  # F5
FOCUS = b"\x1b[17~"  # F6
DOWN = b"\x1b[B"
RIGHT = b"\x1b[C"
END = b"\x1b[F"
ENTER = b"\r"
ESCAPE = b"\x1b"


def command(term, name):
    term.send(PALETTE)
    term.expect_screen("Command palette")
    term.paste(name)
    term.send(ENTER)


def prompt(term, name, value, label=None):
    command(term, name)
    term.expect_screen((label or name) + ":")
    term.paste(value)
    term.send(ENTER)


def scratch(args):
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        command(term, "Open Scratch")
        term.expect_screen("Scratch clean")
        term.paste("личныйчерновик\n- [ ] TODO частное")
        term.expect_screen("Scratch saved")
        term.send(QUIT)
        term.finish()
    assert cli(args, "find", "личныйчерновик") == b""
    assert len(cli(args, "list").splitlines()) == 1
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        command(term, "Open Scratch")
        term.expect_screen("личныйчерновик")
        command(term, "Clear Scratch")
        term.expect_screen("Scratch saved")
        assert "личныйчерновик" not in term.screen_text()
        term.send(b"\x15")  # Ctrl+U
        term.expect_screen("личныйчерновик")
        prompt(term, "Convert Scratch to note", "Inbox")
        term.expect_screen("Convert failed.")
        assert "личныйчерновик" in term.screen_text()
        prompt(term, "Convert Scratch to note", "Перенос")
        term.expect_screen("Converted Scratch")
        term.send(QUIT)
        term.finish()
    results = json.loads(cli(args, "find", "личныйчерновик", "--json"))
    assert [row["title"] for row in results] == ["Перенос"]
    assert cli(args, "show", results[0]["id"]) == "личныйчерновик\n- [ ] TODO частное".encode()
    with editor(args, home=True) as term:
        command(term, "Open Scratch")
        term.expect_screen("Scratch clean")
        assert "личныйчерновик" not in term.screen_text()
        term.send(QUIT)
        term.finish()


def workspace(args):
    title = "Раздел"
    original = "# Тема\nсигнал\nтретья строка"
    note = cli(args, "note", "new", title, "--text", original).decode().strip()
    cli(args, "search", "save", "Сигнал", "сигнал")
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        term.expect_screen("> Inbox")
        command(term, "Toggle navigation sidebar")
        term.expect_screen("Navigation")
        term.send(FOCUS)
        term.expect_screen("Focus: Navigation")
        term.send(PALETTE)
        term.expect_screen("Command palette")
        term.resize(14, 52)
        term.expect_screen("Command palette")
        term.send(ESCAPE)
        term.expect_screen("Focus: Navigation")
        term.resize(24, 80)
        term.expect_screen("> Navigation")
        command(term, "Toggle focus mode")
        term.expect_screen("Focus mode on")
        assert "> Navigation" not in term.screen_text()
        command(term, "Toggle focus mode")
        term.expect_screen("Focus mode off")

        command(term, "Saved searches")
        term.expect_screen("Saved searches  |")
        term.send(ENTER)
        term.expect_screen("Results · Saved search")
        term.send(ENTER)
        term.expect_screen(f"{title} [{note}]")
        command(term, "Toggle inspector")
        term.expect_screen("Outline")
        term.expect_screen("Тема")
        term.send(FOCUS + FOCUS)
        term.expect_screen("Focus: Inspector")
        term.send(RIGHT)
        term.expect_screen("> Properties")
        term.send(FOCUS)
        command(term, "Toggle tabs")
        term.expect_screen("Home  Saved searches")
        # Set the note cursor to the end of the second line.
        term.send(b"\x1b[1;5H" + DOWN + END)  # Ctrl+Home, then the second line.
        command(term, "Open Scratch")
        term.expect_screen("Scratch clean")
        term.send(BACK)
        term.expect_screen(f"{title} [{note}]")
        # Move it elsewhere and use both directions before editing.
        term.send(RIGHT + RIGHT)
        term.send(BACK)
        term.expect_screen("Results · Saved search")
        term.send(FORWARD)
        term.expect_screen(f"{title} [{note}]")
        term.send(BACK + FORWARD)
        term.send(b"!")
        term.expect_screen("Modified")
        term.resize(14, 52)
        term.expect_screen("Modified")
        term.resize(40, 120)
        term.expect_screen("т!ретья строка")
        term.resize(24, 80)
        command(term, "Toggle buffer pin")
        term.expect_screen("Pinned buffer")
        command(term, "Close buffer")
        term.expect_screen("Closed buffer")
        changed = original.replace("третья", "т!ретья").encode()
        assert cli(args, "show", note) == changed, cli(args, "show", note)
        # Reopening restores the cursor and pin.
        command(term, "Reopen last closed buffer")
        term.expect_screen(f"{title} [{note}]")
        term.send(b"?")
        command(term, "Go to Home")
        term.expect_screen("Home  |")
        command(term, "Close other buffers")
        term.expect_screen("Closed other unpinned buffers")
        term.send(BUFFERS)
        term.expect_screen("Open buffers")
        term.paste("рздл")
        term.expect_screen(f"> {title} [{note}]  Pinned")
        term.send(ENTER)
        term.expect_screen(f"{title} [{note}]  |")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show", note) == changed.replace(b"!", b"!?")
    with editor(args, home=True) as term:
        term.expect_screen("Home  |")
        assert term.screen_text().splitlines()[1].strip() == "Home"
        term.send(QUIT)
        term.finish()


def recover_closed(args):
    note = cli(args, "note", "new", "Вторая", "--text", "основа").decode().strip()
    with editor(args, home=True) as term:
        prompt(term, "Search library", "основа")
        term.expect_screen("Results · основа")
        term.send(ENTER)
        term.expect_screen(f"Вторая [{note}]")
        term.paste("Мой ")
        term.expect_screen("Modified")
        path, = (Path(args[-1]) / "notes").glob(f"*--{note}.md")
        path.write_bytes(path.read_bytes() + " на диске".encode())
        term.expect_screen("Conflict")
        command(term, "List modified buffers")
        term.expect_screen(f"Вторая [{note}]  Modified")
        term.send(ESCAPE)
        term.expect_screen("Conflict")
        command(term, "Close buffer")
        term.expect_screen("Close paused.")
        term.send(ESCAPE)
        term.expect_screen("Conflict")
        command(term, "Close buffer")
        term.expect_screen("Close paused.")
        term.send(b"k")
        term.expect_screen("Closed buffer")
        assert cli(args, "show", note) == "основа на диске".encode()
        term.send(QUIT)
        term.finish()
    with editor(args, home=True) as term:
        prompt(term, "Search library", "основа")
        term.expect_screen("Results · основа")
        term.send(ENTER)
        term.expect_screen("Conflict")
        term.expect_screen("Мой основа")
        term.send(b"\x0e")  # Ctrl+N, keep both.
        term.expect_screen("Copied draft")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show", note) == "основа на диске".encode()
    assert cli(args, "find", '"Мой основа"')


def competing_scratch(args):
    with editor(args, home=True) as first, editor(args, home=True) as second:
        for term in (first, second):
            command(term, "Open Scratch")
            term.expect_screen("Scratch clean")
        first.paste("Победитель")
        first.expect_screen("Scratch saved")
        second.paste("Сохранить отдельно")
        second.expect_screen("Scratch save failed.")
        second.send(QUIT)
        second.expect_screen("another session")
        assert second.process.poll() is None
        prompt(second, "Recover Scratch as note", "Копия", "Recovered Scratch note title")
        second.expect_screen("Recovered Scratch as a note")
        second.send(QUIT)
        second.finish()
        first.send(QUIT)
        first.finish()
    with editor(args, home=True) as term:
        command(term, "Open Scratch")
        term.expect_screen("Победитель")
        term.send(QUIT)
        term.finish()
    assert cli(args, "find", '"Сохранить отдельно"')
    assert not cli(args, "find", "Победитель")


def interrupted_conversion(args):
    body = "После сбоя"
    with editor(args, home=True) as term:
        command(term, "Open Scratch")
        term.paste(body)
        term.expect_screen("Scratch saved")
        term.send(QUIT)
        term.finish()
    # Model interruption after the note transaction commits, before clearing
    # Scratch. Replay the user request against the recorded stable ID.
    title = "Уже создана"
    note = cli(args, "note", "new", title, "--text", body).decode().strip()
    scope, = (Path(args[-1]).parent / "state").glob("mnemode/*/scratch.md")
    marker = scope.with_name("scratch-conversion.json")
    marker.write_text(json.dumps({
        "format": 1, "id": note, "title": title, "digest": hashlib.sha256(body.encode()).hexdigest(),
    }))
    before = cli(args, "list")
    with editor(args, home=True) as term:
        command(term, "Open Scratch")
        term.expect_screen(body)
        prompt(term, "Convert Scratch to note", title)
        term.expect_screen("Converted Scratch")
        term.expect_screen(f"{title} [{note}]")
        term.send(QUIT)
        term.finish()
    assert cli(args, "list") == before
    assert scope.read_bytes() == b"" and not marker.exists()


def library_home(args):
    other = Path(args[-1]).with_name("Копия")
    shutil.copytree(args[-1], other)
    with editor(args, home=True, without_library=True) as term:
        term.expect_screen("No library selected")
        term.send(ENTER)
        term.expect_screen("Open library:")
        term.paste(args[-1])
        term.send(ENTER)
        term.expect_screen("Switched library")
        command(term, "Open Scratch")
        term.expect_screen("Scratch clean")
        term.paste("Только здесь")
        term.expect_screen("Scratch saved")
        term.send(OPEN_LIBRARY)
        term.expect_screen("Open library:")
        term.paste(str(other))
        term.send(ENTER)
        term.expect_screen("Switched library")
        command(term, "Open Scratch")
        term.expect_screen("Scratch clean")
        assert "Только здесь" not in term.screen_text()
        term.send(QUIT)
        term.finish()
    created = Path(args[-1]).with_name("Новая")
    with editor(args, home=True, without_library=True) as term:
        term.expect_screen("No library selected")
        term.send(DOWN + ENTER)
        term.expect_screen("Create library:")
        term.paste(str(created))
        term.send(ENTER)
        term.expect_screen("Switched library")
        term.send(QUIT)
        term.finish()
    assert cli([*args[:-1], str(created)], "show") == b""


def main(binary):
    for case in [scratch, workspace, recover_closed, competing_scratch, interrupted_conversion, library_home]:
        with tempfile.TemporaryDirectory(prefix="mnemode-18-") as root:
            args = [str(Path(binary).resolve()), "--library", str(Path(root) / "library")]
            cli(args, "library", "create")
            case(args)
            print(f"{case.__name__} passed", flush=True)


if __name__ == "__main__":
    main(sys.argv[1])
