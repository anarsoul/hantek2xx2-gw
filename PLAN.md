# What is to be done

In this order.

- Send the patch of nextpnr, `gateware/nextpnr-efb.patch`, to its authors.
- Give `gateware/third.v` the generator with the wave table, in place of its square wave.
  - It reads the table and clocks the DAC at 125 MHz, not at 250 MHz as Hantek's:
    the block RAM is made for 150 MHz at the most at the speed grade `-4`, which nextpnr does not check.
    A sketch of it passed with 6 seeds of 6, and one at 250 MHz with 2.
  - The firmware works the amplitude and the offset into the table, so nothing is multiplied in the FPGA.
  - Look at how far apart the 12 bits get to the DAC, against its clock.
  - What a 2C model can show is the test signal, the sign of the table: the DAC needs a 2D model.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
