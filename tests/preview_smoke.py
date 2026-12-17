"""Task 23 offline preview across two fresh libraries and a lost cache."""
from pathlib import Path
import re
import sys
import tempfile

sys.dont_write_bytecode = True
from knowledge_smoke import read, select
from terminal_smoke import cli, editor, OPEN_LIBRARY, QUIT
from workspace_smoke import command, ENTER


def files(root):
    return {p.relative_to(root): p.read_bytes() for p in root.rglob("*") if p.is_file()}


def preview(binary, root):
    first, other = ([binary, "--library", str(root / name)] for name in ("A", "B"))
    for args in (first, other):
        cli(args, "library", "create")
    cli(other, "capture", "Вторая библиотека")
    untouched = files(root / "B")
    text = "Привет мир\n[[a7f3k9m2|Законы]] и [[Категории]]\n".encode()
    inbox = cli(first, "capture", input_bytes=text).strip()
    target = cli(first, "capture", "--note", "--title", "Монада", "Описание").strip()
    before = cli(first, "show")
    assert before.endswith(text)
    query = 'folder:Inbox "Привет мир"'
    hits = cli(first, "find", query)
    assert hits.startswith(inbox + b"\t") and not cli(other, "find", query)
    broken, = read(first, "link", "broken")
    source = root / "A" / broken["source"]["path"]
    original = source.read_bytes()

    with editor(first, home=True) as term:
        term.expect_screen("Home")
        command(term, "Broken links")
        select(term, "Broken · Законы")
        select(term, "Choose replacement target")
        term.expect_screen("Choose link target:")
        term.paste("Монада")
        select(term, "Монада")
        select(term, "Whole note")
        term.expect_screen("Saved link change")
        for args, visible, hidden in ((other, "Вторая библиотека", "Привет мир"),
                                      (first, "Привет мир", "Вторая библиотека")):
            term.send(OPEN_LIBRARY)
            term.expect_screen("Open library:")
            term.paste(args[-1])
            term.send(ENTER)
            term.expect_screen("Switched library")
            term.send(ENTER)
            term.expect_screen(visible)
            assert hidden not in term.screen_text()
        term.send(QUIT)
        term.finish()

    expected = before.replace(b"a7f3k9m2", target)
    assert cli(first, "show", inbox.decode()) == expected
    def without_timestamp(data):
        return re.sub(rb"(?m)^modified: .*?$", b"modified:", data, count=1)

    assert original.endswith(before)
    assert without_timestamp(source.read_bytes()) == without_timestamp(
        original.removesuffix(before) + expected
    )
    assert files(root / "B") == untouched
    saved = files(root / "A")
    (root / "cache").rename(root / "old-cache")
    assert b"index\tmissing" in cli(first, "index", "status")
    assert b"coverage\tcomplete" in cli(first, "index", "rebuild")
    assert cli(first, "find", query) == hits
    assert read(first, "link", "broken") == []
    topic, = read(first, "link", "missing")
    assert topic["topic"] == "Категории"
    link = read(first, "link", "outgoing", inbox.decode())[0]
    assert link["status"] == "resolved" and link["target"]["Note"]["id"] == target.decode()
    assert files(root / "A") == saved


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        preview(str(Path(sys.argv[1]).resolve()), Path(directory))
    print("Preview passed with fixed-label repair, library isolation and cache reconstruction.")
