# What is to be done

In this order.

- Send the patch of nextpnr to its authors, and keep the tools somewhere that `cargo clean` does not empty: they were built in `target/tools/` of hantek2xx2-fw.
- Give the generator of the trial what Hantek's has and it has not: the wave table, the amplitude and the offset, at 250 MHz at the speed grade `-4`.
  The block RAM and the multiplication are what is slow there, and were not tried.
- Finish the acquisition of our own gateware, `gateware/third.v`: "The third design" in [gateware/README.md](gateware/README.md).
  - The test signal: a square wave from register `18`.
  - Each half of the ADC is taken at the edge of the clock that suits it.
    For channel 1 both edges do, by a level that stands still ("The second design" in [gateware/README.md](gateware/README.md));
    a fast signal and channel 2 are to be tried, with register `16`.
    If the delays from the pads turn out to matter, the registers in the pads would help, which nextpnr does not know for the MachXO2.
  - The firmware has to go on with it after a load: set everything up again, and take the end of a capture from register `03` as it is.
  - Load it into a scope.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
