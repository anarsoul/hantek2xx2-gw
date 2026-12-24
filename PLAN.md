# What is to be done

In this order.

- Send the patch of nextpnr to its authors, and keep the tools somewhere that `cargo clean` does not empty: they were built in `target/tools/` of hantek2xx2-fw.
- Give the generator of the trial what Hantek's has and it has not: the wave table, the amplitude and the offset, at 250 MHz at the speed grade `-4`.
  The block RAM and the multiplication are what is slow there, and were not tried.
- Read the trigger, the dividers of the sample rate and the states of the acquisition from Hantek's configuration with `xo2/` ("Not looked at" under "The pins of the FPGA" in `docs/fpga.md`), or decide to do them another way.
  The model of the FPGA in the virtual device, `src/sim/fpga.rs` of hantek2xx2-fw, is to be checked against what is found.
  Not modelled in `xo2/src/sim.rs`, and needed for it: the divider of the PLL that `c8 07` writes, so the clock of the capture is 125 MHz there whatever the time base ("The clocks of the FPGA" in `docs/fpga.md`).
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
- Load the SRAM over the port of PB4, so that the scope can do it without an adapter.
  It needs `0e 01`, the erase of the SRAM, which is allowed for this only: see "Things that can brick a scope" in [AGENTS.md](AGENTS.md).
  Lattice's guide says since its revision 5.1 that this port can write the SRAM; no report of it on a MachXO2 was found, and it was not tried.
  First try it on another board with the same chip: "Trying it on another board" in [gateware/README.md](gateware/README.md).
