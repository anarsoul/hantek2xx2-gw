# What is to be done

In this order.

- Send the patch of nextpnr to its authors, and keep the tools somewhere that `cargo clean` does not empty: they were built in `target/tools/` of hantek2xx2-fw.
- Give the generator of the trial what Hantek's has and it has not: the wave table, the amplitude and the offset, at 250 MHz at the speed grade `-4`.
  The block RAM and the multiplication are what is slow there, and were not tried.
- Read the trigger, the dividers of the sample rate and the states of the acquisition from Hantek's configuration with `xo2/` ("Not looked at" under "The pins of the FPGA" in `docs/fpga.md`), or decide to do them another way.
  The model of the FPGA in the virtual device, `src/sim/fpga.rs` of hantek2xx2-fw, is to be checked against what is found.
  Not modelled in `xo2/src/sim.rs`, and needed for it: the divider of the PLL that `c8 07` writes, so the clock of the capture is 125 MHz there whatever the time base ("The clocks of the FPGA" in `docs/fpga.md`).
- Decide how a gateware gets into the FPGA.
  Lattice's guide has a way that writes only the SRAM, over the port of PB4, and leaves the flash as it is:
  the design of Hantek is back after the power was off.
  It needs `0e 01`, the erase of the SRAM, which differs from the erase of the flash (`0e 04`) and of the UFM (`0e 08`) in one bit, and so a change of the rule that no erase is in any program here.
  Lattice's guide says since its revision 5.1 that this port can write the SRAM; no report of it on a MachXO2 was found, and it was not tried.
  First try it on another board with the same chip: "Trying it on another board" in [gateware/README.md](gateware/README.md).
