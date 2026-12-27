# What is to be done

In this order.

- Try `gateware/third.v` with the seed 94 with a signal, by `tools/check-third.py` of hantek2xx2-fw: wrong codes at every clock of the ADC.
  Then make a release of it.
- Have hantek2xx2-fw wait longer for the version after a load, `VERSION_POLLS`:
  "About one load in a hundred did not start" in [gateware/README.md](gateware/README.md).
- Send the patch of nextpnr, `gateware/nextpnr-efb.patch`, to its authors.
  After it `gateware/nextpnr-oddr.patch`, the output registers of the pads: no design here needs it, but it works on a 2C72.
- Have the generator of `gateware/third.v` tried on a 2D72, by `docs/generator-test.md` of hantek2xx2-fw.
  It works on a 2D42, its DAC with it (2026-12-26): "Loading the SRAM" in `docs/fpga.md`.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
