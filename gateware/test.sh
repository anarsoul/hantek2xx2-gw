#!/bin/sh
# Builds trial.v, first.v, second.v and third.v of gateware/, once for each
# seed of nextpnr, and checks each: that every clock passes, and in xo2/ that it
# does what it should. Ends with 1 if one of them is wrong. Everything is
# made in target/gateware.
#
# Usage: gateware/test.sh DB [SEED...]
#
# DB is the database of prjtrellis with the MachXO2; the seed is 1 if none
# is given. The programs are yosys and ecppack, and nextpnr-himbaechel with
# the patches of gateware/, as gateware/tools.sh builds it: NEXTPNR names it if it is not in the PATH,
# and CHIPDB its file chipdb-LCMXO2-1200.bin if it does not find that.
# DESIGNS names the designs, "trial first second third" if it is not set, and
# JOBS how many builds run at a time, 4 if it is not set.
set -eu

[ $# -ge 1 ] || { echo "Usage: gateware/test.sh DB [SEED...]" >&2; exit 2; }
db=$(cd "$1" && pwd)
shift
[ $# -ge 1 ] || set -- 1
here=$(cd "$(dirname "$0")" && pwd)
out=$here/../target/gateware
designs=${DESIGNS:-trial first second third}
mkdir -p "$out"

(cd "$here/../xo2" && cargo build --release --locked --quiet --target-dir "$out/xo2")
xo2=$(find "$out/xo2" -path '*release/xo2' -type f | head -n 1)

# One design with one seed; what it prints goes to a file of its own.
build() {
    design=$1 seed=$2 name=$out/$1-$2
    shift 2
    # The placer looks more at the delays than it does by itself: of eight seeds the slowest had 134 MHz with
    # this and 125 MHz without it. The other designs have been loaded into a scope as they are.
    # The delays of every wire are for those to the ADC and to the DAC, which nextpnr does not check.
    [ "$design" != third ] || set -- "$@" --placer-heap-timingweight 25 --placer-heap-critexp 3 --sdf "$name.sdf"
    # The speed grade of the FPGA, and no --timing-allow-fail: see AGENTS.md.
    if ! "${NEXTPNR:-nextpnr-himbaechel}" --device LCMXO2-1200HC-4TG100C \
        ${CHIPDB:+--chipdb "$CHIPDB"} "$@" --seed "$seed" --json "$out/$design.json" \
        -o lpf="$here/$design.lpf" -o textcfg="$name.routed" > "$name.log" 2>&1; then
        grep -E 'ERROR' "$name.log" || tail -n 5 "$name.log"
        return 1
    fi
    # The lines after the last critical path are those after the routing.
    awk '/Critical path report/ { clocks = "" }
        /Max frequency for clock/ { clocks = clocks $0 "\n" }
        END { printf "%s", clocks }' "$name.log"
    grep 'Max delay posedge.*-> posedge' "$name.log" || true
    [ "$design" != third ] || python3 "$here/../tools/adcdelay.py" "$name.sdf" || return 1
    ecppack --db "$db" --compress "$name.routed" "$name.bit" || return 1
    if ! python3 "$here/../tools/xo2unpack.py" "$name.bit" --db "$db" \
        > "$name.config" 2> "$name.unpack"; then
        tail -n 5 "$name.unpack"
        return 1
    fi
    "$xo2" "$design" "$name.config" --db "$db"
}

# The third is in more than one file. nextpnr finds no place for all of its flip-flops if yosys gives resets of
# their own to some of them, or clock enables to one or two: the 8 of a tile share the clock and the reset for
# it, and the 2 of a slice the enable. So the flip-flops are made a step early, where the least number that is
# worth it can be told: 3 for an enable, and more than there are for a reset. The cells are those that
# synth_lattice asks for.
synthesize() {
    design=$1
    synth="synth_lattice -family xo2 -top top"
    if [ "$design" = third ]; then
        yosys -q -p "$synth -run :map_ffs; opt_clean; dfflegalize -mince 3 -minsrst 100 \
            -cell \$_DFF_?_ 01 -cell \$_DFF_?P?_ r -cell \$_SDFF_?P?_ r \
            -cell \$_DFFE_??_ 01 -cell \$_DFFE_?P??_ r -cell \$_SDFFE_?P??_ r; \
            $synth -run map_ffs: -json $out/$design.json" \
            "$here/spi.v" "$here/third.v" "$here/capture.v" "$here/board.v"
    else
        yosys -q -p "$synth -json $out/$design.json" "$here/spi.v" "$here/$design.v"
    fi
}

for design in $designs; do
    synthesize "$design"
done

failed=0
running=0
for design in $designs; do
    for seed in "$@"; do
        rm -f "$out/$design-$seed.right" "$out/$design-$seed.bit"
        (
            build "$design" "$seed" > "$out/$design-$seed.out" 2>&1 \
                && touch "$out/$design-$seed.right"
        ) &
        running=$((running + 1))
        if [ $running -ge "${JOBS:-4}" ]; then
            wait
            running=0
        fi
    done
done
wait
for design in $designs; do
    for seed in "$@"; do
        echo "== $design, seed $seed"
        cat "$out/$design-$seed.out"
        [ -e "$out/$design-$seed.right" ] || { echo "WRONG"; failed=1; }
    done
done
exit $failed
