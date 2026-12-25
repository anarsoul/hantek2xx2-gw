//! `xo2 first`: whether the first gateware for a scope, `gateware/first.v`, keeps the board quiet and
//! shows that it runs.
//!
//! What it tells of is logic only, and from the first clock of the design on: what the pads do while
//! the FPGA has no design is not in it.

use crate::design::Design;
use crate::run::start;
use crate::sim::{STEP_NS, Sim};
use crate::trial::{Faults, Part, addresses, paused, port_stays, run_parts, same};

/// Select, clock and data of each input stage.
pub(crate) const STAGES: [[&str; 3]; 2] = [["PL4A", "PL4B", "PL3D"], ["PR5C", "PR5B", "PR5D"]];
/// What the input stages are to get: DC and GND, no coil of the relay.
pub(crate) const SAFE: u8 = 0xf0;
pub(crate) const OFFSETS: [&str; 2] = ["PL3A", "PL2D"];
/// The clocks of the ADC, the two switches of a channel on both halves, and the sync of the generator.
const LOW: [&str; 5] = ["PR5A", "PT9B", "PL3B", "PT9A", "PR8C"];
const VERSION: [u8; 8] = [0x47, 0x57, 0x01, 0, 0, 0, 0xf1, 0];
/// The steps of a period of the design, 8192 clocks of 62.5 MHz.
const PERIOD: u64 = 8192 * 8;
/// The latest end of the first frame, 10 us.
const SOON: u64 = 10_000 / STEP_NS;
/// The shortest time between two edges of a frame: 64 ns, as Hantek's.
const HALF: u64 = 64 / STEP_NS;

/// The frames to an input stage in `seen`, the levels of its select, clock and data at each change:
/// the step at which the select goes up and what the shift register has then.
pub(crate) fn frames(seen: &[(u64, Vec<u8>)]) -> Result<Vec<(u64, u8)>, String> {
    let mut out = Vec::new();
    let mut frame: Option<(u32, u8)> = None;
    let mut edge = 0;
    for (n, (at, now)) in seen.iter().enumerate() {
        let [select, clock, data] = now[..] else {
            return Err("not three pads".to_string());
        };
        let Some((_, before)) = n.checked_sub(1).map(|n| &seen[n]) else {
            if (select, clock) != (1, 0) {
                return Err(format!("select {select} and clock {clock} at the start"));
            }
            continue;
        };
        if before[0] == 1 && select == 0 {
            if clock != 0 {
                return Err("the clock is high where the select goes low".to_string());
            }
            (frame, edge) = (Some((0, 0)), *at);
        }
        if before[1] != clock {
            let Some((bits, byte)) = &mut frame else {
                return Err("a clock while the select is high".to_string());
            };
            if at - edge < HALF {
                return Err(format!("{} ns between two edges", (at - edge) * STEP_NS));
            }
            edge = *at;
            if clock == 1 {
                if before[2] != data {
                    return Err("the data changes at the rising clock".to_string());
                }
                (*bits, *byte) = (*bits + 1, *byte << 1 | data);
            }
        }
        if before[0] == 0 && select == 1 {
            match frame.take() {
                Some((8, byte)) if before[1] == 0 && at - edge >= HALF => out.push((*at, byte)),
                Some((bits, _)) => return Err(format!("the select goes up after {bits} bits")),
                None => return Err("the select goes up without a frame".to_string()),
            }
        }
    }
    Ok(out)
}

/// The writes of the firmware that would do something with Hantek's design, the coils among them.
pub(crate) fn writes(sim: &mut Sim) {
    for register in 0..32 {
        sim.write(register, 0xffff_ffff, 4);
    }
    for value in [0x09, 0x91, 0x98] {
        sim.write(0, value, 1);
        sim.write(1, value, 1);
    }
    sim.spi(&[0xc8, 7, 3], 0);
    sim.spi(&[0x50, 0, 0xff, 0xff], 0);
}

/// An input stage from the first clock on, with writes to its register and the others in the middle: it
/// gets `SAFE` until then, and `after` from some frame on.
pub(crate) fn stage(d: &Design, pads: &[&str; 3], after: u8) -> Result<Faults, String> {
    let mut sim = Sim::new(d)?;
    sim.set("PB4C", 1);
    let begin = sim.step_no;
    let seen = sim.frame(pads, |sim| {
        sim.step(PERIOD);
        writes(sim);
        sim.step(3 * PERIOD);
    });
    let mut faults = Faults::new();
    match frames(&seen) {
        Err(e) => faults.push(format!("{}: {e}", pads[0])),
        Ok(list) => {
            if list.first().is_none_or(|(at, _)| at - begin > SOON) {
                faults.push(format!("{}: no frame in the first 10 us", pads[0]));
            }
            let mut rest = list.iter().skip_while(|(_, byte)| *byte == SAFE);
            if let Some((_, byte)) = rest.find(|(_, byte)| *byte != after) {
                faults.push(format!("{}: got {byte:02x}", pads[0]));
            }
            if list.first().is_some_and(|(_, byte)| *byte != SAFE)
                || list.last().is_some_and(|(_, byte)| *byte != after)
            {
                faults.push(format!(
                    "{}: not {SAFE:02x} first and {after:02x} last",
                    pads[0]
                ));
            }
            if list.len() < 4 || list.windows(2).any(|two| two[1].0 - two[0].0 != PERIOD) {
                faults.push(format!("{}: not a frame every 131 us", pads[0]));
            }
        }
    }
    Ok(faults)
}

/// The offsets: 7629 Hz, half of it high.
pub(crate) fn offsets(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for pad in OFFSETS {
        let seen = sim.frame(&[pad], |sim| {
            writes(sim);
            sim.step(4 * PERIOD);
        });
        let edges: Vec<u64> = seen.iter().skip(1).map(|(at, _)| *at).collect();
        if edges.len() < 7 || edges.windows(2).any(|two| two[1] - two[0] != PERIOD / 2) {
            faults.push(format!("{pad}: not 7629 Hz with half of it high"));
        }
    }
    faults
}

/// The pads that stay low, whatever is written.
pub(crate) fn quiet(d: &Design, low: &[&str]) -> Result<Faults, String> {
    let mut sim = Sim::new(d)?;
    sim.set("PB4C", 1);
    let seen = sim.frame(low, |sim| {
        sim.step(PERIOD);
        writes(sim);
        sim.step(PERIOD);
    });
    let moved = |n: usize| seen.iter().any(|(_, pads)| pads[n] != 0);
    Ok((0..low.len())
        .filter(|&n| moved(n))
        .map(|n| format!("{}: not low all the time", low[n]))
        .collect())
}

/// The version, before and after writes, and zeros everywhere else.
fn registers(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for when in ["at the start", "after writes"] {
        for register in 0..=255 {
            let want = if register == 5 { VERSION } else { [0; 8] };
            let what = format!("register {register:02x} {when}");
            same(&mut faults, &what, &sim.read(register, 8), &want);
        }
        writes(sim);
    }
    faults.extend(addresses(sim, &[]));
    faults
}

/// The version between two other registers, twice.
fn version(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for register in [4, 5, 5, 6] {
        let want = if register == 5 { VERSION } else { [0; 8] };
        let what = format!("register {register:02x}");
        same(&mut faults, &what, &sim.read(register, 8), &want);
    }
    faults
}

/// Whether the design drives the input stages, the offsets and the pads `more`, and no others.
pub(crate) fn driven(sim: &Sim, more: &[&str], source: &str) -> Result<(), String> {
    let mut want: Vec<&str> = STAGES.into_iter().flatten().collect();
    want.extend(OFFSETS);
    want.extend(more);
    want.sort_unstable();
    let got = sim.outputs();
    if got != want {
        return Err(format!(
            "it drives {} and not {}: not {source}",
            got.join(" "),
            want.join(" ")
        ));
    }
    Ok(())
}

/// Runs all parts and prints what is wrong.
pub fn check(d: &Design) -> Result<(), String> {
    driven(&start(d)?, &LOW, "gateware/first.v")?;
    let mut parts: Vec<(String, Part)> = vec![
        (
            "registers".to_string(),
            Box::new(|d| Ok(registers(&mut start(d)?))),
        ),
        (
            "pauses between bytes".to_string(),
            Box::new(|d| paused(d, version)),
        ),
        (
            "offsets".to_string(),
            Box::new(|d| Ok(offsets(&mut start(d)?))),
        ),
        ("configuration port".to_string(), Box::new(port_stays)),
        (
            "pads that stay low".to_string(),
            Box::new(|d| quiet(d, &LOW)),
        ),
    ];
    for (n, pads) in STAGES.iter().enumerate() {
        parts.push((
            format!("input stage {}", n + 1),
            Box::new(move |d| stage(d, pads, SAFE)),
        ));
    }
    run_parts(d, &parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame with `byte`, as Hantek's design sends it.
    fn made(byte: u8, bits: u32) -> Vec<(u64, Vec<u8>)> {
        let mut out = vec![(0, vec![1, 0, 0])];
        for n in 0..bits {
            let (at, data) = (100 + 2 * HALF * u64::from(n), byte >> (7 - n) & 1);
            out.push((at, vec![0, 0, data]));
            out.push((at + HALF, vec![0, 1, data]));
        }
        let end = 100 + 2 * HALF * u64::from(bits);
        out.push((end, vec![0, 0, 0]));
        out.push((end + HALF, vec![1, 0, 0]));
        out
    }

    #[test]
    fn whole_frames() {
        let end = 100 + 17 * HALF;
        assert_eq!(frames(&made(0xf0, 8)), Ok(vec![(end, 0xf0)]));
        assert_eq!(frames(&made(0x09, 8)), Ok(vec![(end, 0x09)]));
    }

    #[test]
    fn faults() {
        assert!(frames(&made(0xf0, 7)).is_err());
        // The select low at the start: its edge takes what is in the shift register.
        assert!(frames(&made(0xf0, 8)[1..]).is_err());
        // The select up while the clock is high.
        let mut cut = made(0xf0, 8);
        cut.truncate(cut.len() - 2);
        cut.push((1000, vec![1, 0, 0]));
        assert!(frames(&cut).is_err());
    }
}
