# What is to be done

In this order.

- Send the patch of nextpnr, `gateware/nextpnr-efb.patch`, to its authors.
  After it `gateware/nextpnr-oddr.patch`, the output registers of the pads: no design here needs it, but it works on a 2C72.
- Have the generator of `gateware/third.v` tried on a 2D72, by `docs/generator-test.md` of hantek2xx2-fw.
  It works on a 2D42, its DAC with it (2026-12-26): "Loading the SRAM" in `docs/fpga.md`.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
