#!/usr/bin/env bash
set -euo pipefail

archive=$(realpath -- "$1")
bundle=$(basename -- "$archive" .tar.gz)
(cd -- "$(dirname -- "$archive")" && sha256sum --strict -c "$bundle.tar.gz.sha256" >&2)

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd -- "$work"
tar -xzf "$archive"
export HOME="$PWD/home" LC_ALL=C.UTF-8
export XDG_CONFIG_HOME="$HOME/config" XDG_STATE_HOME="$HOME/state" XDG_CACHE_HOME="$HOME/cache"
mkdir "$HOME"
cd -- "$bundle"
test -s docs/manual.html
test "$(readlink bin/mn)" = mnemode
bin/mnemode --help | cmp - docs/help.txt
library=$HOME/Заметки
bin/mnemode --library "$library" library create >/dev/null
printf '%s\n' 'Проверка сборки' | bin/mn --library "$library" capture >/dev/null
bin/mnemode --library "$library" show | grep -F 'Проверка сборки' >/dev/null
bin/mn --library "$library" find 'проверка' | grep -F 'Проверка' >/dev/null
bin/mn --library "$library" switch list Inbox | grep -F '/Inbox' >/dev/null
bin/mn --library "$library" find 'сборки' | grep -F 'Проверка сборки' >/dev/null
bin/mn link repair --help | grep -F -- '--related' >/dev/null
grep -F 'link repair SOURCE OLD' docs/BUILD.md >/dev/null
bin/mn note new --help | grep -F -- '--merge-into' >/dev/null
bin/mn --library "$library" note new Проба --text первая >/dev/null
code=0
printf '%s\n' 'вторая' | bin/mn --library "$library" capture --note --title ПРОБА >collision.out 2>collision.err || code=$?
test "$code" -eq 4
test ! -s collision.out
grep -F '/Inbox' collision.err | grep -F 'Проба' >/dev/null
grep -F -- '--merge-into' docs/BUILD.md >/dev/null
