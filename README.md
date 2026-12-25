# hantek2xx2-gw

Towards an open gateware for the FPGA of the Hantek 2C42, 2C72, 2D42 and 2D72 handheld scopes, a Lattice LCMXO2-1200HC, and the tools to look into the one that Hantek made.
The open firmware for the processor of these scopes is [hantek2xx2-fw](https://github.com/anarsoul/hantek2xx2-fw), where this was started.

There is no gateware for the scope here yet, only a trial that shows what the open tools can do and three designs to load into a scope:
a first one that keeps the board quiet and does nothing else, a second one that takes a capture without a trigger, and a third one, which has the captures, the trigger and the generator that the firmware needs.
All three were loaded into the SRAM of a 2C72, by the firmware, and with the third, before it had the table of the generator, the scope measured as with Hantek's design.
No program here writes to a device.

- [gateware/](gateware/README.md): the designs, how they are built with yosys, nextpnr and prjtrellis, how one is loaded without writing the flash, and what was found.
- [xo2/](xo2/README.md): a program that reads a decoded configuration of the FPGA, follows its routing and runs its logic on the computer.
- `tools/xo2unpack.py`: decodes a bitstream into the `.config` text of prjtrellis, which `xo2/` reads:
  `tools/xo2unpack.py fpga-config.bin --db prjtrellis-db > fpga.config`.
- `tools/adcdelay.py`: prints the delays to the ADC and from it, and to the DAC, in a build of `gateware/third.v`; `gateware/test.sh` runs it.

Both need the [database of prjtrellis](https://github.com/YosysHQ/prjtrellis-db).
Hantek's configuration is not in this repository.
How to read a copy of it out of a scope is in [docs/fpga.md](https://github.com/anarsoul/hantek2xx2-fw/blob/main/docs/fpga.md) of the firmware.

A file named here as `docs/...` or `src/sim/fpga.rs` is one of hantek2xx2-fw, also in the comments of the source: the description of the hardware is there.
The history up to "Check the trial gateware from the command line" is that of these files in hantek2xx2-fw, so its messages name other files of that repository too.

## License

GPL-3.0-or-later, see [LICENSE](LICENSE).
