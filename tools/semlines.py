#!/usr/bin/env python3
"""Put each sentence of Markdown prose on a line of its own, in place.

    tools/semlines.py FILE... [--long N]

Breaks a line after '. ', '? ' or '! ' outside code spans, when what follows
starts a sentence. A sentence still longer than N characters (160) is broken
after '; ', then after ': ', both outside code spans and parentheses, and not
at a colon within 60 characters of the last break. Headings, tables, code
blocks and HTML are left alone; a continuation line gets the indent of the
text of its list item. Only whitespace changes: what Markdown renders stays.
"""
import re, sys

LONG = 160
START = re.compile(r'[A-Z`"*\[(0-9]')
# A line starting so would start another block.
BLOCK = re.compile(r'([-+*>#]|\d+[.)])( |$)')

def cuts(text, semicolons):
    out, code, paren, link = [], False, 0, False
    i = 0
    while i < len(text):
        c = text[i]
        if c == '`':
            n = len(text[i:]) - len(text[i:].lstrip('`'))
            code = not code
            i += n
            continue
        if not code:
            if c == '(':
                paren += 1
            elif c == ')':
                paren = max(0, paren - 1)
            nxt = text[i + 2:i + 3]
            if text[i + 1:i + 2] == ' ' and nxt:
                if not semicolons and c in '.?!' and START.match(nxt) \
                        and not text[max(0, i - 4):i + 1].endswith(('e.g.', 'i.e.', 'vs.', 'cf.')):
                    out.append(i + 1)
                if semicolons == ';' and c == ';' and paren == 0:
                    out.append(i + 1)
                if semicolons == ':' and c == ':' and paren == 0 and i - (out[-1] if out else 0) > 60:
                    out.append(i + 1)
        i += 1
    return out

def split(text, semicolons):
    parts, last = [], 0
    for p in cuts(text, semicolons):
        if BLOCK.match(text[p + 1:]):
            continue
        parts.append(text[last:p].rstrip())
        last = p + 1
    parts.append(text[last:])
    return parts

def lines(path):
    fence = False
    for line in open(path).read().split('\n'):
        if line.lstrip().startswith('```'):
            fence = not fence
        if fence or line.lstrip().startswith(('```', '#', '|', '<')) or not line.strip():
            yield line
            continue
        m = re.match(r'(\s*)((?:[-*+]|\d+\.) )?', line)
        lead = m.group(0)
        indent = ' ' * len(lead)
        out = []
        for s in split(line[len(lead):], False):
            for t in (split(s, ';') if len(indent) + len(s) > LONG else [s]):
                out += split(t, ':') if len(indent) + len(t) > LONG else [t]
        yield lead + out[0]
        for s in out[1:]:
            yield indent + s

args = sys.argv[1:]
if '--long' in args:
    i = args.index('--long')
    LONG = int(args[i + 1])
    del args[i:i + 2]
if not args:
    sys.exit(__doc__)
for path in args:
    text = '\n'.join(lines(path))
    with open(path, 'w') as f:
        f.write(text)
