# hantek2xx2-gw

An open gateware for the FPGA of the Hantek 2C42, 2C72, 2D42 and 2D72 handheld scopes, a Lattice LCMXO2-1200HC, and the tools to look into the one that Hantek made.
The open firmware for the processor of these scopes is [hantek2xx2-fw](https://github.com/anarsoul/hantek2xx2-fw), where this was started.

## State

The gateware is the third design, `gateware/third.v`.
It has the captures, the trigger and the generator that the firmware needs, and takes the place of Hantek's design until the power is turned off.
**It is experimental**, and was tried on two scopes only:

| Scope | What was seen |
| --- | --- |
| 2C72 | It measures as with Hantek's design; an hour with settings in a random order, with the release `v20261226`. |
| 2D42 | The generator works, with the release `v20261225`. |
| 2C42, 2D72 | Not tried. |

With the release `v20261226` about one load in a hundred did not start on the 2C72, and the next one did.
The design here waits for its PLL and turns its SPI on again since then: 626 loads in a row were good on the same scope.
It was not tried with a signal yet.

What differs from Hantek's design is under "The third design" in [gateware/README.md](gateware/README.md).

Every build of the firmware has the gateware in it, but does not use it by default.
With the setting `Open gateware` at `On` the firmware loads it into the SRAM of the FPGA each time the scope is turned on.
The bitstream is `third.bit` of the [releases](https://github.com/anarsoul/hantek2xx2-gw/releases).
**It is for the SRAM only, never for the flash**: writing it there erases Hantek's design, and can erase the calibration of the factory with it.
No program here writes to a device.

## What is here

- [gateware/](gateware/README.md): the designs, how they are built with yosys, nextpnr and prjtrellis, how one is loaded without writing the flash, and what was found.
  Before the third design there are a trial of the tools, which is not for a scope, a first design that keeps the board quiet and does nothing else, and a second one that takes a capture without a trigger.
- `gateware/tools.sh`: builds the tools in the versions that give the same bitstream as in CI.
- `gateware/test.sh`: builds the designs and checks their clocks and, with `xo2`, what they do.
- [xo2/](xo2/README.md): a program that reads a decoded configuration of the FPGA, follows its routing and runs its logic on the computer.
- `tools/xo2unpack.py`: decodes a bitstream into the `.config` text of prjtrellis, which `xo2/` reads:
  `tools/xo2unpack.py fpga-config.bin --db prjtrellis-db > fpga.config`.
- `tools/adcdelay.py`: prints the delays to the ADC and from it, and to the DAC, in a build of `gateware/third.v`; `gateware/test.sh` runs it.
- `tools/semlines.py`: puts each sentence of a Markdown file on a line of its own, and checks that in CI.
- [PLAN.md](PLAN.md): what is to be done.

`xo2` and `tools/xo2unpack.py` need the [database of prjtrellis](https://github.com/YosysHQ/prjtrellis-db); `gateware/tools.sh` gets it too.
Hantek's configuration is not in this repository.
How to read a copy of it out of a scope is in [docs/fpga.md](https://github.com/anarsoul/hantek2xx2-fw/blob/main/docs/fpga.md) of the firmware.

A file named here as `docs/...` or `src/sim/fpga.rs` is one of hantek2xx2-fw, also in the comments of the source: the description of the hardware is there.
The history up to "Check the trial gateware from the command line" is that of these files in hantek2xx2-fw, so its messages name other files of that repository too.

## License

GPL-3.0-or-later, see [LICENSE](LICENSE).
