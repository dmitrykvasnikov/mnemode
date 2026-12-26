"""Task 20 knowledge navigation in disposable Linux pseudo-terminals."""
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile

sys.dont_write_bytecode = True
from editor_smoke import find
from terminal_smoke import cli, editor, local_paths, QUIT, SAVE
from workspace_smoke import BACK, DOWN, ENTER, ESCAPE, FORWARD, command

TAB = b"\t"
CLEAR = b"\x15"


def read(args, *command):
    return json.loads(cli(args, *command))


def field(term, label, value, *, replace=False, next_key=ENTER):
    term.expect_screen(label)
    if replace:
        term.send(CLEAR)
    term.paste(value)
    term.send(next_key)


def select(term, label):
    term.expect_screen(label)
    for _ in range(term.rows):
        if any(line.startswith("> ") and label in line for line in term.screen_text().splitlines()):
            term.send(ENTER)
            return
        before = term.screen_text()
        term.send(DOWN)
        while term.screen_text() == before and term.read(0.25):
            pass
    raise AssertionError(f"Unable to select {label!r}:\n{term.screen_text()}")


def switch(term, query, path, *, open_picker=True):
    if open_picker:
        command(term, "Quick switcher")
        term.expect_screen("Quick switcher:")
    term.paste(query)
    select(term, path)


def query(term, text):
    command(term, "Search library")
    field(term, "Search library:", text)


def warm_discovery(args):
    root = Path(args[-1])
    cli(args, "library", "create")
    ids = []
    for title in ("Берег", "Берега", "Лес"):
        note = cli(args, "note", "new", title, "--text", "тихое море").decode().strip()
        cli(args, "metadata", "aliases", note, "Береговой")
        ids.append(note)
    target = ids[1]
    cli(args, "switch", "open", target, "--query", "Берег")
    cli(args, "bookmark", "add", target)
    cli(args, "tag", "add", target, "синий")

    def ranks():
        return [read(args, "switch", "list", text, "--json")
                for text in ("Берег", "бргв", "", target, "/Inbox")]

    def hits(text):
        return read(args, "find", text, "--json")

    direct = ranks()
    assert [row["id"] for row in direct[0]][:2] == ids[:2]
    assert direct[1][0]["id"] == direct[2][0]["id"] == target
    before = hits('"тихое море"')
    assert [row["id"] for row in before] == sorted(ids)
    assert ranks() == direct and hits('"тихое море"') == before
    assert [row["id"] for row in hits("море tag:синий OR лес")] == sorted(ids[1:])
    assert [row["id"] for row in hits("море -tag:синий")] == sorted([ids[0], ids[2]])
    assert [row["id"] for row in hits("лес OR tag:синий")] == sorted(ids[1:])
    database, = Path(local_paths(args)["XDG_CACHE_HOME"]).glob("mnemode/indexes/*/current/index.sqlite")
    database.unlink()
    assert ranks() == direct and hits('"тихое море"') == before
    path, = (root / "notes").glob(f"*--{target}.md")
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        query(term, "море tag:синий")
        term.expect_screen("тихое море")
        stat = path.stat()
        path.write_text(path.read_text().replace("море", "поле").replace("Берега", "Дорога"))
        os.utime(path, ns=(stat.st_atime_ns, stat.st_mtime_ns))
        assert path.stat().st_size == stat.st_size
        term.send(ENTER)
        term.expect_screen("The source changed.")
        term.send(QUIT)
        term.finish()
    assert ranks()[3][0]["title"] == "Дорога"
    assert not hits("море tag:синий")
    assert hits("поле")[0]["passages"][0]["excerpt"] == "тихое поле"
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        term.send(b"\x10")
        term.expect_screen("Quick switcher:")
        term.paste(target)
        term.expect_screen("> /Inbox · Дорога")
        path.unlink()
        term.send(ENTER)
        term.expect_screen("no active note")
        term.send(ESCAPE)
        term.expect_screen("Ctrl+Q Quit")
        term.send(QUIT)
        term.finish()
    assert not ranks()[3] and not hits("поле")
    assert [row["id"] for row in hits("море")] == sorted([ids[0], ids[2]])


def switch_while_another_process_moves_a_note(args):
    cli(args, "library", "create")
    target = cli(args, "note", "new", "Архив", "--text", "Проверка").decode().strip()
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        term.send(b"\x10")
        term.expect_screen("Quick switcher:")
        term.paste("Арх")
        term.expect_screen("> /Inbox · Архив")
        cli(args, "note", "move", target, "/Templates")
        # Typing filters one snapshot, but Enter must check the live target.
        term.paste("ив")
        term.expect_screen("Quick switcher: Архив")
        assert "> /Inbox · Архив" in term.screen_text()
        term.send(ENTER)
        term.expect_screen("Reopen the switcher")
        assert "Проверка" not in term.screen_text()
        term.send(ESCAPE)
        term.expect_screen("Ctrl+Q Quit")
        term.send(b"\x10")
        term.expect_screen("Quick switcher:")
        term.paste("Архив")
        term.expect_screen("Quick switcher: Архив")
        term.expect_screen("No entries")
        term.send(ESCAPE)
        term.expect_screen("Ctrl+Q Quit")
        term.send(QUIT)
        term.finish()


def reference_integrity(args):
    examples = Path(__file__).resolve().parents[1] / "examples" / "format-v1" / "library"
    root = Path(args[-1])
    shutil.copytree(examples, root)
    target, study = "a7f3k9m2", "t2j7v4p6"
    before = {p.name: p.read_bytes() for p in (root / "notes").glob("*.md")}
    with editor(args, home=True) as term:
        switch(term, target, "Monad")
        command(term, "Edit metadata")
        select(term, "Title · Monad")
        field(term, "> Title:", "Монада", replace=True)
        term.expect_screen("Saved metadata")
        changed = [p.name for p in (root / "notes").glob("*.md") if p.read_bytes() != before[p.name]]
        assert changed == ["monad--a7f3k9m2.md"], changed
        command(term, "Raw edit")
        command(term, "Replace in note")
        field(term, "Find:", "Monad laws")
        field(term, "Replace with:", "Законы монады")
        term.expect_screen("Replaced 1")
        term.send(ESCAPE)
        term.expect_screen("Ctrl+Q Quit")
        term.send(SAVE)
        term.expect_screen("Saved")
        switch(term, study, "Study log")
        term.expect_screen("Монада")
        term.expect_screen("monadic computation")
        term.expect_screen("Законы монады")
        command(term, "Raw edit")
        find(term, "[[a7f3k9m2:Monad]]")
        command(term, "Follow link at cursor")
        term.expect_screen(f"Монада [{target}]")
        term.send(BACK)
        term.expect_screen(f"Study log [{study}]")
        find(term, "[[a7f3k9m2|monadic computation]]")
        command(term, "Follow link at cursor")
        term.expect_screen(f"Монада [{target}]")
        term.send(BACK)
        term.expect_screen(f"Study log [{study}]")
        find(term, "[[a7f3k9m2#")
        command(term, "Follow link at cursor")
        term.expect_screen(f"Монада [{target}]")
        term.send(BACK)
        term.expect_screen(f"Study log [{study}]")
        term.send(FORWARD)
        term.expect_screen(f"Монада [{target}]")
        term.send(BACK)
        term.expect_screen(f"Study log [{study}]")
        term.paste("here ")
        term.expect_screen("here [[a7f3k9m2#b2d8:Monad laws]]")
        term.send(SAVE)
        term.expect_screen("Saved")
        outgoing = read(args, "link", "outgoing", study)
        assert [link["label"] for link in outgoing[:3]] == ["Монада", "monadic computation", "Законы монады"], outgoing
        assert outgoing[2]["heading"] is not None
        switch(term, target, "Монада")
        command(term, "Backlinks")
        term.expect_screen("3 inline")
        select(term, "L")
        term.expect_screen(f"Study log [{study}]")
        switch(term, target, "Монада")
        command(term, "Move note to Trash")
        term.expect_screen("1 referring notes")
        term.send(ESCAPE)
        assert target.encode() not in cli(args, "trash", "list")
        command(term, "Move note to Trash")
        select(term, "Confirm move to Trash")
        term.expect_screen("Moved note to Trash")
        assert len(read(args, "link", "trashed")) == 3
        command(term, "Open Trash")
        select(term, f"[{target}]")
        select(term, "Restore note")
        term.expect_screen("Destination (blank uses original)")
        term.send(ENTER)
        term.expect_screen("Restored note")
        assert all(link["status"] == "resolved" for link in read(args, "link", "outgoing", study)[:3])
        command(term, "Move note to Trash")
        select(term, "Confirm move to Trash")
        command(term, "Open Trash")
        select(term, f"[{target}]")
        select(term, "Preview permanent removal")
        select(term, "Continue to permanent removal")
        field(term, "Type note ID", "incorrect")
        term.expect_screen(f"Type {target} to confirm")
        field(term, "Type note ID", target, replace=True)
        term.expect_screen("Permanently removed note")
        command(term, "Broken links")
        term.expect_screen("Broken ·")
        assert len(read(args, "link", "broken")) == 3
        command(term, "Missing notes")
        term.expect_screen("Category theory")
        assert [topic["topic"] for topic in read(args, "link", "missing")] == ["Category theory"]
        select(term, "Category theory")
        select(term, "Resolve in Study log")
        select(term, "Choose existing target")
        term.expect_screen("Choose link target: Category theory")
        term.send(CLEAR)
        term.paste("i1n2b3x4")
        select(term, "Inbox")
        select(term, "Whole note")
        term.expect_screen("Saved link change")
        term.expect_screen("No unresolved occurrences remain")
        assert read(args, "link", "missing") == []
        assert read(args, "link", "outgoing", study)[-1]["status"] == "resolved"
        assert len(read(args, "link", "broken")) == 3
        term.send(QUIT)
        term.finish()


def repair_purged_references(args):
    cli(args, "library", "create")

    def new(title, body=""):
        return cli(args, "note", "new", title, "--text", body).decode().strip()

    def choose_row(term, label):
        term.expect_screen(label)
        first = term.screen_text().splitlines()[1][2:].strip()
        term.send(b"\x1b[H")
        term.expect_screen(f"> {first}")
        select(term, label)

    def files():
        root = Path(args[-1])
        return {p: p.read_bytes() for p in root.rglob("*") if p.is_file()}

    old = new("Цель")
    related = new("Проба", "$x^2$")
    scalar = new("Поле")
    sequence = new("Список")
    mixed = new("Вместе", f"См. [[{old}|Пример]] и [[Категории]].")
    for source in (related, mixed):
        cli(args, "related", "add", source, old, "--one-way")
    cli(args, "property", "define", "автор", "note")
    cli(args, "property", "define", "книги", "list<note>")
    cli(args, "property", "set", scalar, "автор", json.dumps(old))
    cli(args, "property", "set", sequence, "книги", json.dumps([old, old]))
    for action in ("move", "purge"):
        preview = read(args, "trash", "preview", action, old)
        assert preview["notes"][0]["incoming_count"] == 4
        confirm = ["--confirm"] if action == "purge" else []
        cli(args, "trash", action, old, "--expect", preview["expected"], *confirm)
    replacement = new("Цель")
    cli(args, "index", "rebuild")
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        command(term, "Broken links")
        rel = f"Проба [{related}] · related[0]"
        prop = f"Поле [{scalar}] · properties.автор"
        book = f"Список [{sequence}] · properties.книги"
        together = f"Вместе [{mixed}] · related[0]"
        for label in (rel, prop, book + "[0]", book + "[1]", together):
            term.expect_screen(f"{label} → {old}")
        term.expect_screen(f"Пример [{old}]")
        original = files()
        choose_row(term, rel)
        select(term, "Remove reference")
        term.expect_screen("Type yes")
        term.send(ESCAPE)
        term.expect_screen(rel)
        assert files() == original

        choose_row(term, prop)
        select(term, "Choose replacement target")
        term.expect_screen("Choose link target:")
        term.paste("Цель")
        select(term, f"Цель [{replacement}]")
        select(term, f"Retarget to [{replacement}]")
        term.expect_screen("Saved link change")
        assert read(args, "link", "backlinks", replacement)["sources"][0]["properties"] == ["автор"]

        choose_row(term, book + "[1]")
        select(term, "Remove reference")
        field(term, "Type yes", "yes")
        term.expect_screen("Saved link change")
        term.expect_screen(book + "[0]")
        assert book + "[1]" not in term.screen_text()

        choose_row(term, together)
        select(term, "Remove reference")
        field(term, "Type yes", "yes")
        term.expect_screen("Saved link change")
        assert read(args, "related", "list", mixed) == []
        assert old.encode() in cli(args, "show", mixed)
        assert [r["topic"] for r in read(args, "link", "missing")] == ["Категории"]
        choose_row(term, f"Пример [{old}]")
        select(term, "Convert to unresolved topic")
        field(term, "Topic:", "Замена")
        term.expect_screen("Saved link change")
        assert {r["topic"] for r in read(args, "link", "missing")} == {"Замена", "Категории"}

        choose_row(term, rel)
        select(term, "Remove reference")
        term.expect_screen("Type yes")
        cli(args, "tag", "add", related, "новое")
        changed = files()
        field(term, "Type yes", "yes")
        term.expect_screen("changed since")
        assert files() == changed
        term.send(ESCAPE)
        term.expect_screen("Ctrl+Q Quit")
        term.send(QUIT)
        term.finish()
    with editor(args, home=True) as term:
        term.expect_screen("Home")
        switch(term, related, "Проба")
        command(term, "Related notes")
        select(term, f"Unavailable · Broken links [{old}]")
        choose_row(term, rel)
        select(term, "Remove reference")
        field(term, "Type yes", "yes")
        term.expect_screen("Saved link change")
        term.send(QUIT)
        term.finish()
    assert cli(args, "show", related) == b"$x^2$"
    remaining, = read(args, "link", "backlinks", old)["sources"]
    assert remaining["source"]["id"] == sequence
    assert remaining["properties"] == ["книги"]
    issue, = read(args, "doctor", "--json")["issues"]
    assert sequence in issue["path"] and old in issue["detail"]


def test_navigation(args):
    cli(args, "library", "create")
    cli(args, "folder", "create", "Теория")
    cli(args, "folder", "create", "Практика")
    theory = cli(args, "note", "new", "Monad", "--folder", "/Теория",
                 "--text", "# Законы\n\nкирпич точный проход").decode().strip()
    practice = cli(args, "note", "new", "Monad", "--folder", "/Практика",
                   "--text", "другой точный проход").decode().strip()
    for note in (theory, practice):
        cli(args, "metadata", "aliases", note, "Монада")
    cli(args, "tag", "add", theory, "типы")
    cli(args, "tag", "add", practice, "примеры")
    with editor(args, home=True) as term:
        command(term, "Quick switcher")
        term.expect_screen("Quick switcher:")
        term.paste("Монада")
        term.expect_screen("/Теория")
        term.expect_screen("/Практика")
        select(term, "/Теория")
        term.expect_screen(f"Monad [{theory}]")
        # The exact ID wins even after the duplicate title and alias selection.
        switch(term, practice, f"[{practice}]")
        term.expect_screen(f"Monad [{practice}]")
        switch(term, "mnd", "/Теория")
        term.expect_screen(f"Monad [{theory}]")
        command(term, "Search library")
        field(term, "Search library:", '"точный проход" folder:/Те', next_key=TAB)
        select(term, "folder:/Теория")
        term.send(ENTER)
        term.expect_screen("кирпич точный проход")
        assert "/Практика" not in term.screen_text()
        # A stale hit cannot jump to a byte in a changed file.
        cli(args, "note", "rename", theory, "Monad theory")
        term.send(ENTER)
        term.expect_screen("The source changed.")
        command(term, "Search options")
        select(term, "Run query again")
        term.expect_screen("Monad theory")
        term.send(ENTER)
        term.expect_screen(f"Monad theory [{theory}]")
        term.send(BACK)
        term.expect_screen("> /Теория · Monad theory")
        term.send(FORWARD)
        term.expect_screen(f"Monad theory [{theory}]")
        term.send(b"!")
        term.expect_screen("кирпич !точный проход")
        term.send(SAVE)
        term.expect_screen("Saved")
        term.send(BACK)
        term.expect_screen("> /Теория · Monad theory")
        command(term, "Search options")
        select(term, "Add tag filter")
        term.expect_screen("#типы  (1)")
        assert "#примеры" not in term.screen_text()
        term.resize(14, 52)
        term.expect_screen("#типы  (1)")
        select(term, "#типы")
        term.expect_screen("Results ·")
        term.resize(24, 80)
        command(term, "Search options")
        select(term, "Save query as")
        field(term, "Search name:", "Теория и типы")
        term.expect_screen("Saved query")
        command(term, "Saved searches")
        select(term, "Теория и типы")
        term.expect_screen("Results · Saved search")
        command(term, "Search options")
        select(term, "Edit saved query")
        field(term, "Edit saved query:", "unknown-field:x", replace=True)
        term.expect_screen("unknown field")
        assert [row["id"] for row in read(args, "search", "run", "Теория и типы", "--json")] == [theory]
        term.send(ESCAPE)
        term.expect_screen("Results · Saved search")
        query(term, "folder:/Практика OR folder:/Теория")
        term.expect_screen("/Практика")
        term.expect_screen("/Теория")
        command(term, "Search options")
        select(term, "Add tag filter")
        select(term, "#типы")
        term.expect_screen("> /Теория")
        assert not any(line.lstrip().startswith("/Практика") for line in term.screen_text().splitlines())
        term.send(QUIT)
        term.finish()
    metadata = read(args, "metadata", "show", theory)
    assert metadata["aliases"] == ["Монада"] and metadata["tags"] == ["типы"]
    assert cli(args, "show", theory).decode().endswith("кирпич !точный проход")
    results = read(args, "search", "run", "Теория и типы", "--json")
    assert [row["id"] for row in results] == [theory]
    assert results[0]["passages"][0]["excerpt"] == "кирпич !точный проход"
    cli(args, "tag", "add", practice, "типы")
    assert [row["id"] for row in read(args, "search", "run", "Теория и типы", "--json")] == [theory]

    new = cli(args, "note", "new", "Новый пример", "--folder", "/Теория",
              "--text", "ещё один точный проход").decode().strip()
    cli(args, "tag", "add", new, "типы")
    assert {row["id"] for row in read(args, "search", "run", "Теория и типы", "--json")} == {theory, new}


def management(args):
    cli(args, "library", "create")
    cli(args, "property", "define", "priority", "number")
    target = cli(args, "note", "new", "Цель", "--text", "# Раздел\n\nДетали").decode().strip()
    with editor(args, home=True) as term:
        command(term, "Create folder")
        field(term, "Folder name:", "Проект")
        term.expect_screen("Folder · /Проект")
        select(term, "Folder actions")
        select(term, "New note here")
        field(term, "Note title:", "План")
        term.expect_screen("План [")
        plan = read(args, "metadata", "resolve", "План")["id"]
        command(term, "Insert link")
        term.expect_screen("Choose link target:")
        term.paste("Цель")
        select(term, "Цель")
        select(term, "Раздел")
        term.expect_screen("Saved link change")
        outgoing = read(args, "link", "outgoing", plan)
        anchor = outgoing[0]["target"]["Note"]["anchor"]
        assert anchor and outgoing[0]["heading"]
        assert read(args, "link", "source", target)["headings"][0]["anchor"] == anchor

        command(term, "Edit metadata")
        select(term, "Aliases ·")
        field(term, "Aliases (JSON string array)", '["Планирование"]', replace=True)
        term.expect_screen("Saved metadata")
        command(term, "Edit metadata")
        select(term, "Add tag")
        field(term, "New tag:", "важное")
        term.expect_screen("Saved metadata")
        command(term, "Edit metadata")
        select(term, "priority ·")
        field(term, "JSON value", '"bad"')
        term.expect_screen("expected number")
        field(term, "JSON value", "3", replace=True)
        term.expect_screen("Saved metadata")
        metadata = read(args, "metadata", "show", plan)
        assert metadata["properties"] == {"priority": {"type": "number", "value": 3}}
        assert metadata["aliases"] == ["Планирование"] and metadata["tags"] == ["важное"]

        before_property = read(args, "link", "source", plan)["digest"]
        command(term, "Edit metadata")
        select(term, "priority · number · 3")
        term.expect_screen("> JSON value (blank clears): 3")
        term.send(ENTER)
        term.expect_screen("Saved metadata")
        assert read(args, "link", "source", plan)["digest"] == before_property

        command(term, "Related notes")
        select(term, "Add related note")
        term.expect_screen("Choose related note:")
        term.paste("Цель")
        select(term, "Цель")
        select(term, "Yes · both directions")
        term.expect_screen("Saved related notes")
        assert read(args, "related", "list", plan) == [target]
        assert read(args, "related", "list", target) == [plan]
        select(term, "Remove related · Цель")
        select(term, "No · this direction only")
        term.expect_screen("Saved related notes")
        assert read(args, "related", "list", plan) == []
        assert read(args, "related", "list", target) == [plan]
        assert read(args, "link", "outgoing", plan)[0]["target"]["Note"]["anchor"] == anchor
        term.send(BACK)
        term.expect_screen(f"План [{plan}]")
        command(term, "References")
        select(term, "Add external reference")
        field(term, "> Title:", "Данные", next_key=TAB)
        field(term, "> URL:", "https://example.org/путь", next_key=TAB)
        field(term, "> Comment:", "читать")
        term.expect_screen("Saved References")
        assert read(args, "reference", "list", plan) == [
            {"title": "Данные", "url": "https://example.org/путь", "comment": "читать"}
        ]

        command(term, "Browse folders")
        select(term, "/Проект")
        select(term, "Folder actions")
        select(term, "Choose overview")
        select(term, "План")
        term.expect_screen("Overview · План")
        select(term, "Folder actions")
        select(term, "Rename folder")
        field(term, "New name:", "Работа")
        select(term, "Apply reviewed folder change")
        term.expect_screen("Folder · /Работа")
        term.expect_screen("Overview · План")
        assert b"overview" in cli(args, "tree", "/Работа")
        select(term, "Folder actions")
        select(term, "Remove folder")
        term.expect_screen("Refile to")
        term.send(ENTER)
        term.expect_screen("Blocked ·")
        term.send(ESCAPE)
        term.expect_screen("Folder · /Работа")
        select(term, "Folder actions")
        select(term, "Remove folder")
        field(term, "Refile to", "/Inbox")
        select(term, "Apply reviewed folder change")
        term.expect_screen("Saved folder change")
        cli_tree = cli(args, "tree").decode()
        assert "/Работа" not in cli_tree and "План" in cli_tree
        term.send(QUIT)
        term.finish()


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    for test in (repair_purged_references, test_navigation, reference_integrity, management,
                 switch_while_another_process_moves_a_note, warm_discovery):
        with tempfile.TemporaryDirectory(prefix="mnemode-knowledge-") as tmp:
            args = [binary, "--library", str(Path(tmp) / "library")]
            test(args)
        print(f"{test.__name__} passed", flush=True)
