# What is to be done

In this order.

- Send the patch of nextpnr, `gateware/nextpnr-efb.patch`, to its authors.
- Bring the clocks of the ADC out through the registers of their pads, with `gateware/nextpnr-oddr.patch`: "The registers of the pads" below.
- Finish the generator of `gateware/third.v`: "The third design" in [gateware/README.md](gateware/README.md).
  - On a 2C72 the test signal, bit 0 of the table, is right: the DAC needs a 2D model.
    Somebody else with one has to try it, by `docs/generator-test.md` of hantek2xx2-fw.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.

## The registers of the pads

`gateware/third.v` takes the clocks of the ADC, `PR5A` and `PT9B`, from the global net through a LUT each, over ordinary routing.
Hantek's design has an ODDR in the register block of each pad, `IOLOGIC`.

What it is for:

- The two clocks no longer depend on the routing, so the time between the halves of the ADC does not depend on the seed, and the two LUTs need no places given by hand.
- The codes come earlier after the edge that takes them, by the routing and the LUT, some 2 ns, less what the register needs.
  **[G]** Of the 10 ns seen on a 2C72 some 8 ns are left, which is a period at 125 MHz:
  the wrong codes can move from 100 MHz to 125 MHz, and the choice of the edge, register `16`, can still be needed, with another rule.

What is there already:

- `gateware/nextpnr-oddr.patch` has nextpnr put an `ODDRXE` into that block, and `gateware/oddrxe.v` declares it for yosys:
  "What was found" in [gateware/README.md](gateware/README.md).
- Hantek's configuration has the ODDR for `PR5A`, `PT9B` and `PR9C`, the clock of the DAC **[C]**.
  The clock comes from the global net, and `LSR` holds the output low.
  `OPOS` and `ONEG` are constants: 0 and 1 for `PR5A`, 1 and 0 for the other two.
  The database cannot tell whether the clock of the block is inverted.

### 1. The simulation

- `xo2/src/sim.rs` models the ODDR: two values, one for each half of the clock, and the reset.
  Which of `OPOS` and `ONEG` is out while the clock is high is **[G]** until it was seen on a device.
- The three clocks of Hantek's design are then among the outputs: `trace`, `cdc --all` and `select` stay as they are, and `sim` changes by these alone.
- `xo2 third` checks both clocks as now: half a period apart, low while a half is not used, and turned by the bits 0 and 2 of register `16`.

### 2. The third design

- `PR5A` and `PT9B` get an `ODDRXE` each in place of the LUT.
  `D0` and `D1` are the bit of register `16` and its inverse, so both edges can still be chosen, and `RST` stops the clock.
- The clock of the DAC stays as it is: its edge would move against the codes, and there is no 2D model here to see it.
  It is a step of its own, after somebody has seen the generator work.
- Register `05` gets another fourth byte, so that the firmware can tell the rule for the edges of this design from that of the one before.
- `tools/adcdelay.py` no longer finds the LUTs: it prints the delays of the data, and says that those of the clocks are not known.
- `gateware/test.sh` with 30 seeds;
  choose the seed for a scope by the clocks and by how far the bits of a half are apart, and write it to `gateware/third.sha256`.

### 3. On a scope

Only the user loads it, into the SRAM of the 2C72, over the SPI port.
The firmware has to know the new version first: `gateware::THIRD` and `gateware::clock_edges` in hantek2xx2-fw.

- `tools/check-third.py` of hantek2xx2-fw, with both settings of the edges for each half, at 125, 100, 71.4 and 38.5 MHz: which have no wrong codes.
- The time between the halves, with a signal of 1.6 MHz to 7.9 MHz: it was up to 0.43 ns with the LUTs.
- Then the rule for `clock_edges`.
  If one setting is right at every clock the rule can go; if at some clock none is right, take the data at another moment, or go back to the LUTs.

### 4. After it

- Write what was found to `gateware/README.md`, `gateware/RELEASE.md`, `xo2/README.md` and `docs/fpga.md` of hantek2xx2-fw, and take this section out.
- Send the patch to the authors of nextpnr after that of the EFB.
