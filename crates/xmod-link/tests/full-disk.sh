#!/bin/bash
# Runs the example `studio` on disks that are full, or become full. No synth may crash, for it would take its host along.
# Linux only, and needs the right to mount.
# Usage: full-disk.sh target/debug/examples/studio
set -u
bin=$1
disk=$(mktemp -d)
root=; [ "$(id -u)" = 0 ] || root=sudo
trap '$root umount "$disk" 2>/dev/null; rmdir "$disk"' EXIT
failed=0

start() { # seconds
  HOME=$disk XDG_DATA_HOME=$disk "$bin" "$1" &
  synths+=($!)
}
survived() {
  for synth in "${synths[@]}"; do
    wait "$synth"
    # 0 and 1 are the example's own answers. More is a signal, or a panic.
    [ $? -le 1 ] || { echo "CRASHED"; failed=1; }
  done
}

for kilobytes in 64 256 512 1024 1536 2048 2560 3072 3584 4096 5120 6144 8192; do
  echo "== a disk of $kilobytes kB"
  $root mount -t tmpfs -o size=${kilobytes}k,mode=777 xmod "$disk" || exit 1
  synths=()
  for _ in 1 2 3; do start 3; sleep 0.2; done
  survived
  $root umount "$disk"
done

echo "== a disk that is full while two synths play"
$root mount -t tmpfs -o size=32m,mode=777 xmod "$disk" || exit 1
synths=()
start 8; start 8
sleep 3
cat /dev/zero > "$disk/full" 2>/dev/null
start 3; start 3
survived
exit $failed
