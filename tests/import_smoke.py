"""W8 import with an untouched source copy and the 80×24 preview."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from terminal_smoke import QUIT, cli, editor, local_paths
from workspace_smoke import END, ENTER, ESCAPE, command

FIXTURE = Path(__file__).parent / "fixtures" / "import"


def snapshot(root):
    return {
        str(path.relative_to(root)): (
            str(path.readlink()) if path.is_symlink() else hashlib.sha256(path.read_bytes()).hexdigest()
        )
        for path in root.rglob("*")
        if path.is_symlink() or path.is_file()
    }


def preview(args, source, *options):
    return json.loads(cli(args, "import", str(source), *options, "--dry-run", "--json"))


def apply(args, source, token, *options):
    return json.loads(cli(args, "import", str(source), *options, "--expect", token, "--json"))


def cli_workflow(args, root, source):
    cli(args, "library", "create")
    outside = source.parent / "outside.svg"
    outside.write_bytes(b"outside source tree")
    (source / "assets" / "outside.svg").symlink_to(outside)
    (source / "escaped.md").symlink_to(source / "B" / "Цель.md")
    initial_source = snapshot(source)
    initial_library = snapshot(root)
    options = [
        "--note", "A/Обзор.md", "--note", "B/Цель.md",
        "--note", "B/Malformed.md", "--asset", "assets/Выбран.svg",
        "--asset", "assets/outside.svg",
    ]

    all_notes = preview(args, source)
    assert any("Title collision" in row["detail"] for row in all_notes["notes"])
    rename = preview(args, source, "--rename")
    assert any(row["destination"]["title"] == "Повтор (2)" for row in rename["notes"])
    dry = preview(args, source, *options)
    assert dry == preview(args, source, *options)
    assert snapshot(root) == initial_library
    assert snapshot(source) == initial_source
    details = "\n".join(dry["details"])
    for message in (
        "Ambiguous wiki link", "Missing or inaccessible asset", "Out-of-root",
        "Malformed or unsupported front matter", "duplicate or reserved ID",
        "custom-property", "LiteralHtml", "UnsupportedCallout", "symlink or special file",
    ):
        assert message in details, message
    assert "t1a2r3g4" in details and "assets/outside.svg" in details

    # A changed asset or note set invalidates the plan before any publication.
    chosen = source / "assets" / "Выбран.svg"
    bytes_before = chosen.read_bytes()
    chosen.write_bytes(bytes_before + b"\nchanged")
    assert_failure(args, source, dry["expected"], options, 4)
    chosen.write_bytes(bytes_before)
    assert_failure(args, source, dry["expected"], options[:-2], 4)
    assert snapshot(root) == initial_library
    assert snapshot(source) == initial_source

    result = apply(args, source, dry["expected"], *options)
    assert result["notes"] == 3 and result["installed_assets"] == 1
    assert len(list((root / "history").iterdir())) == 1
    rows = {r["source"]: r["destination"] for r in dry["notes"] if r["destination"]}
    assert set(rows) == {"A/Обзор.md", "B/Цель.md", "B/Malformed.md"}
    overview = rows["A/Обзор.md"]
    target = rows["B/Цель.md"]
    assert overview["folder"] == "/A" and target["folder"] == "/B"
    path = root / overview["path"]
    raw = path.read_text()
    archived = next(line for line in raw.splitlines() if line.startswith("imported_front_matter: "))
    archived = json.loads(archived.split(": ", 1)[1])
    assert (source / "A/Обзор.md").read_text().startswith(archived)
    assert "custom-property: {nested: [1, 2]}" in archived
    malformed = (root / rows["B/Malformed.md"]["path"]).read_text()
    assert "Не терять содержимое." in malformed
    assert "незакрытая строка" in malformed
    assert "tags: [\"учёба\", \"import\"]" in raw
    assert f"[[{target['id']}|подробнее]]" in raw
    assert f"[[{target['id']}#i000|к разделу]]" in raw
    assert "# Раздел {#i000}" in cli(args, "show", target["id"]).decode()
    assert "{#i000}" in (root / target["path"]).read_text()
    assert "`[[B/Цель]]`" in raw and "~~~md\n[[B/Цель]]\n~~~" in raw
    assert "[[Повтор]]" in raw and "[[Missing]]" in raw
    assert "[!CUSTOM]" in raw and "<div>Literal HTML</div>" in raw
    assert "../../outside.svg" in raw and "../assets/missing.svg" in raw
    assert "../assets/other.svg" in raw
    key = hashlib.sha256(bytes_before).hexdigest()
    assert set(snapshot(root / "files")) == {key}
    assert (root / "files" / key).read_bytes() == bytes_before
    assert f"![изображение](../files/{key})" in raw
    assert len(cli(args, "list").splitlines()) == 4
    cli(args, "index", "rebuild")
    found = json.loads(cli(args, "find", "has:managed-attachments", "--json"))
    assert [row["id"] for row in found] == [overview["id"]]

    again = preview(args, source, *options)
    assert sum("Duplicate source" in row["detail"] for row in again["notes"]) == 3
    assert all(row["destination"] is None for row in again["notes"])
    after = snapshot(root)
    assert apply(args, source, again["expected"], *options)["operation"] is None
    assert snapshot(root) == after
    assert snapshot(source) == initial_source and outside.read_bytes() == b"outside source tree"


def assert_failure(args, source, token, options, status):
    result = subprocess.run(
        [*args, "import", str(source), "--expect", token, *options],
        capture_output=True, timeout=5, env={**os.environ, **local_paths(args)},
    )
    assert result.returncode == status and not result.stdout, result
    assert b"preview changed" in result.stderr, result.stderr


def keyboard_workflow(args, root, source):
    cli(args, "library", "create")
    before = snapshot(root)
    initial_source = snapshot(source)

    def form(term):
        command(term, "Import Markdown")
        term.expect_screen("Source file or directory")
        term.paste(str(source))
        term.send(b"\t")
        term.paste('["A/Обзор.md","B/Цель.md"]')
        term.send(b"\t")
        term.paste("assets/Выбран.svg")
        term.send(ENTER)
        term.expect_screen("Markdown import preview")
        term.expect_screen("Review 2 note(s)")
        term.expect_screen("Обзор")

    with editor(args, home=True) as term:
        form(term)
        term.send(END)
        term.expect_screen("Apply reviewed import")
        term.send(ESCAPE)
        term.expect_screen("Home")
        assert snapshot(root) == before
        form(term)
        term.send(END)
        term.expect_screen("Apply reviewed import")
        term.send(ENTER)
        term.expect_screen("Imported 2 note(s), installed 1 new asset(s)")
        term.send(QUIT)
        term.finish()
    assert len(cli(args, "list").splitlines()) == 3
    assert snapshot(source) == initial_source


def single_file_workflow(args, root, source):
    cli(args, "library", "create")
    resident = cli(args, "note", "new", "Resident", "--text", "Keep identity").decode().strip()
    asset = source / "assets" / "other.svg"
    cli(args, "attachment", "import", resident, str(asset))
    file = source / "Отдельная.markdown"
    header = "\ufeff---\r\nid: s1i2n3g4\r\nfolder: /Inbox\r\nunknown: true\r\n---\r\n"
    body = f"[[{resident}:Unavailable]]\r\n![[assets/other.svg|подпись]]\r\n"
    original = (header + body).encode()
    file.write_bytes(original)
    options = ["--asset", "assets/other.svg"]
    plan = preview(args, file, *options)
    destination = plan["notes"][0]["destination"]
    assert destination["id"] == "s1i2n3g4" and destination["folder"] == "/Inbox"
    assert "reuse" in "\n".join(plan["details"])
    assert "to avoid a destination collision" in "\n".join(plan["details"])
    applied = apply(args, file, plan["expected"], *options)
    assert (applied["notes"], applied["installed_assets"]) == (1, 0)
    raw = (root / destination["path"]).read_bytes()
    archived = next(line for line in raw.splitlines() if line.startswith(b"imported_front_matter: "))
    assert json.loads(archived.split(b": ", 1)[1]) == header
    imported_body = cli(args, "show", "s1i2n3g4")
    assert f"[[{resident}:Unavailable]]".encode() not in imported_body
    assert b":Unavailable]]\r\n" in imported_body
    assert f"![подпись](../files/{hashlib.sha256(asset.read_bytes()).hexdigest()})\r\n".encode() in imported_body
    assert file.read_bytes() == original
    assert cli(args, "show", resident) == b"Keep identity"


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    for workflow in (cli_workflow, keyboard_workflow, single_file_workflow):
        with tempfile.TemporaryDirectory(prefix="mnemode-import-") as directory:
            workspace = Path(directory)
            source = workspace / "untouched-source"
            root = workspace / "library"
            shutil.copytree(FIXTURE, source)
            workflow([binary, "--library", str(root)], root, source)
    print("W8 import CLI and keyboard smoke passed")
