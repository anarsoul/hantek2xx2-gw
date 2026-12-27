//! The hard blocks of the MachXO2 that the configuration uses: the EFB and the block RAM.

/// The Wishbone slave of the EFB and its SPI slave, a byte at a time
/// (FPGA-TN-02163, "Using User Flash Memory and Hardened Control Functions in
/// MachXO2 Devices"). Nothing else of the EFB.
pub struct Efb {
    reg: [u8; 256],
    /// The registers that were read or written over the Wishbone port.
    used: [bool; 256],
    txdr: u8,
    tx_full: bool,
    rxdr: u8,
    rrdy: bool,
    trdy: bool,
    roe: bool,
    /// The high bit of the next byte, on MISO since the end of the one before.
    high: u8,
    /// The chip select of the SPI slave is low.
    pub selected: bool,
    /// The acknowledge and the data of the Wishbone port.
    pub ack: bool,
    pub dat: u8,
    /// Faults to come: writes to SPICR1 that are acknowledged and change nothing, and cycles that are never
    /// acknowledged.
    pub lost: u32,
    pub mute: u32,
    /// The cycle on its way is one of the latter.
    muted: bool,
    /// The writes to SPICR1 so far, those that were lost too.
    pub turned_on: u32,
}

const SPICR1: u8 = 0x55;
/// Of SPICR1: the SPI is on.
const SPE: u8 = 0x80;
const SPITXDR: u8 = 0x59;
const SPISR: u8 = 0x5a;
const SPIRXDR: u8 = 0x5b;

impl Default for Efb {
    fn default() -> Self {
        let mut reg = [0; 256];
        // As the command 72 of Hantek's stream sets it.
        reg[usize::from(SPICR1)] = SPE;
        Efb {
            reg,
            used: [false; 256],
            txdr: 0xff,
            tx_full: false,
            rxdr: 0,
            rrdy: false,
            trdy: true,
            roe: false,
            high: 0x80,
            selected: false,
            ack: false,
            dat: 0,
            lost: 0,
            mute: 0,
            muted: false,
            turned_on: 0,
        }
    }
}

impl Efb {
    /// Turns the SPI off, as it is after a stream without the command 72: the design has to turn it on.
    pub fn off(&mut self) {
        self.reg[usize::from(SPICR1)] = 0;
    }

    fn on(&self) -> bool {
        self.reg[usize::from(SPICR1)] & SPE != 0
    }

    /// One rising edge of the Wishbone clock: the acknowledge and data for the next cycle.
    pub fn wishbone(&mut self, cyc: bool, stb: bool, we: bool, adr: u8, dat: u8) {
        if !(cyc && stb) || self.ack {
            self.ack = false;
            self.muted &= cyc && stb;
            return;
        }
        if self.mute > 0 && !self.muted {
            (self.mute, self.muted) = (self.mute - 1, true);
        }
        if self.muted {
            return;
        }
        self.ack = true;
        self.used[usize::from(adr)] = true;
        if we && adr == SPICR1 {
            self.turned_on += 1;
            if self.lost > 0 {
                self.lost -= 1;
                return;
            }
        }
        if we {
            self.reg[usize::from(adr)] = dat;
            if adr == SPITXDR {
                (self.txdr, self.tx_full, self.trdy) = (dat, true, false);
            }
        } else if adr == SPISR {
            self.dat = u8::from(self.selected) << 7
                | u8::from(self.trdy) << 4
                | u8::from(self.rrdy) << 3
                | u8::from(self.roe) << 1;
        } else if adr == SPIRXDR {
            (self.dat, self.rrdy, self.roe) = (self.rxdr, false, false);
        } else {
            self.dat = self.reg[usize::from(adr)];
        }
    }

    /// What was last written to a register over the Wishbone port.
    pub fn register(&self, adr: u8) -> u8 {
        self.reg[usize::from(adr)]
    }

    /// Whether a register was read or written over the Wishbone port.
    pub fn used(&self, adr: u8) -> bool {
        self.used[usize::from(adr)]
    }

    /// The byte the slave sends next: the one written to SPITXDR, taken as the byte starts, but for
    /// its high bit. So a byte written in the pause between two bytes goes out early, with a wrong
    /// high bit, as a 2C72 did with the first `gateware/first.v`. One written while TRDY is set,
    /// after the start of a byte, goes out with the next.
    /// Zeros while the SPI is off, as a 2C72 gave when its gateware did not run.
    pub fn start_byte(&mut self) -> u8 {
        if !self.on() {
            return 0;
        }
        let out = if self.tx_full {
            self.high | self.txdr & 0x7f
        } else {
            0xff
        };
        (self.tx_full, self.trdy) = (false, true);
        out
    }

    /// The chip select goes low.
    pub fn select(&mut self) {
        (self.selected, self.high) = (true, self.txdr & 0x80);
    }

    /// The byte that the slave got.
    pub fn end_byte(&mut self, value: u8) {
        if !self.on() {
            return;
        }
        self.high = self.txdr & 0x80;
        self.roe = self.rrdy;
        (self.rxdr, self.rrdy) = (value, true);
    }
}

/// A block RAM: port A and port B, each with its width; 8192 bits, or 512 words of 18.
pub struct Ebr {
    bits: Vec<u8>,
    wide: Vec<u32>,
}

impl Default for Ebr {
    fn default() -> Self {
        Ebr {
            bits: vec![0; 8192],
            wide: vec![0; 512],
        }
    }
}

/// The bits of the address that a word of `width` bits does not use, and the bits of data it has.
fn word(width: u8) -> (u32, u32) {
    match width {
        1 => (0, 1),
        2 => (1, 2),
        4 => (2, 4),
        9 => (3, 8),
        _ => panic!("a block RAM {width} bits wide"),
    }
}

impl Ebr {
    /// The start values, 9 bits a word, for a block RAM that is 18 bits wide: the low half of a word first.
    pub fn fill(&mut self, words: &[u32]) {
        for (wide, two) in self.wide.iter_mut().zip(words.chunks(2)) {
            *wide = two[0] | two.get(1).map_or(0, |high| high << 9);
        }
    }

    pub fn read(&self, width: u8, address: u32) -> u32 {
        if width == 18 {
            return self.wide[(address >> 4 & 511) as usize];
        }
        let (shift, count) = word(width);
        let base = (address >> shift) << shift;
        (0..count)
            .map(|i| u32::from(self.bits[((base + i) & 8191) as usize]) << i)
            .sum()
    }

    pub fn write(&mut self, width: u8, address: u32, value: u32) {
        if width == 18 {
            self.wide[(address >> 4 & 511) as usize] = value;
            return;
        }
        let (shift, count) = word(width);
        let base = (address >> shift) << shift;
        for i in 0..count {
            self.bits[((base + i) & 8191) as usize] = (value >> i & 1) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A byte written 8 bits wide, read 4 bits wide and a bit at a time.
    #[test]
    fn widths() {
        let mut ram = Ebr::default();
        ram.write(9, 5 << 3, 0xa5);
        assert_eq!(ram.read(9, 5 << 3 | 7), 0xa5);
        assert_eq!(ram.read(4, 10 << 2), 0x5);
        assert_eq!(ram.read(4, 11 << 2), 0xa);
        assert_eq!(ram.read(1, 5 << 3 | 2), 1);
        ram.write(18, 3 << 4, 0x2abcd);
        assert_eq!(ram.read(18, 3 << 4 | 15), 0x2abcd);
    }

    /// A byte to send is taken once, and a byte received is read once.
    #[test]
    fn spi() {
        let mut efb = Efb::default();
        assert_eq!(efb.start_byte(), 0xff);
        efb.high = 0;
        efb.wishbone(true, true, true, SPITXDR, 0x13);
        assert!(efb.ack);
        efb.wishbone(true, true, true, SPITXDR, 0x14);
        assert!(!efb.ack);
        efb.wishbone(true, true, false, SPISR, 0);
        assert_eq!(efb.dat, 0);
        assert_eq!(efb.start_byte(), 0x13);
        assert_eq!(efb.start_byte(), 0xff);
        efb.select();
        efb.end_byte(0xa8);
        efb.wishbone(false, false, false, 0, 0);
        efb.wishbone(true, true, false, SPISR, 0);
        assert_eq!(efb.dat, 0x98);
        efb.wishbone(false, false, false, 0, 0);
        efb.wishbone(true, true, false, SPIRXDR, 0);
        assert_eq!(efb.dat, 0xa8);
        efb.wishbone(false, false, false, 0, 0);
        efb.wishbone(true, true, false, SPISR, 0);
        assert_eq!(efb.dat, 0x90);
    }

    /// What a 2C72 answered to a gateware that writes in the pause after a byte.
    #[test]
    fn early() {
        let mut efb = Efb::default();
        let write = |efb: &mut Efb, value| {
            efb.wishbone(true, true, true, SPITXDR, value);
            efb.wishbone(false, false, false, 0, 0);
        };
        write(&mut efb, 0xf1);
        efb.end_byte(0);
        write(&mut efb, 0x00);
        assert_eq!(efb.start_byte(), 0x80);
        efb.end_byte(0);
        write(&mut efb, 0xf1);
        assert_eq!(efb.start_byte(), 0x71);
        // After the start of a byte it is for the next one.
        write(&mut efb, 0xa5);
        efb.end_byte(0);
        assert_eq!(efb.start_byte(), 0xa5);
    }
}
