//! `xo2 third`: whether the third gateware for a scope, `gateware/third.v`, does what it does so far:
//! the clock of the capture by `c8 07`, the version, and a quiet board as the first.

use crate::design::{Design, kind};
use crate::first::{SAFE, STAGES, driven, offsets, quiet, stage, writes};
use crate::run::start;
use crate::sim::{CLKOS_DIVIDER, Sim};
use crate::trial::{Faults, Part, addresses, paused, port_stays, run_parts, same};

/// The clock of the ADC of channel 1, which is CLKOS.
const CLOCK: &str = "PR5A";
/// The clock of the other half, the switches of a channel on both halves, the sync of the generator.
const LOW: [&str; 4] = ["PT9B", "PL3B", "PT9A", "PR8C"];
const VERSION: [u8; 8] = [0x47, 0x57, 0x03, 0, 0, 0, 0xf3, 0];
/// The command for the divider of CLKOS.
const DIVIDE: u8 = 0xc8;
/// The divider less one as the design is configured, 125 MHz.
const CONFIGURED: u8 = 3;
/// The dividers less one that are tried, one after another: those of the firmware, the last one, the ends.
const DIVIDERS: [u8; 9] = [3, 4, 6, 12, 49, 50, 127, 3, 64];
/// What the design may not take: CLKOS faster than 125 MHz, and what is no divider.
const REFUSED: [u8; 6] = [0, 1, 2, 128, 131, 255];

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
    faults.extend(addresses(sim, &[CLKOS_DIVIDER]));
    faults
}

/// Runs all parts and prints what is wrong.
pub fn check(d: &Design) -> Result<(), String> {
    let mut more = LOW.to_vec();
    more.push(CLOCK);
    driven(&start(d)?, &more, "gateware/third.v")?;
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
            "clock of the capture".to_string(),
            Box::new(|d| Ok(clock(&mut start(d)?))),
        ),
        (
            "other registers of the EFB".to_string(),
            Box::new(|d| Ok(others(&mut start(d)?))),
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
    for (n, pads) in STAGES.iter().enumerate() {
        parts.push((
            format!("input stage {}", n + 1),
            Box::new(move |d| stage(d, pads, SAFE)),
        ));
    }
    run_parts(d, &parts)
}
