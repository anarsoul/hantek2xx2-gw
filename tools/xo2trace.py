#!/usr/bin/env python3
"""Follow the nets of a decoded MachXO2-1200 configuration from pad to pad.

Reads the `.config` text that `tools/xo2unpack.py` writes and the database of
prjtrellis (https://github.com/YosysHQ/prjtrellis-db), and joins the routing
of all tiles into nets: see "The pins of the FPGA" in docs/fpga.md.

    tools/xo2trace.py fpga.config --db prjtrellis-db

prints every pad the design uses, with what drives it or what it drives.
`tools/xo2sim.py` builds its netlist with this module.

A wire is (row, column, name), named where the database names it: the
prefixes `N1_`, `E3_` and the like of a name are steps from the tile. Three
things here are not in prjtrellis, whose routing graph leaves them out:

- A span wire (`H02`, `H06`, `V02`, `V06`) that would leave the chip turns
  back at the edge and goes on under the name of the opposite direction with
  the same number: `H06E0103` three columns past the right edge is `H06W0103`.
  The mirror is between the last column of routing and the first one outside
  (columns 0 and 21, rows 1 and 11). With it every span wire of the 2C72's
  configuration that is used has a driver and every one driven is used;
  without it 522 and 504 of 5393 are loose.
- The eight secondary nets: `G_HSBX0n01` of a tile is taken to be
  `G_VSRX0n00` of the centre. The database has only part of that path.
- The primary clocks: `HPSX`, `VPRX`, `VPTX` and `HPBX` number n are one net,
  fed by `G_VPRXCLKIn` of the centre.
"""

import argparse
import json
import os
import re
import sys
from collections import defaultdict

DEVICE = "LCMXO2-1200"
MAX_ROW, MAX_COL = 12, 21  # the pads are in rows 0 and 12; columns 0 and 21 have routing and pads
TOP, BOTTOM = 1, 11  # the first and last row with routing
CENTRE = (6, 12)

SPAN = re.compile(r"([HV])(0[26])([NSEW])(0\d)(0\d)$")
RELATIVE = re.compile(r"^(?:([NS])(\d+))?(?:([EW])(\d+))?_(.*)$")
PRIMARY = re.compile(r"^(?:G_|L_|R_|BRANCH_)?(?:HPSX|VPRX|VPTX|HPBX)(\d\d)00$")
SECONDARY = re.compile(r"^G_(?:HSBX(\d\d)01|VSRX(\d\d)00)$")
OPPOSITE = {"E": "W", "W": "E", "N": "S", "S": "N"}


def position(tile):
    """(row, column) of a tile by its name, columns from 0."""
    name = tile.split(":")[0]
    m = re.search(r"R(\d+)C(\d+)", name)
    if m:
        return int(m.group(1)), int(m.group(2)) - 1
    m = re.match(r"CENTER(\d+)$", name)
    if m:
        return int(m.group(1)), CENTRE[1]
    m = re.match(r"P([LRTB])(\d+)$", name)
    if m:
        n = int(m.group(2))
        return {"L": (n, 0), "R": (n, MAX_COL), "T": (0, n - 1), "B": (MAX_ROW, n - 1)}[m.group(1)]
    return None


def wire(at, name):
    """The wire that a tile at `at` calls `name`, or None for one of another device or one not followed."""
    m = re.match(r"^(\d+D?)_(.*)$", name)
    if m:
        if m.group(1) != "1200":
            return None
        name = m.group(2)
    row, col = at
    m = RELATIVE.match(name)
    if m and (m.group(1) or m.group(3)):
        if m.group(1):
            row += int(m.group(2)) * (1 if m.group(1) == "S" else -1)
        if m.group(3):
            col += int(m.group(4)) * (1 if m.group(3) == "E" else -1)
        name = m.group(5)
    m = PRIMARY.match(name)
    if m:
        return ("PCLK", int(m.group(1)))
    m = SECONDARY.match(name)
    if m:
        return ("SEC", int(m.group(1) or m.group(2)))
    if re.match(r"^G_(HSBX\d\d00|VSTX)", name):
        return None  # the part of the secondary nets that the database has, see above
    if name.startswith("G_"):
        return ("G", name[2:])
    m = SPAN.match(name)
    if m:
        hv, length, way, number, segment = m.groups()
        half = int(length) // 2
        if way == "E" and col > MAX_COL - half:
            col, way = 2 * MAX_COL + 1 - col, "W"
        elif way == "W" and col < half:
            col, way = -1 - col, "E"
        elif way == "S" and row > BOTTOM - half:
            row, way = 2 * BOTTOM + 1 - row, "N"
        elif way == "N" and row < TOP + half:
            row, way = 2 * TOP - 1 - row, "S"
        name = hv + length + way + number + segment
    return (row, col, name)


def label(w):
    """A wire as text: `R4C15_F2_SLICE`, columns from 1 as the tiles are named."""
    if w is None:
        return "-"
    if isinstance(w[0], str):
        return f"{w[0]}{w[1]}" if isinstance(w[1], int) else f"G_{w[1]}"
    return f"R{w[0]}C{w[1] + 1}_{w[2]}"


class Design:
    """The tiles of a `.config` and its nets: `driver[sink] = source`, `loads[source] = {sinks}`."""

    def __init__(self, config, db):
        self.db = os.path.join(db, "MachXO2")
        self.grid = json.load(open(os.path.join(self.db, DEVICE, "tilegrid.json")))
        self.iodb = json.load(open(os.path.join(self.db, DEVICE, "iodb.json")))
        self.types = {}
        self.tiles = {}  # name: {"arc": [(sink, source)], "enum": {}, "word": {}}
        self.bram = {}
        self.read(config)
        self.at = {}
        for t in self.grid:
            self.at.setdefault(position(t), []).append(t)
        self.driver, self.kind, self.loads = {}, {}, defaultdict(set)
        self.join()

    def read(self, path):
        tile = bram = None
        for line in open(path):
            t = line.split()
            if not t:
                tile = bram = None
            elif t[0] == ".device":
                if t[1] != DEVICE:
                    sys.exit(f"{path} is of a {t[1]}: only the {DEVICE} is known here")
            elif t[0] == ".tile":
                tile = self.tiles[t[1]] = {"arc": [], "enum": {}, "word": {}}
            elif t[0] == ".bram_init":
                bram = self.bram[int(t[1])] = []
            elif t[0].startswith("."):
                tile = bram = None
            elif bram is not None:
                bram.extend(int(x, 16) for x in t)
            elif tile is not None and t[0] == "arc:":
                tile["arc"].append((t[1], t[2]))
            elif tile is not None and t[0] in ("enum:", "word:"):
                tile[t[0][:-1]][t[1]] = t[2]

    def tiledb(self, kind):
        """Of a tile type: fixed connections, the sources that a mux has without a bit set, the defaults of its settings."""
        if kind in self.types:
            return self.types[kind]
        fixed, unset, defaults = [], [], {}
        path = os.path.join(self.db, "tiledata", kind, "bits.db")
        mux = None
        if os.path.exists(path):
            for line in open(path):
                t = line.split()
                if not t:
                    mux = None
                elif t[0] == ".fixed_conn":
                    fixed.append((t[1], t[2]))
                elif t[0] == ".mux":
                    mux = t[1]
                elif t[0] in (".config", ".config_enum"):
                    mux = None
                    if len(t) > 2:
                        defaults[t[1]] = t[2]
                elif t[0].startswith("."):
                    mux = None
                elif mux and len(t) == 2 and t[1] == "-":
                    unset.append((mux, t[0]))
                elif mux and kind.startswith("PIC_") and re.search(r"JQ\d$", mux) and "JDI" in t[0]:
                    # The pad's input reaches the routing as JQn. The database has a bit for it that
                    # this configuration does not set on any pad whose JQn is used.
                    unset.append((mux, t[0]))
        self.types[kind] = (fixed, unset, defaults)
        return self.types[kind]

    def setting(self, tile, name):
        """A setting of a tile, its default when the configuration does not have it."""
        value = self.tiles.get(tile, {"enum": {}, "word": {}})
        value = value["enum"].get(name, value["word"].get(name))
        return value if value is not None else self.tiledb(tile.split(":")[1])[2].get(name)

    def connect(self, sink, source, kind):
        if sink is None or source is None:
            return
        if sink in self.driver and kind != "arc":
            if self.driver[sink] != source:
                self.loads[source].add(sink)  # a second fixed source of a wire: kept as a load only
            return
        self.driver[sink], self.kind[sink] = source, kind

    def join(self):
        for t, d in self.tiles.items():
            at = position(t) or (-1, -1)
            for sink, source in d["arc"]:
                self.connect(wire(at, sink), wire(at, source), "arc")
        for t in self.grid:
            at = position(t) or (-1, -1)
            fixed, unset, _ = self.tiledb(t.split(":")[1])
            for sink, source in unset:
                if wire(at, sink) not in self.driver:
                    self.connect(wire(at, sink), wire(at, source), "unset")
            for sink, source in fixed:
                self.connect(wire(at, sink), wire(at, source), "fixed")
        for sink, source in self.driver.items():
            self.loads[source].add(sink)

    def path(self, w):
        """The wires from `w` back to the one nothing drives."""
        out = [w]
        while w in self.driver and len(out) < 400:
            w = self.driver[w]
            out.append(w)
        return out

    def source(self, w):
        return self.path(w)[-1]

    def routed(self, w):
        """Whether a set bit of the configuration is on the way to `w`."""
        return any(self.kind.get(x) == "arc" for x in self.path(w))

    def ends(self, w):
        """The wires that `w` drives and that drive nothing."""
        seen, out, todo = set(), set(), [w]
        while todo:
            x = todo.pop()
            if x in seen:
                continue
            seen.add(x)
            if self.loads.get(x):
                todo.extend(self.loads[x])
            else:
                out.add(x)
        return out

    def pads(self):
        """The pads with a type set: (name, tile, letter, {settings}, bank, function)."""
        meta = {(m["row"], m["col"], m["pio"]): m for m in self.iodb["pio_metadata"]}
        out = []
        for t, d in self.tiles.items():
            if not re.match(r"P[LRTB]\d+:", t):
                continue
            for p in "ABCD":
                if f"PIO{p}.BASE_TYPE" in d["enum"]:
                    row, col = self.pad_wire(t, "", edge=False)[:2]
                    m = meta.get((row, col, p), {})
                    cfg = {k.split(".", 1)[1]: v for k, v in d["enum"].items() if k.startswith(f"PIO{p}.")}
                    cfg["IOLOGIC"] = d["enum"].get(f"IOLOGIC{p}.MODE", "NONE")
                    out.append((t.split(":")[0] + p, t, p, cfg, m.get("bank"), m.get("function", "")))
        return out

    def pad_wire(self, tile, name, edge=True):
        """A wire of a pad: those of the left and right pads are named one column outside."""
        at = position(tile)
        assert at is not None, tile
        row, col = at
        if edge and tile.startswith("PL"):
            col -= 1
        if edge and tile.startswith("PR"):
            col += 1
        return (row, col, name)


def main():
    ap = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    ap.add_argument("config", help="the output of tools/xo2unpack.py")
    ap.add_argument("--db", required=True, help="the database of prjtrellis (prjtrellis-db, or database/ of prjtrellis)")
    args = ap.parse_args()
    d = Design(args.config, args.db)
    for name, tile, p, cfg, bank, function in d.pads():
        print(f"{name:6} bank {bank} {cfg['BASE_TYPE']:16} {function}")
        if "INPUT" in cfg["BASE_TYPE"] or "BIDIR" in cfg["BASE_TYPE"]:
            ends = sorted(label(w) for w in d.ends(d.pad_wire(tile, f"JPADDI{p}_PIO")) if "IOLOGIC" not in w[2])
            print("       to", " ".join(ends) or "nothing in the fabric")
        if "OUTPUT" in cfg["BASE_TYPE"] or "BIDIR" in cfg["BASE_TYPE"]:
            if cfg["IOLOGIC"] != "NONE":
                for pin in ("JOPOS", "JONEG", "JCLK", "JLSR"):
                    for w in d.driver:
                        if w[:2] == d.pad_wire(tile, "")[:2] and re.match(pin + p + r"_\w*IOLOGIC$", str(w[2])):
                            inverted = pin == "JLSR" and d.setting(tile, f"IOLOGIC{p}.LSRMUX") == "INV"
                            print(f"       {pin[1:]} of the ODDR from", label(d.source(w)), "inverted" if inverted else "")
            else:
                print("       from", label(d.source(d.pad_wire(tile, f"PADDO{p}_PIO"))))
            enable = d.pad_wire(tile, f"PADDT{p}_PIO")
            if d.routed(enable):
                # The pad drives while T is low, or high with TSMUX INV.
                level = "high" if d.setting(tile, f"IOLOGIC{p}.TSMUX") == "INV" else "low"
                print("       drives while", label(d.source(enable)), "is", level)


if __name__ == "__main__":
    main()
