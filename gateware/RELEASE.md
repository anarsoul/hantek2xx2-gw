`third.bit` is the gateware for the FPGA of the Hantek 2C42, 2C72, 2D42 and 2D72, an acquisition and a signal generator in place of Hantek's design, for the firmware [hantek2xx2-fw](https://github.com/anarsoul/hantek2xx2-fw).
Every build of the firmware has a copy of a release in it, whose SHA-256 its CI checks, but does not use it by default:
it loads it each time the scope is turned on if its setting `Open gateware` is `On`.

- **It is for the SRAM of the FPGA only**, where it is until the power is turned off.
  Written to the flash it takes the place of Hantek's design, and an erase there can take the factory calibration with it.
  With `openFPGALoader` that is `-m`, and never `-f`.
- **It is experimental.**
  Read "Loading the SRAM" in `docs/fpga.md` of the firmware before you load it.
- What it was seen to do on a scope, and which commit was tried, is in "The third design" in `gateware/README.md`.
  The generator with its DAC works on a 2D42, with the release `v20261225`; it was not tried on a 2D72.
  Since that release the pads of the clocks of the ADC have the drive and the slew rate of Hantek's design, which was tried on a 2C72 only, an hour of it with settings in a random order with the release `v20261226`.
- **The start of the design is a new one.**
  With the release `v20261226` about one load in a hundred did not start on a 2C72.
  Now the design waits for its PLL, and turns its SPI on again if it is off: 626 loads in a row were good.
  Its seed is a new one too, so the delays to the ADC are not those of the releases before, but there was no wrong code on a 2C72 at any clock, with its test signal at either channel.

GitHub Actions built it from the sources of this tag, with the tools of `gateware/tools.sh`, and checked it with `gateware/test.sh`.
Its SHA-256 is the one in `gateware/third.sha256`.
