"""The ways people spell a Hindi word in Latin letters, each with its share. The rules are our own.

Nobody learns such spellings at school, so there are several for most words: चीज़ is cheez, chiz, cheej or chij.
"""

import re
import unicodedata
from pathlib import Path

CONSONANTS = dict(zip(
    "क ख ग घ ङ च छ ज झ ञ ट ठ ड ढ ण त थ द ध न प फ ब भ म य र ल व श ष स ह ळ".split(),
    "k kh g gh n ch chh j jh n t th d dh n t th d dh n p ph b bh m y r l v sh S s h l".split(),
))
WITH_DOT = {"क": "k", "ख": "kh", "ग": "g", "ज": "z", "फ": "f", "ड": "D", "ढ": "Dh"}
# Capitals are long.
VOWELS = dict(zip("अ आ इ ई उ ऊ ए ऐ ओ औ ऑ ऍ ऋ".split(), "a A i I u U e E o O o e R".split()))
SIGNS = dict(zip("ा ि ी ु ू े ै ो ौ ॉ ॅ ृ".split(), "A i I u U e E o O o e R".split()))
DOT, SILENT = "\u093c", "\u094d"
# Only English words have these two vowels.
ENGLISH = "ऑॉऍॅ"
NASALS = "\u0901\u0902"

# How a sound is written at the start of a word, inside it, and at its end. One entry holds for all three.
WAYS = {
    "A": ("aa 52, a 48", "a 82, aa 18", "a 97, aa 3"),
    "I": ("i 60, ee 40", "i 60, ee 40", "i 94, ee 6"),
    "U": ("u 58, oo 42", "u 58, oo 42", "u 88, oo 12"),
    "E": ("ai 85, e 15",),
    "O": ("au 85, ou 10, o 5",),
    "R": ("ri 90, r 10",),
    "v": ("v 85, w 15", "v 60, w 40", "v 80, w 20"),
    "ph": ("f 55, ph 45", "f 92, ph 8", "f 92, ph 8"),
    "z": ("z 72, j 28",),
    "D": ("d 75, r 25",),
    "Dh": ("dh 88, rh 12",),
    "S": ("sh",),
    "sh": ("sh 94, s 6",),
    "chh": ("ch 55, chh 45",),
}
# In short words with one long vowel, such as चीज़ and काम, most people write it twice.
ALONE = {"A": "aa 70, a 30", "I": "ee 62, i 38", "U": "oo 60, u 40"}

# Rarer spellings are left to the words that are known but not listed.
LEAST = 0.03
MOST = 8


def read_ways(text):
    """ "nahi 52, nhi 24" as shares of 1. A lone "-" is no letter at all. Without numbers, each is half as common as
    the one before."""
    ways = {}
    for i, way in enumerate(text.split(",")):
        spelling, _, count = way.strip().partition(" ")
        spelling = spelling.strip("-")
        ways[spelling] = ways.get(spelling, 0) + float(count or 100 / 2**i)
    return shares(ways)


def shares(ways):
    total = sum(ways.values())
    return {spelling: n / total for spelling, n in ways.items()}


def normal(text):
    """The dot and the moon over a letter say the same, and most people type only the dot."""
    return unicodedata.normalize("NFC", text).replace("\u0901", "\u0902").replace("\u200d", "").replace("\u200c", "")


def sounds(word):
    """The sounds and their kinds: C a consonant, V a vowel, a the short a that nobody writes, N a nasal."""
    letters, out = unicodedata.normalize("NFD", word).replace("ज्ञ", "ग्य"), []
    for i, letter in enumerate(letters):
        if letter in CONSONANTS:
            dotted = letters[i + 1 : i + 2] == DOT
            follows = letters[i + 1 + dotted : i + 2 + dotted]
            out.append(((WITH_DOT if dotted else CONSONANTS).get(letter, CONSONANTS[letter]), "C"))
            if follows not in SIGNS and follows != SILENT:
                out.append(("a", "a"))
        elif letter in VOWELS or letter in SIGNS:
            out.append((VOWELS.get(letter) or SIGNS[letter], "V"))
        elif letter in NASALS:
            out.append(("n", "N"))
        elif letter == "ः":
            out.append(("h", "C"))
    return drop_silent(out)


def drop_silent(out):
    """The short a isn't spoken at the end, except after two consonants as in mitra, nor in between as in kar(a)na."""
    kinds = "".join(kind for _, kind in out)
    if len(out) > 2 and kinds.endswith("a"):
        before = out[-3][0]
        kept = out[-2][0] in "ryv" and (kinds[-3] == "C" or out[-2][0] == "y" and before in "iI")
        if not kept:
            out.pop()
    i = len(out) - 2
    while i > 1:
        kinds = "".join(kind for _, kind in out[i - 2 : i + 3])
        if re.fullmatch("[VaN]CaC[Va]", kinds):
            out.pop(i)
            i -= 2
        i -= 1
    return out


def ways_of(out, i):
    """How sound `i` is written, and how many sounds that covers."""
    sound, kind = out[i]
    after, after_kind = out[i + 1] if i + 1 < len(out) else ("", "")
    before = out[i - 1] if i else ("", "")
    is_end = i + 1 == len(out) or i + 2 == len(out) and after_kind == "N"
    if kind == "a":
        if after == "h" and i + 2 < len(out) and out[i + 2][1] == "C":
            return "e 60, a 40", 1
        return ("a", 1) if is_end else ("a 96, - 4", 1)
    if sound == "e" and after_kind == "N" and i + 2 == len(out):
        return "ein 45, en 32, e 23", 2
    if kind == "N":
        if not after:
            return ("m", 1) if before[1] == "a" else ("n 62, - 38", 1)
        return ("m 55, n 45" if after[0] in "pbmv" else "n 95, - 5"), 1
    if kind == "C" and after_kind == "C":
        if (sound, after) == ("ch", "chh"):
            return "chh 40, ch 35, cch 25", 2
        if after in (sound, sound + "h"):
            return f"{sound[0]}{after} 75, {after} 25", 2
    if sound == "v" and before[1] == "C":
        return "w 70, v 30", 1
    if sound == "I" and after == "y":
        return "i", 1
    if sound in ALONE and i and not is_end and sum(k in "Va" for _, k in out) == 1:
        return ALONE[sound], 1
    ways = WAYS.get(sound, (sound,))
    return ways[0 if i == 0 else 2 if is_end else 1] if len(ways) == 3 else ways[0], 1


def join_vowels(spelling):
    """Between two vowels most people write a y: khaye and piye, but some khae and pie."""
    whole = re.sub(r"(?<=[^aeiou])(i|ee)(?=[aeo])", "iy", spelling)
    whole = re.sub(r"(?<=a)(?=ei?n?$|enge$|eg[ai]$)", "y", whole)
    whole = re.sub(r"(?<=a)ie$", "iye", whole)
    return {whole: 0.8, spelling: 0.2} if whole != spelling else {spelling: 1}


def by_rule(word):
    out, i, found = sounds(word), 0, {"": 1.0}
    while i < len(out):
        ways, covered = ways_of(out, i)
        i += covered
        longer = {}
        for start, share in found.items():
            for end, part in read_ways(ways).items():
                longer[start + end] = longer.get(start + end, 0) + share * part
        found = dict(sorted(longer.items(), key=lambda way: -way[1])[:60])
    joined = {}
    for spelling, share in found.items():
        for way, part in join_vowels(spelling).items():
            joined[way] = joined.get(way, 0) + share * part
    best = sorted(joined.items(), key=lambda way: (-way[1], way[0]))[:MOST]
    return shares({way: share for way, share in best if share >= min(LEAST, best[0][1])})


def read_spellings(file):
    """The words whose spellings we wrote down ourselves. "=" points to another word."""
    lines = [line.split("#")[0].partition(":") for line in Path(file).read_text("utf8").splitlines()]
    table = {normal(word.strip()): ways.strip() for word, _, ways in lines if ways}
    return {word: read_ways(table[normal(ways[1:])] if ways[0] == "=" else ways) for word, ways in table.items()}


class Romanizer:
    """`counts` says how often each Hindi word is used."""

    def __init__(self, table, counts):
        self.table, self.counts, self.known = table, counts, {}

    def ways(self, word):
        """Nothing for an English word that our table doesn't have, as the rules would make "teknoloji" of it."""
        if word not in self.known:
            dotted = self.with_dots(word)
            if word[0] < "\u0900":
                self.known[word] = {word: 1.0}
            elif word in self.table or dotted in self.table:
                self.known[word] = self.table.get(word) or self.table[dotted]
            else:
                self.known[word] = {} if any(vowel in word for vowel in ENGLISH) else by_rule(dotted)
        return self.known[word]

    def with_dots(self, word):
        """Many leave out the dot that makes a j a z, or a d an r. But then somebody else has typed it."""
        for letter, share in ("ज", 0.05), ("ड", 1), ("ढ", 1):
            dotted = normal(re.sub(f"{letter}(?!{DOT})", letter + DOT, word))
            if self.counts.get(dotted, 0) > share * self.counts.get(word, 0):
                word = dotted
        return word
