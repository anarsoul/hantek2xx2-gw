//! `xo2 cdc`: the clocks of a decoded configuration and what crosses from one to another.
//!
//! See "The clocks of the FPGA" in docs/fpga.md. Everything with a clock
//! (a flip-flop, the write of the RAM of a tile, a port of a block RAM, the
//! Wishbone port of the EFB) is a sink; each of its inputs is followed back
//! through the logic to what it is made of: outputs of other things with a
//! clock, and pads. Where the clock of a source is not that of the sink, the
//! input crosses.
//!
//! Nothing here knows the delays: it says which signals cross and how they
//! are taken, not whether the timing holds.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::design::Design;
use crate::pins;
use crate::sim::{Action, Cell, Level, Sig, Sim};

/// The primary clocks of this configuration, as `sim` has them.
const PRIMARY: [&str; 4] = [
    "CLKOS 125 MHz",
    "CLKOP 250 MHz",
    "CLKOS2 62.5 MHz",
    "CLKOS3 250 MHz",
];

/// What logic ends in when it is followed back.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Leaf {
    Sig(Sig),
    /// The words of the RAM of a tile.
    Mem(usize),
}

/// An edge of a clock: the signal and its level after the edge.
type Edge = (Sig, u8);

/// Where a leaf comes from.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Origin {
    /// Changes on that edge.
    Clocked(Edge),
    /// An input pad.
    Pad,
    /// A clock read as data.
    Clock,
    /// Nothing drives it: a constant.
    Fixed,
}

/// Something with a clock.
struct Sink {
    edge: Edge,
    name: String,
    /// A flip-flop: its output.
    q: Option<Sig>,
    /// Its inputs by what they are.
    pins: Vec<(&'static str, Vec<Sig>)>,
}

/// How a flip-flop takes a signal of another clock.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Taken {
    /// Alone on D, and the output goes to flip-flops of the same clock only, without logic: a synchronizer.
    Chain,
    /// Alone on D, the output goes into logic.
    Alone,
    /// With other signals in the logic before the flip-flop, or on another pin than D.
    Logic,
}

pub struct Cdc<'a> {
    sim: &'a Sim,
    /// Of each signal: the leaves of the logic that makes it, and the cells on the longest way to one.
    cone: Vec<(BTreeSet<Leaf>, u32)>,
    origin: HashMap<Leaf, Origin>,
    sinks: Vec<Sink>,
    /// Of each signal: the sinks that read it, with the pin, and whether logic is in between.
    readers: HashMap<Leaf, Vec<(usize, &'static str, bool)>>,
    /// The flip-flops without a clock or with nothing on their output.
    idle: usize,
    /// Of a flip-flop: when it changes, from `moves`.
    moves: HashMap<Sig, String>,
}

fn level(l: &Level) -> Vec<Sig> {
    match l {
        Level::Is(s) | Level::Not(s) => vec![*s],
        Level::Fixed(_) => Vec::new(),
    }
}

impl<'a> Cdc<'a> {
    pub fn new(sim: &'a Sim) -> Cdc<'a> {
        let count = sim.names.len();
        // The cells are in an order in which each one comes after those that feed it.
        let mut cone: Vec<Option<(BTreeSet<Leaf>, u32)>> = vec![None; count];
        let of =
            |cone: &Vec<Option<(BTreeSet<Leaf>, u32)>>, inputs: &[Sig], extra: Option<Leaf>| {
                let mut leaves: BTreeSet<Leaf> = extra.into_iter().collect();
                let mut depth = 0;
                for &i in inputs {
                    match &cone[i as usize] {
                        Some((l, d)) => {
                            leaves.extend(l);
                            depth = depth.max(*d);
                        }
                        None => {
                            leaves.insert(Leaf::Sig(i));
                        }
                    }
                }
                (leaves, depth + 1)
            };
        for cell in &sim.cells {
            match cell {
                Cell::Carry { a, f, fci, fco, .. } => {
                    // The first half does not see the inputs of the second.
                    let first: Vec<Sig> = a[0].iter().chain([fci]).copied().collect();
                    cone[f[0] as usize] = Some(of(&cone, &first, None));
                    let all = of(&cone, &cell.inputs(), None);
                    cone[f[1] as usize] = Some(all.clone());
                    cone[*fco as usize] = Some(all);
                }
                Cell::Read { mem, .. } => {
                    let all = of(&cone, &cell.inputs(), Some(Leaf::Mem(*mem)));
                    for o in cell.outputs() {
                        cone[o as usize] = Some(all.clone());
                    }
                }
                Cell::Mux { a, b, sel, f } => {
                    // A mux of a slice whose select is not routed is a wire.
                    let mut all = of(&cone, &[*a, *b, *sel], None);
                    if cone[*sel as usize].is_none() && !Self::driven_by_cell(sim, *sel) {
                        all.1 -= 1;
                    }
                    cone[*f as usize] = Some(all);
                }
                Cell::Lut { .. } => {
                    let all = of(&cone, &cell.inputs(), None);
                    for o in cell.outputs() {
                        cone[o as usize] = Some(all.clone());
                    }
                }
            }
        }
        let cone: Vec<(BTreeSet<Leaf>, u32)> = cone
            .into_iter()
            .enumerate()
            .map(|(s, c)| c.unwrap_or_else(|| ([Leaf::Sig(s as Sig)].into(), 0)))
            .collect();

        let mut origin = HashMap::new();
        let mut sinks = Vec::new();
        let asynchronous: BTreeSet<Sig> = sim.resets.iter().map(|&(_, q, _)| q).collect();
        let mut mem_name: HashMap<usize, String> = HashMap::new();
        for cell in &sim.cells {
            if let Cell::Read { mem, f, .. } = cell {
                mem_name
                    .entry(*mem)
                    .or_insert_with(|| format!("RAM at {}", sim.name(f[0])));
            }
        }
        let mut idle = 0;
        for (edge, actions) in &sim.edges {
            // A flip-flop of a slice in use whose clock is not routed is not used.
            if cone[edge.0 as usize].1 == 0
                && !sim.primary.contains(&edge.0)
                && !sim.pads.values().any(|&p| p == edge.0)
            {
                idle += actions.len();
                continue;
            }
            for action in actions {
                match action {
                    Action::Ff {
                        q, data, ce, reset, ..
                    } => {
                        origin.insert(Leaf::Sig(*q), Origin::Clocked(*edge));
                        let mut pins = vec![("D", vec![*data]), ("CE", level(ce))];
                        if let Some(reset) = reset {
                            let pin = if asynchronous.contains(q) {
                                "asynchronous reset"
                            } else {
                                "reset"
                            };
                            pins.push((pin, level(reset)));
                        }
                        sinks.push(Sink {
                            edge: *edge,
                            name: sim.name(*q).replace("_SLICE", ""),
                            q: Some(*q),
                            pins,
                        });
                    }
                    Action::Ram {
                        mem,
                        write,
                        address,
                        data,
                    } => {
                        origin.insert(Leaf::Mem(*mem), Origin::Clocked(*edge));
                        sinks.push(Sink {
                            edge: *edge,
                            name: mem_name
                                .get(mem)
                                .cloned()
                                .unwrap_or_else(|| format!("RAM {mem}")),
                            q: None,
                            pins: vec![
                                ("write enable", level(write)),
                                ("address", address.to_vec()),
                                ("data", data.to_vec()),
                            ],
                        });
                    }
                    Action::Ebr {
                        ram,
                        port,
                        on,
                        write,
                        address,
                        data,
                    } => {
                        let block = &sim.blocks[*ram];
                        let outs: Vec<Sig> = if block.width[*port] != 18 {
                            block.outs[*port].clone()
                        } else if *port == 1 {
                            block.outs[0]
                                .iter()
                                .chain(&block.outs[1])
                                .copied()
                                .collect()
                        } else {
                            Vec::new()
                        };
                        for o in outs {
                            origin.insert(Leaf::Sig(o), Origin::Clocked(*edge));
                        }
                        let name = sim.name(block.outs[*port][0]);
                        let name = name.split('_').next().unwrap_or(&name).to_string();
                        sinks.push(Sink {
                            edge: *edge,
                            name: format!("EBR {name} port {}", ['A', 'B'][*port]),
                            q: None,
                            pins: vec![
                                ("select", on.iter().map(|&(s, _)| s).collect()),
                                ("write enable", level(write)),
                                ("address", address.clone()),
                                // A port that never writes takes no data.
                                (
                                    "data",
                                    match write {
                                        Level::Fixed(false) => Vec::new(),
                                        _ => data.clone(),
                                    },
                                ),
                            ],
                        });
                    }
                    Action::Efb {
                        cyc,
                        stb,
                        we,
                        adr,
                        dat,
                    } => {
                        for &o in sim.efb_out.iter().chain([&sim.efb_ack]) {
                            origin.insert(Leaf::Sig(o), Origin::Clocked(*edge));
                        }
                        sinks.push(Sink {
                            edge: *edge,
                            name: "EFB".to_string(),
                            q: None,
                            pins: vec![
                                ("strobe", vec![*cyc, *stb, *we]),
                                ("address", adr.clone()),
                                ("data", dat.clone()),
                            ],
                        });
                    }
                }
            }
        }
        for &s in sim.pads.values() {
            origin.insert(Leaf::Sig(s), Origin::Pad);
        }
        for &s in &sim.primary {
            origin.insert(Leaf::Sig(s), Origin::Clock);
        }

        // A flip-flop whose output goes nowhere is the unused half of a slice.
        let mut read: BTreeSet<Sig> = sim.cells.iter().flat_map(Cell::inputs).collect();
        for out in sim.outs.values() {
            read.extend([out.data].into_iter().chain(out.enable));
        }
        loop {
            let mut read = read.clone();
            read.extend(sinks.iter().flat_map(|s| s.pins.iter().flat_map(|p| &p.1)));
            let before = sinks.len();
            sinks.retain(|s| s.q.is_none_or(|q| read.contains(&q)));
            if sinks.len() == before {
                break;
            }
            idle += before - sinks.len();
        }

        let mut readers: HashMap<Leaf, Vec<(usize, &'static str, bool)>> = HashMap::new();
        for (n, sink) in sinks.iter().enumerate() {
            for (pin, signals) in &sink.pins {
                let mut seen = BTreeMap::new();
                for &s in signals {
                    let (leaves, depth) = &cone[s as usize];
                    for &leaf in leaves {
                        let logic = seen.entry(leaf).or_insert(false);
                        *logic |= *depth > 0;
                    }
                }
                for (leaf, logic) in seen {
                    readers.entry(leaf).or_default().push((n, pin, logic));
                }
            }
        }
        Cdc {
            sim,
            cone,
            origin,
            sinks,
            readers,
            idle,
            moves: HashMap::new(),
        }
    }

    /// Runs the design as the processor does and notes of every flip-flop when it changes: at the write of
    /// which register, at the start, during the capture, at which read.
    pub fn watch(&mut self, d: &Design) -> Result<(), String> {
        let flops: Vec<Sig> = self.sinks.iter().filter_map(|s| s.q).collect();
        let mut sim = pins::start(d, 0x80)?;
        sim.count(&flops);
        let mut seen: Vec<Vec<&str>> = vec![Vec::new(); flops.len()];
        let mut note = |sim: &mut Sim, what: &'static str| {
            for (list, count) in seen.iter_mut().zip(sim.counts_since()) {
                if count != 0 && list.last() != Some(&what) {
                    list.push(what);
                }
            }
        };
        sim.step(3000);
        note(&mut sim, "always");
        // Each register with two values that differ in every bit, then as for a capture of both channels.
        let registers: [(u8, usize, u32, &'static str); 13] = [
            (0x00, 1, 0, "write 00"),
            (0x01, 1, 0, "write 01"),
            (0x02, 1, 1, "write 02"),
            (0x03, 3, 118 | 128 << 8 | 138 << 16, "write 03"),
            (0x06, 2, 64, "write 06"),
            (0x08, 2, 64, "write 08"),
            (0x0a, 2, 0x8000, "write 0a"),
            (0x0c, 2, 0x8000, "write 0c"),
            (0x0e, 1, 0x0e, "write 0e"),
            (0x0f, 4, 0, "write 0f"),
            (0x18, 4, 1 << 26, "write 18"),
            (0x1c, 2, 0x7fff, "write 1c"),
            (0x1e, 2, 0x7fff, "write 1e"),
        ];
        for (register, size, value, name) in registers {
            for value in [0x5555_5555, 0xaaaa_aaaa, value] {
                sim.write(register, value, size);
                sim.step(200);
            }
            note(&mut sim, name);
        }
        sim.write(0x17, 0, 1);
        note(&mut sim, "start");
        sim.step(2000);
        for name in pins::ADC {
            sim.put(name, 1);
        }
        sim.propagate();
        sim.step(12000);
        note(&mut sim, "capture");
        sim.step(3000);
        note(&mut sim, "always");
        for (register, size, name) in [
            (0, 1, "read 00"),
            (1, 2, "read 01"),
            (3, 2, "read 03"),
            (0x0c, 4, "read 0c"),
        ] {
            sim.read(register, size);
            note(&mut sim, name);
        }
        sim.spi(&[0xa4, 1, 0, 0, 0xa4, 1, 0xa4, 1], 64);
        note(&mut sim, "read samples");
        for (list, q) in seen.into_iter().zip(flops) {
            let text = if list.contains(&"always") {
                "always".to_string()
            } else if list.len() > 6 {
                "any transfer".to_string()
            } else if list.is_empty() {
                "never".to_string()
            } else {
                list.join(", ")
            };
            self.moves.insert(q, text);
        }
        Ok(())
    }

    fn driven_by_cell(sim: &Sim, s: Sig) -> bool {
        sim.cells.iter().any(|c| c.outputs().contains(&s))
    }

    fn origin(&self, leaf: Leaf) -> Origin {
        self.origin.get(&leaf).copied().unwrap_or(Origin::Fixed)
    }

    fn leaf(&self, leaf: Leaf) -> String {
        match leaf {
            Leaf::Sig(s) => self.sim.name(s).replace("_SLICE", ""),
            Leaf::Mem(m) => self
                .sinks
                .iter()
                .find(|s| {
                    s.q.is_none()
                        && self.origin(Leaf::Mem(m)) == Origin::Clocked(s.edge)
                        && s.name.starts_with("RAM")
                })
                .map_or(format!("RAM {m}"), |s| s.name.clone()),
        }
    }

    fn clock(&self, clock: Sig) -> String {
        match self.sim.primary.iter().position(|&p| p == clock) {
            Some(n) => PRIMARY[n].to_string(),
            None => self.sim.name(clock),
        }
    }

    fn edge(&self, (clock, level): Edge) -> String {
        format!(
            "{}{}",
            self.clock(clock),
            if level == 0 { ", falling" } else { "" }
        )
    }

    /// Where a leaf comes from, as text.
    fn from(&self, leaf: Leaf) -> String {
        match self.origin(leaf) {
            Origin::Clocked(edge) => self.edge(edge),
            Origin::Pad => {
                let Leaf::Sig(s) = leaf else { unreachable!() };
                let pad = self.sim.pads.iter().find(|&(_, &p)| p == s);
                format!("pad {}", pad.map_or("?", |(name, _)| name))
            }
            Origin::Clock => "a clock as data".to_string(),
            Origin::Fixed => "not driven".to_string(),
        }
    }

    /// How the flip-flop `n` takes the leaf on its pin.
    fn taken(&self, n: usize, pin: &str, leaf: Leaf) -> Taken {
        let sink = &self.sinks[n];
        let (Some(q), "D") = (sink.q, pin) else {
            return Taken::Logic;
        };
        let data = sink.pins[0].1[0];
        let alone = self.cone[data as usize]
            .0
            .iter()
            .filter(|&&l| self.origin(l) != Origin::Fixed)
            .all(|&l| l == leaf);
        // The clock enable and the reset of a synchronizer are of its own clock.
        let own = sink.pins[1..].iter().flat_map(|(_, s)| s).all(|&s| {
            self.cone[s as usize].0.iter().all(|&l| {
                matches!(self.origin(l), Origin::Fixed)
                    || self.origin(l) == Origin::Clocked(sink.edge)
            })
        });
        if !alone || !own {
            return Taken::Logic;
        }
        let next = self.readers.get(&Leaf::Sig(q));
        let chain = next.is_some_and(|next| {
            next.iter().all(|&(m, pin, logic)| {
                pin == "D" && !logic && self.sinks[m].edge == sink.edge && self.sinks[m].q.is_some()
            })
        });
        if chain { Taken::Chain } else { Taken::Alone }
    }

    /// A flip-flop by the name of its output, or a RAM: its clock, what its inputs are made of and what reads it.
    pub fn about(&self, name: &str) {
        let Some(sink) = self.sinks.iter().find(|s| s.name == name) else {
            println!(
                "{name} is not the output of a flip-flop in use, as R9C10_Q1, nor a RAM by its name"
            );
            return;
        };
        let moves = |leaf| self.moves(leaf);
        let q = Leaf::Sig(sink.q.unwrap_or(Sig::MAX));
        println!("{name}: {}{}", self.edge(sink.edge), moves(q));
        for (pin, signals) in &sink.pins {
            let leaves: BTreeSet<Leaf> = signals
                .iter()
                .flat_map(|&s| self.cone[s as usize].0.iter().copied())
                .filter(|&l| self.origin(l) != Origin::Fixed)
                .collect();
            for leaf in leaves {
                let other = self.origin(leaf) != Origin::Clocked(sink.edge);
                println!(
                    "  {pin} <- {}{}{}",
                    self.leaf(leaf),
                    moves(leaf),
                    if other {
                        format!(", of {}", self.from(leaf))
                    } else {
                        String::new()
                    }
                );
            }
        }
        for &(m, pin, logic) in self.readers.get(&q).into_iter().flatten() {
            let reader = &self.sinks[m];
            println!(
                "  -> {pin} of {}{}{}{}",
                reader.name,
                reader.q.map_or(String::new(), |q| moves(Leaf::Sig(q))),
                if logic { ", through logic" } else { "" },
                if reader.edge != sink.edge {
                    format!(", of {}", self.edge(reader.edge))
                } else {
                    String::new()
                }
            );
        }
    }

    /// When a leaf changes, in brackets.
    fn moves(&self, leaf: Leaf) -> String {
        match leaf {
            Leaf::Sig(s) => self
                .moves
                .get(&s)
                .map_or(String::new(), |m| format!(" [{m}]")),
            Leaf::Mem(_) => String::new(),
        }
    }

    /// The clocks, and of each pair of them what crosses: in groups, or with `all` signal by signal.
    pub fn print(&self, all: bool) {
        println!("Clocks:");
        let mut clocks: BTreeMap<Edge, [usize; 4]> = BTreeMap::new();
        for sink in &self.sinks {
            let kind = match (&sink.q, sink.name.as_str()) {
                (Some(_), _) => 0,
                (None, name) if name.starts_with("RAM") => 1,
                (None, name) if name.starts_with("EBR") => 2,
                _ => 3,
            };
            clocks.entry(sink.edge).or_default()[kind] += 1;
        }
        for (&edge, counts) in &clocks {
            let names = [
                "flip-flops",
                "RAMs of a tile",
                "ports of a block RAM",
                "EFB",
            ];
            let list: Vec<String> = counts
                .iter()
                .zip(names)
                .filter(|&(&c, _)| c != 0)
                .map(|(c, name)| format!("{c} {name}"))
                .collect();
            println!("  {}: {}", self.edge(edge), list.join(", "));
            if !self.sim.primary.contains(&edge.0) {
                let (leaves, depth) = &self.cone[edge.0 as usize];
                for &leaf in leaves {
                    println!(
                        "      made of {} ({}){}",
                        self.leaf(leaf),
                        self.from(leaf),
                        if *depth == 0 { "" } else { ", through logic" }
                    );
                }
            }
        }
        println!(
            "  {} flip-flops have no clock or nothing on their output: not used.",
            self.idle
        );

        // (from, to) -> leaf -> the sinks that take it.
        type Takers = Vec<(usize, &'static str, bool)>;
        let mut crossings: BTreeMap<(String, Edge), BTreeMap<Leaf, Takers>> = BTreeMap::new();
        for (&leaf, readers) in &self.readers {
            let origin = self.origin(leaf);
            if origin == Origin::Fixed {
                continue;
            }
            for &taker in readers {
                let to = self.sinks[taker.0].edge;
                if origin == Origin::Clocked(to) {
                    continue;
                }
                let from = match origin {
                    Origin::Pad => "pads".to_string(),
                    _ => self.from(leaf),
                };
                crossings
                    .entry((from, to))
                    .or_default()
                    .entry(leaf)
                    .or_default()
                    .push(taker);
            }
        }
        println!();
        println!(
            "What crosses from one clock to another. In brackets, when a flip-flop changed in a"
        );
        println!(
            "run of the design: at the write or the read of which register, at the start (register"
        );
        println!("17), during the capture, at any transfer, always or never.");
        for ((from, to), leaves) in &crossings {
            println!();
            println!("{from} -> {}: {} signals", self.edge(*to), leaves.len());
            // Of each signal: its name, when it changes, how it is taken without and with the names.
            let mut list = Vec::new();
            for (&leaf, takers) in leaves {
                let mut by: BTreeMap<(Taken, &str), Vec<&str>> = BTreeMap::new();
                for &(n, pin, _) in takers {
                    by.entry((self.taken(n, pin, leaf), pin))
                        .or_default()
                        .push(&self.sinks[n].name);
                }
                let (mut how, mut whom) = (Vec::new(), Vec::new());
                for ((taken, pin), mut names) in by {
                    names.sort_unstable();
                    names.dedup();
                    let taken = match taken {
                        Taken::Chain => "a synchronizer".to_string(),
                        Taken::Alone => "D, alone".to_string(),
                        Taken::Logic if pin == "D" => "D, with others".to_string(),
                        Taken::Logic => pin.to_string(),
                    };
                    let count = names.len();
                    names.truncate(4);
                    whom.push(format!(
                        "{taken}: {}{}",
                        names.join(" "),
                        if count > 4 {
                            format!(" .. ({count})")
                        } else {
                            String::new()
                        }
                    ));
                    how.push(taken);
                }
                let name = match self.origin(leaf) {
                    Origin::Pad => format!("{} ({})", self.leaf(leaf), self.from(leaf)),
                    _ => self.leaf(leaf),
                };
                list.push((name, self.moves(leaf), how.join(", "), whom.join("; ")));
            }
            list.sort();
            if all {
                for (name, moves, _, whom) in list {
                    println!("  {name}{moves}: {whom}");
                }
            } else {
                let mut groups: BTreeMap<(&str, &str), (usize, &str)> = BTreeMap::new();
                for (name, moves, how, _) in &list {
                    groups.entry((moves, how)).or_insert((0, name)).0 += 1;
                }
                for ((moves, how), (count, name)) in groups {
                    println!("  {count:4}{moves} to {how}; one is {name}");
                }
            }
        }
    }
}

/// The chip select of the registers.
const SELECT: &str = "PB4C";
/// The steps of a period of the clock of the registers, 62.5 MHz.
const PERIOD: u64 = 8;
/// What register 05 answers.
const VERSION: [u8; 8] = [0x02, 0x00, 0x01, 0x09, 0x13, 0x31, 0x07, 0x00];

/// Which edge of the chip select the flip-flops with the copy take a clock late.
#[derive(Clone, Copy, PartialEq)]
enum Late {
    Never,
    Fall,
    Rise,
}

/// A transfer as `Sim::spi`, with the copy of the chip select a clock behind on one of its edges.
fn transfer(sim: &mut Sim, copy: Sig, late: Late, data: &[u8], read: usize) -> Vec<u8> {
    let mut back = Vec::new();
    sim.put(SELECT, 0);
    if late == Late::Fall {
        sim.step(PERIOD);
    }
    sim.force(copy, 0);
    sim.efb.selected = true;
    sim.step(16);
    for &b in data.iter().chain(std::iter::repeat_n(&0xff, read)) {
        back.push(sim.efb.start_byte());
        sim.step(224);
        sim.efb.end_byte(b);
    }
    sim.step(64);
    sim.efb.selected = false;
    sim.put(SELECT, 1);
    if late == Late::Rise {
        sim.step(PERIOD);
    }
    sim.force(copy, 1);
    sim.step(64);
    back.split_off(data.len())
}

/// A read of the version and a write of bit 4 of register 0e, which is the pad PL3B, with the flip-flops
/// `late` a clock behind on an edge of the chip select: whether the read was answered and the write heard,
/// and whether both are after it, with nothing late.
fn tried(d: &Design, late: &[Sig], edge: Late, offset: u64) -> Result<[bool; 3], String> {
    let mut sim = pins::start(d, 0x80)?;
    sim.step(offset);
    let (copy, count) = sim.copy(SELECT, late);
    if count != late.len() {
        return Err("a flip-flop does not have the chip select on a pin of its own".to_string());
    }
    let version = |sim: &mut Sim, edge| transfer(sim, copy, edge, &[0xa0, 5, 0xa0], 8) == VERSION;
    let read = version(&mut sim, edge);
    transfer(&mut sim, copy, edge, &[0xa8, 0x0e, 0x10], 0);
    let write = sim.pad("PL3B") == 1;
    let after = version(&mut sim, Late::Never) && {
        transfer(&mut sim, copy, Late::Never, &[0xa8, 0x0e, 0x00], 0);
        sim.pad("PL3B") == 0
    };
    Ok([read, write, after])
}

/// The command `c8`: which register of the EFB it writes, and how long after its last byte.
pub fn divider(d: &Design) -> Result<(), String> {
    println!("The command c8, with the chip select held low after it:");
    for (register, value) in [(0x07, 0x04), (0x71, 0xa5)] {
        let mut sim = pins::start(d, 0x80)?;
        sim.set(SELECT, 0);
        sim.efb.selected = true;
        sim.step(16);
        for b in [0xc8, register, value] {
            sim.efb.start_byte();
            sim.step(224);
            sim.efb.end_byte(b);
        }
        let from = sim.step_no;
        while sim.efb.register(register) != value && sim.step_no < from + 4000 {
            sim.step(1);
        }
        if sim.efb.register(register) == value {
            println!(
                "  c8 {register:02x} {value:02x} writes {value:02x} to register {register:02x} of the EFB, {} ns after its last byte",
                (sim.step_no - from) * crate::sim::STEP_NS
            );
        } else {
            println!("  c8 {register:02x} {value:02x} writes nothing to the EFB");
        }
    }
    Ok(())
}

/// What the registers do when an edge of the chip select comes so near an edge of their clock that some of
/// the flip-flops it goes to take it a clock later than the others.
pub fn select(d: &Design) -> Result<(), String> {
    let sim = Sim::new(d)?;
    let cdc = Cdc::new(&sim);
    let pad = Leaf::Sig(sim.pads[SELECT]);
    let mut takers: Vec<(Sig, &str, bool)> = cdc.readers[&pad]
        .iter()
        .filter_map(|&(n, pin, logic)| cdc.sinks[n].q.map(|q| (q, pin, logic)))
        .collect();
    takers.sort_unstable();
    for t in takers.iter().filter(|t| t.2) {
        println!(
            "  {} ({}) has it through logic and is not tried: it is on time here.",
            sim.name(t.0).replace("_SLICE", ""),
            t.1
        );
    }
    let count = takers.len();
    takers.retain(|t| !t.2);
    let all: Vec<Sig> = takers.iter().map(|t| t.0).collect();
    println!(
        "{SELECT}, the chip select, goes to {count} flip-flops of {}.",
        PRIMARY[2]
    );
    if tried(d, &[], Late::Never, 0)? != [true; 3] {
        return Err(
            "the version is not read or register 0e not written with nothing late".to_string(),
        );
    }
    for (edge, name) in [(Late::Fall, "falling"), (Late::Rise, "rising")] {
        println!("The {name} edge a clock late at one flip-flop, or at all but that one:");
        let mut fine = 0;
        for &(q, pin, _) in &takers {
            let others: Vec<Sig> = all.iter().copied().filter(|&x| x != q).collect();
            let mut text = Vec::new();
            for (late, what) in [(vec![q], "late"), (others, "early")] {
                let mut bad = [0; 3];
                for offset in [0] {
                    let got = tried(d, &late, edge, offset)?;
                    for (n, ok) in got.into_iter().enumerate() {
                        bad[n] += u64::from(!ok);
                    }
                }
                if bad != [0; 3] {
                    text.push(format!(
                        "{what}: {}",
                        [
                            "the read is not answered",
                            "the write is not heard",
                            "the next transfer fails"
                        ]
                        .into_iter()
                        .zip(bad)
                        .filter(|&(_, bad)| bad != 0)
                        .map(|(text, _)| text)
                        .collect::<Vec<_>>()
                        .join(", ")
                    ));
                }
            }
            if text.is_empty() {
                fine += 1;
            } else {
                println!(
                    "  {} ({pin}): {}",
                    sim.name(q).replace("_SLICE", ""),
                    text.join("; ")
                );
            }
        }
        println!("  {fine} others: nothing");
    }
    Ok(())
}
