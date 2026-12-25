//! `xo2 trial`: whether the trial gateware, `gateware/trial.v`, does what it should.
//!
//! What it tells of is logic only: the simulation knows no delays, and the
//! edges of its clocks come together, which they do not on the chip.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::design::Design;
use crate::pins::{ADC, DAC};
use crate::run::start;
use crate::sim::Sim;

/// The pad of the pulse train.
const PULSES: &str = "PL3A";
/// The registers that are not only memory: the version and the block RAM.
const VERSION: u8 = 0x05;
const MEMORY: u8 = 0x10;
/// The step of the phase and the value of the pulse train.
const STEP: u8 = 0x18;
const LOW: u8 = 0x0a;
/// The steps of the simulation in a clock of 250 MHz.
pub(crate) const CLOCK: u64 = 2;
/// The clocks of a period of the pulse train.
pub(crate) const PERIOD: u64 = 65536;

/// The steps of the phase that are tried, each with a change to another one.
const STEPS: [u32; 9] = [
    1 << 20,
    17179869,
    0x12345678,
    0xfffffff0,
    0x000fffff,
    0x7fffffff,
    3,
    0x80000001,
    0xf0f0f0f1,
];
/// The values of the pulse train that are tried, each after the one before it.
pub(crate) const VALUES: [u32; 18] = [
    0, 1, 2, 5, 6, 7, 8, 15, 16, 255, 0x1234, 0xfff8, 0xfff9, 0xfffe, 0xffff, 0x7fff, 0x8000, 0,
];

/// The faults of a part that are printed.
const SHOWN: usize = 6;

pub(crate) type Faults = Vec<String>;

pub(crate) fn same(faults: &mut Faults, what: &str, got: &[u8], want: &[u8]) {
    if got != want {
        faults.push(format!("{what}: {got:02x?} and not {want:02x?}"));
    }
}

/// The registers of the EFB that a gateware may use: those of its SPI slave. `70` to `75` are its
/// port to the flash.
const SPI_SLAVE: std::ops::RangeInclusive<u8> = 0x54..=0x5d;

/// The registers of the EFB that the design used so far and should not have: any but those of the SPI
/// slave and `more`.
pub(crate) fn addresses(sim: &Sim, more: &[u8]) -> Faults {
    (0..=255)
        .filter(|adr| sim.efb.used(*adr) && !SPI_SLAVE.contains(adr) && !more.contains(adr))
        .map(|adr| format!("the design uses the register {adr:02x} of the EFB"))
        .collect()
}

/// Whether the configuration port stays on after the design is loaded: without it only the power or
/// JTAG gets another one in.
pub(crate) fn port_stays(d: &Design) -> Result<Faults, String> {
    const SETTING: &str = "SYSCONFIG.SLAVE_SPI_PORT";
    let mut set = d.tiles.values().filter_map(|t| t.enums.get(SETTING));
    Ok(if set.any(|value| value == "ENABLE") {
        Faults::new()
    } else {
        vec!["SLAVE_SPI_PORT is not ENABLE: see the .lpf".to_string()]
    })
}

/// Pauses after the bytes of a transfer, in steps of 2 ns: from less than a clock of the design to
/// longer than a byte, and a mix, as interrupts make it.
const PAUSES: [&[u64]; 5] = [&[5], &[60], &[150], &[700], &[0, 40, 0, 900, 110, 0, 5]];

/// The check `part` with each of `PAUSES`: what is read may not depend on them.
pub(crate) fn paused(d: &Design, part: fn(&mut Sim) -> Faults) -> Result<Faults, String> {
    let mut faults = Faults::new();
    for pauses in PAUSES {
        let mut sim = start(d)?;
        sim.pauses = pauses.to_vec();
        let found = part(&mut sim);
        faults.extend(found.iter().map(|f| format!("pauses {pauses:?}: {f}")));
    }
    Ok(faults)
}

/// A few registers with bits that differ from byte to byte, all written before one is read.
fn few(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    same(
        &mut faults,
        "the version",
        &sim.read(VERSION, 4),
        &[1, 0, 0, 0],
    );
    let list = [
        (0x00, 0x80ff_7f00),
        (0x03, 0x00f1_0157),
        (0x1f, 0xa55a_c33c),
    ];
    for (r, value) in list {
        sim.write(r, value, 4);
    }
    for (r, value) in list {
        let what = format!("register {r:02x}");
        same(
            &mut faults,
            &what,
            &sim.read(r, 4),
            &u32::to_le_bytes(value),
        );
    }
    faults
}

/// The registers: written and read, short and long writes, frames that are not for them.
fn registers(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    let version = [1, 0, 0, 0, 0, 0, 0, 0];
    same(&mut faults, "the version", &sim.read(VERSION, 8), &version);
    for round in 0..2 {
        let value = |r: u8| {
            let mixed = u32::from(r).wrapping_mul(0x9e3779b1);
            mixed.rotate_left(7 * round + 3) ^ 0x5a00a5ff
        };
        for r in 0..32 {
            sim.write(r, value(r), 4);
        }
        for r in (0..32).filter(|&r| r != MEMORY) {
            let want = if r == VERSION { 1 } else { value(r) };
            let what = format!("register {r:02x}");
            same(&mut faults, &what, &sim.read(r, 4), &want.to_le_bytes());
        }
    }
    // Only the bytes that are sent change, and the last one is not lost.
    for r in [0x00, 0x03, 0x11, 0x1f] {
        for size in 1..4 {
            sim.write(r, 0xffff_ffff, 4);
            sim.write(r, 0x0033_2211, size);
            let mut want = [0xff; 4];
            want[..size].copy_from_slice(&[0x11, 0x22, 0x33][..size]);
            let what = format!("register {r:02x} after a write of {size} bytes");
            same(&mut faults, &what, &sim.read(r, 4), &want);
        }
    }
    // Registers that are not there, too many bytes, other commands and frames cut short.
    sim.write(3, 0x01020304, 4);
    sim.write(0x23, 0xffff_ffff, 4);
    sim.write(0x83, 0xffff_ffff, 4);
    sim.spi(&[0xa8, 3, 4, 3, 2, 1, 9, 9, 9, 9], 0);
    sim.spi(&[0xa4, 3, 7, 7, 7, 7], 0);
    sim.spi(&[0xa8, 3], 0);
    sim.spi(&[0xa8], 0);
    same(&mut faults, "register 23", &sim.read(0x23, 4), &[0; 4]);
    // A frame longer than the counter of its bytes, of what would be writes.
    let long: Vec<u8> = [0x50; 2]
        .into_iter()
        .chain([0xa8, 3].repeat(1050))
        .collect();
    sim.spi(&long, 0);
    let what = "register 03 after frames that are not for it";
    same(&mut faults, what, &sim.read(3, 4), &[4, 3, 2, 1]);
    // What writes another register of the EFB in Hantek's design.
    sim.spi(&[0xc8, 0x71, 0xa5], 0);
    faults.extend(addresses(sim, &[]));
    faults
}

/// The block RAM, written with the pads of the ADC.
fn memory(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for value in [0xa5u8, 0x01, 0x5a] {
        for (bit, pad) in ADC.iter().take(8).enumerate() {
            sim.put(pad, value >> bit & 1);
        }
        sim.propagate();
        sim.step(6000); // all of its 1024 words, at 125 MHz
        let what = format!("the block RAM with {value:02x} on the pads of the ADC");
        same(&mut faults, &what, &sim.read(MEMORY, 4), &[value; 4]);
    }
    faults
}

/// The numbers on `pads`, bit 0 first, at every clock of 250 MHz during `transfer` and the 3 us after it.
pub(crate) fn codes(sim: &mut Sim, pads: &[&str], transfer: impl FnOnce(&mut Sim)) -> Vec<u32> {
    let seen = sim.frame(pads, transfer);
    let end = sim.step_no;
    let code = |pads: &[u8]| {
        let bits = pads.iter().enumerate();
        bits.map(|(bit, &level)| u32::from(level == 1) << bit)
            .sum::<u32>()
    };
    let mut out = Vec::new();
    // What is left over in the first part is before its first whole clock.
    for (n, (from, pads)) in seen.iter().enumerate() {
        let to = seen.get(n + 1).map_or(end, |next| next.0);
        out.extend(std::iter::repeat_n(
            code(pads),
            ((to - from) / CLOCK) as usize,
        ));
    }
    out
}

/// The phases that the first of `codes` can have had, from the first to before the last, as what is
/// above its code, if all of them are the top `bits` bits of a phase that `step` is added to.
pub(crate) fn phases(codes: &[u32], step: u32, bits: u32) -> Option<(i64, i64)> {
    let below = 32 - bits;
    let (mut from, mut to) = (0, 1 << below);
    let mut phase = codes[0] << below;
    for &code in codes {
        let off = i64::from((code << below).wrapping_sub(phase) as i32);
        (from, to) = (from.max(off), to.min(off + (1 << below)));
        if from >= to {
            return None;
        }
        phase = phase.wrapping_add(step);
    }
    Some((from, to))
}

/// Whether `codes` are a phase with the step `a` up to one clock and with `b` from it on.
fn one_change(codes: &[u32], a: u32, b: u32) -> bool {
    (1..codes.len() - 1).any(|n| {
        let (Some(before), Some(after)) = (phases(&codes[..=n], a, 12), phases(&codes[n..], b, 12))
        else {
            return false;
        };
        // The phase at the clock n, by what was before it and by what comes after it.
        let there = (codes[0] << 20).wrapping_add(a.wrapping_mul(n as u32));
        let off = i64::from(there.wrapping_sub(codes[n] << 20) as i32);
        (before.0 + off).max(after.0) < (before.1 + off).min(after.1)
    })
}

/// The ramp of the generator with one step, and a change to another.
fn ramp(sim: &mut Sim, step: u32) -> Faults {
    let mut faults = Faults::new();
    sim.write(STEP, step, 4);
    sim.step(200);
    let steady = codes(sim, &DAC, |sim| sim.step(8000));
    if phases(&steady, step, 12).is_none() {
        let first = &steady[..steady.len().min(8)];
        faults.push(format!("step {step:08x}: not its ramp, {first:03x?}"));
    }
    let next = step.rotate_left(9) ^ 0x01000193;
    let turn = codes(sim, &DAC, |sim| sim.write(STEP, next, 4));
    if turn.len() < 3 || !one_change(&turn, step, next) {
        faults.push(format!("step {step:08x} to {next:08x}: not one change"));
    }
    faults
}

/// The pulse train with `value`, after `last`: low for the value plus one clocks, high for the rest.
pub(crate) fn pulses(sim: &mut Sim, (pad, register): (&str, u8), last: u32, value: u32) -> Faults {
    let what = format!("{pad}: pulse train {value:04x} after {last:04x}");
    let mut faults = Faults::new();
    // The rest of a period and a whole one after it, and a little. After a level that was low all the
    // time the first low is not seen to begin: a period more.
    let tenths = if u64::from(last) + 1 == PERIOD {
        31
    } else {
        21
    };
    let seen = sim.frame(&[pad], |sim| {
        sim.write(register, value, 2);
        sim.write(register, value, 2);
        sim.step(PERIOD * CLOCK * tenths / 10);
    });
    // The level and the clocks of each part, and whether its end was seen; the start of the first was not.
    let end = sim.step_no;
    let parts: Vec<(u8, u64, bool)> = seen
        .iter()
        .enumerate()
        .skip(1)
        .map(|(n, (from, pads))| {
            let next = seen.get(n + 1);
            let to = next.map_or(end, |next| next.0);
            (pads[0], (to - from) / CLOCK, next.is_some())
        })
        .collect();
    if u64::from(value) + 1 == PERIOD {
        // Low all the time, after the period that was on its way.
        let still = parts
            .last()
            .map_or(seen[0].1[0] == 0, |&(level, clocks, _)| {
                level == 0 && clocks > PERIOD
            });
        if !still {
            faults.push(format!("{what}: not low all the time, {parts:?}"));
        }
        return faults;
    }
    let mut came = false;
    for pair in parts.windows(2) {
        let [(0, low, true), (1, high, true)] = *pair else {
            continue;
        };
        let new = low == u64::from(value) + 1;
        if low + high != PERIOD || !new && (came || low != u64::from(last) + 1) {
            faults.push(format!("{what}: low for {low} and high for {high} clocks"));
        }
        came |= new;
    }
    if !came {
        faults.push(format!("{what}: no period with the new value, {parts:?}"));
    }
    faults
}

/// A part of the check, on a device of its own.
pub(crate) type Part = Box<dyn Fn(&Design) -> Result<Faults, String> + Sync>;

fn parts() -> Vec<(String, Part)> {
    let mut out: Vec<(String, Part)> = vec![
        (
            "registers".to_string(),
            Box::new(|d| Ok(registers(&mut start(d)?))),
        ),
        (
            "pauses between bytes".to_string(),
            Box::new(|d| paused(d, few)),
        ),
        ("configuration port".to_string(), Box::new(port_stays)),
        (
            "block RAM".to_string(),
            Box::new(|d| Ok(memory(&mut start(d)?))),
        ),
        (
            "generator".to_string(),
            Box::new(|d| {
                let mut sim = start(d)?;
                Ok(STEPS
                    .iter()
                    .flat_map(|&step| ramp(&mut sim, step))
                    .collect())
            }),
        ),
    ];
    // Three changes of the value each, from the last value of the part before.
    for n in (0..VALUES.len() - 1).step_by(3) {
        let values = &VALUES[n..VALUES.len().min(n + 4)];
        let name = format!(
            "pulse train {:04x} to {:04x}",
            values[0],
            values[values.len() - 1]
        );
        let check = move |d: &Design| {
            let mut sim = start(d)?;
            // From the value 0 of the start to the first.
            let mut faults = pulses(&mut sim, (PULSES, LOW), 0, values[0]);
            for pair in values.windows(2) {
                faults.extend(pulses(&mut sim, (PULSES, LOW), pair[0], pair[1]));
            }
            Ok(faults)
        };
        out.push((name, Box::new(check)));
    }
    out
}

/// Runs all parts and prints what is wrong.
pub fn check(d: &Design) -> Result<(), String> {
    // What the parts ask for, so that another configuration gives a message.
    let sim = start(d)?;
    let input = ADC.iter().take(8).find(|pad| !sim.pads.contains_key(**pad));
    let output = DAC
        .iter()
        .chain([&PULSES])
        .find(|pad| !sim.outs.contains_key(**pad));
    if let Some(pad) = input.or(output) {
        return Err(format!(
            "{pad} is not used as in gateware/trial.v: not the trial"
        ));
    }
    run_parts(d, &parts())
}

/// Runs `parts`, as many at a time as the computer has processors, and prints what is wrong.
pub(crate) fn run_parts(d: &Design, parts: &[(String, Part)]) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(vec![Err("not run".to_string()); parts.len()]);
    let work = || {
        while let Some((n, (_, part))) = {
            let n = next.fetch_add(1, Ordering::Relaxed);
            parts.get(n).map(|part| (n, part))
        } {
            let result = part(d);
            results.lock().expect("no thread stops with the lock")[n] = result;
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(parts.len()) {
            scope.spawn(work);
        }
    });
    let mut wrong = 0;
    let results = results.into_inner().expect("no thread stops with the lock");
    for ((name, _), result) in parts.iter().zip(results) {
        let faults = result?;
        println!(
            "{name}: {}",
            if faults.is_empty() { "right" } else { "WRONG" }
        );
        for fault in faults.iter().take(SHOWN) {
            println!("  {fault}");
        }
        if faults.len() > SHOWN {
            println!("  and {} more", faults.len() - SHOWN);
        }
        wrong += usize::from(!faults.is_empty());
    }
    match wrong {
        0 => Ok(()),
        _ => Err(format!("{wrong} of {} parts are wrong", parts.len())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The top 12 bits of a phase, with `a` added up to the clock `turn` and `b` from it on.
    fn made(a: u32, b: u32, turn: usize) -> Vec<u32> {
        let mut phase = 0x89abcdefu32;
        (0..200)
            .map(|n| {
                let code = phase >> 20;
                phase = phase.wrapping_add(if n < turn { a } else { b });
                code
            })
            .collect()
    }

    #[test]
    fn ramps() {
        for step in STEPS {
            let codes = made(step, step, 0);
            assert!(phases(&codes, step, 12).is_some());
            assert!(phases(&codes, step ^ 1 << 24, 12).is_none());
            let mut odd = codes;
            odd[100] ^= 0x10;
            assert!(phases(&odd, step, 12).is_none());
        }
    }

    #[test]
    fn changes() {
        let (a, b) = (0x12345678, 0x0fedcba9);
        let mut codes = made(a, b, 70);
        assert!(one_change(&codes, a, b));
        assert!(!one_change(&codes, b, a));
        // A jump of the phase at the change.
        for code in &mut codes[70..] {
            *code = (*code + 0x100) & 0xfff;
        }
        assert!(!one_change(&codes, a, b));
    }
}
