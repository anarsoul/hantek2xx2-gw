# A gateware of our own: a trial of the tools and the first designs

What it takes to write a configuration for the FPGA of the scope in place of Hantek's.
Started on 2026-12-23.
`first.v`, `second.v` and `third.v` were loaded into the SRAM of a 2C72, by hantek2xx2-fw, and `third.v` into that of a 2D42 too;
the trial into none, and no program in this repository writes the FPGA.

## What is here

- `trial.v`, `trial.lpf`: a design that uses what a gateware for the scope needs.
  The PLL with its four outputs (250, 125, 62.5 and 250 MHz from 25 MHz), the EFB with its SPI slave and a Wishbone master for it, a block RAM written on one clock and read on another, registers with the framing of Hantek's (`a8`, `a0`), and a phase accumulator and a pulse train at 250 MHz.
  It is not a gateware for the scope: do not load it into one.
  It does not drive the input stages, see "The first design".
- `first.v`, `first.lpf`: the first design to load into a scope, see "The first design".
- `second.v`, `second.lpf`: a capture of channel 1 without a trigger, see "The second design".
- `third.v`, `third.lpf`: the acquisition for the firmware, see "The third design".
- `capture.v`: the capture of the third design, with its trigger and the ring of samples.
- `board.v`: the input stages, the offsets and the test signal of the third design.
- `spi.v`: the EFB with its SPI slave and the framing of the registers, used by all four, and for the third the divider of CLKOS, `c8 07`.
- `nextpnr-efb.patch`: what nextpnr lacks for the EFB, see below.
- `nextpnr-oddr.patch`: what nextpnr lacks for `ODDRXE`, the register of an output pad for both edges of the clock, see below.
  It is applied after the other one.
- `oddrxe.v`: that primitive as a black box, as yosys has none for the MachXO2.
  Only the third design of the branch `oddr` uses it.
- `tools.sh`: builds yosys, nextpnr with these patches, and prjtrellis with its database, from the sources of fixed versions, see "Building it".
- `test.sh`: builds the four designs with the seeds that it is given and checks each result, see "Checking it".

## Building it

`gateware/tools.sh target/tools` builds the tools into `target/tools`, once, in some two hours of a processor, and then

    PATH=$PWD/target/tools/bin:$PATH gateware/test.sh target/tools/share/trellis/database 1

builds the designs and checks them, see "Checking it".
**The versions of the tools are fixed there**: with yosys 0.72 in place of 0.66 the netlist is another one, and with it what a seed gives.
With the tools of `tools.sh` the third design of the tag `v20261226` with the seed 16 is the bitstream that was loaded into a 2C72, to the byte.

By hand it is yosys, nextpnr-himbaechel with the patches, and `ecppack` of prjtrellis with a database that has the MachXO2 (`--db`):

    yosys -q -p "synth_lattice -family xo2 -top top -json trial.json" spi.v trial.v
    nextpnr-himbaechel --device LCMXO2-1200HC-4TG100C --json trial.json \
        -o lpf=trial.lpf -o textcfg=trial.config
    ecppack --db prjtrellis-db --compress trial.config trial.bit

The same with `first` in place of `trial` for the other design.

Then, to run it on the computer as Hantek's configuration is run:

    tools/xo2unpack.py gateware/trial.bit --db prjtrellis-db > trial2.config

and `xo2 run` or `xo2 trial` on `trial2.config`.
`xo2 sim` asks for the pads of Hantek's design and does not run the trial.

## Checking it

    gateware/test.sh prjtrellis-db 1 2 3 4 5 6

builds the four designs with each of these values of `--seed`, four at a time (10 minutes for these six with 12 processors), and ends with 1 if a clock does not pass or `xo2 trial`, `xo2 first`, `xo2 second` or `xo2 third` finds a fault.
`DESIGNS=first` builds only that one, and `JOBS` sets how many are built at a time.
The bitstream of `first` with the seed 1 is `target/gateware/first-1.bit`.
`NEXTPNR` names nextpnr if it is not in the `PATH`, and `CHIPDB` its file `chipdb-LCMXO2-1200.bin` if it does not find that.
CI runs it (`.github/workflows/gateware.yml`), the third design with the seed for a scope and the others with the seed 1, and checks the SHA-256 of the third against `gateware/third.sha256`.
After a change of the design or of the tools that file is to have the new one, and the name in it the seed.
For a tag as `v20261225`, on a commit of `main`, it makes a release with that bitstream as `third.bit` and the text of `gateware/RELEASE.md`;
hantek2xx2-fw takes it from there.

`xo2 trial` checks what is under "What was found" of the registers, the block RAM, the generator and the pulse train; the simulation knows no delays.
`xo2 first` checks what is under "The first design", `xo2 second` what is under "The second design", and `xo2 third` what is under "The third design".

`xo2 run` does the steps of its command line with any configuration that has the chip select on `PB4C`, Hantek's too:

    $ xo2 run trial2.config --db prjtrellis-db a80311223344 a003a0+4 'PL3A?'
    a80311223344: ff ff ff ff ff ff |
    a003a0+4: ff ff ff | 11 22 33 44
    PL3A? 1

The bytes before the `|` came back with those that were sent, the ones after it were read; `xo2 --help` has the other steps.

## What was found

- **The open tools are enough.** yosys 0.66, nextpnr 0.11.1 (commit `3e606a97`) and prjtrellis place, route and pack the trial.
  `tools/xo2unpack.py` decodes the result with no bit that the database does not name, and `xo2/` runs it:
  the trial answers a read of register 05 over the SPI of the EFB.
- **nextpnr knows the EFB as a block but cannot use it.**
  Its database has the block and its pins, but the code has no timing class for its ports and its bitstream writer stops at it.
  `nextpnr-efb.patch` adds both, four lines.
  The EFB has no bits of its own in the configuration: its pins are fixed connections, and Hantek's configuration has none for it either. yosys has no `EFB` for the MachXO2:
  `trial.v` declares it as a black box, with the names of the pins that nextpnr has.
- **nextpnr does not know the registers of the pads.**
  Its database has their blocks, `IOLOGIC`, but the code puts nothing into them.
  `nextpnr-oddr.patch` adds `ODDRXE`, for a pad with a place that is always an output, and its clock comes from the global net alone.
  - A small design with it at `PR5A`, `PT9B` and `PR9C` has the settings of the block and of the pad that Hantek's configuration has there, but for the inverted reset at `PR9C`.
    Pads of the other edges were built and decoded too.
    `xo2` runs these registers, but which half of the clock gets `D0` is a guess there.
    On a 2C72 the third design works with them, see "On a scope" in "The third design".
  - The database has no delays of these blocks: nextpnr takes their setup and hold as 0, and does not tell when the pad changes.
  - The database has one bit for `CLK` and `INV` of `CLKOMUX`, and `tools/xo2unpack.py` prints it as `INV`:
    that does not say that the clock is inverted, in Hantek's configuration neither.
- **The SPI of the EFB has to be turned on by the design.**
  Hantek's stream has a command `72` that prjtrellis does not know, with the start values of the registers `54` to `5d` of the EFB, `80` in `55` among them ("Decoding the configuration" in `docs/fpga.md`).
  `ecppack` does not write it.
  The designs here write `80` to register `55` over Wishbone after the start instead, and again while its high bit is not set.
- **Only the chip select goes through the routing.**
  Hantek's design routes the pad `PB4C` to the pin `SPISCSN` of the EFB and to its logic, and nothing to the clock and the data of the SPI:
  those are the pins of the configuration port, which the EFB has by itself while `SLAVE_SPI_PORT` is `ENABLE`.
  The trial does the same.
  A first try with the clock and the data as pads of the design was routed too, and was not run.
- **A byte for the SPI is sent two bytes later.**
  In `xo2/`'s model of the EFB, what the design writes to the register `59` after a byte came in goes out with the byte after the next one.
  This is why a read has a byte that is ignored after the register.
- **The package cannot be told from the pads.**
  The 50 pads that Hantek's design uses are all in the TQFP100, the TQFP144 and the csBGA132.
  The trial names the pins of the TQFP100; the configuration is the same for the three, as it has pads and not pins.
  The chip of a 2C72 is marked `LCMXO2-1200HC-4TG100C`, the TQFP100 (`docs/jtag.md`).
- **250 MHz takes one LUT between two flip-flops.**
  At the speed grade `-4`, which the chip of a 2C72 has by its marking, the generator of the trial reaches 259 to 321 MHz with six values of `--seed`, five of them above 300 MHz.
  It was 263 to 289 MHz until the carry of the pulse train was made a LUT of its own:
  yosys had made it of two LUTs in a row, to share one, and with another placement that gave 230 MHz.
  What was tried for the phase, before that:

  | The phase, 32 bits | MHz |
  |---|---|
  | One adder, with a number from another clock | 168 to 183 |
  | 8 parts of 4 bits, a carry chain in each | 200 to 222 |
  | 16 parts of 2 bits, functions of 5 inputs | 204 to 231 |
  | 32 parts of a bit, functions of 3 inputs | 263 to 289 |

  By nextpnr's estimate a way from one LUT to the next takes up to 2 ns of the 4, and into a carry chain and out of it 1.6 ns.
  Bit k of the phase is k clocks behind bit 0, and a new step reaches it k clocks later too, so the frequency changes from one clock to the next.
  This costs flip-flops: 66 of them bring the top 12 bits together again.
- **The generator works** in `xo2/`: with nine steps the pads of the DAC are the top 12 bits of a phase of 32 bits at every clock, and a change of the step is one clean change.
  The pulse train is low for the value plus one of 65536 clocks, as Hantek's, for 17 values, and no period is made of two values.
- **A number crosses to 250 MHz while it stands still.**
  The registers `18` (the step, 4 bytes) and `0a` (the pulse train, 2 bytes) are kept in flip-flops at 62.5 MHz.
  A clock after the last byte a bit changes, goes through a synchronizer, and the number is taken then.
- **The clocks are not in step with each other on the chip.** nextpnr takes the outputs of the PLL to the global nets over ordinary routing, where Hantek's design has the direct ways.
  `xo2/` has their edges together, so it does not show a fault that comes from this.
  It also had the primary clocks fixed as Hantek's design has them; now it follows each back to its output of the PLL.
- **The registers of the trial work** in `xo2/`: 30 read back what was written, register 05 the version and register 10 the block RAM, with six values of `--seed`, also after writes of 1 to 3 bytes.
  They read as zero at first, by two faults of `xo2/`, and `trial.v` had one of its own:
  - nextpnr takes every input to the logic by way of the register block of its pad (`INDDx`), as the database of prjtrellis has one bit for `JQn` from `JDIx` and for `JDIx` from `INDDx`.
    Hantek's configuration has that bit on no pad, and `xo2/` did not know the way:
    all inputs of the trial read 0, the chip select among them, and no frame ended.
    That `INDDx` follows the pad is taken from the names **[G]**, and whether the way adds a delay was not looked at.
  - `xo2/` wrote the RAM of a tile on every clock, as Hantek's design does, and did not look at the write enable.
  - `trial.v` answered a byte late.
- **The clock of the registers has a margin.**
  With a step of the frame on each clock it reaches 86 to 99 MHz at the grade `-4`, for 62.5 MHz. yosys makes a shifter of a byte written into a number by an index, `step[8 * at +: 8]`, and that alone took it down to 50 MHz.
- **The chip select goes through a synchronizer**, which Hantek's design leaves out ("The clocks of the FPGA" in `docs/fpga.md`).
  A frame begins at its falling edge, and its rising edge resets nothing: the last byte of a write is still in the EFB then.

- **yosys takes the EFB out of a design whose registers reach no pad.**
  It does not know that the EFB drives MISO by itself.
  `spi.v` has `keep` on it.

## The first design

`first.v` keeps the board quiet and shows that it runs, nothing else: no capture, no trigger, no generator, and a write of any register changes nothing.
In `xo2/` it does all that is below, with six values of `--seed`; its clock of 62.5 MHz reaches 139 to 160 MHz.

- **The input stages** get the byte `f0`, DC and GND, every 131 us, the first time some 3 us after the start.
  The bits 0 and 3, the coils of the relay, are never set.
  The frame is as Hantek's: bit 7 first, 128 ns a bit, the clock low for 64 ns before the select goes up.
  **[G]** While the FPGA has no design the select is not driven, and where the design starts its edge can take what is in the shift registers, a coil too:
  the first frame ends that after 3 us.
  A load that is cut short leaves the pads undriven; turn the scope off then.
- **The offsets** of both channels, pins 3 and 2, are high for half of the time, near the middle, at 7629 Hz.
  Hantek's design has 3815 Hz there: this tells from outside which of the two runs.
- **Low all the time**: the two clocks of the ADC, the two switches of a channel on both halves, and `PR8C`, as Hantek's design has them with the channels and the generator off.
- **Not driven**: `PR8A` and `PB9B`, as there, and the DAC of the generator with its clock, which a 2C does not have.
  The design is for a 2C; on a 2D it was not thought through.
- **Register 05** reads `47 57 01 00 00 00 f1 00`, "GW" and the number of the design; Hantek's begins with `02 00`.
  Every other register reads 0.

## The second design

`second.v` takes a capture, to find out on a device whether the clock of the ADC, the moment its data is taken, the memory and the read of the samples are right.
All below is from `xo2/`, with six values of `--seed`, unless it says that it was seen on a device.
Its clock of 125 MHz reaches 171 to 204 MHz and that of 62.5 MHz 101 to 106 MHz.

- **The input stages** get one of two constant bytes, by bit 2 of register `16`:
  `f0`, GND, as in the first design and from the start on, or `90`, DC and the gain of 500 mV/div.
  Neither has a coil of the relay, so the relay stays where the firmware left it:
  the gain is that of 500 mV/div only if the scope was at 500 mV/div or more before the load, and that of 10 mV/div otherwise.
- **The pads** that are low or not driven are as in the first design.
  The one more pad that is not low is `PR5A`, the clock of the ADC of channel 1, 125 MHz all the time.
- **A capture** begins with a write of register `17` and has 6144 samples of channel 1 at 125 MS/s, one a byte from address 0 on, with no trigger and no divider.
  Register `00` is `0c` while it is taken and `32` when it is complete, register `03` is 0 then, as the ring is full, and `a4 01` reads the samples:
  all as Hantek's.
  Hantek's design has the samples of one channel in the same order in `xo2 capture`.
- **The offsets**, registers `0a` and `0c`, are as Hantek's, 3815 Hz, but in steps of 2.
  At GND they do not move the trace, as the ADC is off the amplifier there; with `90` they do.
- **Register `16`** is not one of Hantek's:
  - Bit 0 inverts the clock of the ADC.
    The simulation does not know the delays from the clock to the data, 8 ns being the period, so which of the two is right is to be seen on a device:
    both are, see below.
    **[G]** Wrong bits show where the codes go through a power of 2, as 127 and 128, with codes far from both.
  - Bit 1 writes a pattern in place of the ADC, `a[7:0] ^ a[12:8]` at address `a`: if it is read right, a fault is not in the memory or in the read.
  - Bit 2 takes both input stages from GND to DC and 500 mV/div.
- **Register `05`** reads `47 57 02 01 00 00 f2 00`.
  The design before, of the commit `e83433c`, reads `47 57 02 00 00 00 f2 00` and has no bit 2 in register `16`.

`ecppack` writes the start values of the block RAM with the commands `f6` and `b2`, which the check of the bitstream in hantek2xx2-fw (`src/bitstream.rs`) takes only as `ecppack` writes them.

Seen on a device, a 2C72 (2026-12-24), with the design of the commit `e83433c`, loaded into the SRAM by the firmware (`tools/check-gateware.py` of hantek2xx2-fw), the probes off:

- It loads, start values of the block RAM included, and register `05` reads its version.
  No relay was heard.
- The pattern is right in all 6144 bytes, with both edges of the clock of the ADC.
- At GND the codes are 13 to 17, the mean 15.3 with the clock as it is and 15.0 with it inverted, at every offset;
  the open firmware has 12 to 16 there with Hantek's design.
- Of 104448 samples with each edge none is outside 13 to 17, with 44568 passes between 15 and 16 with the clock as it is and 8205 with it inverted:
  the five low bits change there.
  The bits 5 to 7 did not change.
- After the power was off and on Hantek's design was back, and the UFM was as before.

Seen on the same 2C72 (2026-12-24) with the design of the commit `5126341`, loaded the same way after the firmware had set 500 mV/div, nothing at the inputs, with bit 2 of register `16` set:

- The offset moves the code over the whole range, 0 to 255, up as it goes up, 5.2 steps of the DAC to a code, with 128 at 33390.
  The zero calibration of the open firmware and the UFM of Hantek have that middle and that slope too.
- **Both edges of the clock of the ADC are right**: in 755712 samples with each, all eight bits changed 4726 times with the clock as it is and 7878 times with it inverted, between 127 and 128, and no code was off as a wrong bit would make it.
  So the data stands still at both moments, 4 ns apart.
  The level was a constant one with its noise: a fast signal was not tried.
- Some codes nearly never come, the same ones with both edges: `86` not once, few of `a5` to `a7`.
  "7a" in `docs/quirks.md` has that of Hantek's design.
- Single samples are 7 to 9 codes off now and then, 22 in the 786432 of the captures over the whole range, with both edges.
  Those of one capture are a multiple of 102 samples apart, 816 ns or 1.2 MHz.
  **[G]** They come from outside the ADC, such as a converter of the power supply.
- No relay was heard, Hantek's design was back after the power was off and on, and the UFM was as before.

## The third design

`third.v` is an acquisition that the firmware works with in place of Hantek's design.
It has the clock of the capture, the input stages, the offsets, the capture with its trigger, and the generator with its table.
It has not the largest and smallest codes, register `0c`, and the amplitude and the offset of the generator, registers `1c` and `1e`, are in the table that the firmware writes (`awg::code_bytes` in hantek2xx2-fw).
It was loaded into a 2C72, which has no DAC, and into a 2D42, whose generator works with it: "Loading the SRAM" in `docs/fpga.md` has what was seen.
What is below is from `xo2/`, with six values of `--seed`, but for "On a scope" at the end of this section.
The clock of the capture, which has to pass at 125 MHz, reaches 138 to 159 MHz, that of the generator, 125 MHz too, 167 to 192 MHz, that of the offsets, 250 MHz, 257 to 341 MHz, and that of the registers, 62.5 MHz, 88 to 95 MHz.
It has 882 of the 1280 flip-flops, 1076 of the 1280 LUTs and all 7 block RAMs.
The placer of nextpnr is told to look more at the delays, `--placer-heap-timingweight 25 --placer-heap-critexp 3`:
before the test signal was added, the slowest of eight seeds had 134 MHz with that and 125 MHz without it.

- **`c8 07`** writes the divider of CLKOS less one, as in Hantek's design: CLKOS is 500 MHz / 4 when the design is loaded, and 500 MHz / 5 after `c8 07 04`.
- Only 3 to 63 are taken.
  Below 3 CLKOS is faster than the 125 MHz that nextpnr checks.
  Above 63, slower than 7.8 MHz, a register could be written again before the capture has taken it, see "What crosses" below.
- After `c8` no register but `07` is taken: Hantek's design writes any register of the EFB, those of the flash too.
- **The port of the PLL needs one setting**, `PLL_USE_WB` `ENABLED`, as in Hantek's configuration.
  By the database the wires between the EFB and the PLL are fixed and have no bits, so they are not in `spi.v`.
  With the pins of both in the netlist nextpnr takes the writes, and stops at the data that the PLL gives back.
- The PLL of a 2C72 takes the divider from this design, seen on a device: the frequency of a signal was right at all clocks.
- **Register `05`** reads `47 57 03 01 00 00 f3 00`.
  The fourth byte was 0 before the generator had its table.
- **The registers** that it has, written and read, are listed at the top of `third.v`; every other register reads 0.
  They are Hantek's, except `16`, below, and `13`: written, it is the wait of an auto sweep for its trigger, in periods of 1.05 ms;
  read, it is the address of the sample of the trigger in bytes, which has the bit that register `01` lacks with one channel.
- **The clocks of the ADC**, `PR5A` and `PT9B`, are half a period apart, and each runs only if register `0e` asks for its half. nextpnr has no way from a global net to a pad, so each goes through a LUT.
  The places of these two LUTs are given in `third.v`, see "The delays to the ADC" below.
  The switches that put a channel on both halves, `PL3B` and `PT9A`, are bits 4 and 5 of register `0e`; with both bits neither is on.
- **A start** is taken in every state, and begins the divider of the samples anew.
  From the write of register `17` on the status is not that of the capture before: `04`, or `00` for a roll, until the capture has heard it.
- **The divider of the samples**, register `0f`, counts with all its 32 bits.
  Written again with the same value, as the firmware does, it goes on as it was.
- **The input stages**, registers `00` and `01`, get a frame after each write, as from Hantek's design.
  Until its first write a stage gets `f0`, DC and GND, every 131 µs, as from the first design;
  after it nothing moves on these pads without a write, but for the next point.
- **The coils of the relays**, bits 0 and 3 of these bytes, are made for pulses of 50 ms, which the firmware ends with a second write.
  If it does not, the design sends the byte once more without them, 100 to 102 ms after the first write with a coil.
  Writing a coil again and again does not make this longer, and no coil is sent after it until a byte without one has been written.
  A byte with both coils goes out with neither.
  The design cannot do this while the FPGA is loaded or without its clock.
- **The offsets**, registers `0a` and `0c`, have all 16 bits at 250 MHz, as Hantek's: 3815 Hz, low for the value plus one clocks of 4 ns.
  They are in the middle, `7fff`, until the first write.
  A new value counts at once: the period in which it comes is low for a time between those of the old and the new one, or as long as one of them.
- **The generator** adds the frequency in register `18`, times 2^32 / 250 MHz as Hantek's, to a phase of 32 bits, whose top 9 bits read a table of 512 words, one period.
  A new frequency goes on from the phase of the old one, and the same one written again changes nothing.
  - **It runs at 125 MHz**, the clock of the DAC too, and not at 250 MHz as Hantek's.
    By the delays of the database the block RAM needs a clock that is high and low for 3.33 ns each at the speed grade `-4`, 150 MHz at the most, and nextpnr does not check that.
    So a sine of 25 MHz has 5 codes a period and not 10, and an edge of a square wave comes at a multiple of 8 ns.
  - **The table**, `50 00` and 1024 bytes, the high byte of a word first, is not as Hantek's:
    bits 15 to 4 are the code of the DAC as it goes out, with the amplitude and the offset in it, and bit 0 is the level of the test signal.
    Whole words are taken from a table that is cut short, and nothing after the last one.
    It is written while it is read: until the last word is there the period is made of the old and the new table, some 0.5 ms.
    Before the first write all of it is the middle, `7ff`, with the test signal low.
  - **Bit 6 of register `02`**, the output, drives `PR8A` and `PB9B` low, as Hantek's, and lets the clock of the DAC, `PR9C`, run;
    it stands still at 0 without it.
    The clock rises 4 ns after the codes change, in the middle between two.
  - Bit 6 of the status is the level of `PB9B`, which tells of a generator while the output is off.
  - The pads have the drive, the slew rate and the pull of Hantek's configuration.
- **The test signal**, `PR8C`, is bit 0 of the word that is read, and does not depend on bit 6 of register `02`.
  In Hantek's design it is the sign of the table.
  On a 2C72 it is the test signal that comes out, seen on a device with both.
- **With one channel** a sample is a byte, and the capture ends with a whole pair: one sample more is taken if it has to be.
- **The ring** has the order of Hantek's: channel 1 at the even addresses with both channels on, and with the interleaved sampling the half of channel 2 there, whichever channel it samples.
  Nothing is written after the last sample.
- **The trigger** is the comparator of Hantek's design, with its three thresholds and its memory, at every clock.
  With the interleaved sampling it looks at the half that bit 0 of register `02` names, as Hantek's.
  The rules that `xo2 third` checks this design by were compared with Hantek's configuration in the simulation:
  in 295 captures of random signals, in every mode and with the trigger on either channel, both had the same edge.
  Bit 0 of the status is clear from a start until an edge triggers.
- **Registers `01` and `13` have the sample of the edge itself**:
  without a divider the one with the code that made the comparator change, and with one the first that is taken from that code on.
  The samples go through as many flip-flops as the comparator has.
  Register `03` is the end of the samples after it, to the sample, but for the one more of an odd number with one channel.
- **Register `16`** is for the edge of its clock that suits each half of the ADC, which the firmware writes by the clock: see "On a scope".
  Bit 0 inverts the clock of the half of channel 1 and bit 2 that of the half of channel 2; bit 1 writes the pattern of the second design.

**What crosses** between the clock of the registers and that of the capture, which have nothing to do with each other:

- To the capture, a register as a whole: its number and its bytes stand still, and a level that changes after the last byte goes through a synchronizer.
  The capture has taken the register 6 of its clocks later at the latest, 0.8 µs at 7.8 MHz; the first byte of the next write is there after 1.3 µs or more.
- To the registers, a copy of the status and of all addresses, taken in one clock when the registers ask for it by a level.
  While a frame reads it stands still, so the bytes of one read are of one moment.
- That the wait of an auto sweep is over, a level through a synchronizer.
- The samples, through the block RAM.

The frequency goes to the clock of the generator as a register to the capture, and the table through its block RAM.
The lowest bit of the address that reads a RAM of 18 bits, `ADB4`, nextpnr takes for one of the clock of the writes:
it is the "Max delay" from `clk125` to `clk`, which has to be below 8 ns, and is 2 to 3 ns.

**The delays to the ADC** are not in the clocks that nextpnr checks: `test.sh` prints them for each seed, with `tools/adcdelay.py`.
All of them are nextpnr's estimates.

- With the interleaved sampling the two halves are to sample 4 ns apart, so what one clock takes longer to its pad than the other is an error of the time.
  With the LUTs of the clocks where nextpnr put them, that was 0.05 to 2.3 ns with 40 seeds.
  With places beside the pads, chosen for it, it was 0.01 ns with 23 of 30 seeds, and up to 1 ns with the others, where the router goes another way.
  The clock of the generator then changed the way to these LUTs, and it was 0.28 to 0.98 ns until other places were chosen:
  with those it is 0.04 ns with 28 of 30 seeds, and 0.12 ns with the other two.
  So look at this number after a clock is added or taken away.
  The halves of a 2C72 with Hantek's design were within 0.012 rad of each other ("7" in `docs/quirks.md`), which is 0.26 ns if it was so at 7.3 MHz, the highest frequency there.
- The 8 bits of a half come to their flip-flops 0.6 to 2.1 ns apart.
  In the bitstream of the second design that took the right codes on a device at both edges of the clock it is 0.6 ns.
  How much room there is depends on the clock of the ADC: see "On a scope" below.

**The delays to the DAC** `tools/adcdelay.py` prints too: how long the 12 bits stand still before and after the edge of the clock that takes them, of 8 ns.

- The bits go through flip-flops behind the block RAM.
  Straight from the block RAM, in the middle of the chip, a bit came up to 5.2 ns after it, and was there less than 1 ns before the edge.
- The LUT of the clock has a place beside its pad with the longer one of the two ways from the global net, 2.35 ns to the pad.
  The edge is in the middle of what the bits leave then: with 30 seeds they stand still for 1.2 to 3.5 ns before it and 3.0 to 3.9 ns after it.
- **[G]** Which DAC the 2D models have is not known, so nor is what it needs; those of this speed need 1 to 2 ns before the edge and about as much after it.

**The seed for a scope is 94**: 146 MHz for the capture, 167, 339 and 96 MHz for the others, 0.04 ns between the clocks of the ADC, the bits of its halves 0.58 and 0.77 ns apart, and the codes of the DAC still for 3.3 ns before the edge and 2.9 ns after it.
Of 100 seeds 97 pass.
It was loaded into a 2C72 (2026-12-27), see "About one load in a hundred did not start" below:
of 20000 reads and as many starts none was lost, and the pattern was right in every mode.
With its test signal at CH1 and then at CH2 (`tools/check-third.py` of hantek2xx2-fw) it measured as with Hantek's design.
There was no wrong code at any clock with the edges that the firmware takes.
With the other edge there were some at 100 MHz only, 1725 on CH1 and 2800 on CH2, as with the seed 16 and the fast pads.
The halves were off half a period by 0.38 ns at the most on CH1 and 0.27 ns on CH2.
An hour of settings in a random order was not done with it: what is below is of the seeds 16 and 10.

It was 16 for the design before it waited for the PLL, up to the release `v20261226`:
149 MHz for the capture, 180, 303 and 94 MHz for the others, 0.04 ns between the clocks of the ADC, the bits of its halves 0.74 and 0.80 ns apart, and the codes of the DAC still for 2.9 ns before the edge and 3.9 ns after it.
Of 30 seeds 29 pass.
It was loaded into a 2C72, see below.
It was 10 for the design before it had the table of the generator, the commit `d0d460c`:
146, 319 and 90 MHz, 0.01 ns between the clocks of the ADC, and the bits 1.23 and 0.79 ns apart.
Of 30 seeds 27 passed; this one was chosen for its clocks and for the delays to the ADC together.

**With the seed 16**, a 2C72 (2026-12-25) measured as with Hantek's design again, and its test signal had the duty cycle that was set, 10 % to 90 %, also after 150 changes of the table while it was read.
There was no wrong code with the edges below, and the halves of the ADC were half a period apart within 0.43 ns with a signal of 1.6 MHz to 7.9 MHz.

**On a scope**, a 2C72, the design with the seed 10 was loaded twice (2026-12-24 and 2026-12-25), over the SPI port.
The firmware went on with it, and it measured as Hantek's design did just before: "Loading the SRAM" in `docs/fpga.md` has the numbers.

- Of 140000 reads and as many starts none was lost, where Hantek's design lost some 0.45 % of 100000.
- **The codes come some 10 ns after the edge of the clock that takes them**, a whole period at 100 MHz.
  So one setting of register `16` is not right at every clock:

| Clock of the ADC | As they are, 0 | Both inverted, 5 |
| --- | --- | --- |
| 125 MHz | Right | Wrong codes on channel 2 |
| 100 MHz | Wrong codes on both channels | Right |
| 71.4 MHz and 38.5 MHz | Right, the halves 0.7 ns off half a period | Right, the halves 0.1 ns off |

- A wrong code is one between two, as `255` where 127 and 128 meet.
  The firmware writes 0 at 125 MHz and 5 at every slower clock, and no wrong code was seen after that.
  Keep the edges in mind after a change of the seed or of the places of the LUTs of these clocks:
  `tools/check-third.py` of hantek2xx2-fw looks for wrong codes at every clock.

**About one load in a hundred did not start**, seen on a 2C72 (2026-12-26) with the release `v20261226`: 7 of some 690.
The status of the configuration port was that of a good load, register `05` read eight `00` for as long as 50 ms, and the next load was good.
The cause is not known.
What could be behind it, all of it **[G]**:

- `spi.v` turned the SPI slave of the EFB on with one write of `80` to register `55`, in the first clocks after the start, and never again.
  Any start in another state than that of this write left the SPI off for good.
- Nothing waited for the PLL: its first clocks may be of any length, and LOCK was not looked at.
- A cycle of the EFB without an acknowledge was waited for without end.
- While the configuration port is on, the SPI slave of the user is off, and `26` and `ff` bring it back:
  Lattice's guide of the EFB, TN1205, says so of the port turned on with `74`, and the firmware turns it on with `c6`.
  That first write came before the firmware sends `26`.
- The same guide asks for 1 µs between the end of the reset of the Wishbone port and the first cycle, which the design did not wait.

So the design now starts otherwise:

- The registers wait until LOCK was high for a whole period of 131 µs, 0.13 to 0.26 ms, before they ask anything of the EFB (`settled` in `spi.v`).
  After that LOCK does nothing: it may go low when `c8 07` changes the PLL.
- While the chip select is high they read register `55` in turn with the status, and write `80` again if its high bit is not set.
- After 32 clocks without an acknowledge they give the cycle up and write `80` again.

In `xo2/` it answers after a late LOCK, after lost writes to register `55`, after cycles without an acknowledge, and from random states of all flip-flops of this clock.
The design of the release `v20261226` fails each of these four checks.

**Seen on a 2C72** (2026-12-27) with the seed 94 and `f48a971` of hantek2xx2-fw: 626 loads in a row, each good at the first try (`TRY` 1 of `DIAG:FPGA:LOAD?`).
At one fault in a hundred that would be chance in 0.2 % of the cases.
The UFM was the same before and after 625 of them.

- Register `05` answered at the fourth or fifth read, 1 ms apart, in all but 2 of 625 loads (`WAIT` 3 or 4), so LOCK seems to come some 4 ms after the load **[G]**.
  The design before ran on the clocks of a PLL that was not locked all that time.
- **The firmware has to wait long enough for this.**
  Up to `f48a971` it read the register six times at the most, so a LOCK 1 or 2 ms later would have been taken for a load that failed;
  it waits 20 ms since then (`VERSION_POLLS`).

A clock of 25 MHz from the pad for this wait was tried, and was worse:
it takes one more global net, and then some seeds have no place for all cells or miss the 250 MHz.

**The clocks of the ADC from the registers of their pads**, as in Hantek's design, were tried and are not better than the LUTs.
It is the branch `oddr`, with the seed 65, on the same 2C72 (2026-12-26).
Both were tried with slow pads for these clocks, `DRIVE` 8 and `SLOW`, which nextpnr takes by itself, and with fast ones, `DRIVE=24 SLEWRATE=FAST`, as Hantek's design has them.
How far the halves are off half a period, in ns, on CH1 and CH2, with the edges that the firmware takes, each number the mean of 4 medians of 12 captures:

| Clock of the ADC | LUTs, slow pads, one median | LUTs, fast pads | Registers, slow pads | Registers, fast pads |
| --- | --- | --- | --- | --- |
| 125 MHz, as they are | -0.30, +0.04 | +0.10, +0.07 | -0.07, 0.00 | +0.13, 0.00 |
| 100 MHz, inverted | +0.42, -0.02 | +0.41, +0.09 | +0.56, +0.21 | +0.57, +0.26 |
| 71.4 MHz, inverted | +0.12, +0.08 | +0.14, +0.08 | +0.25, +0.22 | +0.32, +0.28 |
| 38.5 MHz, inverted | +0.06, +0.09 | +0.09, +0.14 | +0.25, +0.32 | +0.29, +0.34 |

- The wrong codes are in the same place with all four: at 100 MHz with the clocks as they are, on both channels, and nowhere else.
  There were 3500 to 3800 in 60 captures of a channel, and 1800 to 2100 with the registers and the fast pads.
  So the way of the clock out of the FPGA is not most of the 10 ns, and one setting of register `16` is right at every clock with none of them.
- The seed 65 has other ways for the data than the seed 16, so not all of the difference has to be from the registers.
- So `third.v` has the LUTs, and since then the fast pads: they are no worse than the slow ones here, and Hantek's design has them.
  The place of everything was the same as before, and so was the seed, 16.
  The release `v20261225` has the slow pads, and only with those was a 2D42 tried, and all of "With the seed 16" above seen.

**With the seed 16 and the fast pads**, the release `v20261226`, a 2C72 (2026-12-26) went through everything once more, with its test signal at both channels:

- An hour of 3279 settings in a random order, 13356 captures: the trigger and the amplitude were right in all of them, and of 131000 reads and as many starts none was lost.
- The zero calibration, the roll, the auto set at 50 Hz to 1 MHz, the spectrum and X-Y with a signal at both channels work.
- No wrong code with a signal of 9.6 MHz on either channel, at any clock of the ADC.
- **At 125 MHz, above the rated speed of the ADC, a sample of channel 1 was 13 counts off** in 2 of 280 captures with both channels on, and in none of 250 at 100 MHz.
  With Hantek's design there was none in 250 captures at 125 MHz: too few to say that the designs differ.
- **A fast test signal jumps up and down on the screen**, with AC coupling most of all:
  its high level is one of the 8 ns clocks of the generator longer in some periods.
  At 9.615 MHz, 13 clocks, the mean of a capture had one of two values 7.7 counts apart at 0.5 V/div, about as often each.
  With Hantek's design, at 4 ns, they are 4.1 counts apart, and less than a tenth of the captures had another value than the rest.
  At 8.929 MHz, 14 clocks, it jumps in a few captures of a hundred, and at 7.8125 MHz, 16 clocks, it stands still.

The numbers are in "Loading the SRAM" in `docs/fpga.md`.

What stands still for long needs no flip-flops on its way: the logic between the bytes of a register and the capture has 40 ns or more, and nextpnr gives its delay as "Max delay".
Look at that number after a change: it is 8 to 10 ns.

The offsets go to the clock of 250 MHz in the same way as a register to the capture, some 40 ns after the write.

The long counters are split in two or more: the low byte counts at every clock, and the rest some clocks after it, when it goes round.
In one piece, with the choice of a new value behind the carry chain, they were the slowest paths, and the clock passed with some of the seeds only.
The upper 24 bits of the divider have 256 clocks for that, and go round a bit at a time: no carry chain, and no second copy of them.

**nextpnr finds no place long before the flip-flops are used up.**
With the square wave of the test signal added to what was there before, no seed of six had a place for all, at 77 % of the flip-flops and 81 % of the LUTs.
What matters, by the source of nextpnr:

- The 8 flip-flops of a tile share the clock and the reset, and one without a reset counts as another reset; the 2 of a slice share the clock enable.
- A flip-flop with a LUT before it is placed first and stays, and one alone cannot push it away.
  With pairs of another clock in every tile there is no place for one alone.

What helped:

- `test.sh` has yosys make no resets for this design, but logic, and clock enables only where three or more flip-flops share one (`dfflegalize -mince 3 -minsrst 100`).
- The codes wait for the comparator in the RAM of LUTs, not in 48 flip-flops alone.
- The offsets are compared with the count by which is larger, a bit at a time, and need no second copy of the value for the end of a period.
- A signal that loads 32 flip-flops at 250 MHz goes to a byte of them at a time, a clock after each other.
  Copies of it made in the same clock yosys makes one again, and the way was too long.

## Loading the first design over JTAG

Not tried.
The pads and the adapter are in `docs/jtag.md`.
This needs no change of the firmware, and it is a way that openFPGALoader has for the whole family.
By its source, `Lattice::program_mem`, it sends:

`e0` (it compares the IDCODE with that of the file and stops if they differ), `1c`, `c6 00`, `0e 01`, `46`, `7a` with the file, `3c` and `26`.

None of them erases or writes the flash, the UFM or the feature row.

1. Have the copies of the UFM and of the configuration of this scope at hand ("Reading the configuration back" in `docs/fpga.md`).
2. Take the probes off, turn the scope on, and do the first steps of `docs/jtag.md` up to the IDCODE, `012ba043`.
3. Build and check: `DESIGNS=first gateware/test.sh prjtrellis-db 1`.
4. Load it: `openFPGALoader -c ft2232 -m target/gateware/first-1.bit`.
   **Never `-f`, and never a `.jed` file**: these erase and write the flash.
   Not `--dump-flash` either: it is made for a flash outside the FPGA.
5. Look at pin 2 or 3 of the FPGA: 7629 Hz.
6. The firmware reads register 05 at its start only.
   To see the version, start the processor again without turning the power off: the open firmware shows `FPGA` as `Vf1` and prints the 8 bytes on its console.
7. Turn the scope off and on: Hantek's design is back, with 3815 Hz on these pins and `V07`.

While the first design runs, start no calibration.
The stock firmware writes the result into the UFM, with an erase before it, and the open one keeps it in the flash of the processor.
What either firmware does with an FPGA that never finishes a capture was not tried.

If the load fails, turn the scope off and on before anything else is tried.

## Loading it over the SPI port

Done on a 2C72 on 2026-12-24, by hantek2xx2-fw, which now does it at start with its setting `Open gateware`:
"Loading the SRAM" in `docs/fpga.md` has the steps to try it.
Its `build.rs` takes no bitstream with a command that is not one of those that `ecppack` writes for the SRAM.
It sends four bytes of `c6`.
The steps are those below, and the file has to be whole: without the texts before the preamble DONE stayed 0, with the error 5, "aborted".
`46 00 00 00` before `7a` was not needed.

The first `first.v` answered register 05 with `57 01 00 00 00 71 80 00` in place of `47 57 01 00 00 00 f1 00`.
Each byte comes a byte early, with the high bit of the byte before.
The processor pauses between two bytes, and `spi.v` wrote SPITXDR in that pause:
the EFB takes it as the next byte starts, but for the high bit, which is out since the end of the byte before.
Hantek's design writes SPITXDR only while TRDY is set, which is after the start of a byte **[C]**, and `spi.v` does so now.
The model in `xo2/src/blocks.rs` had neither the pauses nor the high bit; with both it gives the bytes that the 2C72 gave.
`xo2 trial` and `xo2 first` read registers with pauses of 10 ns to 1.8 us.
The corrected `first.v` was loaded into the 2C72 too, and gave `47 57 01 00 00 00 f1 00`.

The steps, from FPGA-TN-02155-5.1, section 9.4 and figure 9.3, "MachXO2 Slave SPI/I2C SRAM Configuration Flow", for the port of PB4:

1. `79 00 00`, refresh; then nothing on the port for tREFRESH, 1.9 ms typical for the 1200.
2. `c6 00 00`, offline mode with the SRAM as its target (`c6 08` is the flash).
   All pins of the design are tri-stated from here on.
3. `0e 01 00 00`, erase the SRAM; wait 200 us.
4. `3c 00 00 00` and four bytes of status: DONE (bit 8), busy (12) and fail (13) are 0.
5. `7a 00 00 00` and the `.bit` file, compressed or not, with the chip select low for all of it.
6. The status again: DONE is 1, busy and fail are 0.
7. `26 00 00`, then `ff ff ff ff`.

The flash is not written: Hantek's design is loaded again when the power was off, after a refresh, or with PROGRAMN low.
The port stays on after the load only if the design that was loaded has `SLAVE_SPI_PORT` `ENABLE`.

What speaks for it:

- Revision 5.1 of the guide (October 2026) says of the slave SPI port that it "is also capable of directly accessing the configuration SRAM" (section 6.4), as a correction of its older text;
  table 5.1 has "Yes" for the SPI port, for writing and for reading the SRAM.
  Up to revision 4.6 at least, section 6.4 said "not capable", while the table had "Yes" for writing.
- The guide of the MachXO3 (FPGA-TN-02055, revision 2.9) has the same flow, has `7a` in its list of commands as "Configure SRAM", and made the same correction in 2021.
  Lattice's answer 3916 says that a MachXO3 can be configured over the slave SPI port by a processor with another design in its NVCM.
- The help of Diamond 3.14 lists "Slave SPI Fast Configuration" and "Slave SPI Background SEI Fast Program" for the MachXO2 (table 62), and the MachXO2 among the devices of SSPIEmbedded (table 30).
  **[G]** from the names: these write the SRAM.
- The driver of Linux for the ECP5, `drivers/fpga/lattice-sysconfig.c`, loads the SRAM over the slave SPI port with the same commands.
  It sends `46 00 00 00` before `7a`, waits 4 to 8 ms after `79`, and polls busy after the erase. openFPGALoader sends `46` before `7a` too, over JTAG.

What speaks against relying on it:

- No report was found of anyone else who did it on a MachXO2 over SPI, and no open program that does.
  The driver of Linux for the MachXO2, `machxo2-spi.c`, erases and writes the flash: not one to copy from.
- Lattice's answer 1422 still says that the slave SPI port cannot write the SRAM, and the list of commands of the guide has no `7a`: it is in the figure only.
  The guide does not say whether it depends on the revision of the chip.
- The bytes that Lattice's own tool sends were not seen.
  The source of SSPIEmbedded, of which there are copies on GitHub, is an interpreter; the commands for a chip are in the `.sea` file that Diamond makes.
- The erase of the SRAM is `0e 01`.
  The same command with `04` erases the configuration flash, with `08` the UFM, where the calibration is, and with `02` the feature row.
  `c6 08` in place of `c6 00` opens the flash for what follows.
  See "Not erasing the FPGA" in `docs/fpga.md`: no program in this repository has an erase, and this would be the first.
  `0e 01` is allowed for this, the others are not: "Things that can brick a scope" in [AGENTS.md](../AGENTS.md).
- The guide contradicts itself on the length of `c6`: note 1 of table 9.3 says not to send the last operand byte over SPI, `c6 00 00`, and note 2 of figure 9.3 says four bytes for SPI, `c6 00 00 00`.
  The driver of Linux sends four, as the stock firmware does with `74 08 00 00`.
- What a load that is cut short does is not written anywhere.
  By the flow the pins stay tri-stated then, and the power off and on should bring Hantek's design back.

## Trying it on another board

Not done.
The scope is tried first, decided on 2026-12-24; this is for finding out what a scope should not be used for, as step 6, on a board with nothing on it to lose.

The TinyFPGA AX2 has the same LCMXO2-1200HC (in the QFN32) with the port on its pins, by its schematic (<https://github.com/tinyfpga/TinyFPGA-A-Series>).
Whether it is still sold was not looked at.

| Signal | Pad | Pin of the board |
|---|---|---|
| SN | PB20C | 3 |
| SI | PB20D | 4 |
| DONE | PT17D | 7 |
| PROGRAMN | PT15D | 8 |
| CCLK | PB6C | 19 |
| SO | PB6D | 20 |

It also needs an SPI master at 3.3 V, and a JTAG adapter to prepare the board and to repair it.
Two designs that can be told apart from outside, A and B, both with `SLAVE_SPI_PORT` `ENABLE`.

1. Over JTAG: write A to the flash, as Hantek's design is in the scope, and a pattern to the UFM.
   Read both back and keep the copies.
2. Over SPI: read the IDCODE with `e0 00 00 00`; the 2C72 gave `012ba043`.
3. Load B with the steps of "Loading it over the SPI port".
   Try `c6` with three bytes and with four.
   If DONE stays 0, try again with `46 00 00 00` before `7a`, and write down which of the two works.
4. Check that B runs, that the port still answers, and that the flash and the UFM are as in the copies.
5. Turn the power off and on: A has to run again.
   Load B again and send `79 00 00`: the same.
6. Cut a load short, at several places: after the erase, in the middle of the `.bit` file, and with a wrong byte in it.
   After each, see what the status says, whether the port answers, whether `79 00 00` brings A back, and whether the power off and on does.
7. Compare the flash and the UFM with the copies once more.

Step 6 matters most for a scope: the guide does not say what happens there.
