#!/usr/bin/env python3
"""Put each sentence of Markdown prose on a line of its own, in place.

    tools/semlines.py [--long N] FILE...
    tools/semlines.py --check MOST FILE...

Finds the paragraphs with cmark-gfm (`--sourcepos`), in list items and block
quotes too, joins the lines of each and breaks them after '. ', '? ' or '! '
outside code spans, also with a closing '**', '"' or ')' before the space,
when what follows starts a sentence. A sentence still longer than N
characters (160) is broken after '; ', then after ': ', both outside code
spans and parentheses, and not at a colon within 60 characters of the last
break. No line is made that would start another block.

Headings, tables, code blocks, HTML and the mark of a GitHub alert
('> [!NOTE]') are left alone. A continuation line is indented as the text of
its paragraph, with the '>' of its block quotes. Only whitespace changes:
what Markdown renders stays. Running it again changes nothing.

With --check MOST it changes nothing, and fails if a file is not as it would
leave it, or has a line of a paragraph or heading longer than MOST characters
(tables and code blocks are not counted).
"""
import argparse
import re
import subprocess
import sys
import xml.etree.ElementTree as ET

LONG = 160
# What may start a sentence.
START = re.compile(r'[A-Z`"*\[(0-9]')
# A line starting so would start another block.
BLOCK = re.compile(r'([-+*>#]|\d+[.)])( |$)')
ABBREVIATIONS = ('e.g.', 'i.e.', 'vs.', 'cf.', 'etc.')


def cuts(text, kind):
    """Where to break: the index of the space after each mark of `kind`."""
    out, code, paren = [], 0, 0
    i = 0
    while i < len(text):
        c = text[i]
        if c == '`':
            n = len(text[i:]) - len(text[i:].lstrip('`'))
            if not code:
                code = n
            elif n == code:
                code = 0
            i += n
            continue
        if not code:
            if c == '(':
                paren += 1
            elif c == ')':
                paren = max(0, paren - 1)
            if kind == '.' and c in '.?!' and not text[:i + 1].endswith(ABBREVIATIONS):
                # Past what closes with the sentence: '**', '"', ')'.
                j = i + 1
                while text[j:j + 1] in ('*', '_', '"', ')') and text[j:j + 1]:
                    j += 1
                if text[j:j + 1] == ' ' and START.match(text[j + 1:j + 2]):
                    out.append(j)
            following = text[i + 2:i + 3]
            if text[i + 1:i + 2] == ' ' and following:
                if kind == ';' and c == ';' and paren == 0:
                    out.append(i + 1)
                if kind == ':' and c == ':' and paren == 0 \
                        and i - (out[-1] if out else 0) > 60:
                    out.append(i + 1)
        i += 1
    return out


def split(text, kind):
    parts, last = [], 0
    for p in cuts(text, kind):
        if BLOCK.match(text[p + 1:]):
            continue
        parts.append(text[last:p].rstrip())
        last = p + 1
    parts.append(text[last:])
    return parts


def sentences(text, width):
    out = []
    for s in split(text, '.'):
        for t in (split(s, ';') if width + len(s) > LONG else [s]):
            out += split(t, ':') if width + len(t) > LONG else [t]
    return out


def blocks(raw, kinds):
    """(first line, last line, column of the text) of each block of
    `kinds`, counted from 0."""
    xml = subprocess.run(['cmark-gfm', '--sourcepos', '-t', 'xml', '-e', 'table'],
                         input=raw, check=True, capture_output=True).stdout
    xml = re.sub(rb'<!DOCTYPE[^>]*>', b'', xml)
    found = []
    for node in ET.fromstring(xml).iter():
        if node.tag.split('}')[-1] in kinds:
            start, end = node.attrib['sourcepos'].split('-')
            line, column = start.split(':')
            found.append((int(line) - 1, int(end.split(':')[0]) - 1, int(column) - 1))
    return found


def reflow(raw):
    lines = raw.split(b'\n')
    for first, last, column in sorted(blocks(raw, ('paragraph',)), reverse=True):
        head = lines[first]
        prefix = head[:column].decode()
        indent = re.sub(r'[^>]', ' ', prefix)
        quoted = '>' in prefix
        text = [head[column:].decode().strip()]
        for line in lines[first + 1:last + 1]:
            line = line.decode()
            line = re.sub(r'^[ \t]*(?:>[ \t]?)*', '', line) if quoted else line
            text.append(line.strip())
        # A GitHub alert, '> [!NOTE]', has its mark on a line of its own.
        alert = re.match(r'\[!\w+\]$', text[0]) if quoted else None
        parts = sentences(' '.join(text[1:] if alert else text), len(indent))
        if alert:
            parts = [text[0]] + parts
        lines[first:last + 1] = [(prefix + parts[0]).encode()] + \
            [(indent + p).rstrip().encode() for p in parts[1:]]
    return b'\n'.join(lines)


def check(path, raw, most):
    """Whether the file is as reflow leaves it, with no line of text
    longer than `most` characters; prints what is not."""
    good = True
    out = reflow(raw)
    if out != raw:
        old, new = raw.split(b'\n'), out.split(b'\n')
        line = next((n for n, (a, b) in enumerate(zip(old, new)) if a != b),
                    min(len(old), len(new)))
        print(f'{path}:{line + 1}: not a sentence to a line; run tools/semlines.py {path}')
        good = False
    lines = raw.decode().split('\n')
    for first, last, _ in blocks(raw, ('paragraph', 'heading')):
        for n in range(first, last + 1):
            if len(lines[n]) > most:
                print(f'{path}:{n + 1}: {len(lines[n])} characters, more than {most}')
                good = False
    return good


parser = argparse.ArgumentParser(description=(__doc__ or '').split('\n')[0])
parser.add_argument('files', nargs='+', metavar='FILE')
parser.add_argument('--long', type=int, default=LONG,
                    help='break a sentence longer than this at ; and : (%(default)s)')
parser.add_argument('--check', type=int, metavar='MOST',
                    help='change nothing; fail if a file is not as this script leaves it '
                    'or has a line of text longer than MOST characters')
args = parser.parse_args()
LONG = args.long
failed = False
for path in args.files:
    raw = open(path, 'rb').read()
    if args.check is not None:
        failed |= not check(path, raw, args.check)
        continue
    out = reflow(raw)
    if out != raw:
        open(path, 'wb').write(out)
sys.exit(1 if failed else 0)
