#!/usr/bin/env python3
"""Print the delays between the FPGA and the ADC, and the DAC, in gateware/third.v.

    tools/adcdelay.py third.sdf

The file is what `nextpnr-himbaechel --sdf` writes. For each half of the ADC it
prints the delay from the clock of the capture to the pad of the ADC's clock,
without the LUT and the pad, and the least and the largest delay from a pad of
the data to its flip-flop; and how much later the first clock is than the second
one. For the DAC it prints how long its codes stand still before and after the
edge that takes them, of the 8 ns of a code: the clock goes through a LUT and the
codes through a flip-flop, which are taken to be as slow as each other. The
delays are nextpnr's estimates, in ns.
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

    codes = []
    for begin, end, delay in wires:
        if end.startswith("dac["):
            clock = begin.rsplit("/", 1)[0] + "/CLK"
            codes += [delay + d for b, e, d in wires if e == clock and b.startswith("clk125")]
    edge = [d for begin, end, d in wires if end == "clock3/A" or begin == "clock3/F"]
    if len(codes) != 12 or len(edge) != 2:
        sys.exit(f"{sys.argv[1]}: the wires of the DAC are not in it: not gateware/third.v")
    # The clock of the DAC is that of the codes inverted: it rises half a period, 4 ns, later.
    print(
        f"DAC: codes {min(codes):.2f} to {max(codes):.2f} ns, still for {4 + sum(edge) - max(codes):.2f} ns "
        f"before the edge and {4 + min(codes) - sum(edge):.2f} ns after it"
    )


if __name__ == "__main__":
    main()
