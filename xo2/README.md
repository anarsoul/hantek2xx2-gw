# xo2

    cargo run --release -- trace fpga.config --db prjtrellis-db

`--help` lists the commands and the steps of `run`.

`xo2` reads a decoded configuration of the MachXO2-1200, the `.config` text of `tools/xo2unpack.py`, with the database of prjtrellis, and is how "The pins of the FPGA" and "The clocks of the FPGA" in `docs/fpga.md` were found out.
Hantek's configuration is not in the repository: the program takes the file of the user.
It is not the model of the FPGA of the virtual device, `src/sim/fpga.rs`, which is written by hand from the documents.

- `design.rs`: the tiles of the configuration and their nets.
  A wire is a row, a column and a name;
  `wire` gives the wire that a tile means by a name of the database, with the four things that prjtrellis leaves out:
  the span wires that turn back at the edge of the chip, the secondary nets, the primary clocks and the input of a pad by way of its register block, which the designs of nextpnr use.
  `Design::source` goes from a wire back to the one that nothing drives, `Design::routed` tells whether a set bit is on that way, `Design::pads` lists the pads with a type.
- `sim.rs`: the netlist of a design and its run.
  The cells of logic (LUT, carry chain, the read of the RAM of a tile, the muxes of a slice) are put in an order in which each one comes after those that feed it.
  A change of a signal marks the cells that read it, and only those are worked out again.
  What has a clock (flip-flops, the write of a RAM, the ports of a block RAM, the Wishbone port of the EFB) is kept by the edge of its clock:
  all of an edge take their inputs first, then change what they drive.
  A step is 2 ns, half a period of the fastest clock of the PLL; which output of the PLL a primary clock is, `Design::source` tells.
  `Oddr` is the register of an output pad for both edges of its clock, as the clocks of the ADC and of the DAC have it in Hantek's configuration.
  `Divided` is CLKOS, whose divider the design can change through the EFB, as `c8 07` does, if it has `PLL_USE_WB` `ENABLED`.
  `Sim::lock` is LOCK of the PLL, and `Sim::scramble` puts the flip-flops of CLKOS2 at any levels.
  `Sim::spi`, `Sim::write` and `Sim::read` are the processor's side, a byte at a time through the EFB; `Sim::frame` writes down chosen pads at every change.
  The top of the file lists what is modelled and from where.
- `blocks.rs`: the SPI slave of the EFB behind its Wishbone port, and the block RAM with its widths.
  `Efb::off` turns the SPI off, and `lost` and `mute` give it faults: writes that turn it on and do nothing, and cycles without an acknowledge.
- `pins.rs`: `trace`, what each pad is routed to, and `run`, the writes of the registers and the captures behind the table of the pins.
- `cdc.rs`: what crosses between the clocks.
  `Cdc::new` takes the netlist of a `Sim`: everything with a clock is a sink, and each of its inputs is followed back through the cells of logic to its leaves, the outputs of other things with a clock and the pads.
  A leaf whose clock is not that of the sink crosses, and `Cdc::taken` says how:
  by a synchronizer (alone on the D of a flip-flop whose output goes to flip-flops of the same clock without logic), alone on a D, or otherwise.
  A flip-flop without a clock, or with nothing on its output, is left out.
  So are the registers of the pads: what crosses to them is not listed.
  `Cdc::watch` runs the design as the processor does and notes when each flip-flop changes, which names the registers in what `Cdc::print` and `Cdc::about` print.
  `select` is the experiment with the chip select: `Sim::copy` gives chosen flip-flops a copy of a pad, which `transfer` moves a clock after the pad on one edge.
  `divider` shows which register of the EFB the command `c8` writes.
  It knows no delays.
- `run.rs`: `run`, the steps of the command line (transfers, levels of pads, waits) with any configuration that has the chip select on `PB4C`.
- `capture.rs`: `capture`, one capture of Hantek's design with a signal on the pads of the ADC, given as codes over the clocks.
  It prints the status as it changes, registers 01, 03 and 0c, the samples, and at which of them the signal passes the level.
  `Sim::feed` puts the signal on the pads after every clock of the capture, also during a transfer.
  With `tick=` a faster signal takes the place of the 3815 Hz that the auto sweep counts (`Sim::hold`):
  the wait of an auto sweep would take many minutes to run.
  `c807=` sets the divider of CLKOS (`Sim::divide_clkos`), and the clocks of the signal are those of CLKOS.
- `trial.rs`: `check`, whether the configuration made of `gateware/trial.v` does what it should.
  `port_stays` tells whether a design keeps the configuration port on, `SLAVE_SPI_PORT` `ENABLE`: `first.rs`, `second.rs` and `third.rs` ask it too.
  Its parts run on threads, each with a `Sim` of its own; `gateware/test.sh` builds the designs and calls both checks.
- `first.rs`: `check`, whether the configuration made of `gateware/first.v` does what it should:
  the frames to the input stages from the first clock on, the offsets, the pads that stay low, the version, and that it drives no other pad.
  Its parts run as those of `trial.rs`, by `trial::run_parts`.
  Both check with `trial::addresses` that the design uses no register of the EFB but those of the SPI slave.
- `second.rs`: `check`, whether the configuration made of `gateware/second.v` does what it should:
  the captures of a ramp that the ADC gives by the clock on its pad, those of the pattern, the clock of the ADC, the offsets, what bit 2 of register 16 gives the input stages, and with `first.rs` the input stages and the pads that stay low.
- `third.rs`: `check`, whether the configuration made of `gateware/third.v` does what it should so far:
  the clocks of the ADC with each divider that `c8 07` writes and each value of register `0e`;
  the status and the addresses after captures in every mode, with many counts and dividers, round the ring and at four speeds of the clock;
  every sample and the place of the edge in captures of random signals with random settings, against the rules of Hantek's comparator;
  a start from every state, reads while a roll runs, and registers written in part or twice;
  the wait of an auto sweep;
  the start with a late LOCK, with the SPI off, with cycles that the EFB does not acknowledge, and from random states;
  the frames of the input stages for every byte, the coils of the relays when nobody takes them back, the offsets with values written at any place of a period, the generator at every clock:
  its frequencies and the changes of them, its table with every bit, cut short, too long and written while it is read, the clock of the DAC, and what turns the output on;
  that no other register of the EFB can be written with `c8`, that the PLL has its port on (`PLL_USE_WB`), and that it drives no other pad.
- `main.rs`: the command line, `xo2 trace`, `xo2 sim`, `xo2 cdc`, `xo2 select`, `xo2 capture`, `xo2 run`, `xo2 trial`, `xo2 first`, `xo2 second` and `xo2 third`.

The first version was in Python (`tools/xo2trace.py`, `tools/xo2sim.py`).
For the configuration of the 2C72 this one prints the same as those, in 1.8 s where they took 299 s.
