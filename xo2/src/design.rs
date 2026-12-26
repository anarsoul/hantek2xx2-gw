//! The tiles of a decoded MachXO2-1200 configuration and their nets.
//!
//! Reads the `.config` text that `tools/xo2unpack.py` writes and the database
//! of prjtrellis (<https://github.com/YosysHQ/prjtrellis-db>), and joins the
//! routing of all tiles into nets: see "The pins of the FPGA" in
//! docs/fpga.md.
//!
//! A wire is (row, column, name), named where the database names it: the
//! prefixes `N1_`, `E3_` and the like of a name are steps from the tile.
//! Four things here are not in prjtrellis, whose routing graph leaves them
//! out:
//!
//! - A span wire (`H02`, `H06`, `V02`, `V06`) that would leave the chip
//!   turns back at the edge and goes on under the name of the opposite
//!   direction with the same number: `H06E0103` three columns past the right
//!   edge is `H06W0103`. The mirror is between the last column of routing
//!   and the first one outside (columns 0 and 21, rows 1 and 11). With it
//!   every span wire of the 2C72's configuration that is used has a driver
//!   and every one driven is used; without it 522 and 504 of 5393 are loose.
//! - The eight secondary nets: `G_HSBX0n01` of a tile is taken to be
//!   `G_VSRX0n00` of the centre. The database has only part of that path.
//! - `INDDx` of a pad, its input by way of its register block: taken to be the
//!   pad itself, see [`by_way_of_register`].
//! - The primary clocks: `HPSX`, `VPRX`, `VPTX` and `HPBX` number n are one
//!   net, fed by `G_VPRXCLKIn` of the centre.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEVICE: &str = "LCMXO2-1200";
/// The pads are in rows 0 and 12; columns 0 and 21 have routing and pads.
const MAX_ROW: i32 = 12;
const MAX_COL: i32 = 21;
/// The first and last row with routing.
const TOP: i32 = 1;
const BOTTOM: i32 = 11;
const CENTRE_COL: i32 = 12;
/// The longest way back from a wire to its source that is followed.
const LONGEST: usize = 400;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Wire {
    /// A wire of the tile at (row, column), columns from 0.
    At(i32, i32, String),
    /// A primary clock.
    Primary(u32),
    /// A secondary net.
    Secondary(u32),
    /// Another wire of the whole chip, its name without `G_`.
    Global(String),
    /// Not a wire of the chip: the constant 1 of the simulation.
    One,
}

impl Wire {
    pub fn at(at: (i32, i32), name: impl Into<String>) -> Wire {
        Wire::At(at.0, at.1, name.into())
    }

    /// The name of a wire of a tile.
    pub fn name(&self) -> Option<&str> {
        match self {
            Wire::At(_, _, name) => Some(name),
            _ => None,
        }
    }
}

/// A wire as text: `R4C15_F2_SLICE`, columns from 1 as the tiles are named.
impl fmt::Display for Wire {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Wire::At(row, col, name) => write!(f, "R{row}C{}_{name}", col + 1),
            Wire::Primary(n) => write!(f, "PCLK{n}"),
            Wire::Secondary(n) => write!(f, "SEC{n}"),
            Wire::Global(name) => write!(f, "G_{name}"),
            Wire::One => write!(f, "1"),
        }
    }
}

/// The number that `text` starts with and what follows it.
fn number(text: &str) -> Option<(i32, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    Some((text[..end].parse().ok()?, &text[end..]))
}

/// (row, column) of a tile by its name, columns from 0.
pub fn position(tile: &str) -> Option<(i32, i32)> {
    let name = tile.split(':').next().unwrap_or(tile);
    for (i, _) in name.match_indices('R') {
        if let Some((row, rest)) = number(&name[i + 1..])
            && let Some(rest) = rest.strip_prefix('C')
            && let Some((col, _)) = number(rest)
        {
            return Some((row, col - 1));
        }
    }
    if let Some(rest) = name.strip_prefix("CENTER") {
        return match number(rest) {
            Some((n, "")) => Some((n, CENTRE_COL)),
            _ => None,
        };
    }
    let side = name.strip_prefix('P')?.chars().next()?;
    let (n, rest) = number(&name[2..])?;
    if !rest.is_empty() {
        return None;
    }
    match side {
        'L' => Some((n, 0)),
        'R' => Some((n, MAX_COL)),
        'T' => Some((0, n - 1)),
        'B' => Some((MAX_ROW, n - 1)),
        _ => None,
    }
}

/// `name` without the steps that it starts with, `N1E3_` and the like, and the steps south and east.
fn relative(name: &str) -> Option<(i32, i32, &str)> {
    let (mut south, mut east, mut rest) = (0, 0, name);
    let mut any = false;
    for (ways, to) in [(['N', 'S'], &mut south), (['W', 'E'], &mut east)] {
        if let Some(way) = rest.chars().next().filter(|c| ways.contains(c))
            && let Some((n, after)) = number(&rest[1..])
        {
            *to = if way == ways[1] { n } else { -n };
            rest = after;
            any = true;
        }
    }
    let rest = rest.strip_prefix('_')?;
    any.then_some((south, east, rest))
}

/// The two digits that `text` starts with and what follows them.
fn two_digits(text: &str) -> Option<(u32, &str)> {
    let digits = text.get(..2)?;
    if !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, &text[2..]))
}

/// The number of a primary clock by a name of it: `HPSX`, `VPRX`, `VPTX` or `HPBX`, the number and `00`.
fn primary(name: &str) -> Option<u32> {
    let name = ["G_", "L_", "R_", "BRANCH_"]
        .iter()
        .find_map(|p| name.strip_prefix(p))
        .unwrap_or(name);
    let rest = ["HPSX", "VPRX", "VPTX", "HPBX"]
        .iter()
        .find_map(|p| name.strip_prefix(p))?;
    match two_digits(rest)? {
        (n, "00") => Some(n),
        _ => None,
    }
}

/// The number of a secondary net by a name of it: `G_HSBX0n01` or `G_VSRX0n00`.
fn secondary(name: &str) -> Option<u32> {
    let name = name.strip_prefix("G_")?;
    for (prefix, end) in [("HSBX", "01"), ("VSRX", "00")] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return match two_digits(rest)? {
                (n, rest) if rest == end => Some(n),
                _ => None,
            };
        }
    }
    None
}

/// The wire that a tile at `at` calls `name`, or None for one of another device or one not followed.
pub fn wire(at: (i32, i32), name: &str) -> Option<Wire> {
    let mut name = name;
    // A name of one device only: `1200_...`, `7000D_...`.
    if let Some((device, rest)) = name.split_once('_') {
        let digits = device.strip_suffix('D').unwrap_or(device);
        if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
            if device != "1200" {
                return None;
            }
            name = rest;
        }
    }
    let (mut row, mut col) = at;
    if let Some((south, east, rest)) = relative(name) {
        row += south;
        col += east;
        name = rest;
    }
    if let Some(n) = primary(name) {
        return Some(Wire::Primary(n));
    }
    if let Some(n) = secondary(name) {
        return Some(Wire::Secondary(n));
    }
    if let Some(rest) = name.strip_prefix("G_") {
        // The part of the secondary nets that the database has, see above.
        let part = rest
            .strip_prefix("HSBX")
            .and_then(two_digits)
            .is_some_and(|(_, rest)| rest.starts_with("00"));
        if part || rest.starts_with("VSTX") {
            return None;
        }
        return Some(Wire::Global(rest.to_string()));
    }
    let b = name.as_bytes();
    let span = b.len() == 8
        && (b[0] == b'H' || b[0] == b'V')
        && b[1] == b'0'
        && (b[2] == b'2' || b[2] == b'6')
        && b"NSEW".contains(&b[3])
        && b[4] == b'0'
        && b[5].is_ascii_digit()
        && b[6] == b'0'
        && b[7].is_ascii_digit();
    if !span {
        return Some(Wire::At(row, col, name.to_string()));
    }
    let half = i32::from(b[2] - b'0') / 2;
    let mut way = b[3];
    if way == b'E' && col > MAX_COL - half {
        (col, way) = (2 * MAX_COL + 1 - col, b'W');
    } else if way == b'W' && col < half {
        (col, way) = (-1 - col, b'E');
    } else if way == b'S' && row > BOTTOM - half {
        (row, way) = (2 * BOTTOM + 1 - row, b'N');
    } else if way == b'N' && row < TOP + half {
        (row, way) = (2 * TOP - 1 - row, b'S');
    }
    let mut turned = name.to_string();
    turned.replace_range(3..4, &char::from(way).to_string());
    Some(Wire::At(row, col, turned))
}

/// How a wire got its driver.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A set bit of the configuration.
    Arc,
    /// The source that a mux has without a bit set.
    Unset,
    /// A connection that the tile always has.
    Fixed,
}

/// A tile of the configuration.
#[derive(Default)]
pub struct Tile {
    pub arcs: Vec<(String, String)>,
    pub enums: HashMap<String, String>,
    pub words: HashMap<String, String>,
}

/// Of a tile type: fixed connections, the sources that a mux has without a bit set, the defaults of its settings.
#[derive(Default)]
struct TileType {
    fixed: Vec<(String, String)>,
    unset: Vec<(String, String)>,
    defaults: HashMap<String, String>,
}

/// A pad with a type set.
pub struct Pad {
    /// `PL2C`: the tile and the letter.
    pub name: String,
    pub tile: String,
    pub letter: char,
    /// `PIOx.BASE_TYPE`.
    pub base_type: String,
    /// `IOLOGICx.MODE`, `NONE` where the pad has no register.
    pub iologic: String,
    pub bank: Option<i64>,
    pub function: String,
}

impl Pad {
    pub fn input(&self) -> bool {
        self.base_type.contains("INPUT") || self.base_type.contains("BIDIR")
    }

    pub fn output(&self) -> bool {
        self.base_type.contains("OUTPUT") || self.base_type.contains("BIDIR")
    }
}

/// The kind of a tile, the part of its name after the colon.
pub fn kind(tile: &str) -> &str {
    tile.split(':').nth(1).unwrap_or("")
}

pub struct Design {
    /// The tiles of the device, in the order of the database.
    pub grid: Vec<String>,
    /// The tiles of the configuration, in the order of the file.
    pub order: Vec<String>,
    pub tiles: HashMap<String, Tile>,
    /// The start values of the block RAMs, 9 bits a word, by the number that `EBR.WID` gives each.
    pub start: HashMap<u32, Vec<u32>>,
    /// The tiles at a position.
    pub at: HashMap<(i32, i32), Vec<String>>,
    types: HashMap<String, TileType>,
    /// (row, column, letter) of a pad: its bank and its function.
    pio: HashMap<(i64, i64, String), (Option<i64>, String)>,
    /// The source and the kind of the driver of a wire.
    driver: HashMap<Wire, (Wire, Kind)>,
    /// The wires with a driver, in the order they got one.
    pub driven: Vec<Wire>,
    loads: HashMap<Wire, HashSet<Wire>>,
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn json(path: &Path) -> Result<serde_json::Value, String> {
    serde_json::from_str(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

impl Design {
    /// The configuration in the file `config`, with the database of prjtrellis in the folder `db`.
    pub fn new(config: &Path, db: &Path) -> Result<Design, String> {
        let db = db.join("MachXO2");
        let grid = json(&db.join(DEVICE).join("tilegrid.json"))?;
        let grid: Vec<String> = grid
            .as_object()
            .ok_or("tilegrid.json is not a table")?
            .keys()
            .cloned()
            .collect();
        let iodb = json(&db.join(DEVICE).join("iodb.json"))?;
        let mut pio = HashMap::new();
        for m in iodb["pio_metadata"]
            .as_array()
            .ok_or("iodb.json has no pio_metadata")?
        {
            if let (Some(row), Some(col), Some(letter)) =
                (m["row"].as_i64(), m["col"].as_i64(), m["pio"].as_str())
            {
                let function = m["function"].as_str().unwrap_or("").to_string();
                pio.insert(
                    (row, col, letter.to_string()),
                    (m["bank"].as_i64(), function),
                );
            }
        }
        let mut design = Design {
            grid,
            order: Vec::new(),
            tiles: HashMap::new(),
            start: HashMap::new(),
            at: HashMap::new(),
            types: HashMap::new(),
            pio,
            driver: HashMap::new(),
            driven: Vec::new(),
            loads: HashMap::new(),
        };
        design.read(config)?;
        for tile in design.grid.iter().chain(&design.order) {
            if !design.types.contains_key(kind(tile)) {
                design
                    .types
                    .insert(kind(tile).to_string(), tile_type(&db, kind(tile))?);
            }
        }
        for tile in &design.grid {
            if let Some(at) = position(tile) {
                design.at.entry(at).or_default().push(tile.clone());
            }
        }
        design.join();
        Ok(design)
    }

    fn read(&mut self, path: &Path) -> Result<(), String> {
        let mut tile: Option<String> = None;
        let mut ram: Option<u32> = None;
        for line in read(path)?.lines() {
            let t: Vec<&str> = line.split_whitespace().collect();
            let Some(&first) = t.first() else {
                (tile, ram) = (None, None);
                continue;
            };
            if first == ".device" {
                if t.get(1) != Some(&DEVICE) {
                    return Err(format!(
                        "{} is of a {}: only the {DEVICE} is known here",
                        path.display(),
                        t.get(1).unwrap_or(&"device without a name")
                    ));
                }
            } else if first == ".tile" && t.len() > 1 {
                self.order.push(t[1].to_string());
                self.tiles.insert(t[1].to_string(), Tile::default());
                tile = Some(t[1].to_string());
            } else if first.starts_with('.') {
                tile = None;
                ram = (first == ".bram_init")
                    .then(|| t.get(1)?.parse().ok())
                    .flatten();
            } else if let Some(ram) = ram {
                let words = t.iter().filter_map(|w| u32::from_str_radix(w, 16).ok());
                self.start.entry(ram).or_default().extend(words);
            } else if let Some(tile) = tile.as_ref().and_then(|name| self.tiles.get_mut(name))
                && t.len() > 2
            {
                match first {
                    "arc:" => tile.arcs.push((t[1].to_string(), t[2].to_string())),
                    "enum:" => drop(tile.enums.insert(t[1].to_string(), t[2].to_string())),
                    "word:" => drop(tile.words.insert(t[1].to_string(), t[2].to_string())),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// A setting of a tile, its default when the configuration does not have it.
    pub fn setting(&self, tile: &str, name: &str) -> Option<&str> {
        let set = self
            .tiles
            .get(tile)
            .and_then(|t| t.enums.get(name).or_else(|| t.words.get(name)));
        set.or_else(|| self.types.get(kind(tile))?.defaults.get(name))
            .map(String::as_str)
    }

    /// Whether a setting of a tile is `value`.
    pub fn is(&self, tile: &str, name: &str, value: &str) -> bool {
        self.setting(tile, name) == Some(value)
    }

    fn connect(&mut self, sink: Option<Wire>, source: Option<Wire>, kind: Kind) {
        let (Some(sink), Some(source)) = (sink, source) else {
            return;
        };
        match self.driver.get_mut(&sink) {
            Some((old, _)) if kind != Kind::Arc => {
                if *old != source {
                    // A second fixed source of a wire: kept as a load only.
                    self.loads.entry(source).or_default().insert(sink);
                }
            }
            Some(old) => *old = (source, kind),
            None => {
                self.driven.push(sink.clone());
                self.driver.insert(sink, (source, kind));
            }
        }
    }

    fn join(&mut self) {
        let mut found = Vec::new();
        for name in &self.order {
            let at = position(name).unwrap_or((-1, -1));
            for (sink, source) in &self.tiles[name].arcs {
                found.push((wire(at, sink), wire(at, source), Kind::Arc));
            }
        }
        for (sink, source, kind) in found.drain(..) {
            self.connect(sink, source, kind);
        }
        for name in self.grid.clone() {
            let at = position(&name).unwrap_or((-1, -1));
            let Some(tile) = self.types.get(kind(&name)) else {
                continue;
            };
            let pairs = |list: &[(String, String)]| -> Vec<_> {
                list.iter()
                    .map(|(sink, source)| (wire(at, sink), wire(at, source)))
                    .collect()
            };
            let (unset, fixed) = (pairs(&tile.unset), pairs(&tile.fixed));
            for (sink, source) in unset {
                if sink
                    .as_ref()
                    .is_none_or(|sink| !self.driver.contains_key(sink))
                {
                    self.connect(sink, source, Kind::Unset);
                }
            }
            for (sink, source) in fixed {
                self.connect(sink, source, Kind::Fixed);
            }
        }
        for (sink, (source, _)) in &self.driver {
            self.loads
                .entry(source.clone())
                .or_default()
                .insert(sink.clone());
        }
    }

    /// The wires from `w` back to the one nothing drives.
    pub fn path<'a>(&'a self, w: &'a Wire) -> Vec<&'a Wire> {
        let mut out = Vec::new();
        let mut last = w;
        while let Some((source, _)) = self.driver.get(last)
            && out.len() + 1 < LONGEST
        {
            out.push(source);
            last = source;
        }
        out
    }

    /// The wire that drives `w` and that nothing drives: `w` itself where it has no driver.
    pub fn source(&self, w: &Wire) -> Wire {
        self.path(w).last().copied().unwrap_or(w).clone()
    }

    /// Whether a set bit of the configuration is on the way to `w`.
    pub fn routed(&self, w: &Wire) -> bool {
        let arc = |w: &Wire| {
            self.driver
                .get(w)
                .is_some_and(|(_, kind)| *kind == Kind::Arc)
        };
        arc(w) || self.path(w).into_iter().any(arc)
    }

    /// The wires that `w` drives and that drive nothing.
    pub fn ends<'a>(&'a self, w: &'a Wire) -> Vec<&'a Wire> {
        let (mut seen, mut out, mut todo) = (HashSet::new(), Vec::new(), vec![w]);
        while let Some(x) = todo.pop() {
            if !seen.insert(x) {
                continue;
            }
            match self.loads.get(x) {
                Some(loads) if !loads.is_empty() => todo.extend(loads),
                _ => out.push(x),
            }
        }
        out
    }

    /// The pads with a type set.
    pub fn pads(&self) -> Vec<Pad> {
        let mut out = Vec::new();
        for name in &self.order {
            let pad = name.split(':').next().unwrap_or(name);
            let b = pad.as_bytes();
            let is_pad = name.contains(':')
                && b.len() > 2
                && b[0] == b'P'
                && b"LRTB".contains(&b[1])
                && b[2..].iter().all(u8::is_ascii_digit);
            let Some(at) = position(name).filter(|_| is_pad) else {
                continue;
            };
            let enums = &self.tiles[name].enums;
            for letter in ['A', 'B', 'C', 'D'] {
                let Some(base_type) = enums.get(&format!("PIO{letter}.BASE_TYPE")) else {
                    continue;
                };
                let (bank, function) = self
                    .pio
                    .get(&(at.0.into(), at.1.into(), letter.to_string()))
                    .cloned()
                    .unwrap_or((None, String::new()));
                out.push(Pad {
                    name: format!("{pad}{letter}"),
                    tile: name.clone(),
                    letter,
                    base_type: base_type.clone(),
                    iologic: enums
                        .get(&format!("IOLOGIC{letter}.MODE"))
                        .cloned()
                        .unwrap_or("NONE".to_string()),
                    bank,
                    function,
                });
            }
        }
        out
    }

    /// The position of the wires of a pad: those of the left and right pads are named one column outside.
    pub fn pad_at(&self, tile: &str) -> (i32, i32) {
        let (row, col) = position(tile).unwrap_or((-1, -1));
        if tile.starts_with("PL") {
            (row, col - 1)
        } else if tile.starts_with("PR") {
            (row, col + 1)
        } else {
            (row, col)
        }
    }

    /// The wire of the pin `pin` of the register block of a pad, as `OPOS`, if something is routed to it.
    /// The kind of the block, `RIOLOGIC` or another, is in its name: `JOPOSA_RIOLOGIC`.
    pub fn register_pin(&self, pad: &Pad, pin: &str) -> Option<&Wire> {
        let at = self.pad_at(&pad.tile);
        let start = format!("J{pin}{}_", pad.letter);
        self.driven.iter().find(|w| {
            matches!(w, Wire::At(row, col, name)
                if (*row, *col) == at && name.starts_with(&start) && name.ends_with("IOLOGIC"))
        })
    }

    /// A wire of a pad.
    pub fn pad_wire(&self, tile: &str, name: &str) -> Wire {
        Wire::at(self.pad_at(tile), name)
    }
}

/// The wire `INDDx` beside the input `PADDIx` of the register block of a pad: `W1_INDDA_IOLOGIC`
/// for `W1_PADDIA_IOLOGIC`.
///
/// The database has one bit for `JQn` from `JDIx` and for `JDIx` from `INDDx`. nextpnr sets it for
/// every input that goes to the logic, Hantek's configuration for none, so the inputs of a design
/// of nextpnr come by way of `INDDx`. The delay that the block can put there is not modelled.
fn by_way_of_register(name: &str) -> Option<String> {
    (name.contains("PADDI") && name.ends_with("IOLOGIC")).then(|| name.replace("PADDI", "INDD"))
}

/// The file `bits.db` of a tile type, or nothing for a type without one.
fn tile_type(db: &Path, kind: &str) -> Result<TileType, String> {
    let mut out = TileType::default();
    let path: PathBuf = db.join("tiledata").join(kind).join("bits.db");
    if !path.exists() {
        return Ok(out);
    }
    let mut mux: Option<String> = None;
    for line in read(&path)?.lines() {
        let t: Vec<&str> = line.split_whitespace().collect();
        let Some(&first) = t.first() else {
            mux = None;
            continue;
        };
        if first == ".fixed_conn" && t.len() > 2 {
            out.fixed.push((t[1].to_string(), t[2].to_string()));
            if let Some(indd) = by_way_of_register(t[1]) {
                out.fixed.push((indd, t[2].to_string()));
            }
        } else if first == ".mux" && t.len() > 1 {
            mux = Some(t[1].to_string());
        } else if first == ".config" || first == ".config_enum" {
            mux = None;
            if t.len() > 2 {
                out.defaults.insert(t[1].to_string(), t[2].to_string());
            }
        } else if first.starts_with('.') {
            mux = None;
        } else if let Some(mux) = &mux {
            // The pad's input reaches the routing as JQn. The database has a bit for it that
            // this configuration does not set on any pad whose JQn is used.
            let input = || {
                let b = mux.as_bytes();
                let n = b.len();
                kind.starts_with("PIC_")
                    && n > 2
                    && &b[n - 3..n - 1] == b"JQ"
                    && b[n - 1].is_ascii_digit()
                    && first.contains("JDI")
            };
            if (t.len() == 2 && t[1] == "-") || input() {
                out.unset.push((mux.clone(), first.to_string()));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions() {
        assert_eq!(position("R4C15:PLC"), Some((4, 14)));
        assert_eq!(position("CIB_R1C4:CIB_CFG0"), Some((1, 3)));
        assert_eq!(position("CENTER6:CENTER_EBR"), Some((6, 12)));
        assert_eq!(position("PL4:PIC_L0"), Some((4, 0)));
        assert_eq!(position("PR10:PIC_R0"), Some((10, 21)));
        assert_eq!(position("PT9:PIC_T0"), Some((0, 8)));
        assert_eq!(position("PB20:PIC_B0"), Some((12, 19)));
        assert_eq!(position("PLL:GPLL"), None);
    }

    #[test]
    fn names() {
        let at = |row, col, name: &str| Some(Wire::At(row, col, name.to_string()));
        assert_eq!(wire((4, 5), "F2_SLICE"), at(4, 5, "F2_SLICE"));
        assert_eq!(wire((4, 5), "N1_V02N0501"), at(3, 5, "V02N0501"));
        assert_eq!(wire((4, 5), "S3E1_F2"), at(7, 6, "F2"));
        assert_eq!(wire((4, 5), "W2_JQ3"), at(4, 3, "JQ3"));
        assert_eq!(wire((4, 5), "1200_E1_JQ3"), at(4, 6, "JQ3"));
        assert_eq!(wire((4, 5), "7000_E1_JQ3"), None);
        assert_eq!(wire((4, 5), "4000D_JQ3"), None);
        assert_eq!(wire((4, 5), "BRANCH_HPBX0300"), Some(Wire::Primary(3)));
        assert_eq!(wire((4, 5), "G_VPTX0100"), Some(Wire::Primary(1)));
        assert_eq!(wire((4, 5), "G_HSBX0501"), Some(Wire::Secondary(5)));
        assert_eq!(wire((4, 5), "G_VSRX0700"), Some(Wire::Secondary(7)));
        assert_eq!(wire((4, 5), "G_HSBX0500"), None);
        assert_eq!(wire((4, 5), "G_VSTX0300_B2T"), None);
        assert_eq!(
            wire((4, 5), "G_VPRXCLKI0"),
            Some(Wire::Global("VPRXCLKI0".to_string()))
        );
    }

    #[test]
    fn inputs() {
        assert_eq!(
            by_way_of_register("W1_PADDIA_IOLOGIC").as_deref(),
            Some("W1_INDDA_IOLOGIC")
        );
        assert_eq!(
            by_way_of_register("PADDIC_BSIOLOGIC").as_deref(),
            Some("INDDC_BSIOLOGIC")
        );
        assert_eq!(by_way_of_register("JPADDIC_PIO"), None);
        assert_eq!(by_way_of_register("PADDOA_PIO"), None);
    }

    /// A span wire turns back at the edge under the name of the opposite direction.
    #[test]
    fn spans() {
        let at = |row, col, name: &str| Some(Wire::At(row, col, name.to_string()));
        assert_eq!(wire((4, 18), "E3_H06E0103"), at(4, 22, "H06W0103"));
        assert_eq!(wire((4, 21), "E3_H06E0103"), at(4, 19, "H06W0103"));
        assert_eq!(wire((4, 1), "W3_H06W0103"), at(4, 1, "H06E0103"));
        assert_eq!(wire((10, 5), "S1_V02S0501"), at(12, 5, "V02N0501"));
        assert_eq!(wire((1, 5), "N1_V02N0501"), at(1, 5, "V02S0501"));
        assert_eq!(wire((5, 5), "E1_H02E0501"), at(5, 6, "H02E0501"));
    }

    #[test]
    fn labels() {
        assert_eq!(
            Wire::At(4, 14, "F2_SLICE".to_string()).to_string(),
            "R4C15_F2_SLICE"
        );
        assert_eq!(Wire::Primary(2).to_string(), "PCLK2");
        assert_eq!(
            Wire::Global("VPRXCLKI0".to_string()).to_string(),
            "G_VPRXCLKI0"
        );
    }
}
