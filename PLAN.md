# What is to be done

In this order.

- Send the patch of nextpnr to its authors, and keep the tools somewhere that `cargo clean` does not empty: they were built in `target/tools/` of hantek2xx2-fw.
- Give the generator of the trial what Hantek's has and it has not: the wave table, the amplitude and the offset, at 250 MHz at the speed grade `-4`.
  The block RAM and the multiplication are what is slow there, and were not tried.
- Load `gateware/second.v` with bit 2 of register `16` into the SRAM of a 2C72, see "The second design" in [gateware/README.md](gateware/README.md), with `tools/check-gateware.py` of hantek2xx2-fw:
  the mean code against the offset with the inputs at DC, and which edge of the clock of the ADC has no wrong codes where all eight bits change.
- Write the acquisition of our own gateware, after "The acquisition in the configuration" in `docs/fpga.md`, which has what Hantek's does.
  As Hantek's, since the firmware relies on it:
  - The registers, the states and the bits of the status, the ring and its order of bytes, and what registers 01 and 03 say.
  - A start from any state, and counts of 16 bits before and after the trigger.
  - The comparator with its two thresholds and its memory, at every clock.

  Otherwise:
  - The divider takes a new value whole, and is reset for one clock, not until the next write.
    A start resets it too.
  - No write to the ring after the last sample.
  - Register 01 has the sample of the edge itself, also with one channel, so that the trace does not jump by a sample.
    That needs a bit more than the pairs that it counts: a register of its own, and the version in register 05 to tell.
  - One wait of the auto sweep, in time, set by a register.
  - The start crosses as a change of level, not as a pulse, so that it is heard at any clock.
  - Each half of the ADC is taken at the edge of the clock that suits it, with registers in the pads.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
