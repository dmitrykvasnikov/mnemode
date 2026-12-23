"""W10 on Linux. Use a built binary and no user configuration or display."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from terminal_smoke import FIND, OPEN_LIBRARY, QUIT, SAVE, editor, local_paths
from workspace_smoke import BUFFERS, ENTER, ESCAPE, PALETTE, RIGHT, command


def batch(args, *command_args, data=b"", code=0, without_library=False):
    env = {"LANG": "C.UTF-8", "HOME": str(Path(args[-1]).parent / "home"), **local_paths(args)}
    result = subprocess.run(
        [*(args[:1] if without_library else args), *command_args],
        input=data, capture_output=True, timeout=5, env=env,
    )
    assert result.returncode == code, (command_args, result)
    for stream in (result.stdout, result.stderr):
        assert not re.search(rb"[\x00-\x08\x0b-\x1f\x7f]", stream), (command_args, stream)
    if code:
        assert not result.stdout and result.stderr, result
        return result.stderr
    return result.stdout


def parsed(args, *command_args, **options):
    return json.loads(batch(args, *command_args, **options))


def files(root):
    return {path.relative_to(root): path.read_bytes()
            for path in root.rglob("*") if path.is_file() and not path.is_symlink()}


def help_tree(binary, root):
    def visit(path):
        result = subprocess.run(
            [binary, *path, "--help"], cwd=root, input=b"", capture_output=True, timeout=5,
            env={"HOME": str(root / "absent")},
        )
        assert result.returncode == 0 and not result.stderr and b"Usage:" in result.stdout, result
        assert not result.stdout.startswith(b"Usage:"), (path, "missing help description")
        commands = result.stdout.partition(b"\nCommands:\n")[2].split(b"\n\n", 1)[0]
        children = [row.split()[0].decode() for row in commands.splitlines() if row.strip()]
        return 1 + sum(visit([*path, name]) for name in children if name != "help")

    count = visit([])
    assert count > 100, count
    assert not list(root.iterdir()), "help created state"
    print(f"Checked stdout help for {count} command paths", flush=True)


def cli_contract(binary, root):
    lib = root / "Библиотека с пробелами"
    args = [binary, "--library", str(lib)]
    batch(args, "library", "create")
    assert batch(args, "--version").startswith(b"mnemode ")
    settings = parsed(args, "settings", "--json")
    assert settings["values"]["profile"] == {"value": "default", "origin": "default"}
    assert settings["diagnostics"] == []
    before = files(root)
    assert parsed(args, "doctor", "--json") == {
        "index": "missing", "complete": True, "files": 1, "active": 1, "templates": 0,
        "trash": 0, "pending_recovery": False, "conflicted_ids": [], "issues": [],
    }
    assert parsed(args, "index", "status", "--json")["index"] == "missing"
    assert files(root) == before
    (root / "shortcut").symlink_to(lib, target_is_directory=True)
    broken = root / "broken"
    broken.mkdir()
    (broken / "library.json").write_text("not JSON", encoding="utf-8")
    batch([binary, "--library", str(broken)], "doctor", "--json", code=1)
    before = files(root)
    identity = json.loads((lib / "library.json").read_bytes())["library_id"]
    assert parsed(args, "library", "list", str(root), "--json", without_library=True) == [
        {"id": identity, "path": str(lib)},
    ]
    assert files(root) == before
    assert not (root / "cache").exists() and not (root / "state").exists()

    inbox, = parsed(args, "note", "list", "--json")
    assert parsed(args, "list", "--json") == [inbox]
    note = inbox["id"]
    batch(args, "capture", data="Захват с пробелом\nвторая строка\n".encode())
    body = "репликация задержка\nПривет e\u0301 中\n".encode()
    assert batch(args, "note", "edit", "/Inbox/Inbox", "--stdin", data=body).strip().decode() == note
    assert batch(args, "note", "show", "/Inbox/Inbox") == batch(args, "show", note) == body
    tree = parsed(args, "tree", "/Inbox", "--json")
    assert tree[0]["path"] == "/Inbox" and tree[0]["notes"] == [inbox]
    batch(args, "tag", "add", note, "данные")
    batch(args, "property", "define", "status", "text")
    assert parsed(args, "property", "list", "--json") == [{"name": "status", "type": "text"}]
    assert parsed(args, "tag", "complete", "дан", "--json") == [{"tag": "данные", "count": 1}]
    preview = parsed(args, "tag", "rename", "данные", "исследование", "--json")
    assert preview["affected"][0]["id"] == note and preview["expected"]
    catalog = parsed(args, "index", "list", "--json", "--facets", "--tag", "данные")
    assert catalog["complete"] and catalog["notes"][0]["id"] == note
    assert catalog["facets"] == [{"tag": "данные", "count": 1}]
    assert parsed(args, "index", "rebuild", "--json")["index"] == "current"
    query = '"репликация задержка" tag:данные'
    hit, = parsed(args, "find", query, "--json")
    assert hit["id"] == note and hit["passages"][0]["line"] >= 0
    assert parsed(args, "find", "absentxx", "--json") == []
    assert parsed(args, "switch", "list", note, "--json")[0]["id"] == note
    batch(args, "bookmark", "add", note)
    assert parsed(args, "bookmark", "list", "--json")[0]["note"]["id"] == note
    batch(args, "search", "save", "Поиск", query)
    assert parsed(args, "search", "list", "--json")[0]["query"] == query
    assert parsed(args, "search", "run", "Поиск", "--json")[0]["id"] == note
    assert query in parsed(args, "search", "history", "--json")
    revision = parsed(args, "history", "list", "--json")[0]
    history = parsed(args, "history", "preview", revision["operation"], "--json")
    assert history["expected"] and history["revision"] == revision and history["entries"]
    batch(args, "folder", "create", "Исследования")
    plan = parsed(args, "folder", "rename", "/Исследования", "Архив", "--json")
    assert plan["impacts"][0]["kind"] == "folder"
    assert parsed(args, "folder", "rename", "/Исследования", "Архив",
                  "--expect", plan["expected"], "--json")["operation"]
    batch(args, "folder", "create", "Вложенная")
    move = parsed(args, "folder", "move", "/Вложенная", "/Архив", "--json")
    assert move["impacts"][0]["to"] == "/Архив/Вложенная"
    assert parsed(args, "folder", "move", "/Вложенная", "/Архив",
                  "--expect", move["expected"], "--json")["operation"]
    first = batch(args, "note", "new", "Тема", "--blank").decode().strip()
    batch(args, "note", "new", "Тема", "--folder", "/Архив", "--blank")
    batch(args, "note", "rename", "/Inbox/Тема", "Черновик")
    assert parsed(args, "metadata", "show", first)["title"] == "Черновик"
    batch(args, "note", "move", "/Inbox/Черновик", "/Архив", "--title", "Первый")
    assert batch(args, "note", "show", "/Архив/Первый") == b""
    batch(args, "note", "new", "Тема", "--blank")

    missing = "z9999999" if note != "z9999999" else "z9999998"
    before = files(root)
    failures = [
        (["note", "edit", missing, "--stdin"], body, 3),
        (["note", "edit", "/Несуществующая/Тема", "--stdin"], body, 3),
        (["note", "edit", note, "--stdin"], b"\xff", 2),
        (["note", "edit", note], b"", 2),
        (["library", "open"], b"", 2),
        (["note", "rename", missing, "Другой"], b"", 3),
        (["note", "move", note, "/Несуществующая"], b"", 3),
        (["capture", "--append", missing, "Другой"], b"", 3),
        (["capture", "--append", "Тема", "Другой"], b"", 4),
        (["capture", "--clipboard"], b"", 2),
        (["related", "add", note, missing, "--reciprocal"], b"", 3),
        (["bookmark", "add", missing], b"", 3),
        (["tasks", "list", "--invalid"], b"", 2),
        (["search", "delete", "Not found"], b"", 3),
        (["trash", "move", missing], b"", 2),
        (["trash", "move", missing, "--expect", "0" * 64], b"", 3),
        (["attachment", "import", note, str(root / "nonexistent.bin")], b"", 3),
        (["unknown\x1b[31m"], b"", 2),
    ]
    for command_args, data, code in failures:
        batch(args, *command_args, data=data, code=code)
        assert before == files(root), command_args
    batch(args, "find", "example", code=3, without_library=True)
    batch(args, code=2, without_library=True)

    # Doctor identifies external source damage without changing the source or cache.
    (lib / "notes" / "bad.md").write_text("Malformed note\n", encoding="utf-8")
    before = files(root)
    report = parsed(args, "doctor", "--json")
    assert report["index"] == "stale" and not report["complete"]
    assert any(issue["path"] == "notes/bad.md" for issue in report["issues"])
    assert files(root) == before


def keyboard(binary, root, profile):
    lib, other = root / "primary", root / "other"
    args = [binary, "--library", str(lib)]
    batch(args, "library", "create")
    batch([binary, "--library", str(other)], "library", "create")
    body = "Привет e\u0301 中\nследующая строка\n"
    note = batch(args, "note", "edit", "/Inbox/Inbox", "--stdin", data=body.encode()).decode().strip()
    with editor(args, without_library=True, home=True) as term:
        term.expect_screen("> Open library")
        command(term, "Keyboard tour")
        term.expect_screen("Home: choose Create library")
        term.send(ESCAPE)
        term.expect_screen("> Open library")
        term.send(QUIT)
        term.finish()
    with editor(args, "--profile", profile, "--color", "false", home=True) as term:
        term.expect_screen("> Inbox")
        command(term, "Check library health")
        term.expect_screen("Coverage: complete")
        term.send(ESCAPE)
        term.expect_screen("> Inbox")
        term.send(ENTER)
        term.expect_screen("Привет e\u0301 中")
        term.send(RIGHT)
        if profile == "vim":
            term.expect_screen("Vim Normal")
        term.send(PALETTE)
        term.expect_screen("Command palette")
        term.paste("Open Scratch")
        term.expect_screen("> Open Scratch")
        term.resize(40, 120)
        term.expect_screen("> Open Scratch")
        term.resize(24, 80)
        term.expect_screen("> Open Scratch")
        term.send(ENTER)
        term.expect_screen("Scratch clean")
        term.paste("Приватная запись\n中")
        term.expect_screen("Scratch saved")
        term.send(BUFFERS)
        term.expect_screen("Open buffers")
        term.paste(note)
        term.send(ENTER)
        term.expect_screen(f"Inbox [{note}]")
        if profile == "vim":
            term.send(b"i")
            term.expect_screen("Vim Insert")
        term.paste("!")
        term.expect_screen("П!ривет")
        if profile == "vim":
            term.send(ESCAPE)
            term.expect_screen("Vim Normal")
        save = {"default": SAVE, "emacs": b"\x18\x13", "vim": b":w\r"}
        term.send(save[profile])
        term.expect_screen("Saved")
        search = {"default": FIND, "emacs": b"\x13", "vim": b"/"}
        term.send(search[profile])
        term.expect_screen("Find:")
        term.send(ESCAPE)
        term.expect_screen("Styled edit  |  Clean")
        command(term, "Quick capture")
        term.expect_screen("Ctrl+V Clipboard")
        term.send(b"\x16")
        term.expect_screen("Clipboard is empty or unavailable")
        term.expect_screen("Paste or supply UTF-8 text")
        term.send(ESCAPE)
        term.expect_screen("Styled edit  |  Clean")
        term.send(OPEN_LIBRARY)
        term.expect_screen("Open library:")
        term.paste(str(other))
        term.send(ENTER)
        term.expect_screen("Switched library")
        command(term, "Open Scratch")
        term.expect_screen("Scratch clean")
        assert "Приватная запись" not in term.screen_text()
        term.send(QUIT)
        term.finish()
    assert batch(args, "show", note) == body.replace("П", "П!", 1).encode()
    assert parsed(args, "find", "Приватная запись", "--json") == []
    print(f"W10 {profile} profile passed", flush=True)


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="mnemode-w10-") as name:
        root = Path(name)
        for directory in ("help", "cli", "default", "emacs", "vim"):
            (root / directory).mkdir()
        help_tree(binary, root / "help")
        cli_contract(binary, root / "cli")
        for profile in ("default", "emacs", "vim"):
            keyboard(binary, root / profile, profile)
    print("W10 and headless CLI contract passed")
