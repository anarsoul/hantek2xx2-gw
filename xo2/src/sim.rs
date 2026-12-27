//! Runs a decoded MachXO2-1200 configuration: its LUTs, flip-flops, RAM and the SPI of the EFB.
//!
//! For finding out what the pins of the FPGA do, see "The pins of the FPGA"
//! in docs/fpga.md. It builds a netlist from a [`Design`], clocks it as the
//! PLL of the 2C72's configuration does, and talks to it as the processor
//! does, over the SPI slave of the EFB.
//!
//! What is modelled, and from where:
//!
//! - A slice as prjtrellis's TRELLIS_SLICE: two LUT4 (`INIT[{D,C,B,A}]`),
//!   the mux of both by M0 and of FXA and FXB by M1, the carry chain, two
//!   flip-flops with clock enable and reset, and the 16x4 RAM of a tile.
//! - The carry chain as yosys's CCU2D of the MachXO2: the carry out of a
//!   half is the carry in where its LUT4 gives 1, and else the LUT2 of A and
//!   B with the contents `~INIT[15:12]`.
//! - An input with nothing routed to it reads 0, a clock enable 1. With that
//!   the cell that starts every counter here (INIT `f000`, no input) gives
//!   the carry 0 and the next (`5555`, the lowest bit on A) toggles and
//!   carries.
//! - A half of the carry chain with INJECT1 `YES` gives the carry 1 where its
//!   LUT4 gives 0, not the 0 of yosys's CCU2D. Hantek's configuration has it
//!   in one place, the comparison of the divider of register 0f with its
//!   counter, whose chain starts with 0 as all do: with yosys's 0 the two
//!   would always be equal and the divider do nothing, and on a device it
//!   divides. Guessed from that.
//! - The RAM of a tile, not as prjtrellis has it for the ECP5: data bits 0
//!   to 3 are the inputs A, B, C, D of the second LUT of slice C, the address
//!   those of its first LUT. Hantek's configuration chains such RAMs output
//!   0..3 to input A..D, which fits nothing else. The write enable is the
//!   wire LSR2, inverted unless WREMUX is `WRE`: Hantek's RAMs have nothing
//!   routed to it and WREMUX `INV`, and are written on every clock.
//! - The block RAM as two ports with their own width, the output registered.
//!   A port is on while its chip selects are as the word CSDECODE has them;
//!   write enable (of port A) and clock enable not routed are on, reset is
//!   not modelled. The start values are taken for one 18 bits wide only, the
//!   others start with 0. The second register at the output, REGMODE
//!   `OUTREG`, is left out: the data are there a clock early.
//! - The EFB: its Wishbone port and its SPI slave by bytes, nothing else of
//!   it. The high bit of a byte to send is taken at the end of the byte
//!   before, the others at its start, as a 2C72 did. The slave is on from the
//!   start, by the command 72 of Hantek's stream, which the decoded
//!   configuration does not have; `Efb::off` turns it off, for a design that
//!   has to turn it on itself. It gives zeros then.
//! - The PLL: its outputs as clocks of 250 (CLKOP), 125 (CLKOS) and 62.5 MHz
//!   (CLKOS2) with edges together, and locked, but for `Sim::lock`, whatever the configuration
//!   sets its dividers to, and CLKOS3 as 500 MHz by its divider. Which primary clock is which output is followed back from
//!   the centre mux. Of its registers in the EFB only 07 does something, the
//!   divider of CLKOS less one, which the command `c8 07` writes, and only
//!   with `PLL_USE_WB` `ENABLED`: its wires to the EFB are fixed. CLKOS is
//!   500 MHz divided by it from its next rising edge on. That this is so,
//!   and that the PLL takes it at once and stays locked, is guessed. A period
//!   is a whole number of steps, but its high part may be a step shorter than
//!   the low one. 0, which is 500 MHz, is not modelled and changes nothing.
//! - A pad as its data and its output enable, which TSMUX may invert.
//! - The register in a pad as an ODDR only, the one kind that Hantek's
//!   configuration has, for the clocks of the ADC and of the DAC. It takes
//!   OPOS and ONEG at the rising edge of its clock, and gives OPOS while the
//!   clock is high and ONEG while it is low. Which of the two comes first is
//!   guessed, from Lattice's ODDRXE, whose D0 does. The database has one bit
//!   for the clock and the clock inverted, and it is taken as not inverted.
//!   LSR, which LSRMUX may invert, holds the output low at once: SRMODE is
//!   `ASYNC`. The reset of the whole chip, GSR, is not modelled.
//!
//! One step is 2 ns, half a period of the 250 MHz clock. `step_registers` runs CLKOS2 alone, for what
//! takes long and is on that clock only.
//!
//! Only the logic behind a signal that changed is worked out again: each
//! cell of logic has its place in an order in which every cell comes after
//! those that feed it, and a change of a signal marks the cells that read
//! it.

use std::collections::HashMap;

use crate::blocks::{Ebr, Efb};
use crate::design::{Design, Pad, Wire, kind, position};

/// The time of a step.
pub const STEP_NS: u64 = 2;
/// An output of the PLL.
pub(crate) struct Output {
    wire: &'static str,
    pub(crate) name: &'static str,
    /// The steps for half a period.
    half: u64,
}

const fn output(wire: &'static str, name: &'static str, half: u64) -> Output {
    Output { wire, name, half }
}

/// The outputs of the PLL, by the number of the primary clock that each one is in Hantek's configuration.
const PLL: [Output; 4] = [
    output("JCLKOS_PLL", "CLKOS 125 MHz", 2),
    output("JCLKOP_PLL", "CLKOP 250 MHz", 1),
    output("JCLKOS2_PLL", "CLKOS2 62.5 MHz", 4),
    output("JCLKOS3_PLL", "CLKOS3 250 MHz", 1),
];

/// The places of CLKOS, CLKOS2 and CLKOS3 in `PLL`.
const CLKOS: usize = 0;
const CLKOS2: usize = 2;
const CLKOS3: usize = 3;

/// The output of the PLL, as its place in `PLL`, that each primary clock is, from those that the routing
/// tells. The others get what is left, the one of the same number first.
fn share(told: [Option<usize>; 4]) -> [usize; 4] {
    let mut out = told;
    for same in [true, false] {
        for n in 0..4 {
            let free = |k: &usize| !out.contains(&Some(*k)) && (!same || *k == n);
            if out[n].is_none() {
                out[n] = (0..4).find(free);
            }
        }
    }
    // There are as many outputs as clocks, so there is one left for each.
    out.map(|k| k.expect("an output of the PLL for each clock"))
}

const SLICES: [char; 4] = ['A', 'B', 'C', 'D'];
const PINS: [char; 4] = ['A', 'B', 'C', 'D'];
/// The edges of clocks made by logic that are followed in one step.
const ROUNDS: usize = 50;

/// A signal: its number.
pub type Sig = u32;

/// The first signal, the constant 1.
const ONE: Sig = 0;

/// What a pad drives: 0, 1 or, not driving, `Z`.
pub const Z: u8 = 2;

/// A level of a pad as text.
pub fn level(value: u8) -> char {
    match value {
        0 => '0',
        1 => '1',
        _ => 'z',
    }
}

/// A cell of logic without a clock.
#[derive(Clone)]
pub(crate) enum Cell {
    Lut {
        init: u16,
        a: [Sig; 4],
        f: Sig,
    },
    /// A slice as two halves of a carry chain.
    Carry {
        init: [u16; 2],
        a: [[Sig; 4]; 2],
        f: [Sig; 2],
        inject: [bool; 2],
        fci: Sig,
        fco: Sig,
    },
    /// Two bits of the word of the RAM of a tile at the address `a`.
    Read {
        mem: usize,
        a: [Sig; 4],
        f: [Sig; 2],
        bit: u8,
    },
    /// `b` where `sel` is 1, else `a`.
    Mux {
        a: Sig,
        b: Sig,
        sel: Sig,
        f: Sig,
    },
}

impl Cell {
    pub(crate) fn inputs(&self) -> Vec<Sig> {
        match self {
            Cell::Lut { a, .. } | Cell::Read { a, .. } => a.to_vec(),
            Cell::Carry { a, fci, .. } => a[0].iter().chain(&a[1]).chain([fci]).copied().collect(),
            Cell::Mux { a, b, sel, .. } => vec![*a, *b, *sel],
        }
    }

    pub(crate) fn outputs(&self) -> Vec<Sig> {
        match self {
            Cell::Lut { f, .. } | Cell::Mux { f, .. } => vec![*f],
            Cell::Carry { f, fco, .. } => vec![f[0], f[1], *fco],
            Cell::Read { f, .. } => f.to_vec(),
        }
    }
}

/// A level that is a signal, a signal inverted, or fixed.
#[derive(Clone, Copy)]
pub(crate) enum Level {
    Is(Sig),
    Not(Sig),
    Fixed(bool),
}

/// Something that happens on an edge of a clock: all of an edge take their inputs first, then change what they drive.
pub(crate) enum Action {
    Ff {
        q: Sig,
        data: Sig,
        ce: Level,
        reset: Option<Level>,
        value: u8,
    },
    /// The write of the RAM of a tile.
    Ram {
        mem: usize,
        write: Level,
        address: [Sig; 4],
        data: [Sig; 4],
    },
    /// A port of a block RAM: on while each of `on` is at its level.
    Ebr {
        ram: usize,
        port: usize,
        on: Vec<(Sig, u8)>,
        write: Level,
        address: Vec<Sig>,
        data: Vec<Sig>,
    },
    Efb {
        cyc: Sig,
        stb: Sig,
        we: Sig,
        adr: Vec<Sig>,
        dat: Vec<Sig>,
    },
}

/// A block RAM and its pins.
pub(crate) struct Block {
    ram: Ebr,
    /// Of port A and B: the width, the outputs, and the output register: what was read one edge before.
    pub(crate) width: [u8; 2],
    pub(crate) outs: [Vec<Sig>; 2],
    latch: [u32; 2],
}

/// An output pad: its data, its enable, and the level of the enable that turns the pad off.
#[derive(Clone, Copy)]
pub(crate) struct Out {
    pub(crate) data: Sig,
    pub(crate) enable: Option<Sig>,
    off: u8,
}

/// The register of an output pad for both edges of its clock.
struct Oddr {
    clock: Sig,
    /// OPOS and ONEG: what goes out while the clock is high and while it is low.
    /// One that is not routed reads 0.
    data: [Option<Sig>; 2],
    reset: Level,
    /// To the pad.
    q: Sig,
    /// What ONEG was at the last rising edge.
    low: u8,
}

impl Oddr {
    /// An edge of the clock, after which it is at `level`.
    fn edge(&mut self, net: &mut Net, level: u8) {
        if level == 1 {
            let [high, low] = self.data.map(|s| s.map_or(0, |s| net.get(s)));
            self.low = low;
            net.set(self.q, high);
        } else {
            net.set(self.q, self.low);
        }
        self.hold(net);
    }

    /// The reset, which needs no edge.
    fn hold(&mut self, net: &mut Net) {
        if net.level(self.reset) {
            self.low = 0;
            net.set(self.q, 0);
        }
    }
}

/// The signals, and which cells are to be worked out again.
struct Net {
    v: Vec<u8>,
    /// The cells that read a signal.
    readers: Vec<Vec<u32>>,
    /// A bit for each cell, in the order of `Sim::cells`.
    dirty: Vec<u64>,
}

impl Net {
    fn set(&mut self, s: Sig, value: u8) {
        let s = s as usize;
        if self.v[s] != value {
            self.v[s] = value;
            for &c in &self.readers[s] {
                self.dirty[(c / 64) as usize] |= 1 << (c % 64);
            }
        }
    }

    fn get(&self, s: Sig) -> u8 {
        self.v[s as usize]
    }

    fn index(&self, a: &[Sig; 4]) -> usize {
        usize::from(
            self.get(a[0]) | self.get(a[1]) << 1 | self.get(a[2]) << 2 | self.get(a[3]) << 3,
        )
    }

    /// The signals of `list` as the bits of a number, the first the lowest.
    fn number(&self, list: &[Sig]) -> u64 {
        list.iter()
            .enumerate()
            .map(|(n, &s)| u64::from(self.get(s)) << n)
            .sum()
    }

    fn level(&self, level: Level) -> bool {
        match level {
            Level::Is(s) => self.get(s) != 0,
            Level::Not(s) => self.get(s) == 0,
            Level::Fixed(on) => on,
        }
    }
}

/// The register of the EFB that has the divider of CLKOS, less one.
pub(crate) const CLKOS_DIVIDER: u8 = 0x07;

/// CLKOS, whose period can change while the design runs. Times are in steps.
struct Divided {
    /// The edges to come, and the rising ones so far.
    rise: u64,
    fall: u64,
    count: u64,
    period: u64,
}

impl Divided {
    /// Of a period of `period` steps, with the first rising edge after half of it, as the others start.
    fn new(period: u64) -> Divided {
        Divided {
            rise: period / 2,
            fall: 0,
            count: 0,
            period,
        }
    }

    /// The level from this step on, if it changes, with the divider less one as it is set, if it is.
    fn level(&mut self, step: u64, divider: Option<u8>) -> Option<u8> {
        if step == self.rise {
            // 500 MHz less every other: a step is a period of the oscillator of the PLL.
            if let Some(divider @ 1..) = divider {
                self.period = u64::from(divider) + 1;
            }
            self.fall = step + self.period / 2;
            self.rise = step + self.period;
            self.count += 1;
            Some(1)
        } else {
            (step == self.fall).then_some(0)
        }
    }
}

/// Gives, by the number of the rising edge of CLKOS just done, the signals to put a level on: the logic follows
/// in the next step.
pub(crate) type Feed = Box<dyn FnMut(u64) -> Vec<(Sig, u8)> + Send>;

/// The pads that are written down at every change of one of them.
struct Watch {
    pads: Vec<Out>,
    seen: Vec<(u64, Vec<u8>)>,
}

pub struct Sim {
    sig: HashMap<Wire, Sig>,
    pub(crate) names: Vec<Wire>,
    net: Net,
    /// The logic, each cell after those that feed it.
    pub(crate) cells: Vec<Cell>,
    /// Of an edge of a clock, (signal, level after it): what happens on it.
    pub(crate) edges: Vec<((Sig, u8), Vec<Action>)>,
    /// The registers of the output pads.
    oddrs: Vec<Oddr>,
    /// What an edge took as it came, for each of its actions.
    taken: Vec<u64>,
    /// The flip-flops with an asynchronous reset: the reset, the output and its value in reset.
    pub(crate) resets: Vec<(Level, Sig, u8)>,
    /// The 16x4 RAMs, a word of 4 bits per address, and the cells that read each one.
    mem: Vec<[u8; 16]>,
    mem_readers: Vec<Vec<u32>>,
    pub(crate) blocks: Vec<Block>,
    pub efb: Efb,
    /// The pauses after the bytes of a transfer, in steps, one after another and from the first again.
    /// The processor makes some, longer ones when an interrupt comes. None at first.
    pub pauses: Vec<u64>,
    pub(crate) efb_out: Vec<Sig>,
    pub(crate) efb_ack: Sig,
    /// An input pad: its signal.
    pub(crate) pads: HashMap<String, Sig>,
    pub(crate) outs: HashMap<String, Out>,
    /// The clocks with something on an edge, and their level after the last step.
    clocks: Vec<Sig>,
    last: Vec<u8>,
    pub(crate) primary: [Sig; 4],
    /// The output of the PLL that each primary clock is.
    pub(crate) clock_of: [&'static Output; 4],
    pub step_no: u64,
    watch: Option<Watch>,
    /// The signals whose changes are counted: the signal, its level at the last step and the count.
    counted: Vec<(Sig, u8, u32)>,
    clkos: Divided,
    /// LOCK of the PLL.
    locked: Sig,
    /// The PLL takes what is written to its registers in the EFB, `PLL_USE_WB`.
    pll_port: bool,
    /// The steps for half a period of CLKOS3.
    half3: u64,
    /// What is put on signals after each rising edge of CLKOS.
    pub(crate) feed: Option<Feed>,
}

impl Sim {
    /// The netlist of a design, at rest.
    pub fn new(d: &Design) -> Result<Sim, String> {
        let mut sim = Sim {
            sig: HashMap::new(),
            names: Vec::new(),
            net: Net {
                v: Vec::new(),
                readers: Vec::new(),
                dirty: Vec::new(),
            },
            cells: Vec::new(),
            edges: Vec::new(),
            oddrs: Vec::new(),
            taken: Vec::new(),
            resets: Vec::new(),
            mem: Vec::new(),
            mem_readers: Vec::new(),
            blocks: Vec::new(),
            efb: Efb::default(),
            pauses: Vec::new(),
            efb_out: Vec::new(),
            efb_ack: 0,
            pads: HashMap::new(),
            outs: HashMap::new(),
            clocks: Vec::new(),
            last: Vec::new(),
            primary: [0; 4],
            clock_of: PLL.each_ref(),
            step_no: 0,
            watch: None,
            counted: Vec::new(),
            clkos: Divided::new(2 * PLL[CLKOS].half),
            locked: ONE,
            pll_port: false,
            half3: 1,
            feed: None,
        };
        sim.create(Wire::One, 1);
        sim.build(d)?;
        sim.order()?;
        sim.settle();
        sim.last = sim.clocks.iter().map(|&c| sim.net.get(c)).collect();
        Ok(sim)
    }

    // Signals

    fn create(&mut self, w: Wire, value: u8) -> Sig {
        let s = self.names.len() as Sig;
        self.sig.insert(w.clone(), s);
        self.names.push(w);
        self.net.v.push(value);
        s
    }

    /// The signal of a cell's output.
    fn out(&mut self, w: Wire) -> Sig {
        match self.sig.get(&w) {
            Some(&s) => s,
            None => self.create(w, 0),
        }
    }

    /// The signal that drives the input `w` of a cell. One that no cell drives stays at `idle`.
    fn input(&mut self, d: &Design, w: Wire, idle: u8) -> Sig {
        let source = d.source(&w);
        match self.sig.get(&source) {
            Some(&s) => s,
            None => self.create(source, idle),
        }
    }

    fn inp(&mut self, d: &Design, at: (i32, i32), name: impl Into<String>) -> Sig {
        self.input(d, Wire::at(at, name), 0)
    }

    /// The signal of a wire that a cell drives, or that was asked for as the source of an input.
    pub fn signal(&self, w: &Wire) -> Option<Sig> {
        self.sig.get(w).copied()
    }

    /// The name of a signal.
    pub fn name(&self, s: Sig) -> String {
        self.names[s as usize].to_string()
    }

    /// The level of a signal.
    pub fn value(&self, s: Sig) -> u8 {
        self.net.get(s)
    }

    /// The count of signals, of cells of logic, of things with a clock and of block RAMs.
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        (
            self.names.len(),
            self.cells.len(),
            self.edges.iter().map(|(_, actions)| actions.len()).sum(),
            self.blocks.len(),
        )
    }

    // The netlist

    fn build(&mut self, d: &Design) -> Result<(), String> {
        for n in 0..4 {
            self.primary[n] = self.out(Wire::Primary(n as u32));
        }
        self.clock_of = share([0, 1, 2, 3].map(|n| {
            let source = d.source(&Wire::Global(format!("VPRXCLKI{n}")));
            PLL.iter().position(|out| source.name() == Some(out.wire))
        }))
        .map(|k| &PLL[k]);
        for t in &d.grid {
            let at = position(t).unwrap_or((-1, -1));
            let kind = kind(t);
            if kind == "PLC" && d.tiles.contains_key(t) {
                self.plc(d, t, at)?;
            } else if kind.starts_with("EBR0") {
                self.block_ram(d, t, at)?;
            } else if kind == "CIB_CFG0" {
                self.build_efb(d, at);
            } else if kind.starts_with("GPLL") {
                self.pll_port |= d.is(t, "PLL_USE_WB", "ENABLED");
                // The divider less one, as the binary word of the setting.
                let divider = d
                    .setting(t, "CLKOS3_DIV")
                    .and_then(|word| u64::from_str_radix(word, 2).ok());
                match divider {
                    Some(less) if less % 2 == 1 => self.half3 = less.div_ceil(2),
                    Some(0) | None => {}
                    Some(less) => {
                        return Err(format!("CLKOS3 is divided by {}, which is odd", less + 1));
                    }
                }
                // The PLL is a row below the tile and a column to the right, by the names of the database.
                let at = (at.0 + 1, at.1 + 1);
                for (out, clock) in self.clock_of.into_iter().zip(self.primary) {
                    self.sig.insert(Wire::at(at, out.wire), clock);
                }
                // Locked: signal 0 is the constant 1. A design that looks at LOCK gets a signal for it.
                let used = |name| {
                    let lock = Wire::at(at, name);
                    d.ends(&lock).into_iter().any(|end| d.routed(end))
                };
                if ["JLOCK_PLL", "JINTLOCK_PLL"].into_iter().any(used) {
                    self.locked = self.create(Wire::Global("LOCK".to_string()), 1);
                }
                for name in ["JLOCK_PLL", "JINTLOCK_PLL"] {
                    self.sig.insert(Wire::at(at, name), self.locked);
                }
            }
        }
        let pads = d.pads();
        for pad in pads.iter().filter(|pad| pad.input()) {
            let s = self.out(d.pad_wire(&pad.tile, &format!("JPADDI{}_PIO", pad.letter)));
            self.net.v[s as usize] = 1;
            self.pads.insert(pad.name.clone(), s);
        }
        for pad in pads.iter().filter(|pad| pad.output()) {
            let p = pad.letter;
            let enable = d.pad_wire(&pad.tile, &format!("PADDT{p}_PIO"));
            let data = match pad.iologic.as_str() {
                "NONE" => self.input(d, d.pad_wire(&pad.tile, &format!("PADDO{p}_PIO")), 0),
                "IDDR_ODDR" => self.oddr(d, pad)?,
                other => return Err(format!("{}: its register is {other}", pad.name)),
            };
            let enable = d.routed(&enable).then(|| self.input(d, enable, 0));
            // The pad drives while its T is low, or high with TSMUX INV.
            let off = if d.is(&pad.tile, &format!("IOLOGIC{p}.TSMUX"), "INV") {
                0
            } else {
                1
            };
            self.outs
                .insert(pad.name.clone(), Out { data, enable, off });
        }
        Ok(())
    }

    /// The register of an output pad. Gives its output.
    fn oddr(&mut self, d: &Design, pad: &Pad) -> Result<Sig, String> {
        let (name, p) = (&pad.name, pad.letter);
        if !d.is(&pad.tile, &format!("PIO{p}.DATAMUX_ODDR"), "IOLDO") {
            return Err(format!("{name}: its register does not go to the pad"));
        }
        let mut pin = |pin: &str| {
            d.register_pin(pad, pin)
                .map(|w| self.input(d, w.clone(), 0))
        };
        let clock = pin("CLK").ok_or(format!("{name}: its register has no clock"))?;
        let data = ["OPOS", "ONEG"].map(&mut pin);
        let reset = pin("LSR");
        let set =
            |setting: &str, value: &str| d.is(&pad.tile, &format!("IOLOGIC{p}.{setting}"), value);
        let reset = match reset {
            _ if !set("LSROMUX", "LSRMUX") => Level::Fixed(false),
            None => Level::Fixed(set("LSRMUX", "INV")),
            Some(_) if !set("SRMODE", "ASYNC") => {
                return Err(format!("{name}: the reset of its register is not ASYNC"));
            }
            Some(s) if set("LSRMUX", "INV") => Level::Not(s),
            Some(s) => Level::Is(s),
        };
        let q = self.out(d.pad_wire(&pad.tile, &format!("IOLDO{p}_PIO")));
        self.oddrs.push(Oddr {
            clock,
            data,
            reset,
            q,
            low: 0,
        });
        Ok(q)
    }

    fn lut(
        &mut self,
        d: &Design,
        t: &str,
        at: (i32, i32),
        k: usize,
    ) -> Result<(u16, [Sig; 4]), String> {
        let name = format!("SLICE{}.K{}.INIT", SLICES[k / 2], k % 2);
        let init = d
            .setting(t, &name)
            .and_then(|init| u16::from_str_radix(init, 2).ok())
            .ok_or(format!("{t} has no {name}"))?;
        Ok((init, PINS.map(|p| self.inp(d, at, format!("{p}{k}_SLICE")))))
    }

    fn plc(&mut self, d: &Design, t: &str, at: (i32, i32)) -> Result<(), String> {
        let ram = d.is(t, "SLICEC.MODE", "RAMW");
        let mem = self.mem.len();
        if ram {
            self.mem.push([0; 16]);
            let data = PINS.map(|p| self.inp(d, at, format!("{p}5_SLICE")));
            let address = PINS.map(|p| self.inp(d, at, format!("{p}4_SLICE")));
            let enable = self.inp(d, at, "LSR2_SLICE");
            let write = match (
                d.is(t, "LSR2.LSRONMUX", "0"),
                d.is(t, "SLICEA.WREMUX", "WRE"),
            ) {
                (true, plain) => Level::Fixed(!plain),
                (false, true) => Level::Is(enable),
                (false, false) => Level::Not(enable),
            };
            let action = Action::Ram {
                mem,
                write,
                address,
                data,
            };
            self.clocked(d, Some(t), at, 2, None, action);
        }
        for (i, s) in SLICES.into_iter().enumerate() {
            let mode = d.setting(t, &format!("SLICE{s}.MODE"));
            let (k0, k1) = (2 * i, 2 * i + 1);
            let (f0, f1) = (
                self.out(Wire::at(at, format!("F{k0}_SLICE"))),
                self.out(Wire::at(at, format!("F{k1}_SLICE"))),
            );
            let (m0, m1) = (
                self.inp(d, at, format!("M{k0}_SLICE")),
                self.inp(d, at, format!("M{k1}_SLICE")),
            );
            if mode == Some("RAMW") {
                continue;
            }
            let (i0, a0) = self.lut(d, t, at, k0)?;
            let (i1, a1) = self.lut(d, t, at, k1)?;
            if mode == Some("DPRAM") {
                // Both LUTs have the address on their inputs: the first is read.
                if !ram {
                    return Err(format!("{t} reads a RAM that it does not have"));
                }
                self.cells.push(Cell::Read {
                    mem,
                    a: a0,
                    f: [f0, f1],
                    bit: 2 * i as u8,
                });
            } else if mode == Some("CCU2") {
                let fci = self.inp(
                    d,
                    at,
                    if i == 0 {
                        "FCI_SLICE".to_string()
                    } else {
                        format!("FCI{s}_SLICE")
                    },
                );
                let fco = self.out(Wire::at(
                    at,
                    if i == 3 {
                        "FCO_SLICE".to_string()
                    } else {
                        format!("FCO{s}_SLICE")
                    },
                ));
                let inject = [0, 1].map(|n| d.is(t, &format!("SLICE{s}.CCU2.INJECT1_{n}"), "YES"));
                self.cells.push(Cell::Carry {
                    init: [i0, i1],
                    a: [a0, a1],
                    f: [f0, f1],
                    inject,
                    fci,
                    fco,
                });
            } else {
                self.cells.push(Cell::Lut {
                    init: i0,
                    a: a0,
                    f: f0,
                });
                self.cells.push(Cell::Lut {
                    init: i1,
                    a: a1,
                    f: f1,
                });
            }
            let f5 = self.out(Wire::at(at, format!("F5{s}_SLICE")));
            self.cells.push(Cell::Mux {
                a: f0,
                b: f1,
                sel: m0,
                f: f5,
            });
            let fx = self.out(Wire::at(at, format!("FX{s}_SLICE")));
            let (fxa, fxb) = (
                self.inp(d, at, format!("FXA{s}_SLICE")),
                self.inp(d, at, format!("FXB{s}_SLICE")),
            );
            self.cells.push(Cell::Mux {
                a: fxa,
                b: fxb,
                sel: m1,
                f: fx,
            });
        }
        for (i, s) in SLICES.into_iter().enumerate() {
            if matches!(d.setting(t, &format!("CLK{i}.CLKMUX")), Some("0" | "1")) {
                continue;
            }
            if !d.is(t, &format!("SLICE{s}.REGMODE"), "FF") {
                return Err(format!("{t}: slice {s} has a latch"));
            }
            let ce = self.input(d, Wire::at(at, format!("CE{i}_SLICE")), 1);
            let ce = match d.setting(t, &format!("SLICE{s}.CEMUX")) {
                Some("CE") => Level::Is(ce),
                Some("INV") => Level::Not(ce),
                Some("0") => Level::Fixed(false),
                Some("1") => Level::Fixed(true),
                other => return Err(format!("{t}: CEMUX of slice {s} is {other:?}")),
            };
            let mut reset = None;
            if !d.is(t, &format!("LSR{i}.LSRONMUX"), "0") {
                let s = self.inp(d, at, format!("LSR{i}_SLICE"));
                reset = Some(if d.is(t, &format!("LSR{i}.LSRMUX"), "INV") {
                    Level::Not(s)
                } else {
                    Level::Is(s)
                });
            }
            let asynchronous = d.is(t, &format!("LSR{i}.SRMODE"), "ASYNC");
            for k in [2 * i, 2 * i + 1] {
                let q = self.out(Wire::at(at, format!("Q{k}_SLICE")));
                let value = u8::from(d.is(t, &format!("SLICE{s}.REG{}.REGSET", k % 2), "SET"));
                self.net.v[q as usize] = value;
                let pin = if d.is(t, &format!("SLICE{s}.REG{}.SD", k % 2), "1") {
                    "DI"
                } else {
                    "M"
                };
                let data = self.inp(d, at, format!("{pin}{k}_SLICE"));
                if let Some(reset) = reset
                    && asynchronous
                {
                    self.resets.push((reset, q, value));
                }
                self.clocked(
                    d,
                    Some(t),
                    at,
                    i,
                    None,
                    Action::Ff {
                        q,
                        data,
                        ce,
                        reset,
                        value,
                    },
                );
            }
        }
        Ok(())
    }

    /// Something that happens on the edge of the clock of slice `i` of a tile, or of `wire`.
    fn clocked(
        &mut self,
        d: &Design,
        t: Option<&str>,
        at: (i32, i32),
        i: usize,
        wire: Option<Wire>,
        action: Action,
    ) {
        let falling =
            wire.is_none() && t.is_some_and(|t| d.is(t, &format!("CLK{i}.CLKMUX"), "INV"));
        let w = wire.unwrap_or_else(|| Wire::at(at, format!("CLK{i}_SLICE")));
        let edge = (self.input(d, w, 0), u8::from(!falling));
        match self.edges.iter_mut().find(|(e, _)| *e == edge) {
            Some((_, actions)) => actions.push(action),
            None => self.edges.push((edge, vec![action])),
        }
    }

    fn bus(&mut self, d: &Design, at: (i32, i32), name: &str, count: usize) -> Vec<Sig> {
        (0..count)
            .map(|n| self.inp(d, at, format!("J{name}{n}_EBR")))
            .collect()
    }

    fn block_ram(&mut self, d: &Design, t: &str, at: (i32, i32)) -> Result<(), String> {
        let (row, col) = at;
        let tile = |col| {
            let found =
                d.at.get(&(row, col))
                    .and_then(|tiles| tiles.iter().find(|x| x.starts_with("EBR")));
            found.ok_or(format!(
                "{t}: no tile of the block RAM in column {}",
                col + 1
            ))
        };
        let (middle, last) = (tile(col + 1)?, tile(col + 2)?);
        if d.is(t, "EBR.MODE", "NONE") && d.is(middle, "EBR.MODE", "NONE") {
            return Ok(());
        }
        let ram = self.blocks.len();
        let wide = d.is(middle, "EBR.PDPW8KC.DATA_WIDTH_R", "18");
        let width = |tile: &str, name: &str| {
            if wide {
                18
            } else {
                d.setting(tile, name)
                    .and_then(|w| w.parse().ok())
                    .unwrap_or(9)
            }
        };
        let width = [
            width(last, "EBR.DP8KC.DATA_WIDTH_A"),
            width(middle, "EBR.DP8KC.DATA_WIDTH_B"),
        ];
        let mut outs = [Vec::new(), Vec::new()];
        for (n, port) in ['A', 'B'].into_iter().enumerate() {
            let address = self.bus(d, at, &format!("AD{port}"), 13);
            let mut data = self.bus(d, at, "DIA", 9);
            if wide {
                data.extend(self.bus(d, at, "DIB", 9));
            }
            let select = d
                .setting(middle, &format!("EBR.CSDECODE_{port}"))
                .unwrap_or("000")
                .as_bytes();
            let mut on = Vec::new();
            for (cs, &want) in select.iter().enumerate().take(3) {
                // The port is on while its three chip selects are what CSDECODE says, the character
                // number `cs` of the word as it is printed for CSn; one that is not routed reads 0.
                let w = Wire::at(at, format!("JCS{port}{cs}_EBR"));
                if d.routed(&w) {
                    on.push((self.input(d, w, 0), want - b'0'));
                } else if want == b'1' {
                    on.push((ONE, 0)); // never
                }
            }
            let enable = Wire::at(at, format!("JCE{port}_EBR"));
            if d.routed(&enable) {
                on.push((self.input(d, enable, 0), 1));
            }
            let write = Wire::at(at, format!("JWE{port}_EBR"));
            let write = if d.routed(&write) {
                Level::Is(self.input(d, write, 0))
            } else {
                Level::Fixed(port == 'A')
            };
            outs[n] = (0..9)
                .map(|bit| self.out(Wire::at(at, format!("JDO{port}{bit}_EBR"))))
                .collect();
            let clock = Wire::at(at, format!("JCLK{port}_EBR"));
            self.clocked(
                d,
                None,
                at,
                0,
                Some(clock),
                Action::Ebr {
                    ram,
                    port: n,
                    on,
                    write,
                    address,
                    data,
                },
            );
        }
        let mut content = Ebr::default();
        let number = d
            .setting(middle, "EBR.WID")
            .and_then(|word| u32::from_str_radix(word, 2).ok());
        if wide && let Some(words) = number.and_then(|number| d.start.get(&number)) {
            content.fill(words);
        }
        self.blocks.push(Block {
            ram: content,
            width,
            outs,
            latch: [0; 2],
        });
        Ok(())
    }

    fn build_efb(&mut self, d: &Design, at: (i32, i32)) {
        let adr = (0..8)
            .map(|n| self.inp(d, at, format!("JWBADRI{n}_EFB")))
            .collect();
        let dat = (0..8)
            .map(|n| self.inp(d, at, format!("JWBDATI{n}_EFB")))
            .collect();
        self.efb_out = (0..8)
            .map(|n| self.out(Wire::at(at, format!("JWBDATO{n}_EFB"))))
            .collect();
        self.efb_ack = self.out(Wire::at(at, "JWBACKO_EFB"));
        let [cyc, stb, we] = ["CYC", "STB", "WE"].map(|n| self.inp(d, at, format!("JWB{n}I_EFB")));
        self.clocked(
            d,
            None,
            at,
            0,
            Some(Wire::at(at, "JWBCLKI_EFB")),
            Action::Efb {
                cyc,
                stb,
                we,
                adr,
                dat,
            },
        );
    }

    /// Puts the cells in an order in which each one comes after those that feed it.
    fn order(&mut self) -> Result<(), String> {
        let cells = std::mem::take(&mut self.cells);
        let mut producer = vec![usize::MAX; self.names.len()];
        for (n, cell) in cells.iter().enumerate() {
            for o in cell.outputs() {
                producer[o as usize] = n;
            }
        }
        let inputs: Vec<Vec<Sig>> = cells.iter().map(Cell::inputs).collect();
        let mut order = Vec::with_capacity(cells.len());
        // 0: not seen, 1: on the way, 2: placed.
        let mut state = vec![0u8; cells.len()];
        for start in 0..cells.len() {
            if state[start] != 0 {
                continue;
            }
            state[start] = 1;
            let mut stack = vec![(start, 0)];
            while let Some(&(n, next)) = stack.last() {
                let Some(&i) = inputs[n].get(next) else {
                    state[n] = 2;
                    order.push(n);
                    stack.pop();
                    continue;
                };
                stack.last_mut().expect("just seen").1 += 1;
                let p = producer[i as usize];
                if p == usize::MAX || state[p] == 2 {
                    continue;
                }
                if state[p] == 1 {
                    return Err(format!("a loop of logic through {}", self.name(i)));
                }
                state[p] = 1;
                stack.push((p, 0));
            }
        }
        self.cells = order.iter().map(|&n| cells[n].clone()).collect();
        self.net.readers = vec![Vec::new(); self.names.len()];
        self.mem_readers = vec![Vec::new(); self.mem.len()];
        for (n, cell) in self.cells.iter().enumerate() {
            let mut inputs = cell.inputs();
            inputs.sort_unstable();
            inputs.dedup();
            for i in inputs {
                self.net.readers[i as usize].push(n as u32);
            }
            if let Cell::Read { mem, .. } = cell {
                self.mem_readers[*mem].push(n as u32);
            }
        }
        // Everything is worked out once.
        self.net.dirty = vec![u64::MAX; self.cells.len().div_ceil(64)];
        if let Some(last) = self.net.dirty.last_mut()
            && !self.cells.len().is_multiple_of(64)
        {
            *last = (1 << (self.cells.len() % 64)) - 1;
        }
        self.clocks = self.edges.iter().map(|((clock, _), _)| *clock).collect();
        self.clocks.extend(self.oddrs.iter().map(|oddr| oddr.clock));
        self.clocks.sort_unstable();
        self.clocks.dedup();
        Ok(())
    }

    // Running

    /// A cell of logic from its inputs.
    fn work(&mut self, n: usize) {
        let net = &mut self.net;
        match &self.cells[n] {
            Cell::Lut { init, a, f } => net.set(*f, (init >> net.index(a) & 1) as u8),
            Cell::Carry {
                init,
                a,
                f,
                inject,
                fci,
                fco,
            } => {
                let mut c = net.get(*fci);
                for half in 0..2 {
                    let l = (init[half] >> net.index(&a[half]) & 1) as u8;
                    if inject[half] {
                        net.set(f[half], l);
                        c |= l ^ 1;
                    } else {
                        net.set(f[half], l ^ c);
                        if l == 0 {
                            c = (!init[half]
                                >> 12
                                >> (net.get(a[half][0]) | net.get(a[half][1]) << 1)
                                & 1) as u8;
                        }
                    }
                }
                net.set(*fco, c);
            }
            Cell::Read { mem, a, f, bit } => {
                let x = self.mem[*mem][net.index(a)] >> bit;
                net.set(f[0], x & 1);
                net.set(f[1], x >> 1 & 1);
            }
            Cell::Mux { a, b, sel, f } => {
                net.set(*f, net.get(if net.get(*sel) != 0 { *b } else { *a }))
            }
        }
    }

    /// The logic and the asynchronous resets, until nothing moves.
    fn settle(&mut self) {
        loop {
            for word in 0..self.net.dirty.len() {
                // A cell marks only cells after it.
                while self.net.dirty[word] != 0 {
                    let bit = self.net.dirty[word].trailing_zeros() as usize;
                    self.net.dirty[word] &= !(1 << bit);
                    self.work(word * 64 + bit);
                }
            }
            let mut moved = false;
            for &(reset, q, value) in &self.resets {
                if self.net.level(reset) && self.net.get(q) != value {
                    self.net.set(q, value);
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        for oddr in &mut self.oddrs {
            oddr.hold(&mut self.net);
        }
    }

    /// All that is on an edge: its inputs are taken first, then what it drives changes.
    fn edge(&mut self, n: usize) {
        let net = &mut self.net;
        let actions = &self.edges[n].1;
        self.taken.clear();
        for action in actions {
            self.taken.push(match action {
                Action::Ff {
                    q,
                    data,
                    ce,
                    reset,
                    value,
                } => {
                    if reset.is_some_and(|reset| net.level(reset)) {
                        u64::from(*value)
                    } else {
                        u64::from(net.get(if net.level(*ce) { *data } else { *q }))
                    }
                }
                Action::Ram {
                    write,
                    address,
                    data,
                    ..
                } => {
                    let write = usize::from(net.level(*write));
                    (net.index(address) | net.index(data) << 4 | write << 8) as u64
                }
                Action::Ebr {
                    on,
                    write,
                    address,
                    data,
                    ..
                } => {
                    let on = on.iter().all(|&(s, want)| net.get(s) == want);
                    u64::from(on)
                        | u64::from(net.level(*write)) << 1
                        | net.number(address) << 2
                        | net.number(data) << 15
                }
                Action::Efb {
                    cyc,
                    stb,
                    we,
                    adr,
                    dat,
                } => net.number(&[*cyc, *stb, *we]) | net.number(adr) << 3 | net.number(dat) << 11,
            });
        }
        for (action, &taken) in actions.iter().zip(&self.taken) {
            match action {
                Action::Ff { q, .. } => net.set(*q, taken as u8),
                Action::Ram { mem, .. } => {
                    let (address, data) = ((taken & 15) as usize, (taken >> 4 & 15) as u8);
                    if taken >> 8 != 0 && self.mem[*mem][address] != data {
                        self.mem[*mem][address] = data;
                        for &c in &self.mem_readers[*mem] {
                            net.dirty[(c / 64) as usize] |= 1 << (c % 64);
                        }
                    }
                }
                Action::Ebr { ram, port, .. } => {
                    let block = &mut self.blocks[*ram];
                    let width = block.width[*port];
                    let value = block.latch[*port];
                    if width != 18 {
                        for (bit, &s) in block.outs[*port].iter().enumerate() {
                            net.set(s, (value >> bit & 1) as u8);
                        }
                    } else if *port == 1 {
                        // 18 bits wide: port A writes, port B reads, the word on the outputs of both.
                        for (bit, &s) in block.outs[0].iter().chain(&block.outs[1]).enumerate() {
                            net.set(s, (value >> bit & 1) as u8);
                        }
                    }
                    if taken & 1 != 0 {
                        let (address, data) = ((taken >> 2 & 0x1fff) as u32, (taken >> 15) as u32);
                        if taken & 2 != 0 {
                            block.ram.write(width, address, data);
                        }
                        block.latch[*port] = block.ram.read(width, address);
                    }
                }
                Action::Efb { .. } => {
                    self.efb.wishbone(
                        taken & 1 != 0,
                        taken & 2 != 0,
                        taken & 4 != 0,
                        (taken >> 3) as u8,
                        (taken >> 11) as u8,
                    );
                    net.set(self.efb_ack, u8::from(self.efb.ack));
                    for (bit, &s) in self.efb_out.iter().enumerate() {
                        net.set(s, self.efb.dat >> bit & 1);
                    }
                }
            }
        }
    }

    /// After a change of clocks or inputs: flip-flops on every edge that follows, until nothing moves.
    pub fn propagate(&mut self) {
        self.follow();
        for (s, last, count) in &mut self.counted {
            let now = self.net.v[*s as usize];
            if now != *last {
                *last = now;
                *count += 1;
            }
        }
        if let Some(mut watch) = self.watch.take() {
            let now: Vec<u8> = watch.pads.iter().map(|&out| self.drives(out)).collect();
            if watch.seen.last().is_none_or(|(_, last)| *last != now) {
                watch.seen.push((self.step_no, now));
            }
            self.watch = Some(watch);
        }
    }

    fn follow(&mut self) {
        let mut fired = Vec::new();
        for _ in 0..ROUNDS {
            self.settle();
            fired.clear();
            for (n, &c) in self.clocks.iter().enumerate() {
                let now = self.net.get(c);
                if now != self.last[n] {
                    self.last[n] = now;
                    // Before the flip-flops, which may drive what these take.
                    for oddr in self.oddrs.iter_mut().filter(|oddr| oddr.clock == c) {
                        oddr.edge(&mut self.net, now);
                    }
                    fired.extend(self.edges.iter().position(|(edge, _)| *edge == (c, now)));
                }
            }
            if fired.is_empty() {
                return;
            }
            for &n in &fired {
                self.edge(n);
            }
        }
        panic!("the clocks do not come to rest");
    }

    /// `count` steps of 2 ns.
    /// The steps for half a period of the primary clock `n`.
    fn half(&self, n: usize) -> u64 {
        if self.clock_of[n].wire == PLL[CLKOS3].wire {
            self.half3
        } else {
            self.clock_of[n].half
        }
    }

    pub fn step(&mut self, count: u64) {
        for _ in 0..count {
            self.step_no += 1;
            let divider = (self.pll_port && self.efb.used(CLKOS_DIVIDER))
                .then(|| self.efb.register(CLKOS_DIVIDER));
            let clkos = self.clkos.level(self.step_no, divider);
            for n in 0..4 {
                let clock = self.primary[n];
                if self.clock_of[n].wire == PLL[CLKOS].wire {
                    if let Some(level) = clkos {
                        self.net.set(clock, level);
                    }
                } else if self.step_no.is_multiple_of(self.half(n)) {
                    self.net.set(clock, self.net.get(clock) ^ 1);
                }
            }
            self.propagate();
            if clkos == Some(1)
                && let Some(feed) = &mut self.feed
            {
                for (s, value) in feed(self.clkos.count) {
                    self.net.set(s, value);
                }
            }
        }
    }

    /// `count` steps, whole periods of 16 ns, in which only CLKOS2 runs, the clock of the registers. The other
    /// clocks go on after them as if there had been no time. For what takes some 100 ms on that clock alone.
    pub(crate) fn step_registers(&mut self, count: u64) {
        let half = PLL[CLKOS2].half;
        self.step(self.step_no.next_multiple_of(2 * half) - self.step_no);
        let count = count.next_multiple_of(2 * half);
        for _ in 0..count / half {
            self.step_no += half;
            for n in 0..4 {
                if self.clock_of[n].wire == PLL[CLKOS2].wire {
                    let clock = self.primary[n];
                    self.net.set(clock, self.net.get(clock) ^ 1);
                }
            }
            self.propagate();
        }
        self.clkos.rise += count;
        self.clkos.fall += count;
    }

    /// Takes away the flip-flop with the output `name`, as `R9C10_Q1`, so that only a `Feed` or `force` drives
    /// its signal. Returns the signal, or nothing if there is no such flip-flop.
    pub(crate) fn hold(&mut self, name: &str) -> Option<Sig> {
        for (_, actions) in &mut self.edges {
            let found = actions
                .iter()
                .enumerate()
                .find_map(|(n, action)| match action {
                    Action::Ff { q, .. }
                        if self.names[*q as usize].to_string().replace("_SLICE", "") == name =>
                    {
                        Some((n, *q))
                    }
                    _ => None,
                });
            if let Some((n, q)) = found {
                actions.remove(n);
                self.resets.retain(|(_, s, _)| *s != q);
                return Some(q);
            }
        }
        None
    }

    /// A copy of the input pad `pad` that the flip-flops with the outputs `late` get in place of it, as reset and
    /// as clock enable: for an edge of the pad that some take a clock later than the others. Returns the copy
    /// and the count of flip-flops that got it.
    pub(crate) fn copy(&mut self, pad: &str, late: &[Sig]) -> (Sig, usize) {
        let from = self.input_pad(pad);
        let copy = self.create(Wire::Global(format!("{pad}_LATE")), self.net.get(from));
        self.net.readers.push(Vec::new());
        let mut count = 0;
        let swap = |level: &mut Level| match level {
            Level::Is(s) | Level::Not(s) if *s == from => {
                *s = copy;
                true
            }
            _ => false,
        };
        for (_, actions) in &mut self.edges {
            for action in actions {
                if let Action::Ff { q, ce, reset, .. } = action
                    && late.contains(q)
                {
                    let swapped = swap(ce) | reset.as_mut().is_some_and(swap);
                    count += usize::from(swapped);
                }
            }
        }
        (copy, count)
    }

    /// Counts the changes of `signals` from now on, as seen after each step.
    pub(crate) fn count(&mut self, signals: &[Sig]) {
        self.counted = signals.iter().map(|&s| (s, self.net.get(s), 0)).collect();
    }

    /// The changes of each counted signal since the last call.
    pub(crate) fn counts_since(&mut self) -> Vec<u32> {
        self.counted
            .iter_mut()
            .map(|c| std::mem::take(&mut c.2))
            .collect()
    }

    /// Puts a level on a signal that nothing drives, as the copy of a pad.
    pub(crate) fn force(&mut self, s: Sig, value: u8) {
        self.net.set(s, value);
    }

    pub(crate) fn input_pad(&self, pad: &str) -> Sig {
        *self
            .pads
            .get(pad)
            .unwrap_or_else(|| panic!("{pad} is not an input of this configuration"))
    }

    /// Puts a level on an input pad, for the logic to follow at the next step or `propagate`.
    pub fn put(&mut self, pad: &str, value: u8) {
        self.net.set(self.input_pad(pad), value);
    }

    /// Puts a level on an input pad and lets the logic follow.
    pub fn set(&mut self, pad: &str, value: u8) {
        self.put(pad, value);
        self.propagate();
    }

    fn drives(&self, out: Out) -> u8 {
        match out.enable {
            Some(enable) if self.net.get(enable) == out.off => Z,
            _ => self.net.get(out.data),
        }
    }

    fn output_pad(&self, name: &str) -> Out {
        *self
            .outs
            .get(name)
            .unwrap_or_else(|| panic!("{name} is not an output of this configuration"))
    }

    /// What an output pad drives: 0, 1 or `Z`.
    pub fn pad(&self, name: &str) -> u8 {
        self.drives(self.output_pad(name))
    }

    /// The output pads.
    pub fn outputs(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.outs.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// The pads in `pads` at every change of one of them during `transfer` and the 3 us after it, with the step.
    pub fn frame(&mut self, pads: &[&str], transfer: impl FnOnce(&mut Sim)) -> Vec<(u64, Vec<u8>)> {
        self.watch = Some(Watch {
            pads: pads.iter().map(|pad| self.output_pad(pad)).collect(),
            seen: Vec::new(),
        });
        transfer(self);
        self.step(1500);
        self.watch
            .take()
            .map(|watch| watch.seen)
            .unwrap_or_default()
    }

    // The processor's side

    /// LOCK of the PLL. Its clocks run on.
    pub(crate) fn lock(&mut self, on: bool) {
        if self.locked != ONE {
            self.net.set(self.locked, u8::from(on));
        }
    }

    /// Puts the levels that `next` gives on the outputs of the flip-flops of CLKOS2, as a bad start may.
    pub(crate) fn scramble(&mut self, mut next: impl FnMut() -> u8) {
        let registers = (0..4)
            .find(|&n| self.clock_of[n].wire == PLL[CLKOS2].wire)
            .map(|n| self.primary[n]);
        for ((clock, _), actions) in &self.edges {
            for action in actions.iter().filter(|_| Some(*clock) == registers) {
                if let Action::Ff { q, .. } = action {
                    self.net.set(*q, next());
                }
            }
        }
        self.propagate();
    }

    /// The rising edges of CLKOS so far.
    pub(crate) fn clkos(&self) -> u64 {
        self.clkos.count
    }

    /// The period of CLKOS in steps.
    pub(crate) fn clkos_period(&self) -> u64 {
        self.clkos.period
    }

    /// Writes the divider of CLKOS less one with `c8 07`, and waits for the clock to have it. Hantek's design
    /// takes the write 184 ns after the last byte, only while the chip select is still low.
    pub(crate) fn divide_clkos(&mut self, divider: u8) {
        self.transfer(&[0xc8, CLKOS_DIVIDER, divider], 0, 200);
        self.step(2 * 256);
    }

    /// A transfer with the chip select PB4C low: the bytes of `data`, then `read` bytes of ff. Returns what came back.
    pub fn spi(&mut self, data: &[u8], read: usize) -> Vec<u8> {
        self.transfer(data, read, 64)
    }

    /// As `spi`, with the chip select low for `after` steps after the last byte.
    fn transfer(&mut self, data: &[u8], read: usize, after: u64) -> Vec<u8> {
        const SELECT: &str = "PB4C";
        const BYTE_STEPS: u64 = 224;
        let mut back = Vec::new();
        self.set(SELECT, 0);
        self.efb.select();
        self.step(16);
        for (n, &b) in data
            .iter()
            .chain(std::iter::repeat_n(&0xff, read))
            .enumerate()
        {
            back.push(self.efb.start_byte());
            self.step(BYTE_STEPS);
            self.efb.end_byte(b);
            if !self.pauses.is_empty() {
                self.step(self.pauses[n % self.pauses.len()]);
            }
        }
        self.step(after);
        self.efb.selected = false;
        self.set(SELECT, 1);
        self.step(64);
        back
    }

    /// Writes the `size` bytes of `value` to a register, the lowest first.
    pub fn write(&mut self, register: u8, value: u32, size: usize) {
        let mut data = vec![0xa8, register];
        data.extend(&value.to_le_bytes()[..size]);
        self.spi(&data, 0);
    }

    /// Reads `size` bytes of a register.
    pub fn read(&mut self, register: u8, size: usize) -> Vec<u8> {
        self.spi(&[0xa0, register, 0xa0], size).split_off(3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks() {
        // Hantek's: the source of clock 0 is not told by the routing.
        assert_eq!(share([None, Some(1), Some(2), Some(3)]), [0, 1, 2, 3]);
        // The trial: clock 3 is not used.
        assert_eq!(share([Some(0), Some(2), Some(1), None]), [0, 2, 1, 3]);
        assert_eq!(share([Some(3), None, None, None]), [3, 1, 2, 0]);
        assert_eq!(share([None; 4]), [0, 1, 2, 3]);
        assert_eq!(PLL[CLKOS].name, "CLKOS 125 MHz");
    }

    /// The steps of the rising edges of CLKOS, with the divider set at a step.
    fn rises(steps: u64, set: &[(u64, u8)]) -> Vec<u64> {
        let (mut clock, mut divider, mut level) = (Divided::new(4), None, 0);
        let mut out = Vec::new();
        for step in 1..=steps {
            divider = set.iter().find(|s| s.0 == step).map(|s| s.1).or(divider);
            if let Some(new) = clock.level(step, divider) {
                assert_ne!(new, level, "step {step}");
                level = new;
                if new == 1 {
                    out.push(step);
                }
            }
        }
        out
    }

    #[test]
    fn divided() {
        // As configured, and the same with the divider of 125 MHz written.
        assert_eq!(rises(15, &[]), [2, 6, 10, 14]);
        assert_eq!(rises(15, &[(5, 3)]), [2, 6, 10, 14]);
        // 100 MHz and 250 MHz, from the next rising edge on.
        assert_eq!(rises(22, &[(3, 4)]), [2, 6, 11, 16, 21]);
        assert_eq!(rises(13, &[(3, 1)]), [2, 6, 8, 10, 12]);
        // 10 MHz and back.
        assert_eq!(rises(114, &[(3, 49), (57, 3)]), [2, 6, 56, 106, 110, 114]);
        // 500 MHz is left out.
        assert_eq!(rises(11, &[(3, 0)]), [2, 6, 10]);
    }

    /// What an ODDR gives after each edge of its clock, with OPOS, ONEG and the reset set before it.
    #[test]
    fn oddr() {
        const CLOCK: Sig = 1;
        const Q: Sig = 5;
        let mut net = Net {
            v: vec![1, 0, 0, 0, 0, 0],
            readers: vec![Vec::new(); 6],
            dirty: Vec::new(),
        };
        let mut oddr = Oddr {
            clock: CLOCK,
            data: [Some(2), Some(3)],
            reset: Level::Is(4),
            q: Q,
            low: 0,
        };
        // The level after the edge, OPOS, ONEG, the reset, the output.
        for (n, [level, opos, oneg, reset, want]) in [
            [1, 1, 0, 0, 1],
            [0, 1, 0, 0, 0],
            [1, 0, 1, 0, 0],
            [0, 0, 1, 0, 1],
            // Changed while the clock is high: both are from the rising edge.
            [1, 1, 0, 0, 1],
            [0, 0, 1, 0, 0],
            // Held low, and after it from the next rising edge on.
            [1, 1, 1, 1, 0],
            [0, 1, 1, 0, 0],
            [1, 1, 1, 0, 1],
            [0, 1, 1, 0, 1],
        ]
        .into_iter()
        .enumerate()
        {
            for (s, value) in [(2, opos), (3, oneg), (4, reset)] {
                net.set(s, value);
            }
            oddr.edge(&mut net, level);
            assert_eq!(net.get(Q), want, "edge {n}");
        }
        // The reset needs no edge.
        net.set(4, 1);
        oddr.hold(&mut net);
        assert_eq!(net.get(Q), 0);
        // Pins that are not routed read 0.
        net.set(4, 0);
        oddr.data = [None, Some(3)];
        oddr.edge(&mut net, 1);
        assert_eq!(net.get(Q), 0);
        oddr.edge(&mut net, 0);
        assert_eq!(net.get(Q), 1);
    }
}
