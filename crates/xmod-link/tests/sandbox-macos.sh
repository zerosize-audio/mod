#!/bin/bash
# Runs the example `studio` in real macOS App Sandboxes: two instances in one app, then one in each of two apps.
# Usage: sandbox-macos.sh target/debug/examples/studio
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

both() { # first binary, second binary, synths that each should see
  local bad=0
  "$1" 8 "$3" & local first=$!
  "$2" 8 "$3" || bad=1
  wait $first || bad=1
  return $bad
}

a=$(app xmodhosta)
b=$(app xmodhostb)
failed=0
echo "== one sandboxed host, two processes: connected"
both "$a" "$a" 2 || failed=1
echo "== two sandboxed hosts: each on its own"
both "$a" "$b" 1 || failed=1
exit $failed
