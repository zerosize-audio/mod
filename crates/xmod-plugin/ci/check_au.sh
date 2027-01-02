#!/usr/bin/env bash
# Installs the built Audio Unit and runs Apple's validation on it.
set -euo pipefail
folder="$HOME/Library/Audio/Plug-Ins/Components"
mkdir -p "$folder"
rm -rf "$folder/XMOD.component"
cp -R target/bundled/XMOD.component "$folder/"
# It keeps a list of components, and would not see the new one.
killall -9 AudioComponentRegistrar || true
auval -strict -v aumu XMod Zrsz | tee target/auval.log
grep -q "AU VALIDATION SUCCEEDED" target/auval.log
