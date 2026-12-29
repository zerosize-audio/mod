#!/bin/bash
# Runs the spike inside real macOS App Sandboxes: two processes of one app, then two different apps.
set -u
bin=$1
work=$(mktemp -d)

app() { # name -> path of the sandboxed binary
  local dir="$work/$1.app/Contents"
  mkdir -p "$dir/MacOS"
  cp "$bin" "$dir/MacOS/$1"
  cat > "$dir/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.example.$1</string>
<key>CFBundleExecutable</key><string>$1</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
P
  cat > "$work/sandbox.entitlements" <<P
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>com.apple.security.app-sandbox</key><true/></dict></plist>
P
  codesign --force --sign - --entitlements "$work/sandbox.entitlements" "$work/$1.app" >&2
  echo "$dir/MacOS/$1"
}

a=$(app hosta)
b=$(app hostb)
echo "== probe inside the sandbox"
"$a" probe

echo "== one sandboxed host: two processes, same app"
"$a" write TEMP 6 & w=$!
sleep 1.5
"$a" read TEMP 3; same=$?
wait $w || same=1

echo "== racing, same app"
"$a" write TEMP 5 race & w=$!
sleep 1
"$a" read TEMP 3 race; race=$?
wait $w || race=1

echo "== two different sandboxed hosts (expected not to connect)"
"$a" write TEMP 5 & w=$!
sleep 1
"$b" read TEMP 2 && echo "connected" || echo "did not connect"
wait $w

echo "same app: $same, race: $race"
exit $((same + race))
