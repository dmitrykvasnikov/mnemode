#!/bin/sh
# Build an optional demo in a fresh directory using the ordinary CLI.
set -eu

if [ "$#" -ne 2 ]; then
    printf '%s\n' 'Usage: sh examples/demo-library.sh MNEMODE NEW_LIBRARY_DIRECTORY' >&2
    exit 2
fi
binary=$1
library=$2

run() {
    "$binary" --library "$library" "$@"
}

run library create
run folder create Reading >/dev/null
note=$(run note new 'Reading notes' --folder /Reading --blank <<'MARKDOWN'
# Field notes

Привет — café — 中

- [ ] TODO Revisit the terminal walkthrough
MARKDOWN
)
printf 'A reading example: [[%s|Reading notes]]\n' "$note" | run capture >/dev/null
run tag add "$note" reading
printf 'Created demo at %s\n' "$library"
