# Install and upgrade Mnemode on Linux

The local x86-64 GNU/Linux artifact is a `tar.gz` containing one executable and the relative `mn` symlink. Install it under your own account. The commands below keep builds in separate directories and select one through a `current` symlink. Keep collections and backups outside the installation prefix.

## Run the unpacked preview

Extract the archive and open a terminal in the directory containing `bin` and `docs`. Run `./bin/mnemode` to open Home. For the [offline tour](manual.html), run `export PATH="$PWD/bin:$PATH"` in that terminal first. Keep your library outside the extracted folder. You can move the executable by itself. Keep both names together if you use the `mn` symlink.

## Build a preview to share

From the repository root on x86-64 GNU/Linux, run `./build.sh` with the build tools below, grep and diffutils. Cargo can download missing locked dependencies. After staging the crates, use `CARGO_NET_OFFLINE=true ./build.sh` to stay offline.

Share the printed `.tar.gz` file from `target/dist/`. The adjacent `.sha256` file is optional for verification. The script builds the current working tree in release mode, reads the version from the executable, copies the guides and generates `docs/help.txt`. It verifies the extracted archive with a disposable library before replacing the same version’s preview. If a build fails, any previous archive is still an older build. Rebuild after source or documentation changes.

Recipients need the runtime libraries below. Rust, Cargo and project sources are only needed for development. Some guides link to repository fixtures, tests and design records that are outside the archive. The versioned upgrade examples below use separate historical builds.

## Requirements

Use an x86-64 Linux system with a UTF-8 locale. The executable needs the GNU loader, glibc and `libgcc_s.so.1`. On Debian these are provided by `libc6` and `libgcc-s1`. On Arch they are provided by `glibc` and `libgcc`. The basic install commands use Bash, GNU coreutils, tar and gzip. Use a UTF-8 terminal for Home. Capture, search and backups work headlessly after installation. SQLite with FTS5 is compiled into the executable.

For building, add Rust and Cargo 1.96.0, a native C compiler and linker, and libc headers. The following commands provision the build tools as an administrator on an online build machine. Stage the toolchain and crates before disconnecting. For toolchain selection see [Prepare the build environment](BUILD.md#prepare-the-build-environment).

```sh
# Debian
apt-get update
apt-get install build-essential ca-certificates bash coreutils diffutils tar gzip

# Arch
pacman -Syu --needed base-devel ca-certificates bash coreutils diffutils tar gzip
```

## Build the local artifacts

From the repository root, stage the locked crates online. Build on a native x86-64 GNU/Linux host using the same Rust, C toolchain, libc, locked sources and packaging tools for each repeat. Keep the source, Cargo cache and toolchain paths fixed for byte comparisons because compiler diagnostics can include those paths. A binary produced with a different system toolchain can require a newer glibc. Test it against the intended runtime.

```sh
cargo fetch --locked --target x86_64-unknown-linux-gnu
```

Use these commands for the two disposable test builds. Both report `0.1.0`. The artifact names carry distinct build IDs because the previous build uses the Task 34 source and the candidate includes Task 35.

```sh
set -euo pipefail
base="$PWD/target/task-36"
mkdir -p "$base/previous-source"
git archive 2ba0900 | tar -xf - -C "$base/previous-source"
export CARGO_BUILD_JOBS=2
export CARGO_TARGET_DIR="$base/build-one"
bash scripts/package-linux.sh "$base/previous-source" "$base/previous" 2ba0900
bash scripts/package-linux.sh . "$base/candidate" task36
export CARGO_TARGET_DIR="$base/build-two"
bash scripts/package-linux.sh . "$base/rebuilt" task36
bundle=mnemode-0.1.0-task36-linux-x86_64.tar.gz
cmp "$base/candidate/$bundle" "$base/rebuilt/$bundle"
cmp "$base/candidate/$bundle.sha256" "$base/rebuilt/$bundle.sha256"
```

The builder runs Cargo with `--frozen` in a target directory scoped to the build ID and normalizes archive order, ownership, permissions and timestamps. It puts a SHA-256 file beside each archive. Use the checksum from the trusted build output when copying the artifact offline. Keep the two files together. For a build from a different source tree, pass that path and give it a distinct build ID.

## Install for one user

Run the following examples in Bash. Set `artifacts` to the absolute path of the two staging directories' parent. Use a fresh installation prefix or the dedicated prefix created by this procedure. Run one installation or rollback at a time.

```sh
set -euo pipefail
artifacts=/absolute/path/to/target/task-36
prefix="$HOME/.local/opt/mnemode"
previous=mnemode-0.1.0-2ba0900-linux-x86_64
candidate=mnemode-0.1.0-task36-linux-x86_64
mkdir -p -- "$prefix"

stage_package() (
    archive=$1
    release=$(basename -- "$archive" .tar.gz)
    cd -- "$(dirname -- "$archive")"
    sha256sum --strict -c -- "${release}.tar.gz.sha256"
    incoming=$(mktemp -d -- "$prefix/.incoming.XXXXXXXX")
    tar -xzf "$archive" -C "$incoming"
    test -x "$incoming/$release/bin/mnemode"
    test "$(readlink -- "$incoming/$release/bin/mn")" = mnemode
    [[ ! -e $prefix/$release && ! -L $prefix/$release ]]
    mv -T -- "$incoming/$release" "$prefix/$release"
    rmdir -- "$incoming"
)

type -a mnemode mn || true
stage_package "$artifacts/previous/$previous.tar.gz"
ln -sT -- "$previous" "$prefix/current"
export PATH="$prefix/current/bin:$PATH"
hash -r
command -v mnemode
command -v mn
mnemode --version
mn --help
```

For a fresh install of the candidate, use the candidate archive and build ID in the staging and linking commands. Add the PATH export to your shell startup file if you want both names in new shells. If an existing tool uses `mn`, control lookup with PATH order or invoke `"$prefix/current/bin/mnemode"` directly.

## Back up and upgrade a format-v1 collection

Save work and close all writers before backing up. Use the same user and XDG environment as the original library. Set the three paths below to the existing collection and two new destinations with existing parents. Keep the archive outside the library and installation prefix. Follow the [recovery guide](RECOVERY.md#back-up-and-restore-a-library) for private data and external files.

```sh
library=/absolute/path/to/collection
backup=/absolute/path/to/backup-before-upgrade
restored=/absolute/path/to/test-restore
mnemode --library "$library" backup create "$backup"
mnemode backup verify "$backup"

select_build() {
    test -x "$prefix/$1/bin/mnemode" && test -L "$prefix/current" || return 1
    ln -sT -- "$1" "$prefix/next" || return 1
    mv -Tf -- "$prefix/next" "$prefix/current"
}

stage_package "$artifacts/candidate/$candidate.tar.gz"
select_build "$candidate"
readlink -- "$prefix/current"
mnemode --version
mnemode --library "$library" doctor
mnemode --library "$library" list
mnemode backup verify "$backup"
mnemode restore "$backup" "$restored"
mnemode --library "$restored" doctor
```

Compare note IDs, links and attachment digests with the backup and open an expected note. To repeat the restore with a clean profile, call the already-installed binary with isolated `HOME`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME` and `XDG_CACHE_HOME`. See the [package lifecycle test](../tests/package_smoke.sh) for an example. The assessed builds share library and backup format 1. A stale disposable projection can be rebuilt with `mnemode --library "$library" index rebuild`.

## Roll back

For the tested format-v1 pair, close writers again and create and verify a new backup of current work before switching to the retained build. Confirm its identity with `readlink` since both executables report the same Cargo version.

```sh
rollback_backup=/absolute/path/to/backup-before-rollback
mnemode --library "$library" backup create "$rollback_backup"
mnemode backup verify "$rollback_backup"
select_build "$previous"
readlink -- "$prefix/current"
mnemode --library "$library" doctor
mnemode --library "$library" list
```

If staging was interrupted, the original `current` still selects the active build. Check `readlink -- "$prefix/current"` before retrying. An interrupted symlink change can leave `$prefix/next`. After checking its target, remove that temporary symlink before retrying.

For a future incompatible format, preserve the upgraded collection and its later work. Use the earlier executable to restore the verified pre-upgrade backup into a new directory, then open that copy. Keep both collections until you have reviewed how to transfer any later edits. Do not edit the format number. See the [format and rollback example](../decisions/FORMAT.md#compatibility-and-interchange).

## Remove the installed builds

Close running instances, then use the exact installed build directory names. The commands remove the selector, the installed executables and alias links, and empty installation directories. Preview documentation moves to a directory named after the build under your home directory. Check that the destination is unused before starting. List only directories you installed. A directory with extra files stays in place. Keep the backup archives, the collection, the XDG config and state directories, and any external files. Remove the PATH line from your shell startup file if added.

```sh
test -L "$prefix/current"
rm -- "$prefix/current"
for release in "$previous" "$candidate"; do
    rm -- "$prefix/$release/bin/mnemode" "$prefix/$release/bin/mn"
    if [[ -d "$prefix/$release/docs" ]]; then
        mv -T -- "$prefix/$release/docs" "$HOME/$release-docs"
    fi
    rmdir -- "$prefix/$release/bin" "$prefix/$release"
done
rmdir -- "$prefix"
hash -r
type -a mnemode mn || true
```

## Verification

| Disposable runtime | Evidence on 24 December 2026 |
|---|---|
| Debian 13.8 (trixie), x86-64, glibc 2.41, `libgcc-s1` 14.2.0-19 | Both names resolved through the per-user prefix. Help, headless Cyrillic capture and FTS search, Home over an 80×24 pseudo-terminal, fresh-profile restore of the previous backup, format-v1 upgrade, rollback and removal passed. [Debian base image](https://docker.debian.net/) |
| Arch Linux base 20261220.0.641360, x86-64, glibc 2.44, `libgcc` 16.2.1+r23+gd564253eb6c8-1 | The same lifecycle passed in a separate clean profile and root filesystem. Both images already supplied the runtime libraries and shell tools, and neither had Cargo or a C compiler. [Arch base image](https://archlinux.org/download/#docker-image) |

Each run compared manifests across upgrade, fresh restore and rollback. This covered source bytes, retained revisions, Trash, an attachment, link counts and private Scratch. It rejected a write to an unsupported format and refused to restore over an existing directory. Collection and private profile file checksums matched through removal, and both installed names disappeared from PATH.

The verified support here is the x86-64 archive in two Linux base images on a shared host kernel. Native distribution packages, other architectures, a format-changing migration and graphical clipboard providers have no test evidence in this task. Source builds used the already staged Arch toolchain and crate cache. Fresh online installation of build tools was outside the verification. See the [handoff](../sessions/36.md) for image and artifact identifiers.

The candidate's highest referenced glibc symbol version was `GLIBC_2.39` in `readelf --version-info`. Two independent target directories produced byte-identical candidate archives and checksum files under the recorded build setup. The lifecycle logs are `target/task-36/debian.log` and `target/task-36/arch.log`.

### Repeat the isolated install tests

Use the official Linux amd64 base image filesystems listed in the [Task 36 handoff](../sessions/36.md), unpacked into `target/task-36/environments/debian` and `target/task-36/environments/arch`. Prepare images before going offline. The host command below uses util-linux `unshare` and Bubblewrap. Run it from the repository root as an ordinary user with user namespaces enabled. Only the two archives, the golden library and the test script enter the guest as read-only mounts. Each run gets a fresh writable temporary directory and a network namespace with no external interfaces.

```sh
set -euo pipefail
base="$PWD/target/task-36"
for distro in debian arch; do
    unshare --user --map-current-user --net bwrap \
      --ro-bind "$base/environments/$distro" / \
      --dev /dev --proc /proc --tmpfs /tmp --chdir /tmp \
      --ro-bind "$base/previous" /tmp/previous \
      --ro-bind "$base/candidate" /tmp/candidate \
      --ro-bind "$PWD/examples/format-v1/library" /tmp/golden \
      --ro-bind "$PWD/tests/package_smoke.sh" /tmp/package_smoke.sh \
      /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C.UTF-8 /bin/bash -ec '
        cat /etc/os-release
        id
        cat /proc/net/dev
        getconf GNU_LIBC_VERSION
        test "$(locale charmap)" = UTF-8
        test "$(id -u)" -ne 0
        if command -v cc || command -v cargo; then exit 1; fi
        bash /tmp/package_smoke.sh /tmp/previous/*.tar.gz /tmp/candidate/*.tar.gz /tmp/golden
      ' 2>&1 | tee "$base/$distro.log"
done
```
