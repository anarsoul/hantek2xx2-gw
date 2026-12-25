# What is to be done

In this order.

- Send the patch of nextpnr to its authors, and keep the tools somewhere that `cargo clean` does not empty: they were built in `target/tools/` of hantek2xx2-fw.
- Give the generator of the trial what Hantek's has and it has not: the wave table, the amplitude and the offset, at 250 MHz at the speed grade `-4`.
  The block RAM and the multiplication are what is slow there, and were not tried.
- Write the acquisition of our own gateware, after "The acquisition in the configuration" in `docs/fpga.md`, which has what Hantek's does.
  As Hantek's, since the firmware relies on it:
  - The registers, the states and the bits of the status, the ring and its order of bytes, and what registers 01 and 03 say.
  - A start from any state, and counts of 16 bits before and after the trigger.
  - The comparator with its two thresholds and its memory, at every clock.

  `gateware/third.v` has the registers, the states, the counts, the addresses and the wait of the auto sweep:
  "The third design" in [gateware/README.md](gateware/README.md).
  The samples, the ring and the comparator are missing, and the relays, the offsets and the test signal.

  Otherwise than Hantek's:
  - No write to the ring after the last sample.
  - Registers 01 and 13 have the sample of the edge itself, so that the trace does not jump by a sample.
  - Each half of the ADC is taken at the edge of the clock that suits it, with registers in the pads.
    For channel 1 both edges do, by a level that stands still ("The second design" in [gateware/README.md](gateware/README.md));
    a fast signal and channel 2 are to be tried.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
