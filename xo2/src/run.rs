//! `xo2 run`: any configuration, with the steps of the command line.

use std::time::Duration;

use crate::design::Design;
use crate::sim::{STEP_NS, Sim, level};

/// The chip select of the SPI.
pub(crate) const SELECT: &str = "PB4C";
/// The steps of the registers alone before the first transfer, 0.52 ms: `gateware/third.v` waits 0.26 ms after
/// the PLL locked, by a clock that is 0 again after these. Then those of all clocks, 6 us.
pub(crate) const READY: u64 = 4 * 8192 * 8;
const START: u64 = 3000;
/// The longest wait, half a minute or so of the computer.
const LONGEST: Duration = Duration::from_millis(10);

#[derive(Debug, PartialEq)]
enum Step {
    /// The bytes sent, and how many more to read while sending `ff`.
    Transfer(Vec<u8>, usize),
    Set(String, u8),
    Show(Vec<String>),
    /// In steps of the simulation.
    Wait(u64),
    /// After each byte of the transfers from here on, in the same steps.
    Pause(u64),
}

pub(crate) fn bytes(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    if !digits.len().is_multiple_of(2) || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    (0..digits.len())
        .step_by(2)
        .map(|n| u8::from_str_radix(&text[n..n + 2], 16).ok())
        .collect()
}

fn time(text: &str) -> Option<Duration> {
    let end = text.find(|c: char| !c.is_ascii_digit())?;
    let count = text[..end].parse().ok()?;
    match &text[end..] {
        "ns" => Some(Duration::from_nanos(count)),
        "us" => Some(Duration::from_micros(count)),
        "ms" => Some(Duration::from_millis(count)),
        _ => None,
    }
}

fn step(text: &str) -> Result<Step, String> {
    if let Some(pads) = text.strip_suffix('?') {
        return Ok(Step::Show(pads.split(',').map(str::to_string).collect()));
    }
    for (name, make) in [
        ("wait=", Step::Wait as fn(u64) -> Step),
        ("pause=", Step::Pause),
    ] {
        if let Some(wait) = text.strip_prefix(name) {
            let wait = time(wait).ok_or(format!("{text}: give the time as 500ns, 10us or 1ms"))?;
            if wait > LONGEST {
                return Err(format!("{text}: the longest time is 10ms"));
            }
            return Ok(make(wait.as_nanos() as u64 / STEP_NS));
        }
    }
    if let Some((pad, value)) = text.split_once('=') {
        return match value {
            "0" => Ok(Step::Set(pad.to_string(), 0)),
            "1" => Ok(Step::Set(pad.to_string(), 1)),
            _ => Err(format!("{text}: a pad is set to 0 or 1")),
        };
    }
    let (sent, more) = match text.split_once('+') {
        Some((sent, more)) => (sent, more.parse().ok()),
        None => (text, Some(0)),
    };
    match (bytes(sent), more) {
        (Some(sent), Some(more)) if !sent.is_empty() => Ok(Step::Transfer(sent, more)),
        _ => Err(format!("{text} is not a step: see xo2 --help")),
    }
}

/// The design after its start, with the chip select high.
pub(crate) fn start(d: &Design) -> Result<Sim, String> {
    let mut sim = Sim::new(d)?;
    if !sim.pads.contains_key(SELECT) {
        return Err(format!(
            "{SELECT}, the chip select, is not an input of this configuration"
        ));
    }
    sim.set(SELECT, 1);
    sim.step_registers(READY);
    sim.step(START);
    Ok(sim)
}

/// Does the steps in `list` one after another and prints what came back and what the pads do.
pub fn run(d: &Design, list: &[String]) -> Result<(), String> {
    let steps: Vec<Step> = list
        .iter()
        .map(|text| step(text))
        .collect::<Result<_, _>>()?;
    let mut sim = start(d)?;
    for step in &steps {
        let missing = match step {
            Step::Set(pad, _) => (!sim.pads.contains_key(pad)).then_some((pad, "input")),
            Step::Show(pads) => pads
                .iter()
                .find(|pad| !sim.outs.contains_key(*pad))
                .map(|pad| (pad, "output")),
            _ => None,
        };
        if let Some((pad, what)) = missing {
            return Err(format!("{pad} is not an {what} of this configuration"));
        }
    }
    for (text, step) in list.iter().zip(&steps) {
        match step {
            Step::Transfer(sent, more) => {
                let back: Vec<String> = sim
                    .spi(sent, *more)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                let (head, tail) = back.split_at(sent.len());
                println!("{text}: {} | {}", head.join(" "), tail.join(" "));
            }
            Step::Set(pad, value) => sim.set(pad, *value),
            Step::Show(pads) => {
                let levels: String = pads.iter().map(|pad| level(sim.pad(pad))).collect();
                println!("{text} {levels}");
            }
            Step::Wait(count) => sim.step(*count),
            Step::Pause(count) => sim.pauses = vec![*count],
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        assert_eq!(step("a003a0+4"), Ok(Step::Transfer(vec![0xa0, 3, 0xa0], 4)));
        assert_eq!(step("A80311"), Ok(Step::Transfer(vec![0xa8, 3, 0x11], 0)));
        assert_eq!(step("PR2A=1"), Ok(Step::Set("PR2A".to_string(), 1)));
        assert_eq!(step("wait=10us"), Ok(Step::Wait(5000)));
        assert_eq!(step("pause=300ns"), Ok(Step::Pause(150)));
        assert_eq!(
            step("PL3A,PB11C?"),
            Ok(Step::Show(vec!["PL3A".to_string(), "PB11C".to_string()]))
        );
        for wrong in [
            "",
            "a",
            "a0+",
            "+4",
            "a0+x",
            "xy",
            "\u{e9}",
            "PR2A=2",
            "wait=10",
            "wait=us",
            "wait=11ms",
            "pause=1",
        ] {
            assert!(step(wrong).is_err(), "{wrong}");
        }
    }
}
