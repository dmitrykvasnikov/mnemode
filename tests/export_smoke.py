"""W8 portable reads, native transfer collisions and the terminal preview."""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import unquote

sys.dont_write_bytecode = True
from import_smoke import FIXTURE, apply, preview, snapshot
from terminal_smoke import QUIT, cli, editor, local_paths
from workspace_smoke import END, ENTER, ESCAPE, command


def run_export(args, path, *options, token=None):
    confirmation = ("--expect", token) if token else ("--dry-run",)
    result = json.loads(cli(args, "export", str(path), *options, *confirmation, "--json"))
    return result, result["manifest"]


def rejected(args, *command, message):
    result = subprocess.run(
        [*args, *command], capture_output=True, timeout=5,
        env={**os.environ, **local_paths(args)},
    )
    assert result.returncode != 0 and not result.stdout, result
    assert message in result.stderr.decode(), result.stderr


def source_library(args, work):
    cli(args, "library", "create")
    source = work / "fixtures"
    shutil.copytree(FIXTURE, source)
    options = [
        "--note", "A/Обзор.md", "--note", "B/Цель.md",
        "--asset", "assets/Выбран.svg",
    ]
    plan = preview(args, source, *options)
    apply(args, source, plan["expected"], *options)
    rows = {r["source"]: r["destination"]["id"] for r in plan["notes"] if r["destination"]}
    overview, target = rows["A/Обзор.md"], rows["B/Цель.md"]
    cli(args, "folder", "create", "Исследования")
    a = "/Исследования/A"
    for folder, id in (("A", overview), ("B", target)):
        cli(args, "folder", "create", folder, "--parent", "/Исследования")
        cli(args, "note", "move", id, f"/Исследования/{folder}")
    cli(args, "folder", "create", "Пустая", "--parent", a)
    cli(args, "folder", "create", "Обзор.md", "--parent", a)
    for title in ("План:1", "План?1", "CON"):
        cli(args, "note", "new", title, "--folder", a, "--text", "Проверка.")
    outside = cli(args, "note", "new", "Вне выбора", "--text", "Снаружи").decode().strip()
    trashed = cli(args, "note", "new", "Корзина", "--text", "Удалено").decode().strip()
    move = json.loads(cli(args, "trash", "preview", "move", trashed))
    cli(args, "trash", "move", trashed, "--expect", move["expected"])
    cli(args, "folder", "overview", a, overview)
    cli(args, "property", "define", "предшественники", "list<note>")
    cli(args, "property", "set", overview, "предшественники", json.dumps([target, outside, target]))
    cli(args, "related", "add", overview, target, "--one-way")
    cli(args, "related", "add", overview, outside, "--one-way")
    cli(args, "bookmark", "add", target)
    external = work / "Внешний файл.txt"
    external.write_text("external bytes")
    cli(args, "attachment", "link", overview, str(external))
    cli(args, "reference", "set", overview, '[{"url":"https://example.test/guide","title":"Справочник"}]')
    template = cli(args, "note", "new", "Шаблон", "--folder", "/Templates", "--text", "{{title}}").decode().strip()
    cli(args, "template", "default", a, template)
    cli(args, "template", "destination", template, a)
    cli(args, "library", "capture-target", overview)
    body = cli(args, "show", overview).decode() + (
        f"\n[[{outside}|Чужая цель]] [[{trashed}|Корзина]] [[z0z0z0z0|Утеряно]]\n"
        f"[[{target}#z999|Без раздела]] [[{target}:старое имя]]\n"
        f"[[{target}|скобка \\] и знак *]]\n"
    )
    file = next(Path(args[-1]).glob(f"notes/*--{overview}.md"))
    old = file.read_text()
    end = old.index("\n---\n", 4)
    file.write_text(old[:end] + '\nx-owner: {comment: "сохранить"}' + "\n---\n" + body)
    second = work / "Второй.dat"
    second.write_bytes(b"second managed asset")
    cli(args, "attachment", "import", overview, str(second))
    return overview, target, outside, trashed, template


def portable_workflow(args, work, ids):
    overview, target, outside, trashed, template = ids
    output = work / "Читаемая копия"
    options = ("--portable", "--folder", "/Исследования")
    source_before = snapshot(Path(args[-1]))
    dry, manifest = run_export(args, output, *options)
    assert dry == run_export(args, output, *options)[0]
    assert not output.exists()
    rejected(args, "export", str(output), *options, "--no-assets", "--expect", dry["expected"], message="preview changed")
    assert not output.exists()
    blocked = work / "Existing"
    blocked.mkdir()
    (blocked / "unrelated.md").write_text("never overwrite")
    rejected(args, "export", str(blocked), "--dry-run", message="already exists")
    assert (blocked / "unrelated.md").read_text() == "never overwrite"
    blocked_link = work / "link"
    blocked_link.symlink_to(blocked)
    rejected(args, "export", str(blocked_link / "out"), "--dry-run", message="open directory")
    rejected(args, "export", str(Path(args[-1]) / "out"), "--dry-run", message="outside")

    full, full_manifest = run_export(args, work / "Full")
    full_ids = {row["id"] for row in full_manifest["notes"]}
    assert {overview, target, outside, template}.issubset(full_ids) and trashed not in full_ids
    assert len(full["manifest"]["assets"]) == 2
    full_copy = work / "Full"
    run_export(args, full_copy, token=full["expected"])
    assert not any(b"private-scratch-" in file.read_bytes() for file in full_copy.rglob("*") if file.is_file())

    run_export(args, output, *options, token=dry["expected"])
    assert manifest == json.loads((output / "mnemode-export.json").read_text())
    payload = {row["id"]: row for row in manifest["notes"]}
    assert set(payload).isdisjoint({outside, trashed, template}) and len(payload) == 5
    assert all(row["path"].startswith("notes/Исследования/") for row in payload.values())
    assert len({row["path"].casefold() for row in payload.values()}) == len(payload)
    assert any("План_1--" in row["path"] for row in payload.values())
    assert any(row["path"].endswith("/_CON.md") for row in payload.values())
    assert any(p.is_dir() for p in output.rglob("Пустая"))
    for row in [*manifest["notes"], *manifest["assets"]]:
        assert hashlib.sha256((output / row["path"]).read_bytes()).hexdigest() == row["sha256"]
    source_copy = output / payload[overview]["path"]
    target_copy = output / payload[target]["path"]
    body = source_copy.read_text()
    assert "подробнее" in body and "к разделу" in body and "старое имя" not in body
    assert "скобка \\] и знак \\*" in body
    assert "`[[B/Цель]]`" in body and "~~~md\n[[B/Цель]]\n~~~" in body
    assert "![изображение](" in body
    link = re.search(r"\[к разделу\]\(([^)]+)\)", body)[1]
    path, fragment = link.split("#")
    assert (source_copy.parent / unquote(path)).resolve() == target_copy
    assert f'<a id="{fragment}"></a>' in target_copy.read_text()
    image = re.search(r"!\[изображение\]\(([^)]+)\)", body)[1]
    assert (source_copy.parent / unquote(image)).read_bytes() == (FIXTURE / "assets" / "Выбран.svg").read_bytes()
    assert not any(path.name in {"history", "trash", "scratch.md", ".mnemode"} for path in output.rglob("*"))
    report = "\n".join(manifest["details"])
    for message in ("outside the export", "in Trash", "missing target", "missing or duplicate section", "External attachment", "LiteralHtml", "Unavailable or excluded local"):
        assert message in report, (message, report)
    assert snapshot(Path(args[-1])) == source_before
    return source_copy


def native_transfer(args, work, source_root, ids):
    overview, target, outside, _, template = ids
    options = ("--note", overview, "--note", target, "--note", template)
    bundle = work / "Transfer"
    original = (bundle, *options)
    dry, manifest = run_export(args, *original)
    run_export(args, *original, token=dry["expected"])
    src = {row["id"]: row for row in manifest["notes"]}
    for row in src.values():
        assert (bundle / row["path"]).read_bytes() == (source_root / row["source_path"]).read_bytes()

    destination = work / "destination"
    dest = [*args[:-1], str(destination)]
    cli(dest, "library", "create")
    cli(dest, "folder", "create", "Исследования")
    cli(dest, "folder", "create", "A", "--parent", "/Исследования")
    same_title = cli(dest, "note", "new", "Обзор", "--folder", "/Исследования/A", "--text", "Посторонняя заметка").decode().strip()

    def resident(id):
        original = cli(dest, "note", "new", f"Resident {id}", "--text", "Keep identity").decode().strip()
        file = next(destination.glob(f"notes/*--{original}.md"))
        file.write_text(file.read_text().replace(original, id))
        return file

    occupied, unrelated = resident(target), resident(outside)
    baseline = snapshot(destination)
    originals = snapshot(source_root)
    assert any("Title collision" in row["detail"] for row in preview(dest, bundle)["notes"])
    key = hashlib.sha256((FIXTURE / "assets" / "Выбран.svg").read_bytes()).hexdigest()
    asset = next(row["path"] for row in manifest["assets"] if row["sha256"] == key)
    import_options = ("--rename", "--asset", asset)
    plan = preview(dest, bundle, *import_options)
    assert plan == preview(dest, bundle, *import_options)
    assert snapshot(destination) == baseline
    filename = bundle / src[target]["path"]
    old = filename.read_bytes()
    filename.write_bytes(old + b"\nchanged")
    rejected(dest, "import", str(bundle), *import_options, "--expect", plan["expected"], message="manifest digest")
    filename.write_bytes(old)
    manifest_file = bundle / "mnemode-export.json"
    manifest_bytes = manifest_file.read_bytes()
    tampered = json.loads(manifest_bytes)
    tampered["notes"][0]["path"] = "notes/../../outside.md"
    manifest_file.write_text(json.dumps(tampered))
    rejected(dest, "import", str(bundle), "--dry-run", message="invalid or duplicate payload path")
    manifest_file.write_bytes(manifest_bytes)
    assert snapshot(destination) == baseline
    rejected(dest, "import", str(bundle), "--rename", "--expect", plan["expected"], message="preview changed")

    result = apply(dest, bundle, plan["expected"], *import_options)
    assert result["notes"] == 3 and result["installed_assets"] == 1
    mapped = {row["source"]: row["destination"] for row in plan["notes"]}
    target_dest = mapped[src[target]["path"]]
    overview_dest = mapped[src[overview]["path"]]
    target_id = target_dest["id"]
    template_id = mapped[src[template]["path"]]["id"]
    assert target_id != target and overview_dest["title"] == "Обзор (2)"
    raw = (destination / overview_dest["path"]).read_text()
    target_anchor = re.search(r"\{#(\w+)\}", (destination / target_dest["path"]).read_text())[1]
    assert f"[[{target_id}|подробнее]]" in raw and f"[[{target_id}#{target_anchor}|к разделу]]" in raw
    assert f"[[{target_id}:старое имя]]" in raw
    missing = re.search(r"\[\[(\w+)\|Чужая цель\]\]", raw)[1]
    assert missing != outside
    assert json.loads(cli(dest, "related", "list", overview_dest["id"])) == [target_id, missing]
    assert f'предшественники: ["{target_id}", "{missing}", "{target_id}"]' in raw
    assert 'x-owner: {comment: "сохранить"}' in raw and "imported_front_matter:" in raw
    assert f"![изображение](../files/{key})" in raw
    assert len(list((destination / "files").iterdir())) == 1
    report = "\n".join(plan["details"])
    assert f"{outside} remains dangling as {missing}" in report and "omitted from transfer" in report
    check_unchanged(baseline, destination, occupied)
    check_unchanged(baseline, destination, unrelated)
    assert cli(dest, "show", same_title).decode() == "Посторонняя заметка"
    companion = json.loads((destination / "library.json").read_text())
    assert companion["bookmarks"] == [target_id]
    assert "capture_note" not in companion
    a = next(row for row in companion["folders"] if row["name"] == "A")
    assert companion["template_destinations"][template_id] == a["id"]
    assert a["overview"] == overview_dest["id"] and a["default_template"] == template_id
    cli(dest, "index", "rebuild")
    after = snapshot(destination)
    again = preview(dest, bundle, *import_options)
    assert all("Duplicate transfer" in row["detail"] for row in again["notes"])
    assert apply(dest, bundle, again["expected"], *import_options)["operation"] is None
    assert snapshot(destination) == after and snapshot(source_root) == originals


def empty_subtree(args, work):
    bundle = work / "Empty subtree"
    options = ("--folder", "/Исследования/A/Пустая")
    dry, manifest = run_export(args, bundle, *options)
    assert not manifest["notes"]
    run_export(args, bundle, *options, token=dry["expected"])
    dest = [*args[:-1], str(work / "empty-destination")]
    cli(dest, "library", "create")
    plan = preview(dest, bundle)
    assert "/Исследования/A/Пустая" in plan["folders"]
    assert apply(dest, bundle, plan["expected"])["operation"]
    assert "/Исследования/A/Пустая" in cli(dest, "tree").decode()
    unchanged = preview(dest, bundle)
    assert apply(dest, bundle, unchanged["expected"])["operation"] is None


def check_unchanged(before, root, file):
    data = file.read_bytes()
    assert hashlib.sha256(data).hexdigest() == before[str(file.relative_to(root))]


def terminal_preview(args, work):
    output = work / "Export from terminal"
    with editor(args) as term:
        for cancel in (True, False):
            command(term, "Export Markdown")
            term.expect_screen("New export directory")
            term.paste(str(output))
            term.send(ENTER)
            term.expect_screen("Markdown export preview")
            term.send(END)
            term.expect_screen("Write reviewed export")
            term.send(ESCAPE if cancel else ENTER)
            if cancel:
                term.expect_screen("Styled edit  |  Clean")
                assert not output.exists()
            else:
                term.expect_screen("Exported 1 note(s)")
        term.send(QUIT)
        term.finish()
    manifest = json.loads((output / "mnemode-export.json").read_text())
    assert len(manifest["notes"]) == 1 and manifest["notes"][0]["title"] == "Inbox"


def main(binary):
    with tempfile.TemporaryDirectory(prefix="mnemode-export-") as directory:
        work = Path(directory)
        root = work / "source-library"
        args = [str(Path(binary).resolve()), "--library", str(root)]
        ids = source_library(args, work)
        with editor(args, home=True) as term:
            term.expect_screen("Home")
            command(term, "Open Scratch")
            term.expect_screen("Scratch clean")
            term.paste("private-scratch-личный")
            term.expect_screen("Scratch saved")
            term.send(QUIT)
            term.finish()
        portable_workflow(args, work, ids)
        native_transfer(args, work, root, ids)
        empty_subtree(args, work)
        terminal_preview(args, work)
    print("W8 portable export, native transfer and terminal preview passed")


if __name__ == "__main__":
    main(sys.argv[1])
