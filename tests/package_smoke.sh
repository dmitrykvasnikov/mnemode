#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 ]]; then
    printf 'Usage: bash package_smoke.sh PREVIOUS_ARCHIVE CANDIDATE_ARCHIVE GOLDEN_LIBRARY\n' >&2
    exit 2
fi

previous_archive=$(realpath -- "$1")
candidate_archive=$(realpath -- "$2")
golden=$(realpath -- "$3")
previous=$(basename -- "$previous_archive" .tar.gz)
candidate=$(basename -- "$candidate_archive" .tar.gz)

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd -- "$work"
export LC_ALL=C.UTF-8
export HOME="$work/profile"
export XDG_CONFIG_HOME="$HOME/config" XDG_STATE_HOME="$HOME/state" XDG_CACHE_HOME="$HOME/cache"
prefix=$HOME/.local/opt/mnemode
export PATH="$prefix/current/bin:/usr/bin:/bin"
unset DISPLAY WAYLAND_DISPLAY
mkdir -p -- "$prefix"

stage() {
    local prefix=$1 archive=$2 release=$3 incoming
    (cd -- "$(dirname -- "$archive")" && sha256sum --strict -c -- "$(basename -- "$archive").sha256")
    incoming=$(mktemp -d -- "$prefix/.incoming.XXXXXXXX")
    tar -xzf "$archive" -C "$incoming"
    test -x "$incoming/$release/bin/mnemode"
    test "$(readlink -- "$incoming/$release/bin/mn")" = mnemode
    [[ ! -e $prefix/$release && ! -L $prefix/$release ]]
    mv -T -- "$incoming/$release" "$prefix/$release"
    rmdir -- "$incoming"
}

activate() {
    local prefix=$1 release=$2
    test -x "$prefix/$release/bin/mnemode"
    if [[ -e $prefix/current || -L $prefix/current ]]; then
        test -L "$prefix/current"
        ln -sT -- "$release" "$prefix/next"
        mv -Tf -- "$prefix/next" "$prefix/current"
    else
        ln -sT -- "$release" "$prefix/current"
    fi
    test "$(realpath -- "$(command -v mnemode)")" = "$prefix/$release/bin/mnemode"
    test "$(realpath -- "$(command -v mn)")" = "$prefix/$release/bin/mnemode"
}

same_bytes() {
    local expected actual
    expected=$(sha256sum -- "$1")
    actual=$(sha256sum -- "$2")
    if [[ ${expected%% *} != "${actual%% *}" ]]; then
        printf 'Byte check failed for %s and %s.\n' "$1" "$2" >&2
        return 1
    fi
}

stage "$prefix" "$previous_archive" "$previous"
activate "$prefix" "$previous"
mnemode --help > full-help
mn --help > short-help
mn backup verify --help > verify-help
mnemode --version
mn --version
for help in full-help short-help verify-help; do
    grep '^Usage:' "$help"
done
[[ ! -e $XDG_STATE_HOME && ! -e $XDG_CONFIG_HOME && ! -e $XDG_CACHE_HOME ]]
ldd "$(command -v mnemode)"

library=Коллекция
cp -a -- "$golden" "$library"
capture='Проверка кириллицы до обновления'
printf '%s\n' "$capture" | mn --library "$library" capture
mnemode --library "$library" show > before.md
grep -Fx -- "$capture" before.md
state_file=$(mnemode --library "$library" settings path --local)
printf '%s\n' 'Личный черновик' > "$(dirname -- "$state_file")/scratch.md"
settings=$(mnemode settings path)
printf '%s\n' '{"format":1,"profile":"emacs"}' > "$settings"
mnemode --library "$library" backup create previous-backup --json > previous.json
mnemode backup verify previous-backup --json > verified.json
same_bytes previous.json verified.json

stage "$prefix" "$candidate_archive" "$candidate"
activate "$prefix" "$candidate"
previous_digest=$(sha256sum < "$prefix/$previous/bin/mnemode")
candidate_digest=$(sha256sum < "$prefix/$candidate/bin/mnemode")
if [[ $previous_digest == "$candidate_digest" ]]; then
    printf 'The upgrade must exercise two different binaries.\n' >&2
    exit 1
fi
mn --library "$library" show | same_bytes before.md -
mn --library "$library" backup create after-upgrade --json | same_bytes previous.json -
mn --library "$library" find 'кириллицы' > matches
grep -F 'кириллицы' matches
{ sleep 1; printf '\021'; } |
    TERM=xterm-256color timeout 10s script -qefc \
        'stty rows 24 cols 80; exec mn --library Коллекция' terminal.log >/dev/null
grep -aqF 'Home' terminal.log
(
    export HOME="$work/fresh-profile"
    export XDG_CONFIG_HOME="$HOME/config" XDG_STATE_HOME="$HOME/state" XDG_CACHE_HOME="$HOME/cache"
    mkdir -- "$HOME"
    test -z "$(ls -A -- "$HOME")"
    fresh_prefix=$HOME/.local/opt/mnemode
    export PATH="$fresh_prefix/current/bin:/usr/bin:/bin"
    mkdir -p -- "$fresh_prefix"
    stage "$fresh_prefix" "$candidate_archive" "$candidate"
    activate "$fresh_prefix" "$candidate"
    mn --help | grep '^Usage:'
    mn backup verify previous-backup --json | same_bytes previous.json -
    mn restore previous-backup Восстановлено --json | same_bytes previous.json -
    mn --library Восстановлено show | same_bytes before.md -
    mn --library Восстановлено doctor
    mn --library Восстановлено backup create restored-backup --json | same_bytes previous.json -
    # Verify a refused restore leaves the previous restored bytes intact.
    if mn restore previous-backup Восстановлено > rejected.out 2> rejected.err; then
        printf 'Restore unexpectedly accepted an existing destination.\n' >&2
        exit 1
    fi
    [[ ! -s rejected.out && -s rejected.err ]]
    mn --library Восстановлено show | same_bytes before.md -
)

cp -a -- "$library" unsupported-library
sed -i 's/"format": 1,/"format": 99,/' unsupported-library/library.json
grep -F '"format": 99,' unsupported-library/library.json
sha256sum unsupported-library/library.json > unsupported.sha256
if mn --library unsupported-library capture 'Запись запрещена' > rejected.out 2> rejected.err; then
    printf 'A write unexpectedly accepted an unsupported format.\n' >&2
    exit 1
fi
[[ ! -s rejected.out && -s rejected.err ]]
grep -F 'library format 99 is unsupported' rejected.err
sha256sum -c unsupported.sha256

printf '%s\n' 'Сохранено после обновления' | mn --library "$library" capture
mn --library "$library" show > after.md
mn --library "$library" backup create before-rollback --json > after.json
activate "$prefix" "$previous"
mnemode --library "$library" show | same_bytes after.md -
mnemode --library "$library" backup create after-rollback --json | same_bytes after.json -

snapshot() {
    find "$library" "$work/profile/config" "$work/profile/state" -type f -print0 |
        LC_ALL=C sort -z | xargs -0 sha256sum
}
snapshot > before-uninstall.sha256
rm -- "$prefix/current"
for release in "$previous" "$candidate"; do
    rm -- "$prefix/$release/bin/mnemode" "$prefix/$release/bin/mn"
    if [[ -d "$prefix/$release/docs" ]]; then
        mv -T -- "$prefix/$release/docs" "$work/profile/$release-docs"
    fi
    rmdir -- "$prefix/$release/bin" "$prefix/$release"
done
rmdir -- "$prefix"
hash -r
if command -v mnemode || command -v mn; then
    printf 'A packaged command is still on PATH.\n' >&2
    exit 1
fi
snapshot | same_bytes before-uninstall.sha256 -
grep -Fx 'Сохранено после обновления' after.md
printf 'Package lifecycle passed (%s to %s).\n' "$previous" "$candidate"
