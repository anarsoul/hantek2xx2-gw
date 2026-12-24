# A gateware of our own: a trial of the tools

What it takes to write a configuration for the FPGA of the scope in place of Hantek's.
Started on 2026-12-23.
Nothing here was loaded into a device, and nothing here can be yet: no program in this repository writes the FPGA.

## What is here

- `trial.v`, `trial.lpf`: a design that uses what a gateware for the scope needs.
  The PLL with its four outputs (250, 125, 62.5 and 250 MHz from 25 MHz), the EFB with its SPI slave and a Wishbone master for it, a block RAM written on one clock and read on another, registers with the framing of Hantek's (`a8`, `a0`), and a phase accumulator and a pulse train at 250 MHz.
  It is not a gateware for the scope.
- `nextpnr-efb.patch`: what nextpnr lacks for the EFB, see below.
- `test.sh`: builds the trial with the seeds that it is given and checks each result, see "Checking it".

## Building it

With yosys, nextpnr-himbaechel with the patch, and `ecppack` of prjtrellis with a database that has the MachXO2 (`--db`):

    yosys -q -p "synth_lattice -family xo2 -top top -json trial.json" trial.v
    nextpnr-himbaechel --device LCMXO2-1200HC-4TG100C --json trial.json \
        -o lpf=trial.lpf -o textcfg=trial.config
    ecppack --db prjtrellis-db --compress trial.config trial.bit

Then, to run it on the computer as Hantek's configuration is run:

    tools/xo2unpack.py gateware/trial.bit --db prjtrellis-db > trial2.config

and `xo2 run` or `xo2 trial` on `trial2.config`.
`xo2 sim` asks for the pads of Hantek's design and does not run the trial.

## Checking it

    gateware/test.sh prjtrellis-db 1 2 3 4 5 6

builds the trial with each of these values of `--seed`, about 12 s for one, and ends with 1 if a clock does not pass or `xo2 trial` finds a fault.
`NEXTPNR` names nextpnr if it is not in the `PATH`, and `CHIPDB` its file `chipdb-LCMXO2-1200.bin` if it does not find that.
CI does not run it: it has neither the patched nextpnr nor the database.

`xo2 trial` checks what is under "What was found" of the registers, the block RAM, the generator and the pulse train; the simulation knows no delays.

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
- **The SPI of the EFB has to be turned on by the design.**
  Hantek's stream has a command `72` that prjtrellis does not know, with the start values of the registers `54` to `5d` of the EFB, `80` in `55` among them ("Decoding the configuration" in `docs/fpga.md`).
  `ecppack` does not write it.
  The trial writes `80` to register `55` over Wishbone after the start instead.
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
  At the speed grade `-4`, which the chip of a 2C72 has by its marking, the generator of the trial reaches 263 to 289 MHz with six values of `--seed`.
  What was tried before it:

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
  With a step of the frame on each clock it reaches 91 to 92 MHz at the grade `-4`, for 62.5 MHz. yosys makes a shifter of a byte written into a number by an index, `step[8 * at +: 8]`, and that alone took it down to 50 MHz.
- **The chip select goes through a synchronizer**, which Hantek's design leaves out ("The clocks of the FPGA" in `docs/fpga.md`).
  A frame begins at its falling edge, and its rising edge resets nothing: the last byte of a write is still in the EFB then.

## Loading it without writing the flash

Not tried.
From FPGA-TN-02155-5.1, section 9.4 and figure 9.3, "MachXO2 Slave SPI/I2C SRAM Configuration Flow", for the port of PB4:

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

- No report was found of anyone who did it on a MachXO2 over SPI, and no open program that does.
  The driver of Linux for the MachXO2, `machxo2-spi.c`, erases and writes the flash: not one to copy from.
- Lattice's answer 1422 still says that the slave SPI port cannot write the SRAM, and the list of commands of the guide has no `7a`: it is in the figure only.
  The guide does not say whether it depends on the revision of the chip.
- The bytes that Lattice's own tool sends were not seen.
  The source of SSPIEmbedded, of which there are copies on GitHub, is an interpreter; the commands for a chip are in the `.sea` file that Diamond makes.
- The erase of the SRAM is `0e 01`.
  The same command with `04` erases the configuration flash, with `08` the UFM, where the calibration is, and with `02` the feature row.
  `c6 08` in place of `c6 00` opens the flash for what follows.
  See "Not erasing the FPGA" in `docs/fpga.md`: no program in this repository has an erase, and this would be the first.
- The guide contradicts itself on the length of `c6`: note 1 of table 9.3 says not to send the last operand byte over SPI, `c6 00 00`, and note 2 of figure 9.3 says four bytes for SPI, `c6 00 00 00`.
  The driver of Linux sends four, as the stock firmware does with `74 08 00 00`.
- What a load that is cut short does is not written anywhere.
  By the flow the pins stay tri-stated then, and the power off and on should bring Hantek's design back.

## Trying it on another board

Not done.
To be done before anything of this is sent to a scope, on a board with nothing on it to lose.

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
3. Load B with the steps of "Loading it without writing the flash".
   Try `c6` with three bytes and with four.
   If DONE stays 0, try again with `46 00 00 00` before `7a`, and write down which of the two works.
4. Check that B runs, that the port still answers, and that the flash and the UFM are as in the copies.
5. Turn the power off and on: A has to run again.
   Load B again and send `79 00 00`: the same.
6. Cut a load short, at several places: after the erase, in the middle of the `.bit` file, and with a wrong byte in it.
   After each, see what the status says, whether the port answers, whether `79 00 00` brings A back, and whether the power off and on does.
7. Compare the flash and the UFM with the copies once more.

Step 6 matters most for a scope: the guide does not say what happens there.
