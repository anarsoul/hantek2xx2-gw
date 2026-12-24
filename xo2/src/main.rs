//! `xo2 trace` and `xo2 sim`: what the pads of a decoded configuration are routed to, and what they do.

use std::path::PathBuf;
use std::process::ExitCode;

use xo2::design::Design;
use xo2::pins;

const USAGE: &str = "\
Usage: xo2 trace CONFIG --db DB
       xo2 sim CONFIG --db DB [--no-capture]

Follows and runs a decoded configuration of the MachXO2-1200 of the scope.

  trace         Print every pad that the design uses, with what drives it or
                what it drives.
  sim           Run the logic: read the version and the status, write the
                registers that reach a pad and print what the pads do, then
                take four captures with a known code on the pads of the ADC
                and print which pad each bit of a sample is.

  CONFIG        The output of tools/xo2unpack.py.
  --db DB       The database of prjtrellis (prjtrellis-db, or database/ of
                prjtrellis).
  --no-capture  Leave out the captures that give the pads of the ADC.";

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut command, mut config, mut db, mut capture) = (None, None, None, true);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--db" => db = Some(PathBuf::from(args.next().ok_or("--db needs a folder")?)),
            "--no-capture" => capture = false,
            _ if arg.starts_with('-') => {
                return Err(format!("{arg} is not an option of xo2\n\n{USAGE}"));
            }
            _ if command.is_none() => command = Some(arg),
            _ if config.is_none() => config = Some(PathBuf::from(arg)),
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
