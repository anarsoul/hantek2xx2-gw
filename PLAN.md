# What is to be done

In this order.

- Send the patch of nextpnr, `gateware/nextpnr-efb.patch`, to its authors.
- Finish the generator of `gateware/third.v`: "The third design" in [gateware/README.md](gateware/README.md).
  - Load the design into a 2C72 and do the checks of the capture again, with the duty cycle of the test signal: `tools/check-third.py` of hantek2xx2-fw.
  - What a 2C model can show is the test signal, bit 0 of the table: the DAC needs a 2D model.
    Somebody else with one has to try it, by `docs/generator-test.md` of hantek2xx2-fw.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
