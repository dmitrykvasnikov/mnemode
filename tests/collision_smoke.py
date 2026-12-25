"""R02 title collision, retry and reviewed merge in disposable libraries."""

import json
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
from capture_smoke import NOTE, authorship, call, fixture, output_id, source_file
from knowledge_smoke import field, select, switch
from terminal_smoke import QUIT, editor
from transfer_smoke import undo
from workspace_smoke import ENTER, ESCAPE, command, prompt

FIRST = "первая"
SECOND = "вторая\nТочная строка\n"
COLLISION = ("capture", "--note", "--title", "ПРОБА")


def new(args, title, body):
    return output_id(call(args, "note", "new", title, "--text", body))


def batch(args):
    existing = new(args, "Проба", FIRST)
    other = new(args, "Ёж", "другой")
    before = authorship(args)
    for command_args, target, title in [
        (("note", "new", "ПРОБА"), existing, "Проба"),
        (COLLISION, existing, "Проба"),
        (("note", "rename", existing, "Е\u0308Ж"), other, "Ёж"),
    ]:
        error = call(args, *command_args, data=SECOND.encode(), code=4).decode()
        assert all(value in error for value in ("/Inbox", title, target, "different title", "explicit merge", "cancel"))
        assert authorship(args) == before

    call(args, "folder", "create", "Работа")
    elsewhere = output_id(call(args, "note", "new", "ПРОБА", "--folder", "/Работа"))
    assert elsewhere != existing
    call(args, "folder", "create", "Третья")
    before = authorship(args)
    error = call(args, "capture", "--append", "проба", code=4, data=SECOND.encode())
    assert existing.encode() in error and authorship(args) == before

    template = output_id(call(args, "note", "new", "Рецепт", "--folder", "/Templates",
                              "--text", "## Новое {#b2d8}\n\nШаблон {{title}}"))
    call(args, "template", "default", "/Inbox", template)
    call(args, "metadata", "description", template, "Новый смысл")
    call(args, "metadata", "description", existing, "Старый смысл")
    original_body = "## Старое {#b2d8}\n\n" + FIRST
    call(args, "note", "edit", existing, "--stdin", data=original_body.encode())
    merge = (*COLLISION, "--merge-into", existing)
    before = authorship(args)
    call(args, *COLLISION, "--merge-into", elsewhere, "--preview", code=4, data=SECOND.encode())
    call(args, *merge, code=2, data=SECOND.encode())
    assert authorship(args) == before
    preview = json.loads(call(args, *merge, "--preview", data=SECOND.encode()))
    assert not preview["source"]["id"]
    assert preview["destination"]["id"] == existing
    assert preview["anchors"]["b2d8"] != "b2d8"
    assert preview["conflicts"][0]["field"] == "description"
    call(args, *merge, "--expect", preview["expected"], code=4, data=SECOND.encode())
    assert authorship(args) == before

    merge += ("--choose", "description", "source")
    preview = json.loads(call(args, *merge, "--preview", data=SECOND.encode()))
    assert authorship(args) == before
    token = preview["expected"]
    call(args, *merge, "--expect", token, code=4, data="изменено".encode())
    assert authorship(args) == before
    call(args, "note", "edit", existing, "--stdin", data=(original_body + "\nНовое изменение").encode())
    before = authorship(args)
    assert b"preview changed" in call(args, *merge, "--expect", token, code=4, data=SECOND.encode())
    assert authorship(args) == before

    preview = json.loads(call(args, *merge, "--preview", data=SECOND.encode()))
    assert authorship(args) == before
    active = call(args, "note", "list", "--json")
    source = source_file(args, existing).read_bytes()
    result = json.loads(call(args, *merge, "--expect", preview["expected"], data=SECOND.encode()))
    assert result["destination"] == existing
    assert call(args, "note", "list", "--json") == active
    assert not list(Path(args[-1]).glob("trash/notes/*.md"))
    result_body = call(args, "show", existing)
    assert result_body == preview["markdown"].encode()
    assert result_body.count(SECOND.encode()) == 1
    assert "Новый смысл".encode() in source_file(args, existing).read_bytes()
    call(args, "history", "undo", result["operation"])
    assert source_file(args, existing).read_bytes() == source


def cli_terminal(args):
    existing = new(args, "Проба", FIRST)
    before = authorship(args)
    with editor(args, "note", "new", "ПРОБА", "--text", SECOND) as term:
        term.expect(f'"/Inbox": "Проба" [{existing}]'.encode())
        term.expect(b"[m] Review merge")
        term.send(b"m\n")
        term.expect(b"Type merge")
        assert authorship(args) == before
        term.send(b"\nc\n")
        term.finish(code=4, entered=False)
    assert authorship(args) == before
    with editor(args, "note", "new", "ПРОБА", "--text", SECOND) as term:
        term.expect(b"[r] Different title")
        term.send(b"r\n")
        term.expect(b"New title")
        term.send("Новая проба\n".encode())
        term.finish(entered=False)
    assert call(args, "show", "/Inbox/Новая проба") == SECOND.encode()
    assert call(args, "show", existing) == FIRST.encode()

    source = new(args, "Исходник", "Свои строки")
    ref = new(args, "Ссылка", f"[[{source}:Исходник]]")
    ref_bytes = source_file(args, ref).read_bytes()
    with editor(args, "note", "rename", source, "ПРОБА") as term:
        term.expect(b"[r] Different title")
        term.send(b"r\n")
        term.expect(b"New title")
        term.send("Новое имя\n".encode())
        term.finish(entered=False)
    assert call(args, "show", "/Inbox/Новое имя") == call(args, "show", source) == "Свои строки".encode()
    assert source_file(args, ref).read_bytes() == ref_bytes
    assert ref.encode() in call(args, "link", "backlinks", source)

    before_source = source_file(args, source).read_bytes()
    before_dest = source_file(args, existing).read_bytes()
    with editor(args, "note", "rename", source, "ПРОБА") as term:
        term.expect(b"[m] Review merge")
        term.send(b"m\n")
        term.expect(b"Type merge")
        assert source_file(args, source).read_bytes() == before_source
        term.send(b"merge\n")
        term.expect(b"Merge saved")
        term.finish(entered=False)
    assert not list(Path(args[-1]).glob(f"notes/*--{source}.md"))
    assert (Path(args[-1]) / "trash" / "notes" / f"{source}.md").read_bytes() == before_source
    assert f"[[{existing}:".encode() in source_file(args, ref).read_bytes()
    revision = json.loads(call(args, "history", "list", "--json"))[0]["operation"]
    call(args, "history", "undo", revision)
    assert source_file(args, source).read_bytes() == before_source
    assert source_file(args, existing).read_bytes() == before_dest
    assert source_file(args, ref).read_bytes() == ref_bytes


def keyboard(args):
    existing = new(args, "Проба", FIRST)
    source = new(args, "Журнал", "моя запись")
    ref = new(args, "Ссылка", f"[[{source}:Журнал]]")
    ref_bytes = source_file(args, ref).read_bytes()
    original = authorship(args)
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        prompt(term, "New note", "ПРОБА", "Note title")
        term.expect_screen(f"Existing note · /Inbox · Проба [{existing}]")
        term.send(ESCAPE)
        term.expect_screen("Home")
        assert authorship(args) == original

        def collide(text):
            term.send(NOTE)
            term.expect_screen("Capture as note")
            term.paste(text)
            term.send(ENTER)
            term.expect_screen(f"Existing note · /Inbox · Проба [{existing}]")

        collide("ПРОБА\n\n" + SECOND)
        term.send(b"m")
        term.expect_screen("Apply reviewed merge")
        assert authorship(args) == original
        term.send(ESCAPE)
        term.expect_screen("Home")
        assert authorship(args) == original

        collide("ПРОБА\n\n" + SECOND)
        term.send(b"m")
        term.expect_screen("Apply reviewed merge")
        call(args, "note", "edit", existing, "--stdin", data="Другой процесс".encode())
        changed = authorship(args)
        select(term, "Apply reviewed merge")
        term.expect_screen("Transfer preview changed")
        assert authorship(args) == changed
        term.send(b"r")
        term.paste("Сохранённый ввод")
        term.send(ENTER)
        term.expect_screen("Capture preview")
        term.send(ENTER)
        term.expect_screen("Captured in")
        assert call(args, "show", "/Inbox/Сохранённый ввод") == ("ПРОБА\n\n" + SECOND).encode()

        active = call(args, "note", "list", "--json")
        before_merge = source_file(args, existing).read_bytes()
        collide("ПРОБА\n\nтретья")
        term.send(b"m")
        term.expect_screen("Apply reviewed merge")
        select(term, "Apply reviewed merge")
        term.expect_screen("Merge saved")
        assert call(args, "show", existing) == "Другой процесс\n\nПРОБА\n\nтретья".encode()
        assert call(args, "note", "list", "--json") == active
        assert not list(Path(args[-1]).glob("trash/notes/*.md"))
        undo(term)
        assert source_file(args, existing).read_bytes() == before_merge

        switch(term, source, "Журнал")
        command(term, "Metadata")
        select(term, "Title · Журнал")
        field(term, "Title", "ПРОБА", replace=True)
        term.expect_screen(f"Title already exists · /Inbox · Проба [{existing}]")
        select(term, "Choose a different title")
        field(term, "Title", "Журнал 2")
        term.expect_screen("Saved metadata")
        assert call(args, "show", "/Inbox/Журнал 2") == call(args, "show", source) == "моя запись".encode()
        assert source_file(args, ref).read_bytes() == ref_bytes
        term.send(QUIT)
        term.finish()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mnemode-r02-smoke-") as root:
        binary = str(Path(sys.argv[1]).resolve())
        for check in (batch, cli_terminal, keyboard):
            check(fixture(Path(root), check.__name__, binary))
    print("R02 batch, interactive CLI and keyboard collision checks passed.")
