//! `xo2 third`: whether the third gateware for a scope, `gateware/third.v`, does what it does so far:
//! the clock of the capture by `c8 07`, the captures with their samples and their trigger, the input stages
//! with their relays, the offsets, the test signal, and the version.
//!
//! The ADC is one that gives a new code to both halves right after each rising edge of CLKOS. The simulation
//! knows no delays: which edge of its clocks is the right one for a scope is not told here.

use crate::design::{Design, kind};
use crate::first::{OFFSETS, SAFE, STAGES, driven, frames, writes};
use crate::pins::ADC;
use crate::run::start;
use crate::second::{RING, differs, pattern, samples};
use crate::sim::{CLKOS_DIVIDER, STEP_NS, Sig, Sim};
use crate::trial::{
    CLOCK as PULSE, Faults, PERIOD, Part, VALUES, addresses, codes, paused, phases, port_stays,
    run_parts, same,
};

/// The clock of the ADC of channel 1, which is CLKOS, and that of the other half, half a period later.
const CLOCK: &str = "PR5A";
const CLOCK2: &str = "PT9B";
/// The test signal.
const SYNC: &str = "PR8C";
/// The switches of a channel on both halves, channel 1 and 2.
const JOIN: [&str; 2] = ["PL3B", "PT9A"];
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
const LEVELS: u8 = 0x03;
const PRE: u8 = 0x06;
const POST: u8 = 0x08;
const MODE: u8 = 0x0e;
const DIVIDER: u8 = 0x0f;
const WAIT: u8 = 0x13;
const TEST: u8 = 0x16;
const START: u8 = 0x17;
const SQUARE: u8 = 0x18;
/// Bits of the register 02: the trigger is on channel 1, and a capture without a trigger.
const SOURCE: u32 = 1;
const FORCE: u32 = 4;
/// No edge triggers, and the bits for the falling edge and for both.
const NONE: u32 = 2;
const FALLING: u32 = 8;
const BOTH: u32 = 0x10;
/// Bits of the register 16: the clock of the half 1 inverted, the pattern, the clock of the half 2.
const INVERT: [u32; 2] = [1, 4];
const PATTERN: u32 = 2;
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

/// The clocks of the ADC as register 16 inverts them, against CLKOS, and the switches by register 0e.
fn switches(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    sim.write(MODE, 0x0d, 1);
    for test in [0, INVERT[0], INVERT[1], INVERT[0] | INVERT[1], PATTERN, 0] {
        sim.write(TEST, test, 1);
        sim.step(100);
        for _ in 0..8 {
            let before = sim.clkos();
            while sim.clkos() == before {
                sim.step(1);
            }
            // Just after a rising edge of CLKOS.
            let got = [sim.pad(CLOCK), sim.pad(CLOCK2)];
            let want = [
                u8::from(test & INVERT[0] == 0),
                u8::from(test & INVERT[1] != 0),
            ];
            if got != want {
                faults.push(format!(
                    "16 {test:02x}: the clocks are {got:?} and not {want:?}"
                ));
            }
        }
    }
    for (mode, want) in [
        (0x15, [1, 0]),
        (0x29, [0, 1]),
        (0x3d, [0, 0]),
        (0x0c, [0, 0]),
    ] {
        sim.write(MODE, mode, 1);
        sim.step(100);
        let got = JOIN.map(|pad| sim.pad(pad));
        if got != want {
            faults.push(format!("0e {mode:02x}: the switches are {got:?}"));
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
    // What is counted is the same at every clock: with the slow ones it is how the registers get there.
    let dividers: &[u32] = if clock < 10 { &[0, 1, 2, 9] } else { &[0, 2] };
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
            for &divider in dividers {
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

/// Numbers that look random and are the same in every run: splitmix64.
struct Random(u64);

impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (x ^ (x >> 31)) % below
    }
}

/// The codes of both halves of the ADC, by the clock, over and over again.
type Codes = [Vec<u8>; 2];
/// Clocks until the codes come again: no multiple of the length of the ring.
const TURN: usize = 20011;

/// A signal around `level`: a walk, noise, or a square wave with some noise.
fn wave(random: &mut Random, level: u8) -> Vec<u8> {
    // Down, up and down, for the comparator to have the same state whatever was before.
    let mut out = vec![0; 8];
    out.extend([255; 8]);
    out.extend([0; 8]);
    let (kind, reach) = (random.next(3), 4 + random.next(60) as i64);
    let half = 3 + random.next(400) as usize;
    let middle = i64::from(level) + random.next(21) as i64 - 10;
    let mut at = middle;
    while out.len() < TURN {
        at = match kind {
            0 => (at + random.next(9) as i64 - 4).clamp(middle - reach, middle + reach),
            1 => middle - reach + random.next(2 * reach as u64 + 1) as i64,
            _ => {
                let side = if out.len() / half % 2 == 0 {
                    -reach
                } else {
                    reach
                };
                middle + side + random.next(7) as i64 - 3
            }
        };
        out.push(at.clamp(0, 255) as u8);
    }
    out
}

/// The clocks at which the comparator changes as `edge` asks, by the rules of Hantek's: "The trigger" under
/// "The acquisition in the configuration" in docs/fpga.md.
fn edges(codes: &[u8], [low, level, high]: [u8; 3], edge: u32) -> Vec<bool> {
    let (rising, falling) = match edge & (FALLING | BOTH) {
        FALLING => (false, true),
        BOTH => (true, true),
        _ => (true, false),
    };
    let (mut up, mut armed) = (false, false);
    let mut out = Vec::new();
    // Twice, for the state at the beginning to be that after the last code.
    for &code in codes.iter().chain(codes) {
        let change = if up {
            code < low || code < level && armed
        } else {
            code >= high || code >= level && armed
        };
        if change {
            (up, armed) = (!up, false);
        }
        armed |= if up { code >= high } else { code < low };
        out.push(edge & NONE == 0 && change && if up { rising } else { falling });
    }
    out.split_off(codes.len())
}

/// Puts the codes on the pads of the ADC, from the next rising edge of CLKOS on. Gives the number of that edge.
fn give(sim: &mut Sim, codes: &Codes) -> u64 {
    let pads: Vec<Sig> = ADC.iter().map(|name| sim.input_pad(name)).collect();
    let (codes, from) = (codes.clone(), sim.clkos() + 1);
    sim.feed = Some(Box::new(move |edge| {
        let clock = (edge - from) as usize % TURN;
        // The pads of the half 2 are from its bit 7 down.
        let place = |n: usize| if n < 8 { (0, n) } else { (1, 15 - n) };
        let level = |(half, bit): (usize, usize)| codes[half][clock] >> bit & 1;
        pads.iter()
            .enumerate()
            .map(|(n, &pad)| (pad, level(place(n))))
            .collect()
    }));
    from
}

/// A capture with a trigger on an edge.
#[derive(Clone, Copy, Debug)]
struct Aim {
    shot: Shot,
    edge: u32,
    levels: [u8; 3],
}

impl Aim {
    /// The bytes that a sample taken at a clock leaves in the ring.
    fn bytes(self, codes: &Codes, clock: u64) -> Vec<u8> {
        let [one, two] = [0, 1].map(|half: usize| codes[half][clock as usize % TURN]);
        match self.shot.mode & 0x0d {
            // The interleaved sampling: the half 2 is first, whichever channel it is.
            mode if mode & 1 != 0 => vec![two, one],
            0x0c => vec![one, two],
            0x04 => vec![one],
            _ => vec![two],
        }
    }

    /// Takes the capture and says what is wrong with it.
    fn take(self, sim: &mut Sim, codes: &Codes, random: &mut Random) -> Result<(), String> {
        let shot = self.shot;
        let every = u64::from(shot.divider) + 1;
        shot.set(sim);
        for _ in 0..2 {
            let [low, level, high] = self.levels.map(u32::from);
            sim.write(LEVELS, low | level << 8 | high << 16, 3);
            sim.write(TRIGGER, shot.source | self.edge, 1);
        }
        let from = give(sim, codes);
        clocks(sim, 60 + random.next(400));
        sim.write(START, 0, 1);
        let begin = sim.clkos() - from;
        let longest = shot.clocks() + 2 * TURN as u64 + 4 * every;
        let mut status = 0;
        while status & 2 == 0 {
            if sim.clkos() - from > begin + longest {
                return Err(format!("not complete, status {status:02x}"));
            }
            clocks(sim, 100);
            status = sim.read(STATUS, 1)[0];
        }
        // What comes after the end is not to be seen in it.
        clocks(sim, 300);
        let number = |bytes: Vec<u8>| u64::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        let [pairs, end, edge] = [TRIGGER_AT, END, WAIT].map(|r| number(sim.read(r, 2)));
        if sim.read(STATUS, 1)[0] != status || pairs != edge / 2 {
            return Err(format!("status {status:02x}, 01 {pairs}, 13 {edge}"));
        }
        let size = if shot.single() { 1 } else { 2 };
        let ring = 2 * PAIRS;
        let most = (sim.clkos() - from - begin) / every + 2;
        let source = if shot.source == SOURCE { 0 } else { 1 };
        let found = edges(&codes[source], self.levels, self.edge);
        let is_edge = |clock: u64| found[clock as usize % TURN];
        let odd = if size == 1 {
            0
        } else {
            u64::from(shot.mode & 1 & shot.source)
        };
        let (pre, post) = (u64::from(shot.pre), u64::from(shot.post.max(1)));
        // The bytes, but not more than some hundreds of the end of a long capture, now and then all of them.
        let many = if random.next(8) == 0 { ring } else { 700 };
        let mut held: Option<Vec<u8>> = None;
        let mut why = "no sample is that of the trigger".to_string();
        for sample in (pre..=most).filter(|sample| (sample * size + odd) % ring == edge) {
            let total = ((sample + post) * size).next_multiple_of(2);
            let full = if total / 2 >= PAIRS { ROUND } else { 0 };
            if end != total / 2 % PAIRS || status != COMPLETE | 1 | full {
                why = format!("sample {sample}: status {status:02x}, 03 {end}");
                continue;
            }
            let count = total.min(ring).min(many);
            let bytes = held.get_or_insert_with(|| {
                samples(sim, ((total - count) % ring) as usize, count as usize)
            });
            // The clock of the first sample is known but for the time that the start takes.
            for first in begin.saturating_sub(40)..begin + 20 {
                let at = |n: u64| first + n * every;
                let want = (total - count..total).map(|n| {
                    let sample = n / size;
                    self.bytes(codes, at(sample))[(n % size) as usize]
                });
                if !want.eq(bytes.iter().copied()) {
                    continue;
                }
                // The first edge from the wait on is the one, and the sample the first that has it.
                let trigger = at(sample);
                let waiting = at(pre.saturating_sub(1)) + 7;
                if !(trigger.saturating_sub(every - 1)..=trigger).any(is_edge) {
                    why = format!("sample {sample}, clock {trigger}: no edge");
                } else if (waiting..=trigger.saturating_sub(every)).any(is_edge) {
                    why = format!("sample {sample}, clock {trigger}: not the first edge");
                } else {
                    return Ok(());
                }
            }
            why = format!("sample {sample} of {total} bytes, no place fits: {why}");
        }
        Err(why)
    }
}

/// Captures of random signals with random settings.
fn aims(sim: &mut Sim, clock: u8, seed: u64, count: usize) -> Faults {
    let mut faults = Faults::new();
    let mut random = Random(seed);
    sim.divide_clkos(clock);
    for n in 0..count {
        let level = random.next(256) as u8;
        // The distances of the firmware, others, and none.
        let [down, up] =
            [0, 1].map(|_| [10, 10, random.next(40) as u8, 0][random.next(4) as usize]);
        let levels = match random.next(6) {
            0 => [0, level, 255],
            _ => [level.saturating_sub(down), level, level.saturating_add(up)],
        };
        let codes = [0, 1].map(|_| wave(&mut random, level));
        let counts = [0, 1, 2, 3, 63, 64, 100, 255, 256, 257, 511, 513];
        let count = |random: &mut Random| match random.next(12) {
            0 => 1000 + random.next(2500) as u32,
            _ => counts[random.next(counts.len() as u64) as usize],
        };
        let aim = Aim {
            shot: Shot {
                mode: [0x04, 0x08, 0x0c, 0x05, 0x09, 0x15][n % 6],
                divider: [0, 0, 1, 2, 3, 9, 30][random.next(7) as usize],
                pre: count(&mut random),
                post: count(&mut random),
                source: random.next(2) as u32,
            },
            edge: [0, FALLING, BOTH, FALLING | BOTH][random.next(4) as usize],
            levels,
        };
        // A signal that never passes has no trigger, which `untriggered` looks at.
        let half = if aim.shot.source == SOURCE { 0 } else { 1 };
        if !edges(&codes[half], levels, aim.edge).contains(&true) {
            continue;
        }
        if let Err(e) = aim.take(sim, &codes, &mut random) {
            faults.push(format!("c8 07 {clock}, {n}, {aim:x?}: {e}"));
        }
    }
    faults
}

/// The longest captures, round the ring, read whole.
fn whole_ring(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    let mut random = Random(77);
    for (mode, pre, post) in [
        (0x04, 3072, 3072),
        (0x0c, 1536, 1536),
        (0x0c, 3000, 3072),
        (0x05, 40, 3500),
        (0x08, 5000, 1143),
        (0x04, 1, 6400),
    ] {
        let codes = [0, 1].map(|_| wave(&mut random, 128));
        let shot = Shot {
            mode,
            pre,
            post,
            ..SHOT
        };
        let aim = Aim {
            shot,
            edge: BOTH,
            levels: [118, 128, 138],
        };
        if !edges(&codes[0], aim.levels, BOTH).contains(&true) {
            continue;
        }
        // 8 tries at most until all is read: `take` reads all now and then.
        for _ in 0..3 {
            if let Err(e) = aim.take(sim, &codes, &mut random) {
                faults.push(format!("{aim:x?}: {e}"));
            }
        }
    }
    faults
}

/// No trigger where there is none: with bit 1 of register 02, and by an edge of the other channel. What
/// triggers without an edge leaves bit 0 of the status clear.
fn untriggered(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    // Channel 1 goes up and down, and channel 2 stands still.
    let square = |n: usize| if n / 50 % 2 == 0 { 100 } else { 160 };
    let codes = [(0..TURN).map(square).collect(), vec![90; TURN]];
    SHOT.set(sim);
    give(sim, &codes);
    for (control, want) in [
        (SOURCE, 0x13),
        (0, 0x28),
        (SOURCE | NONE, 0x28),
        (SOURCE | FALLING, 0x13),
        (SOURCE | FALLING | NONE, 0x28),
        (FORCE, 0x12),
        (SOURCE | NONE | FORCE, 0x12),
    ] {
        sim.write(TRIGGER, control, 1);
        clocks(sim, 200);
        sim.write(START, 0, 1);
        clocks(sim, 5000);
        same(
            &mut faults,
            &format!("02 {control:02x}"),
            &sim.read(STATUS, 1),
            &[want],
        );
    }
    faults
}

/// The pattern in the whole ring, and reads of it over the ends of the blocks and of the ring.
fn patterns(sim: &mut Sim) -> Faults {
    let mut faults = Faults::new();
    sim.write(TEST, PATTERN, 1);
    for mode in [0x0c, 0x04, 0x05] {
        Shot {
            mode,
            pre: 3072,
            post: 3080,
            ..SHOT
        }
        .set(sim);
        sim.write(START, 0, 1);
        clocks(sim, 6500);
        for (from, count) in [
            (0, RING),
            (1, 3),
            (255, 4),
            (2047, 2),
            (2040, 20),
            (4095, 3),
            (6143, 6),
            (6100, 100),
        ] {
            let got = samples(sim, from, count);
            let want = (from..from + count).map(|n| pattern(n % RING));
            differs(
                &mut faults,
                &format!("0e {mode:02x}, pattern from {from}"),
                &got,
                want,
            );
        }
    }
    faults
}

/// The bits of the coils of the relay in the byte of an input stage.
const COILS: u8 = 0x09;
/// What a stage gets for a byte that is written.
fn sent(byte: u8) -> u8 {
    if byte & COILS == COILS {
        byte & !COILS
    } else {
        byte
    }
}

/// The frames that both stages get while `run` runs.
fn both(sim: &mut Sim, run: impl FnOnce(&mut Sim)) -> Result<[Vec<(u64, u8)>; 2], String> {
    let pads = STAGES.concat();
    let seen = sim.frame(&pads, run);
    let mut out = [Vec::new(), Vec::new()];
    for (n, list) in out.iter_mut().enumerate() {
        // The changes of this stage alone.
        let mut own: Vec<(u64, Vec<u8>)> = Vec::new();
        for (at, levels) in &seen {
            let now = levels[3 * n..][..3].to_vec();
            if own.last().is_none_or(|(_, last)| *last != now) {
                own.push((*at, now));
            }
        }
        *list = frames(&own).map_err(|e| format!("{}: {e}", STAGES[n][0]))?;
    }
    Ok(out)
}

/// What is no frame at all is a fault as any other.
fn found(result: Result<Faults, String>) -> Result<Faults, String> {
    Ok(result.unwrap_or_else(|e| vec![e]))
}

/// The bytes of both stages.
fn bytes(list: &[Vec<(u64, u8)>; 2]) -> [Vec<u8>; 2] {
    [0, 1].map(|n| list[n].iter().map(|(_, byte)| *byte).collect())
}

/// The input stages from the first clock on: `SAFE` every 131 us, each until its own register is written.
fn safe(d: &Design) -> Result<Faults, String> {
    /// 8192 clocks of 62.5 MHz.
    const AGAIN: u64 = 8192 * 8;
    let mut faults = Faults::new();
    for (register, other) in [(0, 1), (1, 0)] {
        let mut sim = Sim::new(d)?;
        sim.set("PB4C", 1);
        let list = both(&mut sim, |sim| {
            sim.step(3 * AGAIN);
            // Not a write of the register, and neither of the stage.
            sim.spi(&[0xa8, register], 0);
            sim.write(2, 0xffff_ffff, 4);
            sim.step(AGAIN);
            sim.write(register, 0x51, 1);
            sim.step(2 * AGAIN);
        })?;
        let all = bytes(&list);
        let (mine, still) = (&all[usize::from(register)], &all[other]);
        // 10 us.
        if list
            .iter()
            .any(|l| l.first().is_none_or(|(at, _)| *at > 5000))
        {
            faults.push("no frame in the first 10 us".to_string());
        }
        let before = mine.iter().take_while(|byte| **byte == SAFE).count();
        if before < 4
            || mine[before..] != [0x51]
            || still.len() < 6
            || still.iter().any(|b| *b != SAFE)
        {
            faults.push(format!("register {register:02x} written: {all:02x?}"));
        }
        // A frame to the other stage may go first, 1.2 us.
        let every = AGAIN - 700..=AGAIN + 700;
        if list[other]
            .windows(2)
            .any(|two| !every.contains(&(two[1].0 - two[0].0)))
        {
            faults.push("not a frame every 131 us".to_string());
        }
    }
    Ok(faults)
}

/// Writes to one stage while the other, whose register was not written yet, gets its repeated frame: none is
/// lost.
fn meeting(d: &Design) -> Result<Faults, String> {
    /// 8192 clocks of 62.5 MHz.
    const AGAIN: u64 = 8192 * 8;
    let mut faults = Faults::new();
    for (register, other) in [(0, 1), (1, 0)] {
        let mut sim = Sim::new(d)?;
        sim.set("PB4C", 1);
        sim.write(register, 0x50, 1);
        for n in 0..24 {
            // The frame begins 1024 steps into the period and takes 584; the register is written some 700
            // steps after the start of the transfer.
            sim.step(AGAIN - sim.step_no % AGAIN);
            let byte = 0x10 | (n as u8 & 7) << 5;
            let list = both(&mut sim, |sim| {
                sim.step(200 + 40 * n);
                sim.write(register, u32::from(byte), 1);
            })?;
            let got = bytes(&list);
            if got[usize::from(register)] != [byte] || got[other] != [SAFE] {
                faults.push(format!("register {register:02x}, {n}: {got:02x?}"));
            }
        }
    }
    Ok(faults)
}

/// A frame for each write of the register of an input stage, with its byte, to that stage alone.
fn stages(sim: &mut Sim) -> Result<Faults, String> {
    let mut faults = Faults::new();
    // The first writes, after which there is no other frame.
    sim.write(0, 0xf0, 1);
    sim.write(1, 0xf0, 1);
    sim.step(2000);
    for value in 0..=255u8 {
        let n = usize::from(value.count_ones() as u8 & 1);
        let list = both(sim, |sim| {
            sim.write(n as u8, u32::from(value), 1);
            sim.write(n as u8, u32::from(value), 1);
        })?;
        let mut want = [Vec::new(), Vec::new()];
        want[n] = vec![sent(value); 2];
        let got = bytes(&list);
        if got != want {
            faults.push(format!("register {n:02x}, {value:02x}: {got:02x?}"));
        }
    }
    // Neither without a write of them.
    let list = both(sim, |sim| {
        for register in 2..32 {
            sim.write(register, 0xffff_ffff, 4);
        }
        sim.write(0x20, 0xff, 1);
        sim.write(0x81, 0xff, 1);
        sim.read(0, 4);
        sim.read(1, 4);
        sim.step(3 * 65536);
    })?;
    if list.iter().any(|list| !list.is_empty()) {
        faults.push(format!("without a write: {:02x?}", bytes(&list)));
    }
    // Both, one right after another, and more bytes than there are.
    let list = both(sim, |sim| {
        sim.write(0, 0xffff_ff91, 4);
        sim.write(1, 0x48, 1);
        sim.write(0, 0x90, 1);
        sim.write(1, 0x40, 1);
    })?;
    let want = [vec![0x91, 0x90], vec![0x48, 0x40]];
    if bytes(&list) != want {
        faults.push(format!("one after another: {:02x?}", bytes(&list)));
    }
    Ok(faults)
}

/// The coils of the relays when the firmware does not take them back: the design does after 100 ms, and does
/// not give another pulse before a byte without them.
fn coils(sim: &mut Sim) -> Result<Faults, String> {
    /// The steps of 1 ms.
    const MS: u64 = 1_000_000 / STEP_NS;
    let mut faults = Faults::new();
    sim.write(0, 0xf0, 1);
    sim.write(1, 0xf0, 1);
    sim.step(2000);
    let list = both(sim, |sim| {
        // A pulse that is taken back first: it does not count for the next one.
        sim.write(0, 0x91, 1);
        sim.step_registers(5 * MS);
        sim.write(0, 0x90, 1);
        sim.write(1, 0x4c, 1);
        sim.step_registers(MS);
        // Again and again, and the other coil.
        for value in [0x51, 0x51, 0x58, 0x51, 0x51, 0x51, 0x51, 0x51, 0x51, 0x51] {
            sim.write(0, value, 1);
            sim.step_registers(12 * MS);
        }
    })?;
    let (first, second) = (&list[0], &list[1]);
    let got = bytes(&list);
    let since = |at: u64, from: u64| (at - from) as f64 / MS as f64;
    // The ninth write is 96 ms after the first and the tenth 108 ms: the design's own frame is between them.
    let want = [
        0x91, 0x90, 0x51, 0x51, 0x58, 0x51, 0x51, 0x51, 0x51, 0x51, 0x51, 0x50, 0x50,
    ];
    if got[0] != want {
        faults.push(format!("register 00: {:02x?}", got[0]));
    }
    let dry = first.iter().skip(2).position(|(_, byte)| *byte == 0x50);
    match dry.map(|n| since(first[n + 2].0, first[2].0)) {
        Some(ms) if (99.0..=102.5).contains(&ms) => {}
        ms => faults.push(format!("register 00: the coil was on for {ms:?} ms")),
    }
    match second[..] {
        [(on, 0x4c), (off, 0x44)] if (99.0..=102.5).contains(&since(off, on)) => {}
        _ => faults.push(format!("register 01: {second:?}")),
    }
    // Still none, then one without a coil, and with one again.
    let list = both(sim, |sim| {
        for value in [0x59, 0x58, 0x51, 0x50, 0x51, 0x50] {
            sim.write(0, value, 1);
        }
    })?;
    if bytes(&list)[0] != [0x50, 0x50, 0x50, 0x50, 0x51, 0x50] {
        faults.push(format!("after it: {:02x?}", bytes(&list)[0]));
    }
    Ok(faults)
}

/// The registers of the offsets.
const OFFSET: [u8; 2] = [0x0a, 0x0c];

/// A new value of an offset, and the steps from which and up to which it can come to the pad.
struct Change {
    from: u64,
    to: u64,
    value: u32,
}

/// Whether an offset, from `begin` on, where a period begins with 7fff, is low for its value plus one clocks
/// of each period, and has the next value from one clock on, `MIXED` clocks aside in which it can be anything.
fn changes(seen: &[(u64, u8)], begin: u64, end: u64, list: &[Change]) -> Faults {
    /// The bits of the count and of the value go through the comparison one after another.
    const MIXED: u64 = 20;
    let mut faults = Faults::new();
    let mut at = 0;
    let mut level = |clock: u64| {
        let step = begin + clock * PULSE + PULSE / 2;
        while seen.get(at + 1).is_some_and(|next| next.0 <= step) {
            at += 1;
        }
        seen[at].1
    };
    let clock = |step: u64| step.saturating_sub(begin) / PULSE;
    let (mut old, mut start) = (0x7fff, 0);
    for (n, change) in list.iter().enumerate() {
        // Up to where the next one can come, or the end.
        let stop = clock(list.get(n + 1).map_or(end, |next| next.from));
        let (mut first, mut last) = (None, None);
        for now in start..stop {
            let (level, place) = (level(now), now % PERIOD);
            if level != u8::from(place > u64::from(old)) {
                first = first.or(Some(now));
            }
            if level != u8::from(place > u64::from(change.value)) {
                last = Some(now);
            }
        }
        let early = first.is_some_and(|first| first < clock(change.from));
        let late = last.is_some_and(|last| last >= clock(change.to));
        // Neither the old value nor the new one for longer than that.
        let neither = matches!((first, last), (Some(a), Some(b)) if b >= a + MIXED);
        if early || late || neither {
            faults.push(format!(
                "{old:04x} to {:04x} in {}: not the old one from the clock {first:?}, the new one after {last:?}",
                change.value,
                clock(change.from),
            ));
        }
        (old, start) = (change.value, stop);
    }
    faults
}

/// Both offsets with values written at places of the period that look random, each twice, and with other
/// registers written at once after them.
fn offsets(sim: &mut Sim, values: &[u32], seed: u64) -> Faults {
    let mut random = Random(seed);
    // The clock of the capture has no part in this: slow, it takes less time to run.
    sim.divide_clkos(63);
    let mut lists = [Vec::new(), Vec::new()];
    let seen = sim.frame(&OFFSETS, |sim| {
        // The first period begins with a fall.
        sim.step(2 * PERIOD * PULSE);
        for &value in values {
            let first = random.next(2) as usize;
            for channel in [first, 1 - first] {
                let value = if channel == 0 { value } else { 0xffff ^ value };
                for _ in 0..2 {
                    let from = sim.step_no;
                    sim.write(OFFSET[channel], value, 2);
                    // 160 ns after the end of the transfer.
                    let to = sim.step_no + 80;
                    lists[channel].push(Change { from, to, value });
                    sim.write(PRE, 0xffff ^ value, 2);
                }
            }
            // A period and some, and now and then a new value in the same one.
            sim.step(match random.next(4) {
                0 => random.next(PERIOD * PULSE / 4),
                _ => (PERIOD + random.next(PERIOD)) * PULSE,
            });
        }
        sim.step(PERIOD * PULSE * 11 / 10);
    });
    let end = sim.step_no;
    let mut faults = Faults::new();
    for (channel, list) in lists.iter().enumerate() {
        let levels: Vec<(u64, u8)> = seen.iter().map(|(at, pads)| (*at, pads[channel])).collect();
        let fall = levels.windows(2).find(|two| two[0].1 == 1 && two[1].1 == 0);
        let Some(begin) = fall.map(|two| two[1].0).filter(|at| *at < list[0].from) else {
            faults.push(format!("{}: no period at the start", OFFSETS[channel]));
            continue;
        };
        let found = changes(&levels, begin, end, list);
        faults.extend(
            found
                .into_iter()
                .map(|e| format!("{}: {e}", OFFSETS[channel])),
        );
    }
    faults
}

/// The test signal: the top bit of a phase to which each of `steps` is added at every clock of 250 MHz. The same
/// step again, a part of another one, and other registers change nothing.
fn square(sim: &mut Sim, steps: &[u32], count: u64) -> Faults {
    let mut faults = Faults::new();
    sim.divide_clkos(63);
    for &step in steps {
        sim.write(SQUARE, step, 4);
        sim.step(400);
        let levels = codes(sim, &[SYNC], |sim| {
            sim.step(count * PULSE / 2);
            sim.write(SQUARE, step, 4);
            sim.write(SQUARE, !step, 3);
            sim.write(SQUARE ^ 1, !step, 4);
            sim.write(OFFSET[0], !step, 2);
            sim.step(count * PULSE / 2);
        });
        if phases(&levels, step, 1).is_none() {
            let edges = levels.windows(2).filter(|two| two[0] != two[1]).count();
            faults.push(format!(
                "18 {step:08x}: not its square wave, {edges} edges in {} clocks",
                levels.len()
            ));
        }
    }
    faults
}

/// The test signal is low until its register is written, whatever else is.
fn square_waits(sim: &mut Sim) -> Faults {
    let seen = sim.frame(&[SYNC], |sim| {
        for register in (0..=255).filter(|register| *register != SQUARE) {
            sim.write(register, 0xffff_ffff, 4);
        }
        let mut table = vec![0x50, 0];
        table.extend([0xa8, SQUARE, 0xff, 0xff].repeat(256));
        sim.spi(&table, 0);
        sim.write(SQUARE, 0xffff_ffff, 3);
        sim.read(SQUARE, 4);
        sim.step(4000);
    });
    if seen.iter().any(|(_, pads)| pads[0] != 0) {
        return vec![format!("{SYNC} moves without a write of 18")];
    }
    Faults::new()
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
    let mut more = vec![SYNC, CLOCK, CLOCK2];
    more.extend(JOIN);
    let sim = start(d)?;
    driven(&sim, &more, "gateware/third.v")?;
    if let Some(pad) = ADC.iter().find(|pad| !sim.pads.contains_key(**pad)) {
        return Err(format!("{pad} is not an input: not gateware/third.v"));
    }
    let mut parts: Vec<(String, Part)> = vec![
        // The longest first: the parts run side by side.
        (
            "coils that stay on".to_string(),
            Box::new(|d| found(coils(&mut start(d)?))),
        ),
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
            "clocks and switches of the ADC".to_string(),
            Box::new(|d| Ok(switches(&mut start(d)?))),
        ),
        (
            "samples of the longest captures".to_string(),
            Box::new(|d| Ok(whole_ring(&mut start(d)?))),
        ),
        (
            "captures without an edge".to_string(),
            Box::new(|d| Ok(untriggered(&mut start(d)?))),
        ),
        (
            "samples of the pattern".to_string(),
            Box::new(|d| Ok(patterns(&mut start(d)?))),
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
            "input stages before a write".to_string(),
            Box::new(|d| found(safe(d))),
        ),
        (
            "input stages at the same time".to_string(),
            Box::new(|d| found(meeting(d))),
        ),
        (
            "input stages".to_string(),
            Box::new(|d| found(stages(&mut start(d)?))),
        ),
        (
            "test signal before a write".to_string(),
            Box::new(|d| Ok(square_waits(&mut start(d)?))),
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
    for (n, (clock, count)) in [
        (3, 40),
        (3, 40),
        (3, 40),
        (4, 40),
        (6, 30),
        (12, 20),
        (49, 8),
        (63, 6),
    ]
    .into_iter()
    .enumerate()
    {
        parts.push((
            format!("triggers on random signals {}, c8 07 {clock}", n + 1),
            Box::new(move |d| Ok(aims(&mut start(d)?, clock, n as u64, count))),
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
    // Those of the trial, and others.
    let mut random = Random(18);
    let mut values = VALUES.to_vec();
    values.resize_with(36, || random.next(1 << 16) as u32);
    for (n, values) in values.chunks(6).enumerate() {
        let values = values.to_vec();
        parts.push((
            format!("offsets, {:04x} and on", values[0]),
            Box::new(move |d| Ok(offsets(&mut start(d)?, &values, n as u64))),
        ));
    }
    // 1.3 kHz, 2.5 kHz and 1 kHz, long enough for the lowest bit of the step to show, and faster ones up to
    // half of the clock and above.
    let slow: [(&[u32], u64); 3] = [
        (&[0x5555], 250_000),
        (&[0xaaaa], 160_000),
        (&[17179], 300_000),
    ];
    let fast: [(&[u32], u64); 2] = [
        (
            &[
                1,
                1_717_987,
                17_179_869,
                171_798_692,
                0x00ff_00ff,
                0x0f0f_0f0f,
            ],
            12_000,
        ),
        (
            &[
                0x0aaa_aaaa,
                0x0555_5555,
                0x5555_5555,
                0xaaaa_aaaa,
                0x7fff_ffff,
                0x8000_0000,
                u32::MAX,
            ],
            6000,
        ),
    ];
    for (steps, count) in slow.into_iter().chain(fast) {
        parts.push((
            format!("test signal, 18 {:08x} and on", steps[0]),
            Box::new(move |d| Ok(square(&mut start(d)?, steps, count))),
        ));
    }
    run_parts(d, &parts)
}
