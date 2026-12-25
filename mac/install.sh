#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
folder=${1:-"$HOME/Applications"}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/Taskboard.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/Taskboard.iconset" "$folder"
swiftc -O -o "$app/Contents/MacOS/Taskboard" "$here/Board.swift" "$here/Icon.swift" "$here/main.swift"
cp "$here/Info.plist" "$app/Contents/Info.plist"
"$app/Contents/MacOS/Taskboard" -icons "$work/Taskboard.iconset"
iconutil -c icns -o "$app/Contents/Resources/Taskboard.icns" "$work/Taskboard.iconset"
codesign --force --sign - "$app"
rm -rf "$folder/Taskboard.app"
mv "$app" "$folder/Taskboard.app"
echo "installed $folder/Taskboard.app"
