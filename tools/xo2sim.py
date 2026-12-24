#!/usr/bin/env python3
"""Run a decoded MachXO2-1200 configuration: its LUTs, flip-flops, RAM and the SPI of the EFB.

For finding out what the pins of the FPGA do, see "The pins of the FPGA" in
docs/fpga.md. It builds a netlist from the `.config` text of
`tools/xo2unpack.py` with `tools/xo2trace.py`, clocks it as the PLL of the
2C72's configuration does, and talks to it as the processor does, over the
SPI slave of the EFB.

    tools/xo2sim.py fpga.config --db prjtrellis-db

reads the version and the status, writes the registers that reach a pad and
prints what the pads do, then takes four captures with a known code on the
pads of the ADC and prints which pad each bit of a sample is. Some minutes:
a step of it is a millisecond of the computer.

What is modelled, and from where:

- A slice as prjtrellis's TRELLIS_SLICE: two LUT4 (`INIT[{D,C,B,A}]`), the
  mux of both by M0 and of FXA and FXB by M1, the carry chain, two flip-flops
  with clock enable and reset, and the 16x4 RAM of a tile.
- The carry chain as yosys's CCU2D of the MachXO2: the carry out of a half is
  the carry in where its LUT4 gives 1, and else the LUT2 of A and B with the
  contents `~INIT[15:12]`.
- An input with nothing routed to it reads 0, a clock enable 1. With that the
  cell that starts every counter here (INIT `f000`, no input) gives the
  carry 0 and the next (`5555`, the lowest bit on A) toggles and carries.
- The RAM of a tile, not as prjtrellis has it for the ECP5: data bits 0 to 3
  are the inputs A, B, C, D of the second LUT of slice C, the address those of
  its first LUT, and it is written on every clock. The configuration chains
  such RAMs output 0..3 to input A..D, which fits nothing else.
- The block RAM as two ports with their own width, the output registered.
  A port is on while its chip selects are as the word CSDECODE has them;
  write enable (of port A) and clock enable not routed are on, reset is not
  modelled.
- The EFB: its Wishbone port and its SPI slave by bytes (FPGA-TN-02163,
  "Using User Flash Memory and Hardened Control Functions in MachXO2
  Devices"), nothing else of it.
- The PLL: its four outputs as clocks of 250, 125, 62.5 and 250 MHz with
  edges together, and locked.
- A pad as its data and its output enable, which TSMUX may invert. The
  registers in the pads are not modelled: the three pads that have one
  (PR5A, PT9B, PR9C, the clocks of the ADC and of the DAC, each an ODDR of
  two constants) are not among the outputs.

One step is 2 ns, half a period of the 250 MHz clock.
"""

import argparse
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import xo2trace  # noqa: E402

STEP_NS = 2
# The primary clocks by the centre mux of this configuration: PCLK0 is CLKOS (125 MHz),
# PCLK1 CLKOP (250), PCLK2 CLKOS2 (62.5), PCLK3 CLKOS3 (250): steps for half a period.
HALF = {0: 2, 1: 1, 2: 4, 3: 1}
PLL_OUT = {"JCLKOP_PLL": 1, "JCLKOS_PLL": 0, "JCLKOS2_PLL": 2, "JCLKOS3_PLL": 3}
SLICES = "ABCD"


class Efb:
    """The Wishbone slave of the EFB and its SPI slave, a byte at a time."""

    SPITXDR, SPISR, SPIRXDR = 0x59, 0x5A, 0x5B

    def __init__(self):
        self.reg = {}
        self.txdr, self.tx_full = 0xFF, False
        self.rxdr, self.rrdy, self.trdy, self.roe = 0, False, True, False
        self.selected = False
        self.ack, self.dat = 0, 0
        self.log = []  # (step, "r" or "w", address, data)
        self.trace = False

    def wishbone(self, step, cyc, stb, we, adr, dat):
        """One rising edge of the Wishbone clock: the acknowledge and data for the next cycle."""
        if not (cyc and stb) or self.ack:
            self.ack = 0
            return
        self.ack = 1
        if we:
            self.reg[adr] = dat
            if adr == self.SPITXDR:
                self.txdr, self.tx_full, self.trdy = dat, True, False
        else:
            if adr == self.SPISR:
                self.dat = (self.selected << 7) | (self.trdy << 4) | (self.rrdy << 3) | (self.roe << 1)
            elif adr == self.SPIRXDR:
                self.dat, self.rrdy, self.roe = self.rxdr, False, False
            else:
                self.dat = self.reg.get(adr, 0)
        if self.trace:
            self.log.append((step, "w" if we else "r", adr, dat if we else self.dat))

    def start_byte(self):
        """The byte the slave sends next: the one written to SPITXDR, taken as the byte starts."""
        out = self.txdr if self.tx_full else 0xFF
        self.tx_full, self.trdy = False, True
        return out

    def end_byte(self, value):
        self.roe = self.rrdy
        self.rxdr, self.rrdy = value, True


class Ebr:
    """A block RAM: port A and port B, each with its width; 8192 bits, or 512 words of 18."""

    def __init__(self, name):
        self.name = name
        self.bits = bytearray(8192)
        self.wide = [0] * 512
        self.port = {}

    def read(self, width, address):
        if width == 18:
            return self.wide[address >> 4 & 511]
        shift = {1: 0, 2: 1, 4: 2, 9: 3}[width]
        base = (address >> shift) << shift
        n = 8 if width == 9 else width
        return sum(self.bits[(base + i) & 8191] << i for i in range(n))

    def write(self, width, address, value):
        if width == 18:
            self.wide[address >> 4 & 511] = value
            return
        shift = {1: 0, 2: 1, 4: 2, 9: 3}[width]
        base = (address >> shift) << shift
        for i in range(8 if width == 9 else width):
            self.bits[(base + i) & 8191] = value >> i & 1


class Sim:
    def __init__(self, design):
        self.d = design
        self.sig = {}  # the wire nothing drives: index into self.v
        self.names = []
        self.v = []
        self.const1 = self.new(("const", 1), 1)
        self.comb = []  # (outputs, inputs, lines of code)
        self.seq = {}  # (clock, edge): [(lines that sample, lines that commit)]
        self.async_lines = []
        self.driven = set()
        self.mem = []  # the 16x4 RAMs, a word of 4 bits per address
        self.ebr = []
        self.efb = Efb()
        self.pads = {}  # pad name: its input signal
        self.outs = {}  # pad name: (data, enable or None, the level of the enable that turns the pad off)
        self.step_no = 0
        self.objects = {"M": self.mem, "E": self.ebr, "EFB": self.efb, "S": self}
        self.build()
        self.compile()

    # Signals

    def new(self, w, value=0):
        self.sig[w] = len(self.v)
        self.names.append(w)
        self.v.append(value)
        return self.sig[w]

    def out(self, w):
        """The signal of a cell's output."""
        i = self.sig[w] if w in self.sig else self.new(w)
        self.driven.add(i)
        return i

    def inp(self, w, idle=0):
        """The signal that drives the input `w` of a cell. One that no cell drives stays at `idle`."""
        s = self.d.source(w)
        return self.sig[s] if s in self.sig else self.new(s, idle)

    def routed(self, w):
        return self.d.routed(w)

    # The netlist

    def build(self):
        d = self.d
        for n in HALF:
            self.out(("PCLK", n))
        for t in d.grid:
            kind = t.split(":")[1]
            at = xo2trace.position(t) or (-1, -1)
            if kind == "PLC" and t in d.tiles:
                self.plc(t, at)
            elif kind.startswith("EBR0"):
                self.block_ram(t, at)
            elif kind == "CIB_CFG0":
                self.build_efb(at)
            elif kind.startswith("GPLL"):
                for name, n in PLL_OUT.items():
                    self.sig[at + (name,)] = self.sig[("PCLK", n)]
                for name in ("JLOCK_PLL", "JINTLOCK_PLL"):
                    self.sig[at + (name,)] = self.const1
        for name, tile, p, cfg, _, _ in d.pads():
            if "INPUT" in cfg["BASE_TYPE"] or "BIDIR" in cfg["BASE_TYPE"]:
                self.pads[name] = self.out(d.pad_wire(tile, f"JPADDI{p}_PIO"))
                self.v[self.pads[name]] = 1
        for name, tile, p, cfg, _, _ in d.pads():
            # The three clock outputs, made by an ODDR from two constants, are left out: see the docstring.
            if ("OUTPUT" in cfg["BASE_TYPE"] or "BIDIR" in cfg["BASE_TYPE"]) and cfg["IOLOGIC"] == "NONE":
                enable = d.pad_wire(tile, f"PADDT{p}_PIO")
                self.outs[name] = (
                    self.inp(d.pad_wire(tile, f"PADDO{p}_PIO")),
                    self.inp(enable) if d.routed(enable) else None,
                    # The pad drives while its T is low, or high with TSMUX INV.
                    0 if d.setting(tile, f"IOLOGIC{p}.TSMUX") == "INV" else 1,
                )

    def lut(self, t, at, k):
        init = self.d.setting(t, f"SLICE{SLICES[k // 2]}.K{k % 2}.INIT")
        return int(init, 2), [self.inp(at + (f"{p}{k}_SLICE",)) for p in "ABCD"]

    @staticmethod
    def index(ins):
        return f"V[{ins[0]}]|V[{ins[1]}]<<1|V[{ins[2]}]<<2|V[{ins[3]}]<<3"

    def plc(self, t, at):
        d = self.d
        ram = d.setting(t, "SLICEC.MODE") == "RAMW"
        m = len(self.mem)
        if ram:
            self.mem.append([0] * 16)
            data = [self.inp(at + (f"{p}5_SLICE",)) for p in "ABCD"]
            address = [self.inp(at + (f"{p}4_SLICE",)) for p in "ABCD"]
            self.clocked(t, at, 2, [f"w{m}=({self.index(address)},{self.index(data)})"], [f"M[{m}][w{m}[0]]=w{m}[1]"])
        for i, s in enumerate(SLICES):
            mode = d.setting(t, f"SLICE{s}.MODE")
            k0, k1 = 2 * i, 2 * i + 1
            f0, f1 = self.out(at + (f"F{k0}_SLICE",)), self.out(at + (f"F{k1}_SLICE",))
            m0, m1 = self.inp(at + (f"M{k0}_SLICE",)), self.inp(at + (f"M{k1}_SLICE",))
            if mode == "RAMW":
                continue
            i0, a0 = self.lut(t, at, k0)
            i1, a1 = self.lut(t, at, k1)
            if mode == "DPRAM":
                assert ram, t  # both LUTs have the address on their inputs: the first is read
                bit = 2 * i
                self.comb.append(([f0, f1], a0, [f"x=M[{m}][{self.index(a0)}]", f"V[{f0}]=x>>{bit}&1", f"V[{f1}]=x>>{bit + 1}&1"]))
            elif mode == "CCU2":
                fci = self.inp(at + ("FCI_SLICE" if i == 0 else f"FCI{s}_SLICE",))
                fco = self.out(at + ("FCO_SLICE" if i == 3 else f"FCO{s}_SLICE",))
                lines = [f"c=V[{fci}]"]
                for init, a, f, inject in ((i0, a0, f0, 0), (i1, a1, f1, 1)):
                    lines.append(f"l={init}>>({self.index(a)})&1")
                    if d.setting(t, f"SLICE{s}.CCU2.INJECT1_{inject}") == "YES":
                        lines += [f"V[{f}]=l", "c=l&c"]
                    else:
                        lines += [f"V[{f}]=l^c", f"c=c if l else {~init >> 12 & 15}>>(V[{a[0]}]|V[{a[1]}]<<1)&1"]
                lines.append(f"V[{fco}]=c")
                self.comb.append(([f0, f1, fco], a0 + a1 + [fci], lines))
            else:
                self.comb.append(([f0], a0, [f"V[{f0}]={i0}>>({self.index(a0)})&1"]))
                self.comb.append(([f1], a1, [f"V[{f1}]={i1}>>({self.index(a1)})&1"]))
            f5 = self.out(at + (f"F5{s}_SLICE",))
            self.comb.append(([f5], [f0, f1, m0], [f"V[{f5}]=V[{f1}] if V[{m0}] else V[{f0}]"]))
            fx = self.out(at + (f"FX{s}_SLICE",))
            fxa, fxb = self.inp(at + (f"FXA{s}_SLICE",)), self.inp(at + (f"FXB{s}_SLICE",))
            self.comb.append(([fx], [fxa, fxb, m1], [f"V[{fx}]=V[{fxb}] if V[{m1}] else V[{fxa}]"]))
        for i, s in enumerate(SLICES):
            if d.setting(t, f"CLK{i}.CLKMUX") in ("0", "1"):
                continue
            assert d.setting(t, f"SLICE{s}.REGMODE") == "FF", t
            ce = f"V[{self.inp(at + (f'CE{i}_SLICE',), idle=1)}]"
            ce = {"CE": ce, "INV": f"(1-{ce})", "0": "0", "1": "1"}[d.setting(t, f"SLICE{s}.CEMUX")]
            reset = None
            if d.setting(t, f"LSR{i}.LSRONMUX") != "0":
                reset = f"V[{self.inp(at + (f'LSR{i}_SLICE',))}]"
                if d.setting(t, f"LSR{i}.LSRMUX") == "INV":
                    reset = f"(1-{reset})"
            asynchronous = d.setting(t, f"LSR{i}.SRMODE") == "ASYNC"
            for k in (2 * i, 2 * i + 1):
                q = self.out(at + (f"Q{k}_SLICE",))
                value = int(d.setting(t, f"SLICE{s}.REG{k % 2}.REGSET") == "SET")
                self.v[q] = value
                pin = "DI" if d.setting(t, f"SLICE{s}.REG{k % 2}.SD") == "1" else "M"
                data = self.inp(at + (f"{pin}{k}_SLICE",))
                expr = f"(V[{data}] if {ce} else V[{q}])"
                if reset:
                    expr = f"({value} if {reset} else {expr})"
                    if asynchronous:
                        self.async_lines.append(f"if {reset} and V[{q}]!={value}: V[{q}]={value}; n=1")
                self.clocked(t, at, i, [f"q{q}={expr}"], [f"V[{q}]=q{q}"])

    def clocked(self, t, at, i, sample, commit, wire=None):
        """Something that happens on the edge of the clock of slice `i` of a tile, or of `wire`."""
        w = wire or at + (f"CLK{i}_SLICE",)
        edge = 1
        if wire is None and self.d.setting(t, f"CLK{i}.CLKMUX") == "INV":
            edge = 0
        self.seq.setdefault((self.inp(w), edge), []).append((sample, commit))

    def bus(self, at, name, count):
        return [self.inp(at + (f"J{name}{n}_EBR",)) for n in range(count)]

    def block_ram(self, t, at):
        d = self.d
        row, col = at
        middle, last = d.at[(row, col + 1)][0], d.at[(row, col + 2)][0]
        middle = next(x for x in d.at[(row, col + 1)] if x.startswith("EBR"))
        last = next(x for x in d.at[(row, col + 2)] if x.startswith("EBR"))
        if d.setting(t, "EBR.MODE") == "NONE" and d.setting(middle, "EBR.MODE") == "NONE":
            return
        e = len(self.ebr)
        ram = Ebr(xo2trace.label(at + ("EBR",)))
        self.ebr.append(ram)
        wide = d.setting(middle, "EBR.PDPW8KC.DATA_WIDTH_R") == "18"
        widths = {
            "A": 18 if wide else int(d.setting(last, "EBR.DP8KC.DATA_WIDTH_A") or 9),
            "B": 18 if wide else int(d.setting(middle, "EBR.DP8KC.DATA_WIDTH_B") or 9),
        }
        ram.port = widths
        for port in "AB":
            width = widths[port]
            address = self.bus(at, "AD" + port, 13)
            data = self.bus(at, "DIA", 9) + (self.bus(at, "DIB", 9) if wide else [])
            select = d.setting(middle, f"EBR.CSDECODE_{port}") or "000"
            cs = []
            for n in range(3):
                # The port is on while its three chip selects are what CSDECODE says, the character
                # n of the word as it is printed for CSn; one that is not routed reads 0.
                w = at + (f"JCS{port}{n}_EBR",)
                if self.routed(w):
                    s = f"V[{self.inp(w)}]"
                    cs.append(s if select[n] == "1" else f"(1-{s})")
                elif select[n] == "1":
                    cs.append("0")
            we = at + (f"JWE{port}_EBR",)
            ce = at + (f"JCE{port}_EBR",)
            cond = cs + [f"V[{self.inp(x)}]" for x in (ce,) if self.routed(x)]
            cond = " and ".join(cond) or "1"
            write = f"V[{self.inp(we)}]" if self.routed(we) else ("1" if port == "A" else "0")
            adr = "|".join(f"V[{a}]<<{n}" for n, a in enumerate(address))
            dat = "|".join(f"V[{a}]<<{n}" for n, a in enumerate(data))
            outs = []
            for n in range(9):
                outs.append(self.out(at + (f"JDO{port}{n}_EBR",)))
            x = f"e{e}{port}"
            sample = [f"{x}=({cond}, {write}, {adr}, {dat})"]
            commit = [f"E[{e}].clock('{port}', {x}, V)"]
            ram.__dict__.setdefault("pins", {})[port] = (width, outs)
            self.clocked(t, at, 0, sample, commit, wire=at + (f"JCLK{port}_EBR",))

    def build_efb(self, at):
        pin = lambda n: self.inp(at + (f"J{n}_EFB",))  # noqa: E731
        adr = "|".join(f"V[{pin(f'WBADRI{n}')}]<<{n}" for n in range(8))
        dat = "|".join(f"V[{pin(f'WBDATI{n}')}]<<{n}" for n in range(8))
        self.efb_out = [self.out(at + (f"JWBDATO{n}_EFB",)) for n in range(8)]
        self.efb_ack = self.out(at + ("JWBACKO_EFB",))
        sample = [f"efb=(V[{pin('WBCYCI')}], V[{pin('WBSTBI')}], V[{pin('WBWEI')}], {adr}, {dat})"]
        commit = ["EFB.wishbone(S.step_no, *efb)", "S.efb_drive()"]
        self.clocked(None, at, 0, sample, commit, wire=at + ("JWBCLKI_EFB",))

    def efb_drive(self):
        self.v[self.efb_ack] = self.efb.ack
        for n, s in enumerate(self.efb_out):
            self.v[s] = self.efb.dat >> n & 1

    # Code

    def compile(self):
        producer = {}
        for n, (outs, ins, lines) in enumerate(self.comb):
            for o in outs:
                producer[o] = n
        order, state = [], [0] * len(self.comb)
        for start in range(len(self.comb)):
            stack = [(start, iter(self.comb[start][1]))]
            if state[start]:
                continue
            state[start] = 1
            while stack:
                n, it = stack[-1]
                for i in it:
                    p = producer.get(i)
                    if p is None or state[p] == 2:
                        continue
                    if state[p] == 1:
                        raise SystemExit(f"a loop of logic through {self.name(i)}")
                    state[p] = 1
                    stack.append((p, iter(self.comb[p][1])))
                    break
                else:
                    state[n] = 2
                    order.append(n)
                    stack.pop()
        src = ["def comb(V, M):"] + ["    " + line for n in order for line in self.comb[n][2]] + ["    pass"]
        src += ["def reset(V):", "    n=0"] + ["    " + line for line in self.async_lines] + ["    return n"]
        self.edges = {}
        for (clock, edge), items in self.seq.items():
            name = f"edge_{clock}_{edge}"
            src.append(f"def {name}(V, M, E, EFB, S):")
            src += ["    " + line for sample, _ in items for line in sample]
            src += ["    " + line for _, commit in items for line in commit]
            self.edges[(clock, edge)] = name
        scope = {}
        exec(compile("\n".join(src), "<netlist>", "exec"), scope)
        self.f_comb, self.f_reset = scope["comb"], scope["reset"]
        self.edges = {k: scope[n] for k, n in self.edges.items()}
        self.clocks = sorted({c for c, _ in self.edges})
        for ram in self.ebr:
            ram.clock = self.ebr_clock.__get__(ram)
            ram.latch = {"A": 0, "B": 0}
        self.settle()
        self.last = [self.v[c] for c in self.clocks]

    @staticmethod
    def ebr_clock(ram, port, sample, v):
        on, write, address, data = sample
        width, outs = ram.pins[port]
        value = ram.latch[port]  # the output register: what was read one edge before
        if width != 18:
            for n, s in enumerate(outs):
                v[s] = value >> n & 1
        elif port == "B":  # 18 bits wide: port A writes, port B reads, the word on the outputs of both
            for n, s in enumerate(ram.pins["A"][1] + outs):
                v[s] = value >> n & 1
        if on:
            if write:
                ram.write(width, address, data)
            ram.latch[port] = ram.read(width, address)

    def name(self, i):
        return xo2trace.label(self.names[i]) if self.names[i][0] != "const" else "1"

    # Running

    def settle(self):
        v = self.v
        while True:
            self.f_comb(v, self.mem)
            if not self.f_reset(v):
                break

    def propagate(self):
        """After a change of clocks or inputs: flip-flops on every edge that follows, until nothing moves."""
        v = self.v
        for _ in range(50):
            self.settle()
            fired = []
            for n, c in enumerate(self.clocks):
                if v[c] != self.last[n]:
                    self.last[n] = v[c]
                    f = self.edges.get((c, v[c]))
                    if f:
                        fired.append(f)
            if not fired:
                return
            for f in fired:
                f(v, self.mem, self.ebr, self.efb, self)
        raise SystemExit("the clocks do not come to rest")

    def step(self, count=1):
        v = self.v
        for _ in range(count):
            self.step_no += 1
            for n, half in HALF.items():
                if self.step_no % half == 0:
                    v[self.sig[("PCLK", n)]] ^= 1
            self.propagate()

    def set(self, pad, value):
        self.v[self.pads[pad]] = value
        self.propagate()

    def pad(self, name):
        """What an output pad drives: 0, 1 or "z"."""
        data, enable, off = self.outs[name]
        if enable is not None and self.v[enable] == off:
            return "z"
        return self.v[data]

    def state(self):
        return {name: self.pad(name) for name in self.outs}

    # The processor's side

    def spi(self, data, read=0, byte_steps=224, select="PB4C"):
        """A transfer with the chip select low: the bytes of `data`, then `read` bytes of ff. Returns what came back."""
        back = []
        self.set(select, 0)
        self.efb.selected = True
        self.step(16)
        for b in list(data) + [0xFF] * read:
            back.append(self.efb.start_byte())
            self.step(byte_steps)
            self.efb.end_byte(b)
        self.step(64)
        self.efb.selected = False
        self.set(select, 1)
        self.step(64)
        return bytes(back)

    def write(self, register, value, size=1):
        self.spi([0xA8, register] + [value >> 8 * n & 0xFF for n in range(size)])

    def read(self, register, size=1):
        return self.spi([0xA0, register, 0xA0], read=size)[3:]


ADC = ["PR2A", "PR2B", "PR3A", "PR3B", "PR4A", "PR4B", "PR4C", "PR4D", "PT10A", "PT10B", "PT12A", "PT12B", "PT12C", "PT12D", "PT15A", "PT15B"]
DAC = ["PB11C", "PB11D", "PB11A", "PB11B", "PB15A", "PB15B", "PB18A", "PB18B", "PB18C", "PR10D", "PR10C", "PR9D"]
DETECT = "PB9B"


def start(design, adc=0):
    """A device just turned on: the ADC pads at `adc`, no generator fitted."""
    sim = Sim(design)
    for name in ADC:
        sim.v[sim.pads[name]] = adc
    sim.v[sim.pads[DETECT]] = 0
    sim.step(3000)
    return sim


def frame(sim, pads, transfer):
    """The pads in `pads` at every change of one of them during `transfer()` and the 3 us after it."""
    out, last = [], None
    propagate = sim.propagate

    def watch():
        nonlocal last
        propagate()
        now = tuple(sim.pad(p) for p in pads)
        if now != last:
            out.append((sim.step_no, now))
            last = now

    sim.propagate = watch
    transfer()
    sim.step(1500)
    sim.propagate = propagate
    return out


def serial(sim, transfer, select, clock, data):
    """The bits on `data` at the rising edges of `clock` while `select` is low, and the count of all rising edges."""
    bits, before, edges = [], None, 0
    for _, (cs, ck, d) in frame(sim, (select, clock, data), transfer):
        if before == 0 and ck == 1:
            edges += 1
            if cs == 0:
                bits.append(d)
        before = ck
    return "".join(str(b) for b in bits) or "none", edges


def capture(design, code):
    """Two bytes of a capture of both channels taken with the ADC pad number j held at `code(j)`: even and odd address."""
    sim = start(design)
    sim.spi([0xC8, 7, 3])
    sim.write(0x0E, 0x0E)  # both channels, 125 MS/s each
    sim.write(0x0F, 0, 4)
    sim.write(0x03, 118 | 128 << 8 | 138 << 16, 3)
    sim.write(0x06, 64, 2)
    sim.write(0x08, 64, 2)
    sim.write(0x02, 1)
    sim.write(0x17, 0)  # a normal sweep: it waits for the edge made below
    sim.step(2000)
    for name in ADC:
        sim.v[sim.pads[name]] = 1
    sim.propagate()
    sim.step(40)
    for j, name in enumerate(ADC):
        sim.v[sim.pads[name]] = code(j)
    sim.propagate()
    for _ in range(8):
        sim.step(1500)
        if sim.read(0)[0] & 2:
            break
    else:
        sys.exit("the capture did not come")
    end = sim.read(3, 2)
    address = (2 * (end[0] | end[1] << 8) - 8) % 6144
    return sim.spi([0xA4, 1, address & 255, address >> 8, 0xA4, 1, 0xA4, 1], read=2)[8:]


def main():
    ap = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    ap.add_argument("config", help="the output of tools/xo2unpack.py")
    ap.add_argument("--db", required=True, help="the database of prjtrellis (prjtrellis-db, or database/ of prjtrellis)")
    ap.add_argument("--no-capture", action="store_true", help="leave out the captures that give the ADC's pads, the slow part")
    args = ap.parse_args()
    design = xo2trace.Design(args.config, args.db)
    sim = start(design)
    print(len(sim.v), "signals,", len(sim.comb), "cells of logic,", sum(len(x) for x in sim.seq.values()), "clocked,", len(sim.ebr), "block RAMs")
    print("register 05, the version:", sim.read(5, 8).hex(" "))
    print("register 00, the status:", sim.read(0).hex(), "and with", DETECT, "high:", end=" ")
    sim.set(DETECT, 1)
    sim.step(100)
    print(sim.read(0).hex())
    sim.set(DETECT, 0)

    sim.step(1500)
    print("\nThe input stages: the bits at the rising clock while the select is low, and the clock pulses, after")
    left, right = ("PL4A", "PL4B", "PL3D"), ("PR5C", "PR5B", "PR5D")
    for what, transfer in (
        ("a write of a5 to register 00", lambda: sim.write(0, 0xA5)),
        ("a write of 3c to register 01", lambda: sim.write(1, 0x3C)),
        ("a write of 01 to register 02", lambda: sim.write(2, 0x01)),
        ("a read of register 00", lambda: sim.read(0)),
        ("a read of register 03", lambda: sim.read(3, 2)),
    ):
        both = [serial(sim, transfer, *pads) for pads in (left, right)]
        print(f"  {what}: {left[0]} {both[0][0]}, {right[0]} {both[1][0]}, {both[0][1]} pulses")

    print("\nRegister 0e: the reset of the two ADC clocks (1 holds the clock) and the pads that follow bits 4 and 5")
    held = [sim.inp(w) for w in ((2, 9, "Q6_SLICE"), (2, 9, "Q7_SLICE"))]  # the flip-flops at R2C10
    for value in (0x00, 0x04, 0x08, 0x0C, 0x15, 0x25):
        sim.write(0x0E, value)
        sim.step(500)
        print(f"  {value:02x}: PR5A held {sim.v[held[0]]}, PT9B held {sim.v[held[1]]}, PL3B {sim.pad('PL3B')}, PT9A {sim.pad('PT9A')}")

    print("\nRegister 02, bit 6, generator on")
    for value in (0x00, 0x40):
        sim.write(0x02, value)
        sim.step(500)
        print(f"  {value:02x}: PB9B {sim.pad('PB9B')}, PR8A {sim.pad('PR8A')}")

    print("\nRegister 1e, the generator's offset: the pad that each bit sets")
    sim.write(0x1C, 0, 2)
    for bit in range(16):
        sim.write(0x1E, 1 << bit, 2)
        sim.step(300)
        print(f"  bit {bit:2}:", " ".join(p for p in DAC if sim.pad(p) == 1) or "none")

    print("\nThe generator: a ramp of -16384 to 16320 in the table, amplitude 7fff, offset 7fff, 64 clocks a period")
    table = []
    for n in range(512):
        table += [(n * 64 - 16384) >> 8 & 255, n * 64 & 255]
    sim.spi([0x50, 0] + table)
    sim.step(500)
    sim.write(0x1C, 0x7FFF, 2)
    sim.write(0x1E, 0x7FFF, 2)
    sim.write(0x18, 1 << 26, 4)
    sim.step(2000)
    codes, sign = [], ""
    for _ in range(64):
        sim.step(2)
        codes.append(sum((sim.pad(p) == 1) << n for n, p in enumerate(DAC)))
        sign += str(sim.pad("PR8C"))
    print("  the DAC:", *codes)
    print("  PR8C:", sign)

    if not args.no_capture:
        print("\nA capture of both channels: the pad of the ADC that each bit of a sample is")
        got = [capture(design, lambda j, r=r: j >> r & 1) for r in range(4)]
        for n, where in enumerate(("even address, channel 1", "odd address, channel 2")):
            pads = [ADC[sum((got[r][n] >> bit & 1) << r for r in range(4))] for bit in range(8)]
            print(f"  {where}, bits 0 to 7:", " ".join(pads))


if __name__ == "__main__":
    main()
