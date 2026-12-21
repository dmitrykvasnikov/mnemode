"""W9. Check durable bytes and independently query a rebuilt, isolated copy."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


GOLDEN = Path(__file__).resolve().parents[1] / "examples/format-v1"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def hashes(root):
    return {str(p.relative_to(root)): sha(p.read_bytes()) for p in root.rglob("*")
            if p.is_file() and not any(s.startswith(".mn") for s in p.relative_to(root).parts)
            and not p.name.endswith(".lock") and p.name != "lock"}


def exercise(work, binary):
    source, archive, copy = (work / s for s in ("Библиотека", "Копия", "Новая"))
    env = {"HOME": str(work), "XDG_STATE_HOME": str(work / "state"),
           "XDG_CACHE_HOME": str(work / "cache"), "XDG_CONFIG_HOME": str(work / "config")}

    def run(*args, library=None, error=None):
        cmd = [binary, *(["--library", library] if library else []), *args]
        p = subprocess.run(cmd, cwd=work, env=env, capture_output=True, timeout=15)
        assert b"\x1b" not in p.stdout + p.stderr
        if error is not None:
            assert p.returncode in (1, 3, 4) and not p.stdout, (cmd, p)
            assert error.lower() in p.stderr.decode().lower(), (cmd, p.stderr)
        else:
            assert p.returncode == 0, (cmd, p.stderr)
            if args[:2] == ("backup", "create"):
                assert b"sensitive" in p.stderr and b"Scratch" in p.stderr
        return p.stdout

    def local(root):
        return Path(run("settings", "path", "--local", library=root).decode().strip()).parent

    def index(root):
        return work / "cache/mnemode/indexes" / local(root).name / "current/index.sqlite"

    def views(root):
        return [run(*args, library=root) for args in (
            ["list"], ["tree"], ["tasks", "list", "--state", "all", "--json"],
            ["link", "outgoing", "t2j7v4p6"], ["link", "backlinks", "a7f3k9m2"],
            ["search", "list"], ["search", "run", "Open reading", "--json"],
            ["history", "list"], ["trash", "list"], ["attachment", "trash"])]

    shutil.copytree(GOLDEN / "library", source)
    nested = source / "notes/Тексты"
    nested.mkdir()
    (source / "notes/monad--a7f3k9m2.md").rename(nested / "Монада.md")
    run("capture", "Проверка восстановления", library=source)
    run("folder", "create", "Пустая", library=source)
    run("related", "add", "i1n2b3x4", "a7f3k9m2", "--one-way", library=source)
    run("property", "set", "i1n2b3x4", "reading_log", '"a7f3k9m2"', library=source)
    asset = work / "Пример.bin"
    asset.write_bytes(b"\x00\xffrevision asset")
    run("attachment", "import", "i1n2b3x4", asset, library=source)
    run("attachment", "detach", "i1n2b3x4", "1", library=source)
    asset.write_bytes(b"external contents must stay outside")
    run("attachment", "link", "i1n2b3x4", asset, library=source)
    run("attachment", "detach", "i1n2b3x4", "1", library=source)
    state = local(source)
    shutil.copytree(GOLDEN / "private", state, dirs_exist_ok=True)
    state.chmod(0o700)
    (state / "terminal-tabs").write_text("yes\n")
    (state / "related-add").write_text("no\n")
    (state / "related-remove").write_text("yes\n")
    (state / "scratch-conversion.json").write_text(json.dumps(dict(
        format=1, id="c1o2n3v4", title="Черновик", digest=sha((state / "scratch.md").read_bytes()))))
    (state / "credentials").write_bytes(b"unrelated secret")
    (state / "attachment-opens").mkdir()
    (state / "attachment-opens/view").write_bytes(b"private viewer")
    base = (source / "notes/inbox--i1n2b3x4.md").read_bytes()
    session = "a" * 32
    draft = state / "drafts" / session / "i1n2b3x4"
    draft.mkdir(parents=True)
    proposed = base + " черновик".encode()
    (draft / "base.md").write_bytes(base)
    (draft / "proposed.md").write_bytes(proposed)
    companion = json.loads((source / "library.json").read_bytes())
    (draft / "draft.json").write_text(json.dumps(dict(
        format=1, library_id=companion["library_id"], session=session, note_id="i1n2b3x4",
        base=sha(base), proposed=sha(proposed))))
    edit = state / "external-edits" / session
    edit.mkdir(parents=True)
    (edit / "base.md").write_bytes(base)
    (edit / "Note body.md").write_text("Недописанное")
    before = views(source)
    assert "Записать выводы" in before[2].decode() and b"b2d8" in before[3]
    assert b"t2j7v4p6" in before[6] and index(source).exists()
    durable = hashes(source)
    private = hashes(state)
    del private["credentials"], private["attachment-opens/view"]
    report = json.loads(run("backup", "create", archive, "--json", library=source))
    assert json.loads(run("backup", "verify", archive, "--json")) == report
    manifest = json.loads((archive / "manifest.json").read_bytes())
    assert manifest == report and report["library_id"] == companion["library_id"]
    assert report["backup_format"] == report["library_format"] == 1
    assert {"/example-only/reading.pdf", str(asset)} <= set(report["external_dependencies"])
    assert report["counts"]["tasks"] == 2 and report["counts"]["templates"] == 1
    assert report["counts"]["trash"] == 1 and report["counts"]["active"] == 3
    assert report["counts"]["revisions"] >= 5
    assert set(report["private_state"]) == {"private/" + name for name in private}
    files = {"library/" + k: v for k, v in durable.items()}
    files.update({"private/" + k: v for k, v in private.items()})
    assert {row["path"]: row["sha256"] for row in report["files"]} == files
    assert set(files) | {"manifest.json", "manifest.sha256"} == {
        str(p.relative_to(archive)) for p in archive.rglob("*") if p.is_file()}
    for row in report["files"]:
        data = (archive / row["path"]).read_bytes()
        assert len(data) == row["bytes"] and sha(data) == row["sha256"]
    assert not archive.stat().st_mode & 0o077
    assert json.loads(run("restore", archive, copy, "--json")) == report
    assert state != local(copy) and hashes(local(copy)) == private
    assert hashes(copy) == durable and index(copy).is_file()
    index(copy).unlink()
    assert index(source).is_file()
    run("index", "rebuild", library=copy)
    assert views(copy) == before and hashes(copy) == durable
    (local(copy) / "scratch.md").write_text("Другое")
    assert hashes(state)["scratch.md"] == private["scratch.md"]
    run("restore", archive, copy, error="already exists")
    run("backup", "create", archive, library=source, error="already exists")
    run("backup", "create", source / "nested", library=source, error="outside")
    run("restore", archive, archive / "nested", error="outside")
    run("restore", archive, source / "notes/nested", error="outside")
    scoped_entries = set(state.iterdir())
    run("restore", archive, state / "inside", error="outside")
    run("backup", "create", state / "backup", library=source, error="outside")
    assert set(state.iterdir()) == scoped_entries
    link = work / "indirect"
    link.symlink_to(work)
    run("restore", archive, link / "nested", error="open directory")
    assert not (work / "nested").exists()
    assert hashes(copy) == hashes(source) == durable
    renamed = work / "held-copy"
    copy.rename(renamed)
    run("restore", archive, copy, error="private state already exists")
    assert not copy.exists() and hashes(renamed) == durable
    renamed.rename(copy)

    def damaged(change, message):
        bad = work / "bad"
        shutil.copytree(archive, bad)
        change(bad)
        snapshot = hashes(work / "state")
        run("backup", "verify", bad, error=message)
        run("restore", bad, work / "rejected", error=message)
        assert not (work / "rejected").exists() and hashes(work / "state") == snapshot
        shutil.rmtree(bad)

    def revise(fn):
        def rewrite(bad):
            doc = json.loads((bad / "manifest.json").read_bytes())
            fn(bad, doc)
            data = json.dumps(doc).encode()
            (bad / "manifest.json").write_bytes(data)
            (bad / "manifest.sha256").write_text(sha(data) + "\n")
        return rewrite

    def flip(path):
        data = path.read_bytes()
        path.write_bytes(data[:-1] + bytes([data[-1] ^ 1]))

    damaged(lambda d: flip(d / "library/notes/Тексты/Монада.md"), "SHA-256")
    damaged(lambda d: (d / "manifest.sha256").unlink(), "manifest.sha256")
    damaged(lambda d: (d / "manifest.json").write_bytes(b"{}"), "manifest")
    damaged(lambda d: (d / "library/library.json").unlink(), "library.json")
    damaged(lambda d: (d / "private/scratch.md").write_bytes(b"corrupt"), "scratch.md")
    damaged(lambda d: next((d / "library/files").iterdir()).write_bytes(b"bad"), "files")
    damaged(lambda d: next((d / "library/history").glob("*/objects/*")).unlink(), "history")
    damaged(lambda d: (d / "private/credentials").write_text("extra"), "credentials")
    damaged(lambda d: (d / "library/notes/x.md").symlink_to(asset), "x.md")
    damaged(lambda d: (d / "library/notes/x.md").hardlink_to(asset), "x.md")
    for field in ("backup_format", "library_format"):
        damaged(revise(lambda _, doc: doc.update({field: 79})), "unsupported")
    for path in ("../escape", "/absolute", "library/notes/../outside.md", "library//library.json",
                 "library/notes/a\\b.md", "private/../../settings.json", "private/credentials"):
        damaged(revise(lambda _, doc: doc["files"][0].update(path=path)), "path")
    damaged(revise(lambda _, doc: doc["files"].append(doc["files"][0])), "duplicate")
    damaged(revise(lambda _, doc: doc["files"].pop()), "manifest")
    damaged(revise(lambda _, doc: doc.update({"\x1b[34m": "extra"})), "manifest")

    def corrupt_object(bad, doc):
        row = next(r for r in doc["files"] if r["path"].startswith("library/files/"))
        flip(bad / row["path"])
        row["sha256"] = sha((bad / row["path"]).read_bytes())
    damaged(revise(corrupt_object), "damaged")

    def foreign_settings(bad, doc):
        row = next(r for r in doc["files"] if r["path"] == "private/settings.json")
        data = json.dumps({"format": 99, "library_id": doc["library_id"]}).encode()
        row.update(sha256=sha(data), bytes=len(data))
        (bad / row["path"]).write_bytes(data)
    damaged(revise(foreign_settings), "settings.json")

    def editor_command(bad, doc):
        row = next(r for r in doc["files"] if r["path"] == "private/settings.json")
        data = json.dumps({"format": 1, "library_id": doc["library_id"],
                           "editor": {"program": "invalid"}}).encode()
        row.update(sha256=sha(data), bytes=len(data))
        (bad / row["path"]).write_bytes(data)
    damaged(revise(editor_command), "trusted user")

    # The archive must work without the original library, private key or cache.
    isolated = work / "separate"
    isolated.mkdir()
    original_env = env
    env = {"HOME": str(isolated)}
    source.rename(work / "offline-source")
    run("restore", archive, isolated / "copy")
    assert hashes(isolated / "copy") == durable
    assert hashes(local(isolated / "copy")) == private
    assert views(isolated / "copy") == before
    empty = isolated / "empty"
    run("library", "create", library=empty)
    plain = run("backup", "create", isolated / "small", library=empty)
    assert b"2 files" in plain and b"Private" not in plain
    assert b"Verified" in run("backup", "verify", isolated / "small")
    run("restore", isolated / "small", isolated / "small-copy")
    assert hashes(empty) == hashes(isolated / "small-copy")
    (work / "offline-source").rename(source)
    env = original_env
    assert asset.read_bytes() == b"external contents must stay outside"
    # A backup cannot silently omit a broken revision or turn an incomplete
    # private checkpoint into a seemingly successful restore.
    broken = source / "history" / ("b" * 32)
    broken.mkdir()
    run("backup", "create", work / "incomplete", library=source, error="history")
    broken.rmdir()
    (draft / "proposed.md").unlink()
    run("backup", "create", work / "incomplete", library=source, error="proposed.md")
    (draft / "proposed.md").write_bytes(proposed)
    next((source / "trash/files").iterdir()).unlink()
    run("backup", "create", work / "missing", library=source, error="missing")
    assert not (work / "missing").exists()
    print("W9 passed", report["counts"], len(files), "durable files")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(Path(tmp), Path(sys.argv[1]).resolve())
