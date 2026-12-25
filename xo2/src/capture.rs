//! `xo2 capture`: one capture of Hantek's design with a signal on the pads of the ADC, and what the
//! registers and the samples say of it. For finding out how the trigger, the divider of the sample rate and
//! the states of the acquisition work: "The acquisition in the configuration" in docs/fpga.md.
//!
//! The signal is a list of codes over the clocks of the capture, CLKOS as `c8 07` has it, so that an edge can be put at a clock and
//! looked for in the samples.
//!
//! An auto sweep counts the changes of a signal of 3815 Hz, the top bit of the counter behind the offset
//! outputs. A run of that length takes many minutes, so `tick=` puts a faster signal in its place: the wait
//! is then to be counted in periods of that signal. The offset outputs are wrong while it is there.

use crate::design::Design;
use crate::pins::{self, ADC};
use crate::sim::{STEP_NS, Sig, Sim};

/// The flip-flop that gives the 3815 Hz in Hantek's design, by its output: the top bit of a counter of 16 bits.
const TICK: &str = "R4C7_Q0";
/// Bytes of the ring of samples.
const RING: usize = 6144;
/// The clocks that a start takes until the status is that of its acquisition, and some more: at a slow clock the
/// status read next would still be that of the one before.
const STARTED: u64 = 8;
/// How many crossings of the level and how many runs of equal samples are printed.
const CROSSINGS: usize = 8;
const RUNS: usize = 40;

/// A part of a signal.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    from: u8,
    to: u8,
    /// The most that noise adds or takes away.
    noise: u8,
    clocks: u64,
}

/// The codes of a channel, from the write that starts the acquisition on. The last code stays.
#[derive(Clone, Debug, PartialEq)]
struct Signal(Vec<Piece>);

impl Signal {
    /// `16*1000,16..200*50,128~3*400,200`: a code, a ramp or a code with noise, each for a count of clocks.
    fn parse(text: &str) -> Option<Signal> {
        let pieces = text.split(',').map(|part| {
            let (code, clocks) = match part.split_once('*') {
                Some((code, clocks)) => (code, clocks.parse().ok().filter(|&n| n > 0)?),
                None => (part, 1),
            };
            let (from, to, noise) = if let Some((from, to)) = code.split_once("..") {
                (from.parse().ok()?, to.parse().ok()?, 0)
            } else if let Some((code, noise)) = code.split_once('~') {
                let code = code.parse().ok()?;
                (code, code, noise.parse().ok()?)
            } else {
                let code = code.parse().ok()?;
                (code, code, 0)
            };
            Some(Piece {
                from,
                to,
                noise,
                clocks,
            })
        });
        pieces.collect::<Option<Vec<_>>>().map(Signal)
    }

    /// The code at a clock: after the last piece, its last code, with its noise.
    fn at(&self, clock: u64) -> u8 {
        let mut left = clock;
        for piece in &self.0 {
            if left < piece.clocks {
                return piece.at(left, clock);
            }
            left -= piece.clocks;
        }
        let last = self.0.last().expect("a signal has a piece");
        last.at(last.clocks - 1, clock)
    }
}

impl Piece {
    fn at(&self, n: u64, clock: u64) -> u8 {
        let (from, to) = (i64::from(self.from), i64::from(self.to));
        let steps = (self.clocks - 1).max(1) as i64;
        let code = from + (to - from) * n as i64 / steps;
        let noise = i64::from(self.noise);
        // The same in every run: the mixing of splitmix64.
        let mut x = clock.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x ^= x >> 31;
        let off = (x % (2 * noise as u64 + 1)) as i64 - noise;
        (code + off).clamp(0, 255) as u8
    }
}

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
struct Setup {
    signals: [Signal; 2],
    /// The divider of CLKOS less one, for `c8 07`.
    clock: u8,
    /// The registers in the order they are written: number, bytes, value. Register 17 starts and comes last.
    registers: Vec<(u8, usize, u32)>,
    /// Transfers at a clock after the start.
    later: Vec<(u64, Vec<u8>)>,
    /// The longest wait for the end, in clocks.
    longest: u64,
    /// The period of the signal in place of the 3815 Hz, in clocks.
    tick: Option<u64>,
}

impl Setup {
    fn new() -> Setup {
        let still = |code| {
            Signal(vec![Piece {
                from: code,
                to: code,
                noise: 0,
                clocks: 1,
            }])
        };
        Setup {
            signals: [still(128), still(128)],
            clock: 3,
            registers: vec![
                (0x0e, 1, 0x0e),
                (0x0f, 4, 0),
                (0x03, 3, 118 | 128 << 8 | 138 << 16),
                (0x06, 2, 64),
                (0x08, 2, 64),
                (0x02, 1, 0x01),
                (0x17, 1, 0),
            ],
            later: Vec::new(),
            longest: 12_500,
            tick: None,
        }
    }

    fn parse(settings: &[String]) -> Result<Setup, String> {
        let mut setup = Setup::new();
        for text in settings {
            setup
                .set(text)
                .ok_or_else(|| format!("{text} is not a setting of a capture: see xo2 --help"))?;
        }
        setup.later.sort_by_key(|(clock, _)| *clock);
        Ok(setup)
    }

    fn set(&mut self, text: &str) -> Option<()> {
        let (name, value) = text.split_once('=')?;
        let count = |text: &str| text.parse().ok().filter(|&n: &u64| n > 0);
        match name {
            "ch1" => self.signals[0] = Signal::parse(value)?,
            "ch2" => self.signals[1] = Signal::parse(value)?,
            // 0 is 500 MHz, which the simulation leaves out.
            "c807" => self.clock = u8::from_str_radix(value, 16).ok().filter(|&n| n > 0)?,
            "for" => self.longest = count(value)?,
            // Both levels last a clock at least.
            "tick" => self.tick = Some(count(value).filter(|&n| n > 1)?),
            "at" => {
                let (clock, bytes) = value.split_once(':')?;
                let bytes = crate::run::bytes(bytes).filter(|b| !b.is_empty())?;
                self.later.push((clock.parse().ok()?, bytes));
            }
            _ => {
                let number = u8::from_str_radix(name, 16).ok()?;
                let register = self.registers.iter_mut().find(|r| r.0 == number)?;
                let value = u32::from_str_radix(value, 16).ok()?;
                if register.1 < 4 && value >> (8 * register.1) != 0 {
                    return None;
                }
                register.2 = value;
            }
        }
        Some(())
    }

    fn register(&self, number: u8) -> u32 {
        self.registers
            .iter()
            .find(|r| r.0 == number)
            .map_or(0, |r| r.2)
    }

    /// Both channels are on: a pair of bytes is a sample of each.
    fn both(&self) -> bool {
        self.register(0x0e) & 0x0c == 0x0c
    }

    /// The samples of a channel in a pair of bytes.
    fn in_pair(&self) -> usize {
        if self.both() { 1 } else { 2 }
    }

    /// The pairs of bytes of a capture: with the interleaved sampling registers 06 and 08 count pairs.
    fn pairs(&self) -> usize {
        let samples = (self.register(0x06) + self.register(0x08)) as usize;
        if self.both() || self.register(0x0e) & 1 != 0 {
            samples
        } else {
            samples.div_ceil(2)
        }
    }
}

/// The places where the samples go through the level, each the first sample at or past it: rising, falling.
fn crossings(samples: &[u8], level: u8) -> [Vec<usize>; 2] {
    let found = |past: fn(u8, u8, u8) -> bool| {
        (1..samples.len())
            .filter(|&n| past(samples[n - 1], samples[n], level))
            .collect()
    };
    [
        found(|before, now, level| before < level && now >= level),
        found(|before, now, level| before > level && now <= level),
    ]
}

/// Samples as runs of equal ones: `16*64 200*64`.
fn runs(samples: &[u8]) -> String {
    let runs: Vec<&[u8]> = samples.chunk_by(|a, b| a == b).collect();
    let mut text: Vec<String> = runs
        .iter()
        .take(RUNS)
        .map(|run| match run.len() {
            1 => run[0].to_string(),
            n => format!("{}*{n}", run[0]),
        })
        .collect();
    if runs.len() > RUNS {
        text.push(format!("and {} runs more", runs.len() - RUNS));
    }
    text.join(" ")
}

/// The channel, from 0, and the bit of its code that a pad of `ADC` carries.
fn bit(pad: usize) -> (usize, usize) {
    if pad < 8 { (0, pad) } else { (1, 15 - pad) }
}

/// Puts the signals on the pads of the ADC after every rising edge of the clock of the capture, and the
/// signal of `tick` in its place, counted from now.
fn feed(sim: &mut Sim, setup: &Setup) -> Result<(), String> {
    let pads: Vec<Sig> = ADC.iter().map(|name| sim.input_pad(name)).collect();
    let tick = match setup.tick {
        Some(period) => {
            let signal = sim.hold(TICK).ok_or(format!(
                "{TICK} is not a flip-flop of this configuration: leave out tick="
            ))?;
            Some((signal, period))
        }
        None => None,
    };
    let signals = setup.signals.clone();
    let from = sim.clkos() + 1;
    sim.feed = Some(Box::new(move |edge| {
        let clock = edge - from;
        let codes = [signals[0].at(clock), signals[1].at(clock)];
        let mut out: Vec<(Sig, u8)> = pads
            .iter()
            .enumerate()
            .map(|(n, &pad)| {
                let (channel, bit) = bit(n);
                (pad, codes[channel] >> bit & 1)
            })
            .collect();
        if let Some((signal, period)) = tick {
            out.push((signal, u8::from(clock % period >= period / 2)));
        }
        out
    }));
    Ok(())
}

fn word(bytes: &[u8]) -> usize {
    usize::from(bytes[0]) | usize::from(bytes[1]) << 8
}

/// Reads `count` bytes of the ring from `address` on.
fn samples(sim: &mut Sim, address: usize, count: usize) -> Vec<u8> {
    let [low, high] = (address as u16).to_le_bytes();
    let head = [0xa4, 1, low, high, 0xa4, 1, 0xa4, 1];
    sim.spi(&head, count).split_off(head.len())
}

/// Takes a capture as `settings` ask and prints what came of it.
pub fn run(d: &Design, settings: &[String]) -> Result<(), String> {
    let setup = Setup::parse(settings)?;
    let mut sim = pins::start(d, 0)?;
    // The first codes of the signals, long enough for the capture after power-on to end with them.
    for (n, name) in ADC.iter().enumerate() {
        let (channel, bit) = bit(n);
        sim.put(name, setup.signals[channel].at(0) >> bit & 1);
    }
    sim.divide_clkos(setup.clock);
    let (start, before) = setup.registers.split_last().expect("register 17 is there");
    for &(register, size, value) in before {
        sim.write(register, value, size);
    }
    sim.step(2000);

    // The clocks count from the end of the write that starts.
    sim.write(start.0, start.2, start.1);
    let (from, began) = (sim.clkos(), sim.step_no);
    feed(&mut sim, &setup)?;
    sim.step(STARTED * sim.clkos_period());
    println!(
        "Clocks are of {} ns, from the end of the write of register 17. A status is read in 2 us.",
        sim.clkos_period() * STEP_NS
    );
    let clock = |sim: &Sim| sim.clkos() - from;
    let mut later = setup.later.iter().peekable();
    let mut last = None;
    loop {
        while let Some((_, bytes)) = later.next_if(|(at, _)| *at <= clock(&sim)) {
            let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
            println!("  clock {:6}: sends {}", clock(&sim), hex.join(" "));
            match bytes[..] {
                [0xc8, 7, divider] => sim.divide_clkos(divider),
                _ => {
                    sim.spi(bytes, 0);
                    sim.step(STARTED * sim.clkos_period());
                }
            }
        }
        let status = sim.read(0, 1)[0];
        if last != Some(status) {
            println!(
                "  clock {:6}: status {status:02x}, state {}{}{}{}",
                clock(&sim),
                status >> 2 & 7,
                if status & 1 != 0 { ", triggered" } else { "" },
                if status & 2 != 0 { ", complete" } else { "" },
                if status & 0x20 != 0 { ", bit 5" } else { "" },
            );
            last = Some(status);
        }
        if status & 2 != 0 && later.peek().is_none() {
            break;
        }
        if clock(&sim) >= setup.longest {
            println!(
                "Not complete after {} clocks, {} us.",
                clock(&sim),
                (sim.step_no - began) * STEP_NS / 1000
            );
            break;
        }
    }

    let (trigger, end) = (word(&sim.read(1, 2)), word(&sim.read(3, 2)));
    let extremes = sim.read(0x0c, 4);
    println!("Register 01: {trigger}. Register 03: {end}. Register 0c: {extremes:?}.");
    if last.is_none_or(|status| status & 2 == 0) {
        return Ok(());
    }
    let pairs = setup.pairs();
    if pairs == 0 || 2 * pairs > RING {
        println!("Registers 06 and 08 ask for {pairs} pairs of bytes: the samples are not read.");
        return Ok(());
    }
    let address = (2 * end + RING - 2 * pairs) % RING;
    let bytes = samples(&mut sim, address, 2 * pairs);
    let place = (2 * trigger + RING - address) % RING / 2 * setup.in_pair();
    println!("The trigger of register 01 is at sample {place} of the capture.");
    let channels: Vec<(usize, Vec<u8>)> = if setup.both() {
        (0..2)
            .map(|n| (n + 1, bytes.iter().skip(n).step_by(2).copied().collect()))
            .collect()
    } else {
        let two = setup.register(0x0e) & 0x0c == 0x08;
        vec![(1 + usize::from(two), bytes)]
    };
    let level = (setup.register(0x03) >> 8) as u8;
    for (channel, samples) in channels {
        println!(
            "Channel {channel}, {} samples: {}",
            samples.len(),
            runs(&samples)
        );
        for (what, places) in ["rising", "falling"].iter().zip(crossings(&samples, level)) {
            if !places.is_empty() {
                let shown: Vec<String> = places
                    .iter()
                    .take(CROSSINGS)
                    .map(usize::to_string)
                    .collect();
                println!(
                    "  {what} through {level} at sample {}{}",
                    shown.join(", "),
                    if places.len() > CROSSINGS {
                        ", ..."
                    } else {
                        ""
                    }
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(settings: &[&str]) -> Result<Setup, String> {
        Setup::parse(&settings.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn signals() {
        let s = Signal::parse("16*3,10..14*5,200").unwrap();
        let codes: Vec<u8> = (0..11).map(|n| s.at(n)).collect();
        assert_eq!(codes, [16, 16, 16, 10, 11, 12, 13, 14, 200, 200, 200]);
        // A ramp down, and its last code after its end.
        let s = Signal::parse("14..10*3").unwrap();
        assert_eq!([s.at(0), s.at(1), s.at(2), s.at(9)], [14, 12, 10, 10]);
        for wrong in ["", "256", "16*", "16*0", "1..", "5~", "16,", "x"] {
            assert!(Signal::parse(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn noise() {
        let s = Signal::parse("128~3").unwrap();
        let codes: Vec<u8> = (0..500).map(|n| s.at(n)).collect();
        assert_eq!(codes.iter().min(), Some(&125));
        assert_eq!(codes.iter().max(), Some(&131));
        let s = Signal::parse("254~9").unwrap();
        assert!((0..500).all(|n| s.at(n) >= 245));
    }

    #[test]
    fn settings() {
        let s = setup(&[
            "02=05",
            "0f=63",
            "06=0600",
            "at=900:a81700",
            "at=5:a80200",
            "tick=20",
        ])
        .unwrap();
        assert_eq!(s.register(0x02), 5);
        assert_eq!(s.register(0x0f), 0x63);
        assert_eq!(s.register(0x06), 1536);
        assert_eq!(s.later[0], (5, vec![0xa8, 0x02, 0x00]));
        assert_eq!(s.tick, Some(20));
        assert_eq!(setup(&["c807=31"]).unwrap().clock, 49);
        // The start stays the last one that is written.
        assert_eq!(
            setup(&["17=01"]).unwrap().registers.last(),
            Some(&(0x17, 1, 1))
        );
        for wrong in [
            "", "02", "02=100", "07=1", "at=5", "at=5:", "tick=1", "for=0", "c807=0", "ch3=1",
        ] {
            assert!(setup(&[wrong]).is_err(), "{wrong}");
        }
    }

    #[test]
    fn lengths() {
        // Both channels, one alone, and one alone on both halves of the ADC.
        for (mode, pairs, in_pair) in [("0e=0e", 128, 1), ("0e=04", 64, 2), ("0e=17", 128, 2)] {
            let s = setup(&[mode]).unwrap();
            assert_eq!((s.pairs(), s.in_pair()), (pairs, in_pair), "{mode}");
        }
    }

    #[test]
    fn levels() {
        let [rising, falling] = crossings(&[10, 128, 130, 128, 10, 200], 128);
        assert_eq!(rising, [1, 5]);
        assert_eq!(falling, [3]);
        assert_eq!(runs(&[1, 1, 1, 2, 3, 3]), "1*3 2 3*2");
    }
}
