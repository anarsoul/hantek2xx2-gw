//! `xo2 trace`, `xo2 sim`, `xo2 cdc` and `xo2 select`: what the pads of a decoded configuration are routed
//! to and what they do, and what crosses between its clocks. `xo2 run` runs any configuration and
//! `xo2 capture` takes a capture with a signal on the pads of the ADC, and `xo2 trial`, `xo2 first`, `xo2 second` and
//! `xo2 third` check those of `gateware/trial.v`, `gateware/first.v`, `gateware/second.v` and `gateware/third.v`.

use std::path::PathBuf;
use std::process::ExitCode;

use xo2::capture;
use xo2::cdc::{self, Cdc};
use xo2::design::Design;
use xo2::first;
use xo2::pins;
use xo2::run;
use xo2::second;
use xo2::sim::Sim;
use xo2::third;
use xo2::trial;

const USAGE: &str = "\
Usage: xo2 trace CONFIG --db DB
       xo2 sim CONFIG --db DB [--no-capture]
       xo2 cdc CONFIG --db DB [--all | --about NAME[,NAME...]]
       xo2 select CONFIG --db DB
       xo2 capture CONFIG --db DB [SETTING...]
       xo2 run CONFIG --db DB STEP...
       xo2 trial CONFIG --db DB
       xo2 first CONFIG --db DB
       xo2 second CONFIG --db DB
       xo2 third CONFIG --db DB

Follows and runs a decoded configuration of the MachXO2-1200 of the scope.

  trace         Print every pad that the design uses, with what drives it or
                what it drives.
  sim           Run the logic: read the version and the status, write the
                registers that reach a pad and print what the pads do, then
                take four captures with a known code on the pads of the ADC
                and print which pad each bit of a sample is.

  cdc           Print the clocks and what crosses from one to another: which
                signals, and whether a synchronizer takes them.
  select        Run a read and a write with the chip select a clock late at
                each flip-flop that it goes to, and print which ones matter.
  capture       Take a capture of Hantek's design with a signal on the pads of
                the ADC, and print the status as it changes, the registers
                01, 03 and 0c, the samples and where they pass the level.
  run           Run any configuration that has the chip select on PB4C, with
                the steps given, and print what comes back.
  trial         Check the configuration made of gateware/trial.v: its
                registers, its generator, its pulse train and its block RAM.
  first         Check the configuration made of gateware/first.v: what it sends
                to the input stages, the pads it holds, and its version.
  second        Check the configuration made of gateware/second.v: its captures
                of channel 1 and of the pattern, the clock of the ADC, the
                offsets, and what the first has too.
  third         Check the configuration made of gateware/third.v: the clock of
                the capture and its divider, the states, the counts and the
                addresses of captures without a trigger on an edge, the
                input stages with their relays, and the offsets.

  STEP          a003a0+4   Send these bytes, then read 4 more. Prints what came
                           back with the bytes sent, then the bytes read.
                PR2A=1     Put a level on an input pad.
                PL3A,PL3B? Print the levels of output pads: 0, 1 or z.
                wait=10us  Wait, in ns, us or ms, up to 10ms.
                pause=1us  Pause after each byte of the transfers that follow.

  SETTING       ch1=16*900,200  The signal of a channel (ch1, ch2), in codes of the
                           ADC, each for a count of clocks of the capture from
                           the start on; the last one stays. 16..200*50 is a
                           ramp and 128~3*400 a code with noise of up to 3. 128
                           at first.
                c807=31    The divider of the clock of the capture less one, in
                           hexadecimal: the clock is 500 MHz / (0x31 + 1). At
                           first 3, a clock of 8 ns.
                02=05      The value of a register, in hexadecimal: 02, 03, 06,
                           08, 0e, 0f or 17. At first 02=01 03=8a8076 06=40
                           08=40 0e=0e 0f=0 17=0: both channels, a sample a
                           clock, a normal sweep, channel 1 rising, 64 samples
                           before the trigger and 64 after it.
                at=900:a81700  Send these bytes at this clock.
                for=50000  Give up after so many clocks. 12500 at first.
                tick=100   Put a signal with a period of so many clocks in place
                           of the 3815 Hz (32768 clocks of 8 ns) that the auto
                           sweep counts.

  CONFIG        The output of tools/xo2unpack.py.
  --db DB       The database of prjtrellis (prjtrellis-db, or database/ of
                prjtrellis).
  --no-capture  Leave out the captures that give the pads of the ADC.
  --all         Every signal that crosses, not groups of them.
  --about NAME  A flip-flop by its output, as R9C10_Q1: its clock, what its
                inputs are made of and what reads it.";

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut command, mut config, mut db, mut capture) = (None, None, None, true);
    let (mut all, mut about) = (false, None);
    let mut steps = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--db" => db = Some(PathBuf::from(args.next().ok_or("--db needs a folder")?)),
            "--no-capture" => capture = false,
            "--all" => all = true,
            "--about" => about = Some(args.next().ok_or("--about needs a name")?),
            _ if arg.starts_with('-') => {
                return Err(format!("{arg} is not an option of xo2\n\n{USAGE}"));
            }
            _ if command.is_none() => command = Some(arg),
            _ if config.is_none() => config = Some(PathBuf::from(arg)),
            _ if matches!(command.as_deref(), Some("run" | "capture")) => steps.push(arg),
            _ => return Err(format!("{arg}: one configuration only\n\n{USAGE}")),
        }
    }
    let (Some(command), Some(config), Some(db)) = (command, config, db) else {
        return Err(USAGE.to_string());
    };
    let design = Design::new(&config, &db)?;
    match command.as_str() {
        "trace" => pins::trace(&design),
        "sim" => pins::run(&design, capture)?,
        "cdc" => {
            let sim = Sim::new(&design)?;
            let mut cdc = Cdc::new(&sim);
            cdc.watch(&design)?;
            match about {
                Some(names) => names.split(',').for_each(|name| cdc.about(name)),
                None => {
                    cdc.print(all);
                    println!();
                    cdc::divider(&design)?;
                }
            }
        }
        "select" => cdc::select(&design)?,
        "capture" => capture::run(&design, &steps)?,
        "run" => run::run(&design, &steps)?,
        "trial" => trial::check(&design)?,
        "first" => first::check(&design)?,
        "second" => second::check(&design)?,
        "third" => third::check(&design)?,
        _ => return Err(format!("{command} is not a command of xo2\n\n{USAGE}")),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
