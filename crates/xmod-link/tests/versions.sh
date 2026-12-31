#!/bin/bash
# Runs builds of older commits next to this one: `tests/older-builds.txt` names them.
# Usage: crates/xmod-link/tests/versions.sh, with a clone that has the whole history.
set -eu
cd "$(dirname "$0")/../../.."
work=$(mktemp -d)
trap 'git worktree remove --force "$work/older" 2>/dev/null || true; rm -rf "$work"' EXIT

while read -r commit about; do
  case $commit in ''|'#'*) continue ;; esac
  echo "== $commit $about"
  git worktree add -q --detach "$work/older" "$commit"
  layout=$(sed -n 's/^pub const LAYOUT: u32 = \([0-9]*\);/\1/p' "$work/older/crates/xmod-link/src/lib.rs")
  older=$(cd "$work/older" && CARGO_TARGET_DIR="$work/target" cargo test --locked -p zerosize-xmod-link --test processes --no-run \
    --message-format=json | sed -n 's/.*"executable":"\([^"]*processes[^"]*\)".*/\1/p' | tail -1)
  XMOD_OLDER=$older XMOD_OLDER_LAYOUT=$layout \
    cargo test --locked -p zerosize-xmod-link --test processes -- --exact an_older_build_takes_part --ignored
  git worktree remove --force "$work/older"
done < crates/xmod-link/tests/older-builds.txt
