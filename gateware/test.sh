#!/bin/sh
# Builds gateware/trial.v, once for each seed of nextpnr, and checks it:
# that every clock passes, and in xo2/ that it does what it should. Ends
# with 1 if one of them is wrong. Everything is made in target/gateware.
#
# Usage: gateware/test.sh DB [SEED...]
#
# DB is the database of prjtrellis with the MachXO2; the seed is 1 if none
# is given. The programs are yosys and ecppack, and nextpnr-himbaechel with
# gateware/nextpnr-efb.patch: NEXTPNR names it if it is not in the PATH,
# and CHIPDB its file chipdb-LCMXO2-1200.bin if it does not find that.
set -eu

[ $# -ge 1 ] || { echo "Usage: gateware/test.sh DB [SEED...]" >&2; exit 2; }
db=$(cd "$1" && pwd)
shift
[ $# -ge 1 ] || set -- 1
here=$(cd "$(dirname "$0")" && pwd)
out=$here/../target/gateware
mkdir -p "$out"

(cd "$here/../xo2" && cargo build --release --locked --quiet --target-dir "$out/xo2")
xo2=$(find "$out/xo2" -path '*release/xo2' -type f | head -n 1)
yosys -q -p "synth_lattice -family xo2 -top top -json $out/trial.json" "$here/trial.v"

failed=0
for seed in "$@"; do
    echo "== seed $seed"
    name=$out/trial-$seed
    # The speed grade of the FPGA, and no --timing-allow-fail: see AGENTS.md.
    if ! "${NEXTPNR:-nextpnr-himbaechel}" --device LCMXO2-1200HC-4TG100C \
        ${CHIPDB:+--chipdb "$CHIPDB"} --seed "$seed" --json "$out/trial.json" \
        -o lpf="$here/trial.lpf" -o textcfg="$name.routed" > "$name.log" 2>&1; then
        grep -E 'ERROR' "$name.log" || tail -n 5 "$name.log"
        failed=1
        continue
    fi
    # The last three are after the routing, the ones before them an estimate.
    grep 'Max frequency for clock' "$name.log" | tail -n 3
    grep 'Max delay posedge.*-> posedge' "$name.log" || true
    ecppack --db "$db" --compress "$name.routed" "$name.bit"
    if ! python3 "$here/../tools/xo2unpack.py" "$name.bit" --db "$db" \
        > "$name.config" 2> "$name.unpack"; then
        tail -n 5 "$name.unpack"
        failed=1
        continue
    fi
    "$xo2" trial "$name.config" --db "$db" || failed=1
done
exit $failed
