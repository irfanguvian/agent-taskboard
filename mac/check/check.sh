#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
port=${1:-7791}
work=$(mktemp -d)
server=
stop_server() { if [ -n "$server" ]; then kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; server=; fi; }
start_server() { python3 -m http.server --bind 127.0.0.1 --directory "$work/site" "$port" >/dev/null 2>&1 & server=$!; }
trap 'stop_server; rm -rf "$work"' EXIT
app="$work/Window Check.app"
mkdir -p "$app/Contents/MacOS" "$work/site"
sed 's/local\.taskboard\.window/local.taskboard.window.check/' "$here/../Info.plist" > "$app/Contents/Info.plist"
swiftc -o "$app/Contents/MacOS/Taskboard" "$here/../Board.swift" "$here/main.swift"
cat > "$work/site/index.html" <<'PAGE'
<!doctype html><title>Window Check</title>
<a id="page" target="_blank" rel="noopener" href="/page.html">page</a>
<a id="away" href="https://example.com/away">away</a>
<a id="inside" href="#projects">inside</a>
<script>const keys = []; addEventListener("keydown", (event) => keys.push(event.key))</script>
PAGE
start_server
mkfifo "$work/output"
"$app/Contents/MacOS/Taskboard" -board "http://127.0.0.1:$port/" > "$work/output" 2>"$work/errors" &
window=$!
while read -r line; do
  case $line in
    "SERVER OFF") stop_server ;;
    "SERVER ON") start_server ;;
    *) echo "$line" ;;
  esac
done < "$work/output"
wait "$window" || { cat "$work/errors"; exit 1; }
