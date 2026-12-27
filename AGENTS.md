# AGENTS.md

Guidance for coding agents (Claude Code and others) in this repository.
`CLAUDE.md` is a symlink to it.

## What this is

See [README.md](README.md).
The firmware and the description of the hardware are in hantek2xx2-fw, <https://github.com/anarsoul/hantek2xx2-fw>, usually checked out beside this one:
`docs/...` here is a file there.
`docs/fpga.md` has the registers, the pins and the clocks of the FPGA, `docs/quirks.md` what its link needs, `docs/jtag.md` the pads on the board.

## Commands

- `cd xo2 && cargo test && cargo clippy --all-targets && cargo fmt --check`.
- `cd xo2 && cargo run --release -- --help`: the commands of `xo2`, see [xo2/README.md](xo2/README.md).
- `tools/xo2unpack.py`: decodes a bitstream into the `.config` text that `xo2` reads.
- `gateware/tools.sh FOLDER`: builds yosys, nextpnr and prjtrellis for it, in the versions that give the same bitstream as in CI.
- `gateware/test.sh DB SEED...`: builds the designs of `gateware/` with these seeds of nextpnr and checks the clocks and, with `xo2 trial`, `xo2 first`, `xo2 second` and `xo2 third`, what they do.
  See "Checking it" in `gateware/README.md`.
- `tools/adcdelay.py`: the delays to the ADC and from it, and to the DAC, in a build of `gateware/third.v`, printed by `gateware/test.sh` too.
- `tools/semlines.py`: the line breaks of Markdown, see below.

CI (`.github/workflows/build.yml`) runs the formatter's check, clippy and the tests of `xo2/`, and `tools/semlines.py --check 400`.
`.github/workflows/gateware.yml` builds the gateware with the tools of `gateware/tools.sh` and runs `gateware/test.sh`;
it compares the third design with `gateware/third.sha256`, and makes a release of it for a tag `v` and the date.
Tag only what the user says: hantek2xx2-fw takes the bitstream for a scope from the release.

## Things that can brick a scope

The port of the FPGA that reads its calibration, PB4 of the processor, can also erase its configuration.
Putting one back on an erased FPGA was never tried: treat an erase as the end of the device.

- No program here writes to a device or erases anything.
  Ask the user before adding one that does.
- **One exception, allowed on 2026-12-24: the erase of the SRAM alone, `0e 01`, to load a gateware into the SRAM**, over JTAG or over the SPI port.
  - Only after `c6 00`, never after `c6 08` or `74 08`, and with the bytes as constants.
  - No other bit in the operand of `0e`, and none of `70`, `c9`, `e4`, `f8` and `ce` as a command.
  - With `openFPGALoader` only `-m` and a `.bit` file: `-f` erases and writes the flash, and a `.jed` file goes there even with `-m`.
  - Only the user loads a scope, or says so for that one load.
- `0e 01` erases the SRAM, `0e 04` the configuration flash, `0e 08` the UFM with the calibration of the factory, and `0e 02` the feature row:
  they differ in a bit.
  What was found about loading the SRAM is in `gateware/README.md`; over SPI the firmware does it with its setting `Open gateware`.
- Keep `SLAVE_SPI_PORT` `ENABLE` in every design: without it the port does not answer after the design is loaded.
- **The registers `70` to `75` of the EFB are its port to the same flash [G]**, by Lattice's map, and a design reaches them over Wishbone, without PB4.
  Give the Wishbone master of a gateware its addresses as constants, those of the SPI slave (`54` to `5d`) and of what else it needs, and never an address that comes over the SPI.
  `gateware/spi.v` does so, and `xo2 trial`, `xo2 first`, `xo2 second` and `xo2 third` check it.
  Hantek's design takes one from the command `c8`, which the firmware sends for the divider of the clock only:
  a gateware takes `c8 07` as that divider and nothing else after `c8`.
- The calibration of the factory and the serial number are in the UFM of each device and nowhere else for certain:
  nothing here may put a UFM of its own into a bitstream for a scope.
- See "Not erasing the FPGA" and "The clocks of the FPGA" in `docs/fpga.md`.

## Rules

- A gateware (`gateware/`) is written for the speed grade `-4`, the slowest of the MachXO2 HC, which the FPGA of a 2C72 has by its marking (`docs/jtag.md`):
  - Give nextpnr the device `LCMXO2-1200HC-4TG100C`, never a faster grade.
  - Keep the logic between two flip-flops short, and split adders, comparisons and wide multiplexers over several clocks.
    At 250 MHz that is one LUT of 4 inputs, with no carry chain and no function of 5 inputs, which yosys makes of two LUTs:
    see the generator of `gateware/trial.v`.
  - Every clock passes at its frequency with several values of `--seed`, and with some margin: the delays of nextpnr are estimates.
    Do not use `--timing-allow-fail`, which hides a clock that does not pass.
  - nextpnr gives a path from one clock to another as "Max delay" and does not say whether it passes:
    take such a signal through a synchronizer, and a number of more than one bit as one that stands still while a synchronized bit tells of it.
    The clocks of the PLL are not in step with each other on the chip: nextpnr takes them to the global nets over ordinary routing.
  - Run `gateware/test.sh` with several seeds after a change, and extend `xo2/src/trial.rs`, `xo2/src/first.rs`, `xo2/src/second.rs` or `xo2/src/third.rs` with what the gateware is to do.
    The simulation knows no delays, so it says nothing about the timing.
- The firmware of hantek2xx2-fw is the other side of the registers:
  keep their numbers, their bytes and the framing (`a8`, `a0`, `a4`, `c8`, `50`) as `docs/fpga.md` has them.
  It sends every write twice, except the start, register `17`: a second write of the same value has to change nothing.
  A register that Hantek's design does not have needs a way for the firmware to tell the two designs apart, as the version in register `05`.
- A design for a scope never leaves the select of an input stage undriven, and never holds bit 0 or 3 of what it sends there:
  they are the coils of a relay, made for pulses of 50 ms (registers 00 and 01 in `docs/fpga.md`).
  A design that takes these bytes from the firmware takes the coils back by itself if the firmware does not, as `gateware/board.v`.
- Take the pin of a pad on the top or the bottom edge from `docs/jtag.md` or from what `xo2 trace` prints of the result:
  `iodb.json` of prjtrellis counts the columns from 0, so its column 9 is `PT10`.
- Hantek's configuration and what is decoded from it are not committed, they are Hantek's.
- What `xo2` prints of Hantek's configuration stays as it is after a change of the simulation, unless the change is about that:
  compare `trace`, `sim`, `cdc --all` and `select` before and after.
- Mark what is guessed with **[G]**, and what is read from a configuration or a program with **[C]** where it matters.
  Nothing was seen on a device unless the text says "seen on a device"; say in commit messages whether something was run on one or only in `xo2/`.
- Keep the documents in step with the code, in the same commit as the change:
  - [README.md](README.md) when a program or a design is added, removed or does something else, when a scope is tried, and when a release or the way to load it changes.
    Read its "State" again as a whole and correct what is no longer true, do not only add to it.
  - [gateware/README.md](gateware/README.md) when the build, the check or what a design does changes, something is seen on a scope, or something is found out about the tools.
  - [xo2/README.md](xo2/README.md) when a module or a command of `xo2` is added or changes what it does; its `--help` is in `xo2/src/main.rs`.
  - The top of `xo2/src/sim.rs` when something more is modelled, or differently.
- Comments refer to the documents by file and section name, those of hantek2xx2-fw too: keep the references in step when either side moves.
- Keep `.github/workflows/build.yml` in step when a check or a program is added.
- After a change of the third design or of the tools choose the seed for a scope again, and put it and the SHA-256 into `gateware/third.sha256`.
  Keep `gateware/RELEASE.md`, the text of the releases, in step with what was tried on a scope.
- Write plain technical English in what `xo2` prints and in the documents, as in the manual of an instrument:
  an idea a sentence, numbers with a unit and a space ("250 MHz"), and in an error what is wrong and what to do.
- When a register, a pin or a clock of Hantek's design is found out, it goes into `docs/fpga.md` of hantek2xx2-fw.
- [PLAN.md](PLAN.md) lists what is to be done: take an entry out when it is done.

## Line breaks in Markdown

In every Markdown file, each sentence goes on a line of its own, so that a diff shows the sentences that changed and not a whole paragraph.
A long sentence is broken after a `;` or a `:` between its parts, not inside parentheses or a code span.
Do not wrap at a fixed width: a word added at the start of a paragraph would move every line after it.
A continuation line in a list item is indented as the text of the item, and never starts with `-`, `+`, `*`, `>`, `#` or a number and a dot, which would start another block.
Tables stay one row to a line.
No line of a paragraph or a heading has more than 400 characters: split a longer sentence into several.
Before every commit that changes a Markdown file, run the check that CI runs, and commit only when it prints nothing:
`tools/semlines.py --check 400 $(git ls-files '*.md' ':!CLAUDE.md')`.
Where it names a file, run `tools/semlines.py <file>` and check again.
`tools/semlines.py` does this to a file without changing what Markdown renders;
check a large change with `git diff --word-diff`, which should show no changed word.
