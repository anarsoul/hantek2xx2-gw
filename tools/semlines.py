#!/usr/bin/env python3
"""Put each sentence of Markdown prose on a line of its own, in place.

    tools/semlines.py FILE... [--long N]

Finds the paragraphs with cmark-gfm (`--sourcepos`), in list items and block
quotes too, joins the lines of each and breaks them after '. ', '? ' or '! '
outside code spans, also with a closing '**', '"' or ')' before the space,
when what follows starts a sentence. A sentence still
longer than N characters (160) is broken after '; ', then after ': ', both
outside code spans and parentheses, and not at a colon within 60 characters
of the last break. No line is made that would start another block.

Headings, tables, code blocks, HTML and the mark of a GitHub alert
('> [!NOTE]') are left alone. A continuation line is indented as the text of
its paragraph, with the '>' of its block quotes. Only whitespace changes:
what Markdown renders stays. Running it again changes nothing.
"""
import argparse
import re
import subprocess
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


def paragraphs(path):
    """(first line, last line, column of the text), counted from 0."""
    xml = subprocess.run(['cmark-gfm', '--sourcepos', '-t', 'xml', '-e', 'table', path],
                         check=True, capture_output=True).stdout
    xml = re.sub(rb'<!DOCTYPE[^>]*>', b'', xml)
    found = []
    for node in ET.fromstring(xml).iter():
        if node.tag.endswith('paragraph'):
            start, end = node.attrib['sourcepos'].split('-')
            line, column = start.split(':')
            found.append((int(line) - 1, int(end.split(':')[0]) - 1, int(column) - 1))
    return found


def reflow(path):
    raw = open(path, 'rb').read()
    lines = raw.split(b'\n')
    for first, last, column in sorted(paragraphs(path), reverse=True):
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
    out = b'\n'.join(lines)
    if out != raw:
        open(path, 'wb').write(out)


parser = argparse.ArgumentParser(description=(__doc__ or '').split('\n')[0])
parser.add_argument('files', nargs='+', metavar='FILE')
parser.add_argument('--long', type=int, default=LONG,
                    help='break a sentence longer than this at ; and : (%(default)s)')
args = parser.parse_args()
LONG = args.long
for path in args.files:
    reflow(path)
