//! `xo2 second`: whether the second gateware for a scope, `gateware/second.v`, takes a capture of
//! channel 1 and keeps the board as quiet as the first.
//!
//! The ADC is one that gives a new code right after each rising edge of the clock that the design
//! sends it. The simulation knows no delays: which of the two edges of that clock is the right one
//! for a scope is not told here.

use crate::design::Design;
use crate::first::{OFFSETS, SAFE, STAGES, driven, frames, quiet, stage, writes};
use crate::pins::ADC;
use crate::run::start;
use crate::sim::{STEP_NS, Sim};
use crate::trial::{Faults, Part, addresses, paused, port_stays, run_parts, same};

/// The clock of the ADC of channel 1.
const CLOCK: &str = "PR5A";
/// The clock of the other half, the switches of a channel on both halves, the sync of the generator.
const LOW: [&str; 4] = ["PT9B", "PL3B", "PT9A", "PR8C"];
const VERSION: [u8; 8] = [0x47, 0x57, 0x02, 0x01, 0, 0, 0xf2, 0];
const STATUS: u8 = 0x00;
const END: u8 = 0x03;
const TEST: u8 = 0x16;
const START: u8 = 0x17;
/// Bits of the register 16.
const INVERT: u32 = 1;
const PATTERN: u32 = 2;
const AMPLIFIER: u32 = 4;
/// What the input stages get with `AMPLIFIER`: DC and 500 mV/div, no coil of the relay.
const DC: u8 = 0x90;
/// The status while the samples are taken and when the ring is full.
const TAKING: u8 = 0x0c;
const FULL: u8 = 0x32;
/// Bytes of the ring.
pub(crate) const RING: usize = 6144;
/// The steps of a clock of the capture, 8 ns.
const SAMPLE: u64 = 8 / STEP_NS;
/// The steps of a whole capture, and a little more.
const CAPTURE: u64 = (RING as u64 + 100) * SAMPLE;
/// The steps from a frame to the input stages to the next.
const FRAMES: u64 = 8192 * 8;
/// The codes of the ADC repeat after so many: no power of 2, for a block in the place of another to be seen.
const CODES: usize = 251;
/// The clocks of 125 MHz of a period of the offsets.
const PERIOD: u64 = 32768;
/// The offsets that are tried, one after another, for channel 1 and in the other order for channel 2.
const VALUES: [u32; 6] = [0x0000, 0xfffd, 0x8000, 0x7fff, 0x0003, 0x5a5b];

/// Steps on with the ADC at work: `code` counts what it gave.
fn convert(sim: &mut Sim, code: &mut usize, steps: u64) {
    let mut before = sim.pad(CLOCK);
    for _ in 0..steps {
        sim.step(1);
        let now = sim.pad(CLOCK);
        if before == 0 && now == 1 {
            *code = (*code + 1) % CODES;
            for (bit, pad) in ADC.iter().take(8).enumerate() {
                sim.put(pad, (*code >> bit & 1) as u8);
            }
        }
        before = now;
    }
}

/// Reads `count` bytes of the ring from `address` on.
pub(crate) fn samples(sim: &mut Sim, address: usize, count: usize) -> Vec<u8> {
    let [low, high] = (address as u16).to_le_bytes();
    let head = [0xa4, 1, low, high, 0xa4, 1, 0xa4, 1];
    sim.spi(&head, count).split_off(head.len())
}

/// What the pattern has at an address of the ring.
pub(crate) fn pattern(address: usize) -> u8 {
    (address ^ address >> 8) as u8
}

/// The first byte of `got` that is not the one of `want`.
pub(crate) fn differs(faults: &mut Faults, what: &str, got: &[u8], want: impl Iterator<Item = u8>) {
    let found = got
        .iter()
        .zip(want)
        .enumerate()
        .find(|(_, (a, b))| **a != *b);
    if let Some((n, (got, want))) = found {
        faults.push(format!("{what}: byte {n} is {got:02x} and not {want:02x}"));
    }
}

/// Captures of a ramp, with both edges of the clock, one of them started while another one is taken.
fn ramps(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    let mut code = 0;
    for (test, cut) in [(0, false), (INVERT, false), (0, true)] {
        let what = format!("ramp, register 16 {test}, cut short {cut}");
        sim.write(TEST, test, 1);
        convert(sim, &mut code, 100);
        if cut {
            sim.write(START, 0, 1);
            convert(sim, &mut code, CAPTURE / 3);
        }
        sim.write(START, 0, 1);
        same(&mut faults, &what, &sim.read(STATUS, 1), &[TAKING]);
        convert(sim, &mut code, CAPTURE);
        same(&mut faults, &what, &sim.read(STATUS, 1), &[FULL]);
        same(&mut faults, &what, &sim.read(END, 2), &[0, 0]);
        let got = samples(sim, 0, RING);
        // The codes stood still during the transfers at the start, which `spi` does without the ADC:
        // the ramp is followed back from the last sample to the end of them.
        let last = usize::from(got[RING - 1]);
        let tail = RING * 9 / 10;
        let want = (0..tail).map(|n| ((last + CODES * tail - n) % CODES) as u8);
        let back: Vec<u8> = got.iter().rev().take(tail).copied().collect();
        differs(&mut faults, &format!("{what}, from the end"), &back, want);
        // Nothing is written after the end.
        convert(sim, &mut code, 1000);
        let still = samples(sim, 0, RING);
        differs(
            &mut faults,
            &format!("{what}, later"),
            &still,
            got.into_iter(),
        );
    }
    faults
}

/// The pattern, and reads of it from places where something changes, over the end of the ring too.
fn patterns(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    sim.write(TEST, PATTERN, 1);
    sim.write(START, 0, 1);
    sim.step(CAPTURE);
    for (from, count) in [
        (0, RING),
        (1, 3),
        (255, 4),
        (1023, 2),
        (2040, 20),
        (3071, 3),
        (4095, 3),
        (5119, 2),
        (6143, 6),
        (6100, 100),
    ] {
        let got = samples(sim, from, count);
        let want = (from..from + count).map(|n| pattern(n % RING));
        differs(&mut faults, &format!("pattern from {from}"), &got, want);
    }
    faults
}

/// A short part of the pattern and the version, for `paused`.
fn few(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    same(&mut faults, "register 05", &sim.read(5, 8), &VERSION);
    sim.write(TEST, PATTERN, 1);
    sim.write(START, 0, 1);
    sim.step(CAPTURE);
    let want = (1020..1040).map(pattern);
    differs(&mut faults, "pattern", &samples(sim, 1020, 20), want);
    same(&mut faults, "register 05", &sim.read(5, 8), &VERSION);
    same(&mut faults, "the status", &sim.read(STATUS, 1), &[FULL]);
    faults
}

/// The version, the status, and zeros everywhere else.
fn registers(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for when in ["at the start", "after writes"] {
        sim.step(CAPTURE);
        for register in 0..=255 {
            let want = match register {
                STATUS => [FULL; 8],
                5 => VERSION,
                _ => [0; 8],
            };
            let what = format!("register {register:02x} {when}");
            same(&mut faults, &what, &sim.read(register, 8), &want);
        }
        writes(sim);
    }
    faults.extend(addresses(sim, &[]));
    faults
}

/// The clock of the ADC: 125 MHz, and turned over by the register 16.
fn clock(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    let mut highs = Vec::new();
    for test in [0, INVERT] {
        sim.write(TEST, test, 1);
        sim.step(100);
        let seen = sim.frame(&[CLOCK], |sim| sim.step(4000));
        let edges: Vec<u64> = seen.iter().skip(1).map(|(at, _)| *at).collect();
        if edges.len() < 1000 || edges.windows(2).any(|two| two[1] - two[0] != SAMPLE / 2) {
            faults.push(format!("{CLOCK}: not 125 MHz with register 16 {test}"));
        }
        // Where in the period of the capture, which does not move, it goes high.
        highs.extend(
            seen.iter()
                .skip(1)
                .find(|(_, p)| p[0] == 1)
                .map(|(at, _)| at % SAMPLE),
        );
    }
    if highs.len() != 2 || highs[0].abs_diff(highs[1]) != SAMPLE / 2 {
        faults.push(format!(
            "{CLOCK}: bit 0 of register 16 does not turn it over"
        ));
    }
    faults
}

/// The input stages by register 16: bit 2 and no other changes what they get, and the coils of the relay are
/// never set. A write in the middle of the two bits that differ is not tried.
fn inputs(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for pads in &STAGES {
        let mut last = SAFE;
        for (n, test) in [4, 0, 7, 3, 0xff, 0xfb, 4].into_iter().enumerate() {
            let want = if test & AMPLIFIER != 0 { DC } else { SAFE };
            let what = format!("{}: register 16 {test:02x}", pads[0]);
            sim.step(n as u64 * 9_363);
            let seen = sim.frame(pads, |sim| {
                sim.write(TEST, test, 1);
                sim.step(3 * FRAMES);
            });
            // `frames` begins with the select high.
            let from = seen
                .iter()
                .position(|(_, p)| p[0] == 1 && p[1] == 0)
                .unwrap_or(0);
            match frames(&seen[from..]) {
                Err(e) => faults.push(format!("{what}: {e}")),
                Ok(list) => {
                    let bytes: Vec<u8> = list.iter().map(|(_, byte)| *byte).collect();
                    let turn = bytes.iter().position(|b| *b != last).unwrap_or(0);
                    if bytes.len() < 2 || turn > 1 || bytes[turn..].iter().any(|b| *b != want) {
                        faults.push(format!("{what}: got {bytes:02x?} after {last:02x}"));
                    }
                }
            }
            last = want;
        }
    }
    faults
}

/// The offset of a channel: 3815 Hz, low for the value plus one of 65536, whole clocks of 8 ns.
fn offset(sim: &mut Sim, channel: usize) -> Faults {
    let mut faults = Faults::new();
    let mut values = VALUES.to_vec();
    if channel == 1 {
        values.reverse();
    }
    let low = |value: u32| u64::from(value >> 1) + 1;
    let mut last = 0x7fff;
    for value in values {
        let what = format!("{}: {value:04x} after {last:04x}", OFFSETS[channel]);
        let seen = sim.frame(&[OFFSETS[channel]], |sim| {
            sim.write([0x0a, 0x0c][channel], value, 2);
            sim.step(PERIOD * SAMPLE * 31 / 10);
        });
        let parts: Vec<(u8, u64)> = seen
            .windows(2)
            .skip(1)
            .map(|two| (two[0].1[0], (two[1].0 - two[0].0) / SAMPLE))
            .collect();
        let mut came = false;
        for two in parts.windows(2) {
            let [(0, down), (1, up)] = *two else {
                continue;
            };
            if down + up != PERIOD || down != low(value) && (came || down != low(last)) {
                faults.push(format!("{what}: low for {down} and high for {up} clocks"));
            }
            came |= down == low(value);
        }
        if !came {
            faults.push(format!("{what}: no period with the new value, {parts:?}"));
        }
        last = value;
    }
    faults
}

/// Runs all parts and prints what is wrong.
pub fn check(d: &Design) -> Result<(), String> {
    let sim = start(d)?;
    let mut more = LOW.to_vec();
    more.push(CLOCK);
    driven(&sim, &more, "gateware/second.v")?;
    if let Some(pad) = ADC.iter().take(8).find(|pad| !sim.pads.contains_key(**pad)) {
        return Err(format!("{pad} is not an input: not gateware/second.v"));
    }
    let mut parts: Vec<(String, Part)> = vec![
        (
            "registers".to_string(),
            Box::new(|d| Ok(registers(&mut start(d)?))),
        ),
        (
            "pauses between bytes".to_string(),
            Box::new(|d| paused(d, few)),
        ),
        (
            "captures of a ramp".to_string(),
            Box::new(|d| Ok(ramps(&mut start(d)?))),
        ),
        (
            "captures of the pattern".to_string(),
            Box::new(|d| Ok(patterns(&mut start(d)?))),
        ),
        (
            "input stages by register 16".to_string(),
            Box::new(|d| Ok(inputs(&mut start(d)?))),
        ),
        (
            "clock of the ADC".to_string(),
            Box::new(|d| Ok(clock(&mut start(d)?))),
        ),
        ("configuration port".to_string(), Box::new(port_stays)),
        (
            "pads that stay low".to_string(),
            Box::new(|d| quiet(d, &LOW)),
        ),
    ];
    for (n, pads) in STAGES.iter().enumerate() {
        parts.push((
            format!("offset {}", n + 1),
            Box::new(move |d| Ok(offset(&mut start(d)?, n))),
        ));
        parts.push((
            format!("input stage {}", n + 1),
            Box::new(move |d| stage(d, pads, DC)),
        ));
    }
    run_parts(d, &parts)
}
