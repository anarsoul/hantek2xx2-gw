#!/usr/bin/env python3
"""Decode a MachXO2 bitstream into the text of prjtrellis's .config.

For the configuration of the FPGA as Hantek's update file has it, or as
`tools/fpga-readback.py --dump` reads it from a device: see "Decoding the
configuration" in docs/fpga.md. It reads the commands of the stream, unpacks
the compressed frames, checks their CRC, and names the set bits of every tile
with the database of prjtrellis (https://github.com/YosysHQ/prjtrellis-db),
which it only reads. Written from prjtrellis's Bitstream.cpp and
BitDatabase.cpp, without its library.

    tools/xo2unpack.py fpga-config.bin --db prjtrellis-db > fpga.config

The commands of the stream go to stderr. The output has a `.tile` block per
tile with `arc:` (routing), `word:` and `enum:` (settings that are not the
default) and `unknown:` (set bits the database does not name), then a
`.bram_init` block per EBR with its initial 9-bit words, eight a line.
"""

import argparse
import json
import os
import sys

PREAMBLE = b"\xff\xff\xbd\xb3"
CRC_POLY = 0x8005


class Crc16:
    """CRC16 of the MachXO2 stream: polynomial 0x8005, from zero, 16 zero bits pushed out at the end."""

    def __init__(self):
        self.value = 0

    def byte(self, b):
        for i in range(7, -1, -1):
            top = self.value >> 15
            self.value = ((self.value << 1) | ((b >> i) & 1)) & 0xFFFF
            if top:
                self.value ^= CRC_POLY

    def final(self):
        v = self.value
        for _ in range(16):
            top = v >> 15
            v = (v << 1) & 0xFFFF
            if top:
                v ^= CRC_POLY
        return v


class Stream:
    def __init__(self, data):
        self.data, self.pos, self.crc = data, 0, Crc16()

    def left(self):
        return len(self.data) - self.pos

    def opcode(self):
        op = self.data[self.pos]
        self.pos += 1
        if op != 0xFF:  # the filler between commands is not in the CRC
            self.crc.byte(op)
        return op

    def byte(self):
        b = self.data[self.pos]
        self.pos += 1
        self.crc.byte(b)
        return b

    def bytes(self, n):
        return bytes(self.byte() for _ in range(n))

    def check_crc(self):
        calc = self.crc.final()
        got = self.bytes(2)
        self.crc = Crc16()
        exp = (got[0] << 8) | got[1]
        return f"CRC {exp:04x} " + ("matches" if calc == exp else f"DOES NOT MATCH, computed {calc:04x}")

    def compressed(self, count, dictionary):
        """`count` bytes of compressed frame data. Each byte is one of
        0 (a zero byte), 10 0xxx (bit xxx alone set), 10 1xxx (pattern xxx
        of the dictionary), 11 xxxxxxxx (the byte itself). A frame starts
        on a byte boundary."""
        out, buf, have = bytearray(), 0, 0

        def take(n):
            nonlocal buf, have
            while have < n:
                buf = (buf << 8) | self.byte()
                have += 8
            have -= n
            return (buf >> have) & ((1 << n) - 1)

        for _ in range(count):
            if not take(1):
                out.append(0)
            elif take(1):
                out.append(take(8))
            else:
                out.append(dictionary[take(4)])
        return out


def find_device(db, frames):
    for name, dev in json.load(open(os.path.join(db, "devices.json")))["families"]["MachXO2"]["devices"].items():
        if dev["frames"] == frames:
            return name, dev
    sys.exit(f"no MachXO2 in the database has {frames} frames")


def parse(data, db, log):
    s = Stream(data)
    start = data.find(PREAMBLE)
    if start < 0:
        sys.exit("no preamble ff ff bd b3: not a MachXO2 bitstream")
    s.pos = start + len(PREAMBLE)
    name = device = cram = dictionary = None
    ebrs, ebr, addr = {}, 0, 0
    while s.left():
        at = s.pos
        op = s.opcode()
        if op == 0xFF:
            continue
        if op == 0x3B:
            s.bytes(3)
            s.crc = Crc16()
            log(f"{at:#06x} 3b LSC_RESET_CRC")
        elif op == 0xE2:
            s.bytes(3)
            log(f"{at:#06x} e2 VERIFY_ID {s.bytes(4).hex()}")
        elif op == 0x02:
            params = s.bytes(3)
            patterns = s.bytes(8)  # pattern 7 first
            dictionary = [1 << i for i in range(8)] + [patterns[7 - i] for i in range(8)]
            log(f"{at:#06x} 02 LSC_WRITE_COMP_DIC, patterns 7..0: {patterns.hex(' ')}")
            if params[0] & 0x80:
                log("     " + s.check_crc())
        elif op == 0x46:
            s.bytes(3)
            log(f"{at:#06x} 46 LSC_INIT_ADDRESS")
        elif op in (0xB8, 0x82):
            params = s.bytes(3)
            count = (params[1] << 8) | params[2]
            name, device = find_device(db, count)
            bits = device["bits_per_frame"]
            pad = device["pad_bits_after_frame"]
            size = (bits + pad + device["pad_bits_before_frame"]) // 8
            if op == 0xB8:
                if dictionary is None:
                    sys.exit("compressed frames before the dictionary")
                size += 7 - ((size - 1) % 8)  # padded to 64 bits before compression
            check, each = params[0] & 0x80, not params[0] & 0x40
            log(f"{at:#06x} {op:02x} {'LSC_PROG_INCR_CMP' if op == 0xB8 else 'LSC_PROG_INCR_RTI'} "
                f"{params.hex()}: {count} frames of {bits} bits ({name})")
            cram = []
            for k in range(count):
                frame = s.compressed(size, dictionary) if op == 0xB8 else s.bytes(size)
                cram.append([(frame[size - 1 - (j + pad) // 8] >> ((j + pad) % 8)) & 1 for j in range(bits)])
                if check and (each or k == count - 1):
                    log(f"     after frame {k}: " + s.check_crc())
                s.bytes(params[0] & 0x0F)
        elif op == 0x22:
            s.bytes(3)
            log(f"{at:#06x} 22 LSC_PROG_CNTRL0 {s.bytes(4).hex()}")
        elif op == 0xC2:
            params = s.bytes(3)
            log(f"{at:#06x} c2 ISC_PROGRAM_USERCODE {s.bytes(4).hex()}")
            if params[0] & 0x80:
                log("     " + s.check_crc())
            s.crc = Crc16()
        elif op == 0x72:
            # Not in prjtrellis. Its length here is that of the stream
            # from Hantek's update file, where USERCODE follows it.
            log(f"{at:#06x} 72 (not in prjtrellis; the registers of the EFB, as it seems) {s.bytes(13).hex(' ')}")
        elif op == 0xF6:
            s.bytes(3)
            word = int.from_bytes(s.bytes(4), "big")
            ebr, addr = (word >> 11) & 0x3FF, word & 0x7FF
            log(f"{at:#06x} f6 LSC_EBR_ADDRESS EBR {ebr}, word {addr}")
        elif op == 0xB2:
            params = s.bytes(3)
            count = (params[1] << 8) | params[2]
            for _ in range(count):  # 72 bits: eight 9-bit words, the first at the top
                frame = int.from_bytes(s.bytes(9), "big")
                for k in range(8):
                    ebrs.setdefault(ebr, {})[addr + k] = (frame >> (9 * (7 - k))) & 0x1FF
                addr += 8
            log(f"{at:#06x} b2 LSC_EBR_WRITE {params.hex()}: {count * 8} words to EBR {ebr}")
            if params[0] & 0x80:
                log("     " + s.check_crc())
        elif op == 0xCE:
            s.bytes(3)
            log(f"{at:#06x} ce ISC_PROGRAM_SECURITY")
        elif op == 0x5E:
            params = s.bytes(3)
            log(f"{at:#06x} 5e ISC_PROGRAM_DONE")
            if params[0] & 0x80:
                log("     " + s.check_crc())
        elif op == 0x00 and not any(data[s.pos:]):
            break
        else:
            log(f"{at:#06x} {op:02x}: unknown command, stopping")
            break
    if cram is None:
        sys.exit("no configuration frames")
    return name, cram, ebrs


def bit_group(tokens):
    group = []
    for t in tokens:
        if t == "-":
            continue
        inv = t.startswith("!")
        f, b = t.lstrip("!")[1:].split("B")
        group.append((int(f), int(b), inv))
    return group


def load_bits(path):
    """muxes {sink: [(source, group)]}, words {name: ([group], default)}, enums {name: ([(value, group)], default)}."""
    muxes, words, enums = {}, {}, {}
    if not os.path.exists(path):
        return muxes, words, enums
    kind = name = None
    for line in open(path):
        t = line.split("#")[0].split()
        if not t:
            kind = None
        elif t[0] == ".mux":
            kind, name = "mux", t[1]
            muxes[name] = []
        elif t[0] == ".config":
            kind, name = "word", t[1]
            words[name] = ([], t[2] if len(t) > 2 else None)
        elif t[0] == ".config_enum":
            kind, name = "enum", t[1]
            enums[name] = ([], t[2] if len(t) > 2 else None)
        elif t[0].startswith("."):
            kind = None
        elif kind == "mux":
            muxes[name].append((t[0], bit_group(t[1:])))
        elif kind == "word":
            words[name][0].append(bit_group(t))
        elif kind == "enum":
            enums[name][0].append((t[0], bit_group(t[1:])))
    return muxes, words, enums


def decode_tile(cram, tile, bits):
    """Lines for one tile as prjtrellis matches them, and the set of CRAM bits it accounts for."""
    f0, b0 = tile["start_frame"], tile["start_bit"]
    muxes, words, enums = bits

    def match(group):
        return all(cram[f0 + f][b0 + b] != inv for f, b, inv in group)

    def best(options):  # the match with the most bits, the last of equals
        found = None
        for value, group in options:
            if match(group) and (found is None or len(group) >= len(found[1])):
                found = (value, group)
        return found

    known, lines = set(), []
    for sink, arcs in muxes.items():
        found = best(arcs)
        if found and found[1]:
            known.update((f0 + f, b0 + b) for f, b, inv in found[1] if not inv)
            lines.append(f"arc: {sink} {found[0]}")
    for name, (groups, default) in words.items():
        value = "".join("1" if match(g) else "0" for g in reversed(groups))
        for g in groups:
            known.update((f0 + f, b0 + b) for f, b, _ in g)
        # As prjtrellis: a word is left out when it has its default, which for
        # the contents of a LUT is all ones (its bits are stored inverted).
        if value != (default or "0" * len(groups)):
            lines.append(f"word: {name} {value}")
    for name, (options, default) in enums.items():
        found = best(options)
        if found:
            known.update((f0 + f, b0 + b) for f, b, inv in found[1] if not inv)
            if found[0] != default:
                lines.append(f"enum: {name} {found[0]}")
    return lines, known


def main():
    ap = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    ap.add_argument("bitstream", help="the configuration as the FPGA's flash holds it")
    ap.add_argument("--db", required=True, help="the database of prjtrellis (prjtrellis-db, or database/ of prjtrellis)")
    args = ap.parse_args()

    data = open(args.bitstream, "rb").read()
    name, cram, ebrs = parse(data, args.db, lambda m: print(m, file=sys.stderr))
    grid = json.load(open(os.path.join(args.db, "MachXO2", name, "tilegrid.json")))
    tiles = sorted(grid.items(), key=lambda x: (x[1]["start_frame"], x[1]["start_bit"]))

    cache, known, decoded = {}, set(), []
    for tname, tile in tiles:
        kind = tile["type"]
        if kind not in cache:
            cache[kind] = load_bits(os.path.join(args.db, "MachXO2", "tiledata", kind, "bits.db"))
        lines, k = decode_tile(cram, tile, cache[kind])
        known |= k
        decoded.append((tname, tile, lines))

    print(f".device {name}\n")
    for tname, tile, lines in decoded:
        f0, b0 = tile["start_frame"], tile["start_bit"]
        lines = lines + [f"unknown: F{f - f0}B{b - b0}"
                         for f in range(f0, f0 + tile["cols"]) for b in range(b0, b0 + tile["rows"])
                         if cram[f][b] and (f, b) not in known]
        if lines:
            print(f".tile {tname}")
            print("\n".join(lines))
            print()
    for e, words in sorted(ebrs.items()):
        print(f".bram_init {e}")
        w = [words.get(i, 0) for i in range(max(words) + 1)]
        for i in range(0, len(w), 8):
            print(" ".join(f"{x:03x}" for x in w[i:i + 8]))
        print()

    total = sum(map(sum, cram))
    unknown = sum(1 for f, frame in enumerate(cram) for b, v in enumerate(frame) if v and (f, b) not in known)
    print(f"{total} bits set in {len(cram)} frames, {unknown} of them not in the database", file=sys.stderr)


if __name__ == "__main__":
    main()
