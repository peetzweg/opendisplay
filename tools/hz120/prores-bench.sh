#!/bin/zsh
# prores-bench.sh: measure ProRes frame sizes for a 2420x1668 desktop-like picture.
#
# Compiles tools/hz120/prores-bench.swift and runs it. It encodes 8 synthetic
# desktop frames as ProRes proxy / LT / 422, writes the frames for the link test
# (build-prores/frames, read by Shared/LinkTest.swift), and writes a size report
# plus 1:1 text / code / photo crops to tools/hz120/results/<timestamp>-prores-bench.
#
# CPU-ONLY, enforced: the program uses only VideoToolbox's software ProRes
# encoder. Each session is created with an explicit software EncoderID, and the
# "using hardware encoder" property is read back; anything but false aborts the
# run before a single frame is encoded. Decoding for the crops is software too.
#
# Panic history: on 2026-12-02 this Mac (M4 Pro, macOS 27.2) kernel-panicked three
# times from a HARDWARE video-encoder workload (HEVC, DART fault in AppleAVE2).
# Never feed any encoder incompressible content (noise, static), and never switch
# this bench to a hardware encoder without the user's explicit consent.
#
# Sustained mode: `tools/hz120/prores-bench.sh --sustained 5` paces 120 frames/s of
# 8-bit 4:2:0 `420v` (the app's capture format, converted on the CPU with vImage)
# into the software encoders for 5 s per picture (busy / plain) x profile
# (proxy / lt / 422). It reports frames submitted / encoded / skipped, fps, latency,
# frame size, MB/s, CPU cores (this process and VTEncoderXPCService) and a
# "keeps up at 120/s" verdict, to stdout and <out>/report.txt. No frame files.
# Any extra arguments are passed to the bench; without --out one is added.
#
# Usage: tools/hz120/prores-bench.sh                  (run from the repo root, or anywhere)
#        tools/hz120/prores-bench.sh --sustained 5    (sustained mode, see above)
#        build-prores/prores-bench --list             (read-only: lists ProRes encoders)
#        build-prores/prores-bench --clients          (read-only: media-engine clients)

set -euo pipefail
cd "$(dirname "$0")/../.."

mkdir -p build-prores
xcrun swiftc -O -o build-prores/prores-bench tools/hz120/prores-bench.swift

out="tools/hz120/results/$(date +%Y%m%d-%H%M%S)-prores-bench"
if (( $# > 0 )); then
    # Extra arguments (e.g. --sustained 5) replace the default frame-writing run.
    if [[ " $* " == *" --out "* ]]; then
        build-prores/prores-bench "$@"
    else
        build-prores/prores-bench "$@" --out "$out"
    fi
else
    build-prores/prores-bench --frames build-prores/frames --out "$out"
fi
