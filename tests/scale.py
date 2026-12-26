"""W12 on Linux. Run a separate Python process per size, using a release binary."""
import hashlib
import json
import math
import os
from pathlib import Path
import random
import resource
import signal
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
import terminal_smoke as pty

SEED = 35059
SAMPLES = 100
WARMUP = 5
pty.TIMEOUT = 120


def note_id(i):
    return f"n{i:07}"


def title(i):
    return "Inbox" if i == 0 else f"Запись {i // 10:05}"


def generate(root, size):
    rng = random.Random(SEED)
    notes = root / "notes"
    notes.mkdir(parents=True)
    folders = [{"id": f"f{i:07}", "parent": None, "name": f"Group {i}"} for i in range(10)]
    folders[0]["name"] = "Inbox"
    folders.append({"id": "t0000000", "parent": None, "name": "Templates"})
    companion = dict(format=1, library_id=f"{size:032x}", inbox_folder="f0000000",
                     inbox_note=note_id(0), templates_folder="t0000000", folders=folders,
                     property_types={}, searches=[], bookmarks=[], retired_notes=[])
    (root / "library.json").write_bytes(json.dumps(companion).encode())
    lengths = []
    for i in range(size):
        line = rng.choice(["Тихий берег и зелёный лес.", "A river winds past the town.",
                           "Café e\u0301 中 — утро в городе."])
        # Five distinct non-self references, the first to a local heading.
        targets = [(i + offset) % size for offset in rng.sample(range(1, size), 5)]
        links = " ".join(f"[[{note_id(j)}{'#a001' if k == 0 else ''}]]"
                         for k, j in enumerate(targets))
        repeats = 3072 if i == 0 else rng.randint(1, 16)
        body = (f"# Field {i} {{#a001}}\n\nМетка probe{i} field report\n\n" +
                (line + "\n") * repeats + f"\n{links}\n")
        data = (f'---\nid: {note_id(i)}\ntitle: "{title(i)}"\nfolder: f{i % 10:07}\n'
                'created: "2026-01-01T00:00:00Z"\nmodified: "2026-01-01T00:00:00Z"\n'
                f'tags: ["batch{i % 20}", "чтение"]\n---\n{body}').encode()
        (notes / f"note--{note_id(i)}.md").write_bytes(data)
        lengths.append(len(data))
    print("notes", size, "bytes", sum(lengths), "min/median/max", min(lengths),
          sorted(lengths)[size // 2], max(lengths), flush=True)


def elapsed(start):
    return (time.perf_counter() - start) * 1000


def distribution(label, samples):
    values = sorted(samples)
    n = len(values)
    print(label, len(values), "min/p50/p95/max ms",
          *(round(values[i], 2) for i in (0, math.ceil(.5 * n) - 1, math.ceil(.95 * n) - 1, -1)),
          flush=True)


def measured(args, *command):
    start = time.perf_counter()
    output = pty.cli(args, *command, "--json")
    duration = elapsed(start)
    return json.loads(output), duration


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def cancel(args):
    cache = Path(pty.local_paths(args)["XDG_CACHE_HOME"])
    database, = cache.glob("mnemode/indexes/*/current/index.sqlite")
    before = digest(database)
    with subprocess.Popen([*args, "index", "rebuild"], env=pty.local_paths(args),
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
        for line in process.stderr:
            if b"Scanning index sources (100 files)" in line:
                start = time.perf_counter()
                process.send_signal(signal.SIGINT)
                break
        else:
            raise AssertionError("missing rebuild progress")
        out, err = process.communicate(timeout=pty.TIMEOUT)
        delay = elapsed(start)
        assert process.returncode == 130 and not out, (process.returncode, out, err)
    assert digest(database) == before
    assert measured(args, "index", "status")[0]["index"] == "current"
    print("cancel at 100 files, exit 130, cache intact, ms", round(delay, 2), flush=True)


def queries(size):
    for k, i in enumerate(random.Random(SEED).sample(range(10, size), WARMUP + SAMPLES)):
        switch = [note_id(i), title(i), f"зпс{i // 10:05}"][k % 3]
        find = [f"probe{i}", f'"метка probe{i}"', f"probe{i} tag:batch{i % 20}"][k % 3]
        yield k, i, switch, find


def picker_openings(args):
    """Measure openings separately, leaving the original W12 workload unchanged."""
    report, _ = measured(args, "index", "rebuild")
    assert report["complete"] and not report["issues"], report
    with pty.editor(args, home=True) as term:
        term.expect_screen("Ctrl+Q Quit")
        samples = []
        replay = []
        for _ in range(WARMUP + SAMPLES):
            # Time new PTY bytes just as for filtering. Reconstructing the
            # screen replays all earlier frames and grows with every sample.
            since = len(term.output)
            start = time.perf_counter()
            term.send(b"\x10")
            # The footer is drawn after the results. "No entries" itself
            # can be split by cursor escapes over the previous Home rows.
            term.expect(b"Esc Return", since)
            samples.append(elapsed(start))
            start = time.perf_counter()
            term.expect_screen("Quick switcher:")
            term.expect_screen("No entries")
            replay.append(elapsed(start))
            term.send(b"\x1b")
            term.expect_screen("Ctrl+Q Quit")
        term.send(pty.QUIT)
        term.finish()
    distribution("picker opening", samples[WARMUP:])
    print("screen verification first/last ms", round(replay[0], 2), round(replay[-1], 2))


def picker(args, size):
    samples = []
    with pty.editor(args, home=True) as term:
        term.expect_screen("Quit")
        start = time.perf_counter()
        term.send(b"\x10")
        term.expect_screen("Quick switcher:")
        term.expect_screen("No entries")
        print("open switcher ms", round(elapsed(start), 2), flush=True)
        for k, i, query, _ in queries(size):
            # Start each query with an empty result pane. Wait for the first
            # matching row's ID, not just the echo of the input in the header.
            since = len(term.output)
            first = i if k % 3 == 0 else i - i % 10
            start = time.perf_counter()
            term.paste(query)
            term.expect(f"[{note_id(first)}]".encode(), since)
            if k >= WARMUP:
                samples.append(elapsed(start))
            since = len(term.output)
            term.send(b"\x15")
            term.expect(b"No entries", since)
        term.send(b"\x1b")
        term.expect_screen("Ctrl+Q Quit")
        term.send(pty.QUIT)
        term.finish()
    distribution("open picker query", samples)


def run(args, size):
    start = time.perf_counter()
    with pty.editor(args, home=True) as term:
        term.expect_screen("Quit")
        term.expect_screen("Inbox")
        print("cold Home ms", round(elapsed(start), 2), flush=True)
        term.send(pty.QUIT)
        term.finish()
    hits, cold = measured(args, "find", "probe0")
    assert [hit["id"] for hit in hits] == [note_id(0)] and hits[0]["passages"]
    print("cold find ms", round(cold, 2), flush=True)
    report, rebuild = measured(args, "index", "rebuild")
    assert report["complete"] and report["active"] == size and not report["issues"], report
    print("rebuild ms", round(rebuild, 2), flush=True)
    cancel(args)
    health, _ = measured(args, "doctor")
    assert health["complete"] and health["active"] == size and not health["issues"], health
    if size == 100000:
        return  # exploratory only
    picker(args, size)
    times = {"switch": [], "find": []}
    for k, i, query, search in queries(size):
        rows, switch = measured(args, "switch", "list", query)
        assert any(row["id"] == note_id(i) for row in rows), (query, rows[:3])
        if k % 3 == 0:
            assert rows[0]["id"] == note_id(i)
        hits, find = measured(args, "find", search)
        assert [hit["id"] for hit in hits] == [note_id(i)] and hits[0]["passages"]
        if k < WARMUP:
            print("warmup switch/find ms", round(switch, 2), round(find, 2), flush=True)
        else:
            times["switch"].append(switch)
            times["find"].append(find)
    for label, samples in times.items():
        distribution(label, samples)
    # Check that a same-size external edit invalidates the warm projection.
    path = Path(args[-1]) / "notes" / f"note--{note_id(7)}.md"
    path.write_bytes(path.read_bytes().replace(b"probe7", b"other7"))
    assert not measured(args, "find", "probe7")[0]
    assert measured(args, "find", "other7")[0][0]["id"] == note_id(7)
    before = pty.cli(args, "show")
    keys = "абвгдежзиклмнопрстуф"
    with pty.editor(args) as term:
        term.expect_screen("Clean")
        latencies = []
        for key in keys:
            since = len(term.output)
            start = time.perf_counter()
            term.send(key.encode())
            term.expect(key.encode(), since)
            latencies.append(elapsed(start))
        distribution("Inbox key to PTY echo", latencies)
        term.send(pty.SAVE)
        term.expect_screen("Saved")
        term.send(pty.QUIT)
        term.finish()
    assert pty.cli(args, "show") == keys.encode() + before
    assert measured(args, "find", keys)[0][0]["id"] == note_id(0)


if __name__ == "__main__":
    size = int(sys.argv[2])
    assert size in (1000, 10000, 100000)
    with tempfile.TemporaryDirectory(prefix="mnemode-scale-") as directory:
        root = Path(directory) / "library"
        os.environ["HOME"] = directory
        generate(root, size)
        args = [str(Path(sys.argv[1]).resolve()), "--library", str(root)]
        if sys.argv[3:] == ["--open-picker"]:
            picker_openings(args)
        else:
            assert not sys.argv[3:]
            run(args, size)
        print("peak child RSS KiB", resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)
