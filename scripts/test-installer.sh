#!/bin/sh
# Run from the repository root with this platform's binary in platform/public/releases.
set -eu
sandbox=$(mktemp -d)
pid=
cleanup() {
  if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; fi
  rm -rf "$sandbox"
}
trap cleanup EXIT
trap 'exit 1' INT TERM HUP
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) artifact=rw-linux-x86_64 ;;
  Darwin-arm64) artifact=rw-macos-aarch64 ;;
  *) echo "This test covers Apple silicon or Linux x64." >&2; exit 1 ;;
esac
export HOME="$sandbox/user" RW_NO_PATH=1
unset RW_HOME
mkdir -p "$HOME" "$sandbox/site/releases"
cp platform/public/releases/install.sh "$sandbox/site"
cp platform/public/releases/"$artifact" platform/public/releases/SHA256SUMS* "$sandbox/site/releases"
python3 - "$sandbox" <<'PY' &
import functools, http.server, sys, pathlib
root=pathlib.Path(sys.argv[1])
handler=functools.partial(http.server.SimpleHTTPRequestHandler,directory=str(root/'site'))
with http.server.ThreadingHTTPServer(('127.0.0.1',0),handler) as server:
    (root/'port').write_text(str(server.server_port))
    server.serve_forever()
PY
pid=$!
for _ in 1 2 3 4 5; do
    if [ -s "$sandbox/port" ]; then break; fi
    sleep 1
done
export RW_ORIGIN="http://127.0.0.1:$(cat "$sandbox/port")"
curl -fsS "$RW_ORIGIN/install.sh" >"$sandbox/bootstrap"
sh "$sandbox/bootstrap"
sh "$sandbox/bootstrap"
binary="$HOME/.reworld/bin/rw"
"$binary" --version | grep '^rw Reworld '
"$binary" demo --json >/dev/null
test ! -e "$HOME/.profile" && test ! -e "$HOME/.zshrc" && test ! -e "$HOME/.bashrc"
cmp "$binary" "platform/public/releases/$artifact"
printf corruption >> "$sandbox/site/releases/$artifact"
if sh "$sandbox/bootstrap"; then echo "Bad bytes accepted" >&2; exit 1; fi
cmp "$binary" "platform/public/releases/$artifact"
cp "platform/public/releases/$artifact" "$sandbox/site/releases/$artifact"
printf corruption >> "$sandbox/site/releases/SHA256SUMS"
if sh "$sandbox/bootstrap"; then echo "Bad manifest accepted" >&2; exit 1; fi
cp platform/public/releases/SHA256SUMS "$sandbox/site/releases/"
echo unmanaged > "$binary"
if sh "$sandbox/bootstrap"; then echo "Modified binary replaced" >&2; exit 1; fi
grep -qx unmanaged "$binary"
echo "PASS fresh install, reinstall, corrupted download and local drift"
