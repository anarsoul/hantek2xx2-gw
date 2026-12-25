# What is to be done

In this order.

- Send the patch of nextpnr, `gateware/nextpnr-efb.patch`, to its authors.
- Finish the generator of `gateware/third.v`: "The third design" in [gateware/README.md](gateware/README.md).
  - Look at how far apart the 12 bits get to the DAC, against its clock, and find places again for the LUTs of the two clocks of the ADC:
    they are 0.28 to 0.98 ns apart now, and were 0.01 ns.
    Then choose a seed for a scope.
  - Have the firmware work the amplitude and the offset into the table, and load the design into a scope.
  - What a 2C model can show is the test signal, bit 0 of the table: the DAC needs a 2D model.
    Somebody else with one has to try it: write down what to do and what to look at in a file of its own in hantek2xx2-fw, once the firmware can do it.
- Load `gateware/first.v` into the SRAM over JTAG: "Loading the first design over JTAG" in [gateware/README.md](gateware/README.md).
  Write down what was seen there and in `docs/jtag.md`.
