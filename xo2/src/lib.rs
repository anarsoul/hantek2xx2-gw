//! Follows and runs a decoded configuration of the MachXO2-1200 of the scope:
//! see "The pins of the FPGA" in docs/fpga.md.
//!
//! [`design`] reads the `.config` text of `tools/xo2unpack.py` with the
//! database of prjtrellis and joins the routing into nets, [`sim`] makes a
//! netlist of them and runs it, [`pins`] is what is done with both to find
//! out what the pins of the FPGA do.

pub mod blocks;
pub mod capture;
pub mod cdc;
pub mod design;
pub mod first;
pub mod pins;
pub mod run;
pub mod second;
pub mod sim;
pub mod third;
pub mod trial;
