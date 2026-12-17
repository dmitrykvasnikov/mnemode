"""Task 21 settings, key profiles and external editing in disposable Linux terminals."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from terminal_smoke import ENTER_SCREEN, LEAVE_SCREEN, QUIT, SAVE, cli, editor, local_paths
from workspace_smoke import BUFFERS, ENTER, ESCAPE, command


def fixture(binary, root):
    root.mkdir()
    args = [binary, "--library", str(root / "library with spaces")]
    cli(args, "library", "create")
    return args


def config_path(args, local=False):
    scope = ["--local"] if local else []
    return Path(os.fsdecode(cli(args, "settings", "path", *scope)).strip())


def write_config(path, **fields):
    path.write_text(json.dumps({"format": 1, **fields}), encoding="utf-8")


def effective(args, *flags):
    return json.loads(cli(args, *flags, "settings", "--json"))


def assert_value(report, key, value, origin):
    assert report["values"][key] == {"value": value, "origin": origin}, report


def settings(args):
    report = effective(args)
    assert_value(report, "profile", "default", "default")
    assert_value(report, "revision_limit", 20, "default")
    user, local = config_path(args), config_path(args, local=True)
    library_id = json.loads((Path(args[-1]) / "library.json").read_text())["library_id"]
    write_config(user, profile="emacs", tabs=True, color=False, revision_limit=7,
                 navigation_keys={"buffers": "F7"}, editor_keys={"find": "F8"})
    write_config(local, library_id=library_id, revision_limit=2, profile="vim",
                 navigation_keys={"next-buffer": "F9"}, editor_keys={"undo": None})
    report = effective(args, "--tabs", "false", "--color", "true")
    assert_value(report, "profile", "vim", "library")
    assert_value(report, "revision_limit", 2, "library")
    assert_value(report, "tabs", False, "flag")
    assert_value(report, "color", True, "flag")
    binding = {row["action"]: (row["keys"], row["origin"]) for row in report["bindings"]}
    assert binding["buffers"] == ("F7", "user"), binding
    assert binding["find"] == ("F8", "user"), binding
    assert binding["next-buffer"] == ("F9", "library"), binding
    assert binding["undo"] == ("Unbound", "library"), binding
    assert not report["diagnostics"], report["diagnostics"]
    assert_value(effective(args, "--profile", "default", "--revision-limit", "1"),
                 "revision_limit", 1, "flag")
    write_config(user, profile="emacs", tabs=True, color=False, revision_limit=7,
                 navigation_keys={"buffers": "F7"}, editor_keys={"find": "F8"})
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        term.send(ENTER)
        term.expect_screen("Inbox [")
        term.send(b"\x1b[18~")  # F7, user navigation override.
        term.expect_screen("Open buffers")
        term.send(ESCAPE)
        term.expect_screen("Vim Normal")
        term.send(b"\x1b[19~")  # F8, user editor override.
        term.expect_screen("Find:")
        term.send(ESCAPE)
        term.expect_screen("Vim Normal")
        term.send(QUIT)
        term.finish()
    for text in ["Первый", "Второй", "Третий"]:
        cli(args, "capture", text)
    assert len(cli(args, "history", "list").splitlines()) == 2
    cli(args, "--revision-limit", "1", "capture", "Четвёртый")
    assert len(cli(args, "history", "list").splitlines()) == 1

    before = local.read_bytes()
    backup = Path(os.fsdecode(cli(args, "settings", "reset", "--local")).strip())
    assert not local.exists() and backup.read_bytes() == before
    assert_value(effective(args), "profile", "emacs", "user")
    assert_value(effective(args), "revision_limit", 7, "user")
    clone = [*args[:-1], str(Path(args[-1]).parent / "other library")]
    cli(clone, "library", "create")
    other = config_path(clone, local=True)
    other_id = json.loads((Path(clone[-1]) / "library.json").read_text())["library_id"]
    write_config(other, library_id=other_id, profile="vim")
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        term.send(b"\x0c")  # Ctrl+L
        term.expect_screen("Open library:")
        term.paste(clone[-1])
        term.send(ENTER)
        term.expect_screen("Switched library")
        term.send(ENTER)
        term.expect_screen("Vim Normal")
        term.send(QUIT)
        term.finish()

    write_config(user, profile="emacs", navigation_keys={"buffers": "F1", "switcher": "F8"},
                 editor_keys={"find": "F8"})
    report = effective(args)
    assert any("reserved key" in line for line in report["diagnostics"]), report
    assert any("Key collision" in line and "switcher" in line and "find" in line
               for line in report["diagnostics"]), report
    assert any(row["action"] == "buffers" and row["keys"] == "F2" for row in report["bindings"])
    user.write_text('{"format": 1, "profile": "default", "profile": "vim"}', encoding="utf-8")
    assert_value(effective(args), "profile", "default", "default")
    write_config(user, revision_limit=0, profile="vim")
    assert_value(effective(args), "profile", "default", "default")
    invalid = user.read_bytes()
    with editor(args, home=True) as term:
        term.expect_screen("Invalid settings.")
        command(term, "Show effective settings")
        term.expect_screen("Effective settings")
        term.expect_screen('profile = "default"  [default]')
        term.send(ESCAPE)
        term.expect_screen("> Inbox")
        command(term, "Reset user settings")
        term.expect_screen("Reset user settings and keep a backup?")
        term.send(ESCAPE)
        term.expect_screen("Focus: Editor")
        assert user.read_bytes() == invalid
        command(term, "Reset user settings")
        term.expect_screen("Reset user settings and keep a backup?")
        term.send(ENTER)
        term.expect_screen("Settings reset.")
        term.send(QUIT)
        term.finish()
    assert not user.exists()
    backup, = user.parent.glob("settings.json.reset-*.bak")
    assert backup.read_bytes() == invalid


def profiles(args, profile):
    write_config(config_path(args), profile=profile)
    note = cli(args, "capture", "Первая строка\nвторая строка").decode().strip()
    original = cli(args, "show", note)
    search = {"default": b"\x06", "emacs": b"\x13", "vim": b"/"}[profile]
    save = {"default": SAVE, "emacs": b"\x18\x13", "vim": b":w\r"}[profile]
    undo = {"default": b"\x1a", "emacs": b"\x1bu", "vim": b"u"}[profile]
    switch = {"default": BUFFERS, "emacs": b"\x18b", "vim": b":b\r"}[profile]
    with editor(args) as term:
        term.expect_screen("Первая строка")
        term.send(search)
        term.expect_screen("Find:")
        term.paste("вторая")
        term.expect_screen("Find: вторая  |  1/1")
        term.send(ESCAPE)
        term.expect_screen("Styled edit")
        if profile == "vim":
            term.expect_screen("Vim Normal")
            term.send(b"vll")
            term.expect_screen("Vim Visual")
            term.send(ESCAPE)
            term.expect_screen("Vim Normal")
            term.send(b"0i")
            term.expect_screen("Vim Insert")
        term.paste("Правка ")
        term.expect_screen("Правка ##")
        if profile == "vim":
            term.send(ESCAPE)
            term.expect_screen("Vim Normal")
        term.send(save)
        term.expect_screen("Saved")
        assert cli(args, "show", note) == "Правка ".encode() + original
        term.send(undo)
        term.expect_screen("Modified")
        term.send(save)
        term.expect_screen("Saved")
        assert cli(args, "show", note) == original
        command(term, "Open Scratch")
        term.expect_screen("Scratch clean")
        term.send(BUFFERS)
        term.expect_screen("Open buffers")
        term.paste("Inbox")
        term.send(ENTER)
        term.expect_screen(f"Inbox [{note}]")
        term.send(switch)
        term.expect_screen("Open buffers")
        term.paste("Scratch")
        term.send(ENTER)
        term.expect_screen("Scratch clean")
        command(term, "Show active key bindings")
        term.expect_screen("Active key bindings")
        term.expect_screen("command-palette")
        term.resize(40, 120)
        term.expect_screen("Active key bindings")
        term.send(ESCAPE)
        term.expect_screen("Scratch clean")
        term.send(QUIT)
        term.finish()


def make_editor(args):
    root = Path(args[-1]).parent
    program = root / "trusted editor"
    program.write_text(
        f"""#!{sys.executable}
import os
from pathlib import Path
import sys
import termios
expected = os.environ.get("EXPECT_ARG")
assert sys.argv[1:-1] == ([expected] if expected else [])
copy = Path(sys.argv[-1])
assert copy.name == "Note body.md"
assert copy.is_absolute() and " " in str(copy)
assert copy.parent == Path.cwd()
assert termios.tcgetattr(0)[3] & termios.ICANON
assert termios.tcgetattr(0)[3] & termios.ECHO
copy.write_text(os.environ["EDITOR_BODY"], encoding="utf-8")
print("external editor ready", flush=True)
input()
sys.exit(int(os.environ.get("EDITOR_EXIT", "0")))
""",
        encoding="utf-8",
    )
    program.chmod(0o700)
    return program


def retained(args):
    return list(Path(local_paths(args)["XDG_STATE_HOME"]).glob("mnemode/*/external-edits/*/Note body.md"))


def external(args):
    root = Path(args[-1])
    program = make_editor(args)
    user = config_path(args)
    local = config_path(args, local=True)
    marker = root.parent / "unexpected invocation"
    shell_text = f"$(touch '{marker}')"
    editor_setting = {"program": str(program), "args": [shell_text]}
    env = {"EXPECT_ARG": shell_text, "EDITOR_BODY": "Правка снаружи\n"}
    note = cli(args, "capture", f"Данные {shell_text}").decode().strip()
    before = cli(args, "show", note)
    (root / "settings.json").write_text(json.dumps({"format": 1, "editor": editor_setting}))
    with editor(args) as term:
        command(term, "Edit in external editor")
        term.expect_screen("configure an editor")
        term.send(QUIT)
        term.finish()
        assert term.output.count(ENTER_SCREEN) == 1
    assert not marker.exists()
    assert cli(args, "show", note) == before
    library_id = json.loads((root / "library.json").read_text())["library_id"]
    write_config(local, library_id=library_id, editor=editor_setting)
    assert any("trusted user settings" in line for line in effective(args)["diagnostics"])
    with editor(args) as term:
        command(term, "Edit in external editor")
        term.expect_screen("configure an editor")
        term.send(QUIT)
        term.finish()
    cli(args, "settings", "reset", "--local")

    write_config(user, editor={"program": "mnemode-editor-missing"})
    with editor(args) as term:
        command(term, "Edit in external editor")
        term.expect_screen("executable unavailable outside the library")
        term.send(QUIT)
        term.finish()
    assert not retained(args)
    batch = subprocess.run(
        [*args, "note", "edit", note], env={**os.environ, **local_paths(args)},
        stdin=subprocess.DEVNULL, capture_output=True, timeout=5,
    )
    assert batch.returncode == 2 and not batch.stdout and b"requires terminal" in batch.stderr

    # An environment value is one executable name, looked up in absolute PATH entries.
    cli(args, "settings", "reset")
    with editor(args, env={
        "VISUAL": program.name, "EDITOR": "mnemode-editor-missing", "PATH": str(program.parent),
        "EDITOR_BODY": "Визуальный редактор",
    }) as term:
        command(term, "Edit in external editor")
        term.expect(b"external editor ready")
        term.send(ENTER)
        term.expect_screen("Визуальный редактор")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show", note).decode() == "Визуальный редактор"

    write_config(user, editor=editor_setting)
    with editor(args, env={**env, "VISUAL": "mnemode-editor-missing"}) as term:
        command(term, "Edit in external editor")
        term.expect(b"external editor ready")
        term.send(ENTER)
        term.expect_screen("Правка снаружи")
        term.expect_screen("Saved")
        assert cli(args, "show", note).decode() == env["EDITOR_BODY"]
        assert not retained(args)
        term.send(QUIT)
        term.finish()
        assert term.output.count(ENTER_SCREEN) == term.output.count(LEAVE_SCREEN) == 2
    assert not marker.exists()

    # A failed child leaves its edited body and original envelope available.
    with editor(args, env={**env, "EDITOR_BODY": "Текст после ошибки", "EDITOR_EXIT": "7"}) as term:
        command(term, "Edit in external editor")
        term.expect(b"external editor ready")
        term.send(ENTER)
        term.expect_screen("exit status: 7")
        term.expect_screen("Правка снаружи")
        term.send(QUIT)
        term.finish()
    failed, = retained(args)
    assert failed.read_text() == "Текст после ошибки"
    assert failed.with_name("base.md").read_text().endswith(env["EDITOR_BODY"])

    # Simulate Ctrl+C delivered to the foreground group including Mnemode.
    with editor(args, env={**env, "EDITOR_BODY": "Текст после сигнала"}) as term:
        command(term, "Edit in external editor")
        term.expect(b"external editor ready")
        os.killpg(term.process.pid, signal.SIGINT)
        term.expect_screen("editor exited")
        term.expect_screen("Правка снаружи")
        term.send(QUIT)
        term.finish()
    assert "Текст после сигнала" in {path.read_text() for path in retained(args)}

    env = {**env, "EDITOR_BODY": "Моя внешняя версия"}
    with editor(args, env=env) as term:
        command(term, "Edit in external editor")
        term.expect(b"external editor ready")
        cli(args, "capture", "Другой процесс")
        disk = cli(args, "show", note)
        term.send(ENTER)
        term.expect_screen("Conflict")
        term.expect_screen("Моя внешняя версия")
        term.send(b"\t")
        term.expect_screen("Другой процесс")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show", note) == disk
    assert env["EDITOR_BODY"] in {path.read_text() for path in retained(args)}
    with editor(args) as term:
        term.expect_screen("Conflict")
        term.send(b"\x0e")  # Ctrl+N keeps both versions.
        term.expect_screen("Copied draft")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show", note) == disk
    assert cli(args, "find", '"Моя внешняя версия"')

    # The same checked write is available through the CLI, including exit 4.
    with editor(args, "note", "edit", note, env={**env, "EDITOR_BODY": "Версия CLI"}) as term:
        term.expect(b"external editor ready")
        cli(args, "capture", "Ещё одна попытка")
        disk = cli(args, "show", note)
        term.send(ENTER)
        term.expect(b"Editor copy kept at")
        term.finish(code=4, entered=False)
    assert cli(args, "show", note) == disk
    assert "Версия CLI" in {path.read_text() for path in retained(args)}
    with editor(args, "note", "edit", note, env={**env, "EDITOR_BODY": "Успешная версия CLI"}) as term:
        term.expect(b"external editor ready")
        term.send(ENTER)
        term.finish(entered=False)
    assert cli(args, "show", note).decode() == "Успешная версия CLI"


if __name__ == "__main__":
    for name in ["VISUAL", "EDITOR", "NO_COLOR"]:
        os.environ.pop(name, None)
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="mnemode preferences ") as name:
        root = Path(name)
        settings(fixture(binary, root / "settings"))
        for profile in ("default", "emacs", "vim"):
            profiles(fixture(binary, root / profile), profile)
        external(fixture(binary, root / "external"))
    print("Preferences, three key profiles and external editing passed")
