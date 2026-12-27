"""Reads the corpora. Every reader gives (writer, sentence); README.md says where the files come from."""

import bz2
import gzip
import html
import re
from pathlib import Path


def tatoeba(file):
    with bz2.open(file, "rt", encoding="utf8") as lines:
        for line in lines:
            fields = line.split("\t")
            if len(fields) > 3:
                yield fields[3], fields[2]


def in_blocks(lines, size):
    """These corpora name no writer. Neighbouring lines are from the same article, so a block stands for one."""
    for i, line in enumerate(lines):
        yield str(i // size), line.strip()


def global_voices(file):
    with gzip.open(file, "rt", encoding="utf8") as lines:
        yield from in_blocks(lines, 60)


def common_voice(file):
    with open(file, encoding="utf8") as lines:
        yield from in_blocks(lines, 60)


# What stands in wikitext beside the sentences.
NOT_TEXT = re.compile(r"<ref.*?(?:/>|</ref>)|<!--.*?-->|<[^>]*>|\{\|.*?\|\}|https?://\S+|'{2,}", re.S)
TEMPLATE = re.compile(r"\{\{[^{}]*\}\}")
LINK = re.compile(r"\[\[(?:[^\[\]|]*\|)?([^\[\]|:]*)\]\]")


def wikinews(file):
    article, lines = 0, None
    with bz2.open(file, "rt", encoding="utf8") as xml:
        for line in xml:
            if "<ns>" in line:
                wanted = "<ns>0<" in line
            if "<text" in line:
                lines, line = [], line[line.index(">", line.index("<text")) + 1 :]
            if lines is None:
                continue
            lines.append(line)
            if "</text>" in line:
                if wanted:
                    article += 1
                    for sentence in plain("".join(lines).replace("</text>", "")):
                        yield str(article), sentence
                lines = None


def plain(wikitext):
    text = html.unescape(html.unescape(wikitext))
    text = NOT_TEXT.sub("", text)
    while TEMPLATE.search(text):
        text = TEMPLATE.sub("", text)
    for line in LINK.sub(r"\1", text).split("\n"):
        line = line.strip()
        if len(line) > 40 and line[0].isalpha() and line[-1] in ".!?" and not re.search(r"[\[\]{}|=]", line):
            yield line


# Folder, reader, ending of the file, and how much this source counts. Tatoeba is closest to how people chat.
SOURCES = {
    "tatoeba": (tatoeba, "tsv.bz2", 1.0),
    "gv": (global_voices, "txt.gz", 0.4),
    "cv": (common_voice, "txt", 0.25),
    "news": (wikinews, "xml.bz2", 0.25),
}


def available(folder, language):
    return [name for name, (_, ending, _) in SOURCES.items() if path(folder, name, language).exists()]


def path(folder, source, language):
    return Path(folder) / source / f"{language}.{SOURCES[source][1]}"


def read(folder, source, language):
    return SOURCES[source][0](path(folder, source, language))
