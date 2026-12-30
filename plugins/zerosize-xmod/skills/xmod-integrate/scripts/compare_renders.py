#!/usr/bin/env python3
"""Compares two files of raw samples bit for bit, and says where they first differ.

compare_renders.py before.f32 after.f32 [bytes per sample, 4 if not given]
"""

import pathlib
import sys

if len(sys.argv) not in (3, 4):
    sys.exit(__doc__)
width = int(sys.argv[3]) if len(sys.argv) == 4 else 4
before, after = (pathlib.Path(p).read_bytes() for p in sys.argv[1:3])
if not before or not any(before):
    sys.exit("The first file is empty or silent, so it proves nothing.")
if len(before) != len(after):
    sys.exit(f"Different lengths: {len(before) // width} and {len(after) // width} samples.")
wrong = [i // width for i in range(0, len(before), width) if before[i : i + width] != after[i : i + width]]
if wrong:
    sys.exit(f"{len(wrong)} of {len(before) // width} samples differ, the first is sample {wrong[0]}.")
print(f"All {len(before) // width} samples are the same.")
