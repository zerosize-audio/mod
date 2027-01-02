#!/bin/bash
# Runs other builds next to this one: older commits, named in `tests/older-builds.txt`, and this commit as other compilers
# build it. Two synths are hardly ever made by the same one.
# Usage: crates/xmod-link/tests/versions.sh, with a clone that has the whole history, and the oldest Rust that
# `Cargo.toml` allows.
set -eu
cd "$(dirname "$0")/../../.."
work=$(mktemp -d)
trap 'git worktree remove --force "$work/older" 2>/dev/null || true; rm -rf "$work"' EXIT

# Prints the program of the test `processes`, built in this folder. Further arguments go to cargo.
build() {
  (cd "$1" && shift && cargo "$@" test --locked -p zerosize-xmod-link --test processes --no-run --message-format=json) |
    sed -n 's/.*"executable":"\([^"]*processes[^"]*\)".*/\1/p' | tail -1
}
meet() { # program, its source
  layout=$(sed -n 's/^pub const LAYOUT: u32 = \([0-9]*\);/\1/p' "$2/crates/xmod-link/src/lib.rs")
  XMOD_OLDER=$1 XMOD_OLDER_LAYOUT=$layout \
    cargo test --locked -p zerosize-xmod-link --test processes -- --ignored --exact \
    an_older_build_takes_part an_older_build_does_not_mind_notes
}

while read -r commit about; do
  case $commit in ''|'#'*) continue ;; esac
  echo "== $commit $about"
  git worktree add -q --detach "$work/older" "$commit"
  meet "$(CARGO_TARGET_DIR="$work/target" build "$work/older")" "$work/older"
  git worktree remove --force "$work/older"
done < crates/xmod-link/tests/older-builds.txt
rm -rf "$work/target"

oldest=$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)
echo "== this commit, by Rust $oldest"
meet "$(CARGO_TARGET_DIR="$work/target" build . "+$oldest")" .
rm -rf "$work/target"

# Rust may order the fields of a struct as it likes, unless we tell it not to. Here it does so at random.
echo "== this commit, optimized, with its structs in another order"
export RUSTC_BOOTSTRAP=1
meet "$(CARGO_TARGET_DIR="$work/target" RUSTFLAGS="-Zrandomize-layout -Copt-level=3" build .)" .
