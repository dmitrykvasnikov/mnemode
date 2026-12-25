#!/usr/bin/env bash
set -euo pipefail

lock_flag=--frozen
preview=false
if [[ ${1:-} == --preview ]]; then
    preview=true
    lock_flag=--locked
    shift
fi

if [[ $# != 3 || ! $3 =~ ^[a-zA-Z0-9][a-zA-Z0-9._-]*$ ]]; then
    printf 'Usage: bash scripts/package-linux.sh [--preview] SOURCE OUTPUT BUILD_ID\n' >&2
    exit 2
fi

source_dir=$(cd -- "$1" && pwd -P)
mkdir -p -- "$2"
output_dir=$(cd -- "$2" && pwd -P)
build_id=$3
if "$preview"; then
    guides=(manual.html INSTALL.md COMMANDS.md RECOVERY.md BUILD.md QUALITY.md ACCEPTANCE.md)
    for guide in "${guides[@]}"; do
        file=$source_dir/docs/$guide
        if [[ ! -f $file || -L $file || ! -s $file ]]; then
            printf 'Missing or invalid guide: %s\n' "$file" >&2
            exit 1
        fi
    done
fi
target=x86_64-unknown-linux-gnu
if [[ $(rustc --version --verbose | sed -n 's/^host: //p') != "$target" ]]; then
    printf 'Build this package on native %s.\n' "$target" >&2
    exit 2
fi

target_dir=${CARGO_TARGET_DIR:-"$source_dir/target/package-linux"}/$build_id
mkdir -p -- "$target_dir"
target_dir=$(cd -- "$target_dir" && pwd -P)
(
    cd -- "$source_dir"
    cargo build "$lock_flag" --release --target "$target" --target-dir "$target_dir" --bin mnemode
)

binary=$target_dir/$target/release/mnemode
version_line=$("$binary" --version)
if [[ ! $version_line =~ ^mnemode\ ([0-9][a-zA-Z0-9.+-]*)$ ]]; then
    printf 'Unexpected mnemode version: %s\n' "$version_line" >&2
    exit 1
fi
bundle=mnemode-${BASH_REMATCH[1]}-$build_id-linux-x86_64
archive=$bundle.tar.gz

stage=$(mktemp -d -- "$output_dir/.package.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
install -d -m 755 -- "$stage/$bundle" "$stage/$bundle/bin"
install -m 755 -- "$binary" "$stage/$bundle/bin/mnemode"
ln -s -- mnemode "$stage/$bundle/bin/mn"
if "$preview"; then
    install -d -m 755 -- "$stage/$bundle/docs"
    for guide in "${guides[@]}"; do
        file=$source_dir/docs/$guide
        install -m 644 -- "$file" "$stage/$bundle/docs/"
    done
    "$binary" --help > "$stage/$bundle/docs/help.txt"
fi
(
    cd -- "$stage"
    LC_ALL=C tar --sort=name --format=ustar --mtime=@0 --owner=0 --group=0 \
        --numeric-owner --mode='u+rwX,go+rX,go-w' -cf - -- "$bundle" |
        gzip -n -9 > "$archive"
    sha256sum -- "$archive" > "$archive.sha256"
)
if "$preview"; then
    bash "$source_dir/tests/dist_smoke.sh" "$stage/$archive"
fi
mv -T -- "$stage/$archive" "$output_dir/$archive"
mv -T -- "$stage/$archive.sha256" "$output_dir/$archive.sha256"
printf '%s\n' "$output_dir/$archive"
