//! `xo2 third`: whether the third gateware for a scope, `gateware/third.v`, does what it does so far:
//! the clock of the capture by `c8 07`, the states, the counts and the addresses of a capture, the
//! version, and a quiet board as the first.
//!
//! No sample is written yet, so a capture is known by what the registers tell of it.

use crate::design::{Design, kind};
use crate::first::{SAFE, STAGES, driven, offsets, quiet, stage, writes};
use crate::run::start;
use crate::sim::{CLKOS_DIVIDER, Sim};
use crate::trial::{Faults, Part, addresses, paused, port_stays, run_parts, same};

/// The clock of the ADC of channel 1, which is CLKOS, and that of the other half, half a period later.
const CLOCK: &str = "PR5A";
const CLOCK2: &str = "PT9B";
/// The switches of a channel on both halves, the sync of the generator.
const LOW: [&str; 3] = ["PL3B", "PT9A", "PR8C"];
const VERSION: [u8; 8] = [0x47, 0x57, 0x03, 0, 0, 0, 0xf3, 0];
/// The command for the divider of CLKOS.
const DIVIDE: u8 = 0xc8;
/// The divider less one as the design is configured, 125 MHz.
const CONFIGURED: u8 = 3;
/// The dividers less one that are tried, one after another: those of the firmware, the last one, the ends.
const DIVIDERS: [u8; 9] = [3, 4, 6, 12, 49, 50, 63, 3, 32];
/// What the design may not take: CLKOS faster than 125 MHz or slower than 7.8 MHz.
const REFUSED: [u8; 8] = [0, 1, 2, 64, 67, 127, 128, 255];

const STATUS: u8 = 0x00;
const TRIGGER_AT: u8 = 0x01;
const TRIGGER: u8 = 0x02;
const END: u8 = 0x03;
const PRE: u8 = 0x06;
const POST: u8 = 0x08;
const MODE: u8 = 0x0e;
const DIVIDER: u8 = 0x0f;
const WAIT: u8 = 0x13;
const START: u8 = 0x17;
/// Bits of the register 02: the trigger is on channel 1, and a capture without a trigger.
const SOURCE: u32 = 1;
const FORCE: u32 = 4;
/// Bits of the register 17.
const AUTO: u32 = 1;
const ROLL: u32 = 2;
/// The status of a capture that is complete without a trigger, and its bit that the ring is full.
const COMPLETE: u8 = 0x12;
const ROUND: u8 = 0x20;
/// Pairs of bytes in the ring.
const PAIRS: u64 = 3072;
/// The steps of a period of the wait of an auto sweep, 65536 clocks of 62.5 MHz.
const BEAT: u64 = 65536 * 8;
/// Clocks of the capture that what a register tells may be old: it goes there and back between the clocks.
const OLD: u64 = 40;

/// Whether the PLL takes its registers from the EFB. The wires between the two are fixed.
fn pll_port(d: &Design) -> Result<Faults, String> {
    let mut tiles = d.grid.iter().filter(|t| kind(t).starts_with("GPLL"));
    Ok(if tiles.any(|t| d.is(t, "PLL_USE_WB", "ENABLED")) {
        Faults::new()
    } else {
        vec!["PLL_USE_WB is not ENABLED: c8 07 does nothing".to_string()]
    })
}

/// Whether the clock of the ADC has the divider `want` less one.
fn runs(faults: &mut Faults, sim: &mut Sim, what: &str, want: u8) {
    // The period before it ends first, and the logic follows the clock.
    sim.step(2 * 128);
    let period = u64::from(want) + 1;
    let seen = sim.frame(&[CLOCK], |sim| sim.step(10 * period));
    let rises: Vec<u64> = seen
        .iter()
        .skip(1)
        .filter(|(_, pads)| pads[0] == 1)
        .map(|(at, _)| *at)
        .collect();
    if rises.len() < 8 || rises.windows(2).any(|two| two[1] - two[0] != period) {
        faults.push(format!("{what}: {CLOCK} is not 500 MHz / {period}"));
    }
}

/// The divider of CLKOS, and what may not change it.
fn clock(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    runs(&mut faults, sim, "at the start", CONFIGURED);
    for divider in DIVIDERS {
        // The firmware sends it twice.
        for time in ["once", "twice"] {
            sim.spi(&[DIVIDE, CLKOS_DIVIDER, divider], 0);
            runs(&mut faults, sim, &format!("{divider} {time}"), divider);
        }
        for refused in REFUSED {
            sim.spi(&[DIVIDE, CLKOS_DIVIDER, refused], 0);
            runs(&mut faults, sim, &format!("{refused}, refused"), divider);
            // The simulation does not change the clock for a 0, so the register is looked at too.
            if sim.efb.register(CLKOS_DIVIDER) != divider {
                faults.push(format!("{refused} was written to the divider of CLKOS"));
            }
        }
    }
    // Frames that are not for it, or cut short, and one with bytes after the divider.
    let last = DIVIDERS[DIVIDERS.len() - 1];
    for frame in [
        &[DIVIDE][..],
        &[DIVIDE, CLKOS_DIVIDER],
        &[0xa8, CLKOS_DIVIDER, 9, 9, 9, 9],
        &[0xa0, CLKOS_DIVIDER, 9, 9, 9],
        &[0xa4, CLKOS_DIVIDER, 9, 9, 9],
        &[0x50, CLKOS_DIVIDER, 9, 9, 9],
        &[0, DIVIDE, CLKOS_DIVIDER, 9],
    ] {
        sim.spi(frame, 0);
        runs(&mut faults, sim, &format!("{frame:02x?}"), last);
    }
    sim.spi(&[DIVIDE, CLKOS_DIVIDER, 9, 19, CLKOS_DIVIDER, 29], 0);
    runs(&mut faults, sim, "bytes after the divider", 9);
    same(&mut faults, "register 05", &sim.read(5, 8), &VERSION);
    faults.extend(addresses(sim, &[CLKOS_DIVIDER]));
    faults
}

/// `c8` with every register of the EFB, 70 to 75 among them: only that of the divider is written.
fn others(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for register in (0..=255).filter(|r| *r != CLKOS_DIVIDER) {
        sim.spi(&[DIVIDE, register, 0x29, 0x2a, 0x2b], 0);
    }
    faults.extend(addresses(sim, &[]));
    runs(&mut faults, sim, "c8 with other registers", CONFIGURED);
    faults
}

/// The divider and the version with pauses between the bytes.
fn few(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for divider in [4, 49] {
        sim.spi(&[DIVIDE, CLKOS_DIVIDER, divider], 0);
        runs(&mut faults, sim, &format!("{divider}"), divider);
        same(&mut faults, "register 05", &sim.read(5, 8), &VERSION);
    }
    faults
}

/// The version, the status, and zeros everywhere else, before and after writes.
fn registers(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for (when, first) in [("at the start", true), ("after writes", false)] {
        for register in 0..=255 {
            let want = match register {
                // The writes leave it in a roll.
                STATUS | TRIGGER_AT | END | WAIT if !first => continue,
                STATUS => [COMPLETE; 8],
                5 => VERSION,
                _ => [0; 8],
            };
            let what = format!("register {register:02x} {when}");
            same(&mut faults, &what, &sim.read(register, 8), &want);
        }
        writes(sim);
    }
    faults.extend(addresses(sim, &[CLKOS_DIVIDER]));
    faults
}

/// The clocks of the two halves of the ADC by the register 0e.
fn halves(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for mode in (0..64).chain([0x0c, 0]) {
        sim.write(MODE, mode, 1);
        sim.step(100);
        let seen = sim.frame(&[CLOCK, CLOCK2], |sim| sim.step(400));
        for (n, channel) in [(0, 4), (1, 8)] {
            let mut turns: Vec<u64> = seen
                .windows(2)
                .filter(|two| two[0].1[n] != two[1].1[n])
                .map(|two| two[1].0)
                .collect();
            let on = mode & (1 | channel) != 0;
            let runs = turns.len() > 100 && turns.windows(2).all(|two| two[1] - two[0] == 2);
            turns.truncate(1);
            if on && !runs || !on && (!turns.is_empty() || seen[0].1[n] != 0) {
                faults.push(format!("0e {mode:02x}: the clock {n} of the ADC"));
            }
        }
        if mode & 1 != 0 && seen.iter().skip(1).any(|(_, pads)| pads[0] == pads[1]) {
            faults.push(format!(
                "0e {mode:02x}: the clocks are not half a period apart"
            ));
        }
    }
    faults
}

/// A capture without a trigger on an edge.
#[derive(Clone, Copy, Debug)]
struct Shot {
    mode: u32,
    divider: u32,
    pre: u32,
    post: u32,
    source: u32,
}

const SHOT: Shot = Shot {
    mode: 0x0c,
    divider: 0,
    pre: 64,
    post: 64,
    source: SOURCE,
};

impl Shot {
    /// One channel, so that a sample is a byte.
    fn single(self) -> bool {
        self.mode & 1 == 0 && self.mode & 0x0c != 0x0c
    }

    /// Writes the registers as the firmware does, each twice.
    fn set(self, sim: &mut Sim) {
        for (register, value, size) in [
            (DIVIDER, self.divider, 4),
            (MODE, self.mode, 1),
            (PRE, self.pre, 2),
            (POST, self.post, 2),
            (TRIGGER, self.source | FORCE, 1),
        ] {
            sim.write(register, value, size);
            sim.write(register, value, size);
        }
    }

    /// The clocks of the capture, and some more.
    fn clocks(self) -> u64 {
        (u64::from(self.pre) + u64::from(self.post) + 4) * (u64::from(self.divider) + 1) + 100
    }

    /// Whether the registers tell of this capture, with the sample of the trigger one of the first that can
    /// be: the samples before it, and those that are taken while the states change.
    fn told(self, sim: &mut Sim) -> Result<(), String> {
        let status = sim.read(STATUS, 1)[0];
        let number = |bytes: Vec<u8>| u64::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        let [trigger, end, edge] = [TRIGGER_AT, END, WAIT].map(|r| number(sim.read(r, 2)));
        let post = u64::from(self.post.max(1));
        let right = (0..=2 + 8 / (u64::from(self.divider) + 1)).any(|late| {
            let sample = u64::from(self.pre) + late;
            let (byte, pairs) = if self.single() {
                (sample, (sample + post).div_ceil(2))
            } else {
                let odd = u64::from(self.mode & 1 & self.source);
                (2 * sample + odd, sample + post)
            };
            let round = if pairs >= PAIRS { ROUND } else { 0 };
            status == COMPLETE | round && end == pairs % PAIRS && edge == byte % (2 * PAIRS)
        });
        if right && trigger == edge / 2 {
            Ok(())
        } else {
            Err(format!(
                "{self:x?}: status {status:02x}, 01 {trigger}, 03 {end}, 13 {edge}"
            ))
        }
    }
}

/// Runs the capture for so many clocks of its own.
fn clocks(sim: &mut Sim, count: u64) {
    sim.step(count * sim.clkos_period());
}

/// Takes captures one after another.
fn shots(sim: &mut Sim, clock: u8, list: &[Shot]) -> Faults {
    let mut faults = Faults::new();
    sim.divide_clkos(clock);
    for shot in list {
        shot.set(sim);
        sim.write(START, 0, 1);
        clocks(sim, shot.clocks());
        // Nothing moves after the end.
        for _ in 0..2 {
            if let Err(e) = shot.told(sim) {
                faults.push(format!("c8 07 {clock}: {e}"));
            }
            clocks(sim, 200);
        }
    }
    faults
}

/// The counts of a capture in every mode.
fn counts(sim: &mut Sim, clock: u8) -> Faults {
    let mut list = Vec::new();
    for mode in [0x04, 0x08, 0x0c, 0x05, 0x09, 0x0d] {
        for (pre, post) in [
            (0, 0),
            (0, 1),
            (1, 2),
            (2, 1),
            (5, 3),
            (64, 64),
            (101, 34),
            (33, 100),
        ] {
            for divider in [0, 1, 2, 9] {
                let source = (pre ^ mode >> 3) & 1;
                list.push(Shot {
                    mode,
                    divider,
                    pre,
                    post,
                    source,
                });
            }
        }
    }
    shots(sim, clock, &list)
}

/// Captures that go round the ring.
fn long(sim: &mut Sim) -> Faults {
    let mut list = Vec::new();
    for mode in [0x04, 0x0c, 0x05] {
        for (pre, post) in [
            (1536, 1536),
            (3072, 3072),
            (3000, 72),
            (40, 3033),
            (3073, 6200),
        ] {
            list.push(Shot {
                mode,
                pre,
                post,
                ..SHOT
            });
        }
    }
    shots(sim, CONFIGURED, &list)
}

/// The pairs that a roll has taken `since` clocks after its start.
fn rolled(since: u64, divider: u32) -> u64 {
    since / (u64::from(divider) + 1) + 1
}

/// Reads the end of a roll and says whether it can be right between two clocks after the start: the
/// numbers move while they are read, and the two bytes have to be of one moment.
fn follows(sim: &mut Sim, begin: u64, divider: u32) -> Result<(), String> {
    let from = (sim.clkos() - begin).saturating_sub(OLD);
    let end = sim.read(END, 2);
    let to = sim.clkos() - begin;
    let end = u64::from(u16::from_le_bytes([end[0], end[1]]));
    let least = if from == 0 { 0 } else { rolled(from, divider) };
    if (least..=rolled(to, divider)).any(|pairs| pairs % PAIRS == end) {
        Ok(())
    } else {
        Err(format!(
            "divider {divider}: 03 is {end} between the clocks {from} and {to}"
        ))
    }
}

/// The dividers, by how far a roll is before and after the clock of a sample.
fn dividers(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    for (divider, sample) in [
        (0, 5000),
        (1, 3000),
        (4, 2000),
        (99, 700),
        (254, 700),
        (255, 700),
        (256, 700),
        (257, 700),
        (511, 700),
        (512, 700),
        (999, 300),
        (65535, 3),
        (65536, 3),
        (131071, 2),
        (131328, 2),
    ] {
        Shot { divider, ..SHOT }.set(sim);
        sim.write(START, ROLL, 1);
        let begin = sim.clkos();
        let at = sample * (u64::from(divider) + 1);
        for (n, to) in [at / 2, at - 250, at + 100].into_iter().enumerate() {
            clocks(sim, (begin + to).saturating_sub(sim.clkos()));
            // The same divider again, and what is not the whole of another, change nothing.
            if n == 0 {
                sim.write(DIVIDER, divider, 4);
                sim.write(DIVIDER, 0x0101_0101, 3);
                sim.write(MODE, SHOT.mode, 1);
            }
            faults.extend(follows(sim, begin, divider).err());
        }
        // The ring may become full while the status is read.
        let from = (sim.clkos() - begin).saturating_sub(OLD);
        let status = sim.read(STATUS, 1)[0];
        let to = sim.clkos() - begin;
        let full = |since| rolled(since, divider) >= PAIRS;
        let round = status == ROUND;
        if status & !ROUND != 0 || full(from) && !round || !full(to) && round {
            faults.push(format!(
                "roll, divider {divider}: status {status:02x} between the clocks {from} and {to}"
            ));
        }
    }
    faults
}

/// Reads of a roll that takes a pair at every clock, at every phase of the two clocks.
fn torn(sim: &mut Sim, clock: u8) -> Faults {
    let mut faults = Faults::new();
    sim.divide_clkos(clock);
    SHOT.set(sim);
    sim.write(START, ROLL, 1);
    let begin = sim.clkos();
    for n in 0..500 {
        sim.step(n % 97);
        if let Err(e) = follows(sim, begin, 0) {
            faults.push(format!("c8 07 {clock}, read {n}: {e}"));
        }
    }
    faults
}

/// Starts from every state: what is read right after one is never of the capture before.
fn starts(sim: &mut Sim, clock: u8) -> Faults {
    let mut faults = Faults::new();
    sim.divide_clkos(clock);
    let slow = Shot {
        mode: 0x04,
        divider: 9,
        pre: 700,
        post: 300,
        ..SHOT
    };
    let mut check = |sim: &mut Sim, from: &str| {
        for what in [("once", 1), ("twice", 2)] {
            for _ in 0..what.1 {
                sim.write(START, 0, 1);
            }
            let begin = sim.clkos();
            let what = format!("c8 07 {clock}: a start from {from}, {}", what.0);
            // The state 1, not complete, and few samples.
            same(&mut faults, &what, &sim.read(STATUS, 1), &[0x04]);
            let end = sim.read(END, 2);
            let most = (sim.clkos() - begin + 20) / 20 + 2;
            if u64::from(u16::from_le_bytes([end[0], end[1]])) > most {
                faults.push(format!("{what}: 03 is {end:02x?}, not above {most}"));
            }
            clocks(sim, slow.clocks());
            faults.extend(slow.told(sim).err().map(|e| format!("{what}: {e}")));
        }
    };
    slow.set(sim);
    check(sim, "complete");
    sim.write(START, 0, 1);
    clocks(sim, 1000);
    check(sim, "the samples before the trigger");
    sim.write(START, 0, 1);
    clocks(sim, 8500);
    check(sim, "the samples after it");
    sim.write(TRIGGER, slow.source, 1);
    sim.write(START, 0, 1);
    clocks(sim, 8500);
    let waiting = sim.read(STATUS, 1);
    sim.write(TRIGGER, slow.source | FORCE, 1);
    // The trigger that it now has is let go by.
    check(sim, "the wait for the trigger");
    sim.write(START, ROLL, 1);
    clocks(sim, 1000);
    let rolling = sim.read(STATUS, 1);
    check(sim, "the roll");
    same(&mut faults, "the wait", &waiting, &[0x08]);
    same(&mut faults, "the roll", &rolling, &[0x00]);
    faults
}

/// The numbers of a register are taken whole: a write that is cut short changes nothing.
fn whole(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    let shot = Shot {
        pre: 0x0123,
        post: 0x0154,
        ..SHOT
    };
    shot.set(sim);
    sim.write(PRE, 0x02, 1);
    sim.write(POST, 0x02, 1);
    sim.spi(&[0xa8, MODE], 0);
    sim.spi(&[0xa8, START], 0);
    same(&mut faults, "no start", &sim.read(STATUS, 1), &[COMPLETE]);
    // Other registers in between.
    sim.write(0x1c, 0x7777, 2);
    sim.write(5, 0x0102_0304, 4);
    // More bytes than the register has.
    sim.write(TRIGGER, 0xffff_ff00 | shot.source | FORCE, 4);
    sim.write(START, 0xffff_ff00, 4);
    clocks(sim, shot.clocks());
    faults.extend(shot.told(sim).err());
    faults
}

/// The wait of an auto sweep, in periods of 1.05 ms, and a normal sweep that waits for ever.
fn waits(sim: &mut Sim, wait: u32) -> Faults {
    let mut faults = Faults::new();
    SHOT.set(sim);
    sim.write(TRIGGER, SOURCE, 1);
    sim.write(WAIT, wait, 2);
    for (sweep, what) in [(AUTO, "auto"), (0, "normal")] {
        // Not at the beginning of a period.
        sim.step(BEAT / 3);
        sim.write(START, sweep, 1);
        let begin = sim.step_no;
        let last = begin + (u64::from(wait) + 1) * BEAT + 5000;
        let mut end = None;
        while sim.step_no < last && end.is_none() {
            sim.step(4000);
            let status = sim.read(STATUS, 1)[0];
            if status & 0x1c > 0x08 {
                end = Some(sim.step_no - begin);
                if status & !ROUND != COMPLETE && status & !ROUND != 0x0c {
                    faults.push(format!("{what}, wait {wait}: status {status:02x}"));
                }
            }
        }
        let least = u64::from(wait) * BEAT;
        match (sweep, end) {
            (AUTO, Some(end)) if end >= least => {}
            (0, None) => {}
            _ => faults.push(format!("{what}, wait {wait}: {end:?} steps of 2 ns")),
        }
    }
    faults
}

/// A start while the last capture has waited long enough, but has no sample to trigger on yet: the new
/// one waits all of its own time.
fn again(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    // A sample every half period of the wait, and none before the trigger.
    let shot = Shot {
        divider: 65535,
        pre: 0,
        post: 1,
        ..SHOT
    };
    shot.set(sim);
    sim.write(TRIGGER, SOURCE, 1);
    sim.write(WAIT, 1, 2);
    for (n, restart) in [false, true, true, true, true].into_iter().enumerate() {
        // The periods run on from the beginning. From 0.95 of one on, the wait is over after 1.05 and
        // the samples are at 1 and 1.5.
        let phase = sim.step_no % BEAT;
        sim.step((BEAT + BEAT * 95 / 100 - phase) % BEAT);
        sim.write(START, AUTO, 1);
        sim.step(BEAT * 5 / 4 + 3 * n as u64);
        same(
            &mut faults,
            "the wait is over",
            &sim.read(STATUS, 1),
            &[0x08],
        );
        if restart {
            sim.write(START, AUTO, 1);
        }
        // Past the next sample, and before the end of the new wait.
        sim.step(BEAT * 7 / 10);
        let want = if restart { 0x08 } else { COMPLETE };
        same(&mut faults, "after it", &sim.read(STATUS, 1), &[want]);
    }
    faults
}

/// A few captures, for `paused`.
fn little(sim: &mut Sim) -> Faults {
    let mut faults = few(sim);
    for clock in [CONFIGURED, 49] {
        let one = Shot {
            mode: 0x04,
            pre: 300,
            post: 21,
            ..SHOT
        };
        faults.extend(shots(sim, clock, &[SHOT, one]));
    }
    faults
}

/// Runs all parts and prints what is wrong.
pub fn check(d: &Design) -> Result<(), String> {
    let mut more = LOW.to_vec();
    more.extend([CLOCK, CLOCK2]);
    driven(&start(d)?, &more, "gateware/third.v")?;
    let mut parts: Vec<(String, Part)> = vec![
        (
            "registers".to_string(),
            Box::new(|d| Ok(registers(&mut start(d)?))),
        ),
        (
            "pauses between bytes".to_string(),
            Box::new(|d| paused(d, little)),
        ),
        (
            "clock of the capture".to_string(),
            Box::new(|d| Ok(clock(&mut start(d)?))),
        ),
        (
            "other registers of the EFB".to_string(),
            Box::new(|d| Ok(others(&mut start(d)?))),
        ),
        (
            "clocks of the ADC".to_string(),
            Box::new(|d| Ok(halves(&mut start(d)?))),
        ),
        (
            "captures round the ring".to_string(),
            Box::new(|d| Ok(long(&mut start(d)?))),
        ),
        (
            "divider of the samples".to_string(),
            Box::new(|d| Ok(dividers(&mut start(d)?))),
        ),
        (
            "registers taken whole".to_string(),
            Box::new(|d| Ok(whole(&mut start(d)?))),
        ),
        ("port of the PLL".to_string(), Box::new(pll_port)),
        ("configuration port".to_string(), Box::new(port_stays)),
        (
            "offsets".to_string(),
            Box::new(|d| Ok(offsets(&mut start(d)?))),
        ),
        (
            "pads that stay low".to_string(),
            Box::new(|d| quiet(d, &LOW)),
        ),
    ];
    // 125 MHz, 100 MHz, 10 MHz and the slowest clock.
    for clock in [CONFIGURED, 4, 49, 63] {
        parts.push((
            format!("counts, c8 07 {clock}"),
            Box::new(move |d| Ok(counts(&mut start(d)?, clock))),
        ));
        parts.push((
            format!("reads of a roll, c8 07 {clock}"),
            Box::new(move |d| Ok(torn(&mut start(d)?, clock))),
        ));
        parts.push((
            format!("starts, c8 07 {clock}"),
            Box::new(move |d| Ok(starts(&mut start(d)?, clock))),
        ));
    }
    parts.push((
        "start while an auto sweep waits".to_string(),
        Box::new(|d| Ok(again(&mut start(d)?))),
    ));
    for wait in [0, 1, 2] {
        parts.push((
            format!("wait of an auto sweep, {wait}"),
            Box::new(move |d| Ok(waits(&mut start(d)?, wait))),
        ));
    }
    for (n, pads) in STAGES.iter().enumerate() {
        parts.push((
            format!("input stage {}", n + 1),
            Box::new(move |d| stage(d, pads, SAFE)),
        ));
    }
    run_parts(d, &parts)
}
