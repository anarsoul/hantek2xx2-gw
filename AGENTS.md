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
- `gateware/test.sh DB SEED...`: builds the trial gateware with these seeds of nextpnr and checks the clocks and, with `xo2 trial`, what it does.
  See "Checking it" in `gateware/README.md`.
- `tools/semlines.py`: the line breaks of Markdown, see below.

CI (`.github/workflows/build.yml`) runs the formatter's check, clippy and the tests of `xo2/`, and `tools/semlines.py --check 400`.
It does not build the gateware: it has neither the patched nextpnr nor the database.

## Things that can brick a scope

The port of the FPGA that reads its calibration, PB4 of the processor, can also erase its configuration.
Putting one back on an erased FPGA was never tried: treat an erase as the end of the device.

- No program here writes to a device or erases anything.
  Ask the user before adding one that does.
- `0e 01` erases the SRAM, `0e 04` the configuration flash, `0e 08` the UFM with the calibration of the factory, and `0e 02` the feature row:
  they differ in a bit.
  What was found about loading the SRAM is in `gateware/README.md`; it is to be tried on another board first.
- Keep `SLAVE_SPI_PORT` `ENABLE` in every design: without it the port does not answer after the design is loaded.
- See "Not erasing the FPGA" in `docs/fpga.md`.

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
  - Run `gateware/test.sh` with several seeds after a change, and extend `xo2/src/trial.rs` with what the gateware is to do.
    The simulation knows no delays, so it says nothing about the timing.
- What `xo2` prints of Hantek's configuration stays as it is after a change of the simulation, unless the change is about that:
  compare `trace`, `sim`, `cdc --all` and `select` before and after.
- Mark what is guessed with **[G]** and say what was only simulated: nothing was seen on a device unless the text says so.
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
