//! What is done with a design to find out what the pins of the FPGA do:
//! "The pins of the FPGA" in docs/fpga.md.

use crate::design::{Design, Wire};
use crate::sim::{Sim, level};

/// The pads of the ADC: bit 0 to 7 of the half of channel 1, then bit 7 to 0 of that of channel 2.
pub(crate) const ADC: [&str; 16] = [
    "PR2A", "PR2B", "PR3A", "PR3B", "PR4A", "PR4B", "PR4C", "PR4D", "PT10A", "PT10B", "PT12A",
    "PT12B", "PT12C", "PT12D", "PT15A", "PT15B",
];
/// The pads of the DAC, from bit 0.
pub(crate) const DAC: [&str; 12] = [
    "PB11C", "PB11D", "PB11A", "PB11B", "PB15A", "PB15B", "PB18A", "PB18B", "PB18C", "PR10D",
    "PR10C", "PR9D",
];
/// The pad that tells whether the generator is fitted.
const DETECT: &str = "PB9B";

/// Prints every pad that the design uses, with what drives it or what it drives.
pub fn trace(d: &Design) {
    for pad in d.pads() {
        let p = pad.letter;
        let bank = pad.bank.map_or("None".to_string(), |bank| bank.to_string());
        println!(
            "{:6} bank {bank} {:16} {}",
            pad.name, pad.base_type, pad.function
        );
        if pad.input() {
            let input = d.pad_wire(&pad.tile, &format!("JPADDI{p}_PIO"));
            let mut ends: Vec<String> = d
                .ends(&input)
                .into_iter()
                .filter(|w| !w.name().is_some_and(|name| name.contains("IOLOGIC")))
                .map(Wire::to_string)
                .collect();
            ends.sort_unstable();
            println!(
                "       to {}",
                if ends.is_empty() {
                    "nothing in the fabric".to_string()
                } else {
                    ends.join(" ")
                }
            );
        }
        if pad.output() {
            if pad.iologic != "NONE" {
                let at = d.pad_at(&pad.tile);
                for pin in ["OPOS", "ONEG", "CLK", "LSR"] {
                    let start = format!("J{pin}{p}_");
                    for w in &d.driven {
                        let Wire::At(row, col, name) = w else {
                            continue;
                        };
                        let middle = name
                            .strip_prefix(&start)
                            .and_then(|rest| rest.strip_suffix("IOLOGIC"));
                        if (*row, *col) == at
                            && middle.is_some_and(|middle| {
                                middle
                                    .chars()
                                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                            })
                        {
                            let inverted = pin == "LSR"
                                && d.is(&pad.tile, &format!("IOLOGIC{p}.LSRMUX"), "INV");
                            println!(
                                "       {pin} of the ODDR from {} {}",
                                d.source(w),
                                if inverted { "inverted" } else { "" }
                            );
                        }
                    }
                }
            } else {
                println!(
                    "       from {}",
                    d.source(&d.pad_wire(&pad.tile, &format!("PADDO{p}_PIO")))
                );
            }
            let enable = d.pad_wire(&pad.tile, &format!("PADDT{p}_PIO"));
            if d.routed(&enable) {
                // The pad drives while T is low, or high with TSMUX INV.
                let level = if d.is(&pad.tile, &format!("IOLOGIC{p}.TSMUX"), "INV") {
                    "high"
                } else {
                    "low"
                };
                println!("       drives while {} is {level}", d.source(&enable));
            }
        }
    }
}

/// A device just turned on: the ADC pads at `adc`, no generator fitted.
pub fn start(d: &Design, adc: u8) -> Result<Sim, String> {
    let mut sim = Sim::new(d)?;
    for name in ADC {
        sim.put(name, adc);
    }
    sim.put(DETECT, 0);
    sim.step(3000);
    Ok(sim)
}

/// The bits on `data` at the rising edges of `clock` while `select` is low, and the count of all rising edges.
fn serial(
    sim: &mut Sim,
    transfer: impl FnOnce(&mut Sim),
    [select, clock, data]: [&str; 3],
) -> (String, usize) {
    let (mut bits, mut before, mut edges) = (String::new(), None, 0);
    for (_, now) in sim.frame(&[select, clock, data], transfer) {
        if before == Some(0) && now[1] == 1 {
            edges += 1;
            if now[0] == 0 {
                bits.push(level(now[2]));
            }
        }
        before = Some(now[1]);
    }
    (
        if bits.is_empty() {
            "none".to_string()
        } else {
            bits
        },
        edges,
    )
}

/// Two bytes of a capture of both channels taken with the ADC pad number j held at `code(j)`: even and odd address.
pub fn capture(d: &Design, code: impl Fn(usize) -> u8) -> Result<Vec<u8>, String> {
    let mut sim = start(d, 0)?;
    sim.spi(&[0xc8, 7, 3], 0);
    sim.write(0x0e, 0x0e, 1); // both channels, 125 MS/s each
    sim.write(0x0f, 0, 4);
    sim.write(0x03, 118 | 128 << 8 | 138 << 16, 3);
    sim.write(0x06, 64, 2);
    sim.write(0x08, 64, 2);
    sim.write(0x02, 1, 1);
    sim.write(0x17, 0, 1); // a normal sweep: it waits for the edge made below
    sim.step(2000);
    for name in ADC {
        sim.put(name, 1);
    }
    sim.propagate();
    sim.step(40);
    for (j, name) in ADC.into_iter().enumerate() {
        sim.put(name, code(j));
    }
    sim.propagate();
    let mut came = false;
    for _ in 0..8 {
        sim.step(1500);
        if sim.read(0, 1)[0] & 2 != 0 {
            came = true;
            break;
        }
    }
    if !came {
        return Err("the capture did not come".to_string());
    }
    let end = sim.read(3, 2);
    let end = i32::from(end[0]) | i32::from(end[1]) << 8;
    let address = (2 * end - 8).rem_euclid(6144);
    Ok(sim
        .spi(
            &[
                0xa4,
                1,
                (address & 255) as u8,
                (address >> 8) as u8,
                0xa4,
                1,
                0xa4,
                1,
            ],
            2,
        )
        .split_off(8))
}

fn hex(bytes: &[u8], between: &str) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(between)
}

/// Reads the version and the status, writes the registers that reach a pad and prints what the pads do;
/// with `captures`, takes four captures with a known code on the pads of the ADC and prints which pad
/// each bit of a sample is.
pub fn run(d: &Design, captures: bool) -> Result<(), String> {
    let mut sim = start(d, 0)?;
    let (signals, cells, clocked, rams) = sim.counts();
    println!("{signals} signals, {cells} cells of logic, {clocked} clocked, {rams} block RAMs");
    println!("register 05, the version: {}", hex(&sim.read(5, 8), " "));
    let status = sim.read(0, 1);
    sim.set(DETECT, 1);
    sim.step(100);
    println!(
        "register 00, the status: {} and with {DETECT} high: {}",
        hex(&status, ""),
        hex(&sim.read(0, 1), "")
    );
    sim.set(DETECT, 0);

    sim.step(1500);
    println!(
        "\nThe input stages: the bits at the rising clock while the select is low, and the clock pulses, after"
    );
    let (left, right) = (["PL4A", "PL4B", "PL3D"], ["PR5C", "PR5B", "PR5D"]);
    type Transfer = fn(&mut Sim);
    let transfers: [(&str, Transfer); 5] = [
        ("a write of a5 to register 00", |sim| sim.write(0, 0xa5, 1)),
        ("a write of 3c to register 01", |sim| sim.write(1, 0x3c, 1)),
        ("a write of 01 to register 02", |sim| sim.write(2, 0x01, 1)),
        ("a read of register 00", |sim| drop(sim.read(0, 1))),
        ("a read of register 03", |sim| drop(sim.read(3, 2))),
    ];
    for (what, transfer) in transfers {
        let (a, pulses) = serial(&mut sim, transfer, left);
        let (b, _) = serial(&mut sim, transfer, right);
        println!(
            "  {what}: {} {a}, {} {b}, {pulses} pulses",
            left[0], right[0]
        );
    }

    println!(
        "\nRegister 0e: the reset of the two ADC clocks (1 holds the clock) and the pads that follow bits 4 and 5"
    );
    // The flip-flops at R2C10.
    let held = ["Q6_SLICE", "Q7_SLICE"].map(|name| sim.signal(&Wire::at((2, 9), name)));
    let [Some(pr5a), Some(pt9b)] = held else {
        return Err("no flip-flops at R2C10: not the configuration of the 2C72".to_string());
    };
    for value in [0x00, 0x04, 0x08, 0x0c, 0x15, 0x25] {
        sim.write(0x0e, value, 1);
        sim.step(500);
        let (pl3b, pt9a) = (level(sim.pad("PL3B")), level(sim.pad("PT9A")));
        println!(
            "  {value:02x}: PR5A held {}, PT9B held {}, PL3B {pl3b}, PT9A {pt9a}",
            sim.value(pr5a),
            sim.value(pt9b)
        );
    }

    println!("\nRegister 02, bit 6, generator on");
    for value in [0x00, 0x40] {
        sim.write(0x02, value, 1);
        sim.step(500);
        println!(
            "  {value:02x}: PB9B {}, PR8A {}",
            level(sim.pad("PB9B")),
            level(sim.pad("PR8A"))
        );
    }

    println!("\nRegister 1e, the generator's offset: the pad that each bit sets");
    sim.write(0x1c, 0, 2);
    for bit in 0..16 {
        sim.write(0x1e, 1 << bit, 2);
        sim.step(300);
        let set: Vec<&str> = DAC.into_iter().filter(|p| sim.pad(p) == 1).collect();
        println!(
            "  bit {bit:2}: {}",
            if set.is_empty() {
                "none".to_string()
            } else {
                set.join(" ")
            }
        );
    }

    println!(
        "\nThe generator: a ramp of -16384 to 16320 in the table, amplitude 7fff, offset 7fff, 64 clocks a period"
    );
    let mut table = vec![0x50, 0];
    for n in 0..512i32 {
        table.extend([((n * 64 - 16384) >> 8) as u8, (n * 64) as u8]);
    }
    sim.spi(&table, 0);
    sim.step(500);
    sim.write(0x1c, 0x7fff, 2);
    sim.write(0x1e, 0x7fff, 2);
    sim.write(0x18, 1 << 26, 4);
    sim.step(2000);
    let (mut codes, mut sign) = (Vec::new(), String::new());
    for _ in 0..64 {
        sim.step(2);
        let code: u32 = DAC
            .iter()
            .enumerate()
            .map(|(n, p)| u32::from(sim.pad(p) == 1) << n)
            .sum();
        codes.push(code.to_string());
        sign.push(level(sim.pad("PR8C")));
    }
    println!("  the DAC: {}", codes.join(" "));
    println!("  PR8C: {sign}");

    if captures {
        println!("\nA capture of both channels: the pad of the ADC that each bit of a sample is");
        let mut got = Vec::new();
        for r in 0..4 {
            got.push(capture(d, |j| (j >> r & 1) as u8)?);
        }
        for (n, place) in ["even address, channel 1", "odd address, channel 2"]
            .into_iter()
            .enumerate()
        {
            let pads: Vec<&str> = (0..8)
                .map(|bit| {
                    ADC[(0..4)
                        .map(|r| usize::from(got[r][n] >> bit & 1) << r)
                        .sum::<usize>()]
                })
                .collect();
            println!("  {place}, bits 0 to 7: {}", pads.join(" "));
        }
    }
    Ok(())
}
