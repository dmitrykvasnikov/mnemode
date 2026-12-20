"""Verify template and capture workflows in disposable Linux libraries."""

import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from terminal_smoke import TIMEOUT, cli, editor, local_paths, QUIT, SAVE
from workspace_smoke import command

ENTER = b"\r"
TAB = b"\t"
QUICK = b"\x1b1"  # Alt+1
NOTE = b"\x1b2"  # Alt+2
TASK = b"\x1b3"  # Alt+3
APPEND = b"\x1b4"  # Alt+4
TEMPLATE = b"\x1b5"  # Alt+5


def call(args, *command, code=0, env=None, data=b""):
    result = subprocess.run(
        [*args, *command], input=data, capture_output=True, timeout=TIMEOUT,
        env={**local_paths(args), **(env or {})},
    )
    assert result.returncode == code, (command, result.returncode, result.stderr)
    if code == 0:
        assert not result.stderr, result.stderr
    else:
        assert not result.stdout, result.stdout
    return result.stdout if code == 0 else result.stderr


def output_id(output):
    value = output.decode().strip()
    assert re.fullmatch("[a-z][a-z0-9]{7}", value), value
    return value


def authorship(args):
    root = Path(args[-1])
    paths = [root / "library.json", *root.glob("notes/**/*.md"), *root.glob("history/**/*")]
    return {path.relative_to(root): path.read_bytes() for path in paths if path.is_file()}


def source_file(args, note):
    return next(Path(args[-1]).glob(f"notes/*--{note}.md"))


def fixture(root, name, binary):
    args = [binary, "--library", str(root / name / "library")]
    Path(args[-1]).parent.mkdir()
    call(args, "library", "create")
    return args


def capture_variants(args):
    inbox = json.loads((Path(args[-1]) / "library.json").read_bytes())["inbox_note"]
    quick = "Первая мысль\nВторая строка\n".encode()
    assert output_id(call(args, "capture", data=quick)) == inbox
    assert re.fullmatch(rb"## \d{4}-\d\d-\d\dT[^\n]+Z\n\n" + re.escape(quick), call(args, "show"))
    raw = "\n# **Заголовок**\n\nЗапись\n\n- [ ] Локальный пункт\n".encode()
    note = output_id(call(args, "capture", "--note", data=raw))
    assert f'{note}\t'.encode() in call(args, "list")
    assert any(line.endswith("\tЗаголовок".encode()) for line in call(args, "list").splitlines())
    assert call(args, "show", note) == raw
    before = authorship(args)
    assert b"title already exists" in call(args, "capture", "--note", "--title", "заголовок", "Повтор", code=4)
    assert authorship(args) == before
    assert output_id(call(args, "capture", "--task", "Разобрать архив\nПродолжение")) == inbox
    assert "\n\n- [ ] TODO Разобрать архив\n  Продолжение".encode() in call(args, "show")
    tasks = json.loads(call(args, "tasks", "list", "--json", "--state", "all"))
    assert [(row["note_id"], row["label"], row["completed"]) for row in tasks] == [
        (inbox, "Разобрать архив", False),
    ]
    call(args, "folder", "create", "Другие")
    other = output_id(call(args, "note", "new", "Заголовок", "--folder", "/Другие"))
    before = authorship(args)
    error = call(args, "capture", "--append", "ЗАГОЛОВОК", "Не писать", code=4)
    assert note.encode() in error and other.encode() in error
    assert authorship(args) == before

    requested = ("--append", "/Другие/Заголовок", "Добавление")
    preview = json.loads(call(args, "capture", *requested, "--preview"))
    assert (preview["target"], preview["folder"], preview["body"]) == (other, "/Другие", "Добавление")
    assert authorship(args) == before
    call(args, "capture", "--append", other, "Из другого процесса")
    before = authorship(args)
    assert b"preview changed" in call(args, "capture", *requested, "--expect", preview["expected"], code=4)
    assert authorship(args) == before
    preview = json.loads(call(args, "capture", *requested, "--preview"))
    assert output_id(call(args, "capture", *requested, "--expect", preview["expected"])) == other
    assert call(args, "show", other) == "Из другого процесса\n\nДобавление".encode()

    call(args, "library", "capture-target", other)
    assert output_id(call(args, "capture", "Отдельный журнал")) == other
    assert call(args, "show", other).endswith("\n\nОтдельный журнал".encode())
    assert output_id(call(args, "capture", "--task", "Остаётся в Inbox")) == inbox
    call(args, "library", "capture-target")
    assert output_id(call(args, "capture", "Возврат в Inbox")) == inbox

    call(args, "capture", "--append", inbox, "```")
    before = authorship(args)
    assert b"standalone task" in call(args, "capture", "--task", "Защищённый текст", code=4)
    assert authorship(args) == before


def template_variants(args):
    call(args, "folder", "create", "Семена", "--parent", "/Templates")
    call(args, "folder", "create", "Работа")
    ordinary = output_id(call(args, "note", "new", "Цель"))
    source = output_id(call(args, "note", "new", "Исходник", "--text",
        "## TODO {{title}}\n\n{{date}} {{time}} {{datetime}} {{folder}}\n\n"
        "Курсор: {{cursor}}конец{{cursor}}\n"
        f"[[{ordinary}]]\nсекретноесемя $(printf 'данные')\n"
        "{{unknown}}"))
    call(args, "metadata", "aliases", source, "Синоним")
    body = call(args, "show", source)
    base_path = source_file(args, source)
    header, original = base_path.read_bytes().split(b"\n---\n", 1)
    base_path.write_bytes(header + b'\nfuture: {value: "{{title}}"}\n---\n' + original)
    original_source = base_path.read_bytes()

    template = output_id(call(args, "template", "save", source, "--folder", "/Templates/Семена", "--title", "Рецепт"))
    assert source != template
    assert base_path.read_bytes() == original_source
    assert call(args, "show", template) == body
    assert b'future: {value: "{{title}}"}' in source_file(args, template).read_bytes()
    catalog = json.loads(call(args, "template", "list", "--json"))
    assert len(catalog) == 1 and catalog[0]["id"] == template
    assert catalog[0]["folder"] == "/Templates/Семена"

    assert template.encode() not in call(args, "find", "секретноесемя")
    assert template.encode() not in call(args, "switch", "list", "Рецепт")
    assert template.encode() not in call(args, "link", "backlinks", ordinary)
    assert source.encode() in call(args, "link", "backlinks", ordinary)
    call(args, "template", "destination", template, "/Работа")
    call(args, "template", "default", "/Inbox", template)
    one = output_id(call(args, "note", "new", "Экземпляр 1"))
    two = output_id(call(args, "capture", "--template", "/Templates/Семена/Рецепт", "--title", "Экземпляр 2"))
    blank = output_id(call(args, "note", "new", "Пустая", "--blank"))
    assert len({source, template, one, two, blank}) == 5
    assert not call(args, "show", blank)
    one_body = call(args, "show", one)
    two_body = call(args, "show", two)
    assert "/Inbox".encode() in one_body and "/Работа".encode() in two_body
    assert one_body.startswith("## TODO Экземпляр 1\n\n".encode())
    assert re.search(rb"\d{4}-\d\d-\d\d \d\d:\d\d:\d\d \d{4}-\d\d-\d\dT[^ ]+Z ", one_body)
    assert "Курсор: конец".encode() in one_body and b"{{cursor}}" not in one_body
    assert b"{{unknown}}" in one_body
    stamp = re.compile(rb'created: "([^"]+)"\nmodified: "([^"]+)"')
    stamps = [stamp.search(source_file(args, note).read_bytes()).groups() for note in (source, template, one, two)]
    assert len({created for created, _ in stamps}) == 4
    assert all(created == modified for created, modified in stamps[1:])

    requested = ("--template", template, "--title", "Третий", "Текст {{date}}")
    preview = json.loads(call(args, "capture", *requested, "--preview"))
    assert preview["template"] == template and preview["target"] is None
    assert preview["body"].encode()[preview["cursor"]:].startswith("конец".encode())
    assert preview["body"].endswith("Текст {{date}}")
    path = source_file(args, template)
    path.write_bytes(path.read_bytes().replace("секретноесемя".encode(), "изменено".encode()))
    before = authorship(args)
    call(args, "capture", *requested, "--expect", preview["expected"], code=4)
    assert authorship(args) == before
    assert call(args, "show", one) == one_body and call(args, "show", two) == two_body
    preview = json.loads(call(args, "capture", *requested, "--preview"))
    three = output_id(call(args, "capture", *requested, "--expect", preview["expected"]))
    assert call(args, "show", three) == preview["body"].encode()
    call(args, "template", "default", "/Inbox")
    unconfigured = output_id(call(args, "note", "new", "Без умолчания"))
    assert not call(args, "show", unconfigured)
    return template


def clipboard_fixture(root):
    stub = root / "xclip"
    stub.write_text(
        "#!/bin/sh\n"
        '[ "$*" = "-selection clipboard -out" ] || exit 9\n'
        'printf "read\\n" >> "$CLIPBOARD_LOG"\n'
        'printf "%s" "$CLIPBOARD_TEXT"\n'
    )
    stub.chmod(0o700)
    log = root / "read.log"
    return log, {"PATH": str(root), "DISPLAY": ":fixture", "CLIPBOARD_LOG": str(log)}


def clipboard_variants(args, template):
    log, env = clipboard_fixture(Path(args[-1]).parent)
    with_clipboard = output_id(call(args, "note", "new", "Буфер", "--folder", "/Templates", "--text", "Вставка {{clipboard}} {{cursor}}."))
    call(args, "capture", "--template", template, "--title", "Без буфера", "--template-clipboard", env=env)
    assert not log.exists()
    before = authorship(args)
    call(args, "capture", "--template", with_clipboard, "--title", "Отказ", code=2, env=env)
    assert not log.exists() and authorship(args) == before

    for flags in [("--clipboard",), ("--template", with_clipboard, "--template-clipboard")]:
        assert b"Clipboard is empty" in call(args, "capture", *flags, code=2, env=env)
        assert authorship(args) == before
    env["CLIPBOARD_TEXT"] = "Внешний {{date}}\n"
    call(args, "capture", "--clipboard", env=env)
    assert call(args, "show").endswith(env["CLIPBOARD_TEXT"].encode())
    note = output_id(call(args, "capture", "--template", with_clipboard, "--template-clipboard", "--title", "С буфером", env=env))
    assert call(args, "show", note) == "Вставка Внешний {{date}}\n .".encode()
    assert log.read_bytes() == b"read\n" * 4

    wayland = log.parent / "wl-paste"
    wayland.write_text(
        "#!/bin/sh\n"
        '[ "$*" = "--no-newline --type text" ] || exit 9\n'
        'printf "%s" "$CLIPBOARD_TEXT"\n'
    )
    wayland.chmod(0o700)
    env.update(WAYLAND_DISPLAY="fixture", CLIPBOARD_TEXT="Wayland без перевода строки")
    call(args, "capture", "--clipboard", env=env)
    assert call(args, "show").endswith(env["CLIPBOARD_TEXT"].encode())
    assert log.read_bytes() == b"read\n" * 4


def terminal_variants(args):
    other = output_id(call(args, "note", "new", "Запись"))
    template = output_id(call(args, "note", "new", "Шаблон", "--folder", "/Templates",
        "--text", "{{title}}\n\nДо {{cursor}}после"))
    clipboard_template = output_id(call(args, "note", "new", "Буфер", "--folder", "/Templates",
        "--text", "Клип {{clipboard}}."))
    log, env = clipboard_fixture(Path(args[-1]).parent)
    env["CLIPBOARD_TEXT"] = "Буферный текст"
    with editor(args, home=True, env=env) as term:
        term.expect_screen("Home")
        term.send(QUICK)
        term.expect_screen("Quick capture")
        term.paste("Строка один")
        term.send(b"\x0a")  # Ctrl+J
        term.paste("Строка два")
        before = authorship(args)
        term.send(ENTER)
        term.expect_screen("Capture preview")
        assert authorship(args) == before
        term.send(ENTER)
        term.expect_screen("Captured in")
        assert "Строка один\nСтрока два".encode() in call(args, "show")

        term.send(TASK)
        term.expect_screen("Capture as task")
        term.send(b"\x16")
        term.expect_screen("Буферный текст")
        term.send(ENTER)
        term.expect_screen("Capture preview")
        term.send(ENTER)
        term.expect_screen("Captured in")
        assert call(args, "show").endswith("- [ ] TODO Буферный текст".encode())

        term.send(NOTE)
        term.expect_screen("Capture as note")
        term.paste("Отдельная запись")
        term.send(ENTER)
        term.expect_screen("Capture preview")
        term.send(ENTER)
        term.expect_screen("Отдельная запись [")

        term.send(APPEND)
        term.expect_screen("Append to note")
        term.paste("Добавление из TUI")
        term.send(TAB + b"\x15")
        term.paste(other)
        term.send(ENTER)
        term.expect_screen("Capture preview")
        term.send(ENTER)
        term.expect_screen(f"Запись [{other}]")
        assert call(args, "show", other) == "Добавление из TUI".encode()

        term.send(TEMPLATE)
        term.expect_screen("Use a template")
        term.paste(template)
        term.send(TAB)
        term.paste("Копия")
        term.send(ENTER)
        term.expect_screen("Capture preview")
        term.send(ENTER)
        term.expect_screen("Копия [")
        term.paste("вставка ")
        term.send(SAVE)
        term.expect_screen("Saved")
        row = next(line for line in call(args, "list").splitlines() if line.endswith("\tКопия".encode()))
        copy = row.split(b"\t", 1)[0].decode()
        assert call(args, "show", copy) == "Копия\n\nДо вставка после".encode()

        command(term, "Save as template")
        term.expect_screen("Save as template")
        term.send(ENTER)
        term.expect_screen("Saved template copy")
        assert any(entry["title"] == "Копия" for entry in json.loads(call(args, "template", "list", "--json")))

        term.send(TEMPLATE)
        term.expect_screen("Use a template")
        term.paste(clipboard_template)
        term.send(TAB)
        term.paste("Явная вставка")
        term.send(ENTER)
        term.expect_screen("requires clipboard text")
        assert log.read_bytes() == b"read\n"
        term.send(b"\x02")
        term.expect_screen("Clipboard ready for preview")
        term.send(ENTER)
        term.expect_screen("Capture preview")
        term.expect_screen("Клип Буферный текст.")
        term.resize(40, 120)
        term.send(ENTER)
        term.expect_screen("Явная вставка [")
        assert log.read_bytes() == b"read\n" * 2
        term.send(QUIT)
        term.finish()


def main():
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="mnemode-capture-") as tmp:
        root = Path(tmp)
        capture_variants(fixture(root, "variants", binary))
        args = fixture(root, "templates", binary)
        clipboard_variants(args, template_variants(args))
        terminal_variants(fixture(root, "terminal", binary))
    print("Capture and template smoke passed")


if __name__ == "__main__":
    main()
