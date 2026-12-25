//! `xo2 third`: whether the third gateware for a scope, `gateware/third.v`, does what it does so far:
//! the clock of the capture by `c8 07`, the states, the counts and the addresses of a capture, the input
//! stages with their relays, the offsets, and the version.
//!
//! No sample is written yet, so a capture is known by what the registers tell of it.

use crate::design::{Design, kind};
use crate::first::{OFFSETS, SAFE, STAGES, driven, frames, quiet, writes};
use crate::run::start;
use crate::sim::{CLKOS_DIVIDER, STEP_NS, Sim};
use crate::trial::{
    CLOCK as PULSE, Faults, PERIOD, Part, VALUES, addresses, paused, port_stays, pulses, run_parts,
    same,
};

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

/// The offsets of both channels, one after another: every value, from the one before it.
fn offsets(sim: &mut Sim, values: &[u32]) -> Faults {
    let mut faults = Faults::new();
    sim.divide_clkos(63);
    // The middle until the first write.
    let mut last = 0x7fff;
    for &value in values {
        for n in [0, 1] {
            faults.extend(pulses(sim, (OFFSETS[n], OFFSET[n]), last, value));
        }
        last = value;
    }
    faults
}

/// The offsets written at every place around the end of a period, at once followed by another write: the
/// period that begins there has the old value or the new one, and no mixture.
fn closing(sim: &mut Sim, places: &[(u64, usize)]) -> Faults {
    /// The steps of a write of 2 bytes.
    const WRITE: u64 = 4 * 224 + 144;
    /// How long before the end of the period the first place is, 5.2 us.
    const EARLY: u64 = 2600;
    let mut faults = Faults::new();
    // Different in every part of 2 bits.
    let values = [0x5555, 0xaaaa];
    for register in OFFSET {
        sim.write(register, values[1], 2);
    }
    // The clock of the capture has no part in this: slow, it takes less time to run.
    sim.divide_clkos(63);
    let seen = sim.frame(&OFFSETS, |sim| sim.step(5 * PERIOD * PULSE / 2));
    let falls: Vec<u64> = seen
        .windows(2)
        .filter(|two| two[0].1[0] == 1 && two[1].1[0] == 0)
        .map(|two| two[1].0)
        .collect();
    let Some(&begin) = falls.last() else {
        return vec!["no period".to_string()];
    };
    for (n, &(place, more)) in places.iter().enumerate() {
        // The design asks its SPI slave for a byte every 4 clocks, and the period is a multiple of that: a
        // transfer of an odd number of bytes moves this against the period.
        if more > 0 {
            sim.spi(&[0xff; 8][..more], 0);
        }
        let value = values[n % 2];
        let mut end = begin + (sim.step_no - begin).next_multiple_of(PERIOD * PULSE);
        if end < sim.step_no + WRITE + EARLY + 1000 {
            end += PERIOD * PULSE;
        }
        let first = n / 2 % 2;
        // One of them ends so many steps before the end of the period or after it, from `EARLY` on.
        sim.step(end - sim.step_no - WRITE - EARLY + place);
        let seen = sim.frame(&OFFSETS, |sim| {
            sim.write(OFFSET[first], value, 2);
            // At once another register, with the other bits.
            sim.write(6, 0xffff ^ value, 2);
            sim.write(OFFSET[1 - first], value, 2);
            sim.write(6, 0xffff ^ value, 2);
            sim.step(18 * PERIOD * PULSE / 10);
        });
        let [new, old] = [value, 0xffff ^ value].map(|v| u64::from(v) + 1);
        for (channel, pad) in OFFSETS.iter().enumerate() {
            let mut edges: Vec<(u64, u8)> = Vec::new();
            for (at, levels) in &seen {
                if edges
                    .last()
                    .is_none_or(|(_, last)| *last != levels[channel])
                {
                    edges.push((*at, levels[channel]));
                }
            }
            let lows: Vec<u64> = edges
                .windows(2)
                .skip(1)
                .filter(|two| two[0].1 == 0)
                .map(|two| (two[1].0 - two[0].0) / PULSE)
                .collect();
            let turn = lows.iter().position(|low| *low == new);
            let right = turn.is_some_and(|turn| {
                turn < 2
                    && lows[..turn].iter().all(|low| *low == old)
                    && lows[turn..].iter().all(|low| *low == new)
            });
            if !right {
                faults.push(format!(
                    "{pad}, {place} and {more}: low for {lows:?}, {old} to {new}"
                ));
            }
        }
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
    for values in VALUES.chunks(3) {
        parts.push((
            format!("offsets, {:04x} and on", values[0]),
            Box::new(move |d| Ok(offsets(&mut start(d)?, values))),
        ));
    }
    // Every 16 ns around the end of the period, where the value is taken, and wider apart elsewhere.
    let places: Vec<(u64, usize)> = (0..2560)
        .step_by(320)
        .chain((2560..=2696).step_by(8))
        .chain((2720..3100).step_by(64))
        .flat_map(|place| [(place, 0), (place, 1)])
        .collect();
    let places: Vec<Vec<(u64, usize)>> = places.chunks(18).map(<[_]>::to_vec).collect();
    for (n, places) in places.into_iter().enumerate() {
        parts.push((
            format!("offsets at the end of a period, {}", n + 1),
            Box::new(move |d| Ok(closing(&mut start(d)?, &places))),
        ));
    }
    run_parts(d, &parts)
}
