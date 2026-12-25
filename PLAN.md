# What is to be done

In this order.

- Send the patch of nextpnr to its authors, and keep the tools somewhere that `cargo clean` does not empty: they were built in `target/tools/` of hantek2xx2-fw.
- Give the generator of the trial what Hantek's has and it has not: the wave table, the amplitude and the offset, at 250 MHz at the speed grade `-4`.
  The block RAM and the multiplication are what is slow there, and were not tried.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
