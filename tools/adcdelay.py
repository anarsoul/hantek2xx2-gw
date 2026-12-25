#!/usr/bin/env python3
"""Print the delays between the FPGA's clock and the ADC in gateware/third.v.

    tools/adcdelay.py third.sdf

The file is what `nextpnr-himbaechel --sdf` writes. For each half of the ADC it
prints the delay from the clock of the capture to the pad of the ADC's clock,
without the LUT and the pad, and the least and the largest delay from a pad of
the data to its flip-flop; and at last how much later the first clock is than
the second one. The delays are nextpnr's estimates, in ns.
"""

import re
import sys

WIRE = re.compile(r"\s*\(INTERCONNECT (\S+) (\S+) \((\d+):")


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    wires = []
    with open(sys.argv[1], encoding="utf-8") as text:
        for line in text:
            if found := WIRE.match(line):
                begin, end, delay = found.groups()
                wires.append((begin.replace("\\", ""), end.replace("\\", ""), int(delay) / 1000))
    clocks = []
    for half in "12":
        data = [d for begin, _, d in wires if begin.startswith(f"adc{half}[")]
        to_lut = [d for begin, end, d in wires if end == f"clock{half}/A" and begin.startswith("sampling")]
        to_pad = [d for begin, end, d in wires if begin == f"clock{half}/F" and end.startswith(f"adc{half}_clk")]
        if len(data) < 8 or len(to_lut) != 1 or len(to_pad) != 1:
            sys.exit(f"{sys.argv[1]}: the wires of the half {half} of the ADC are not in it: not gateware/third.v")
        clocks.append(to_lut[0] + to_pad[0])
        print(
            f"ADC, half {half}: clock {clocks[-1]:.2f} ns, data {min(data):.2f} to {max(data):.2f} ns, "
            f"{max(data) - min(data):.2f} ns apart"
        )
    print(f"ADC: the clock of the half 1 is {clocks[0] - clocks[1]:+.2f} ns after that of the half 2")


if __name__ == "__main__":
    main()
