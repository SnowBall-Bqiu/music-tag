#!/bin/sh
# Run in a disposable Debian container with no network and a temporary /tmp.
set -eu
test "$(id -u)" -ne 0
cd "$(dirname "$0")"
. /etc/os-release
echo "$PRETTY_NAME $(uname -m), non-root"
sha256sum -c MusicTag-Linux-x64.tar.gz.sha256
work=$(mktemp -d /tmp/riffden-final.XXXXXXXXXX)
export HOME="$work" RIFFDEN_CREDENTIAL_DIR="$work/private" LANG=C.UTF-8
tar -xzf MusicTag-Linux-x64.tar.gz -C "$work"
cp synthetic.tak "$work/中文 示例.tak"
cd "$work"
cli="$work/MusicTag-Linux-x64/music-tag-cli"
test -x "$cli"
for bin in "$cli" "$work/MusicTag-Linux-x64/libmusic_tag_native.so"; do
    ldd "$bin" > "$work/links"
    if grep -q 'not found' "$work/links"; then exit 1; fi
done
run() {
    "$cli" --mode headless --data-dir "$work/app" "$@" > "$work/receipt"
    grep -Eq '"ok"[[:space:]]*:[[:space:]]*true' "$work/receipt"
}
run info
grep -Fq "${1:?expected version}" "$work/receipt"
run schema
grep -q '"update check"' "$work/receipt"
song="$work/中文 示例.tak"
digest=$(sha256sum "$song")
run tags read "$song"
run tags set "$song" --set TITLE=RuntimeFixture
run tags read "$song"
grep -q RuntimeFixture "$work/receipt"
run tags undo "$song"
test "$digest" = "$(sha256sum "$song")"
echo 'PASS release archive hash, shared libraries, version, schema, TAK write, read and byte-identical undo.'
