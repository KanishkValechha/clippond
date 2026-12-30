"""Writes one language in the form WordList.kt reads. The two describe the same bytes, so change them together.

All numbers are big-endian. A "cost" is -ln(probability) in steps of 1/16.

    "CWL2", then six u32: where the trie starts, how many words, and where the followers, fronts and seen words start,
    and where the seen words end
    accents       26 lines of up to 7 letters each: count byte, then two bytes per letter
    costs         256 x u16: how many words have a cost below 0, 1, 2...  Words are numbered from the most common.
    letters       27 x 27 x 27 bytes: the cost of a letter after two others. 0 is the edge of a word.
    trie          see node()
    followers     for each word number from 0 (the start of a sentence), and then one per word: how many bytes, then
                  varints of (distance to the last word number) * 16 + cost in steps of 0.6
    fronts        a byte that is 1 if words are often made of others, as in German, and 2 if they are spelled by ear, as
                  in Hinglish. A count byte, then the u16 numbers of the words that others are joined to, such as l' in
                  l'homme
    seen          a Bloom filter of more words, too rare to suggest but not mistakes either. See bits_of()
"""

import math
import struct
from collections import defaultdict

from languages import WIDE, fold

STEP = 16
FOLLOWER_STEP = 0.6
MAX_WORDS = 0xC000
MAX_LENGTH = 24
APOSTROPHE = 7
SEEN_BITS = 10
SEEN_HASHES = 6
COMPOUNDS, BY_EAR = 1, 2


def is_front(word):
    return word.endswith("'") and word not in ("po'", "mo'")


def varint(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    out.append(n)
    return bytes(out)


def accents_of(words):
    """Up to seven accented letters for each key, the most common first."""
    seen = [defaultdict(int) for _ in range(26)]
    for word in words:
        for c in word.lower():
            if not "a" <= c <= "z" and c != "'":
                seen[ord(fold(c)[0]) - 97][c] += 1
    return [sorted(s, key=lambda c: (-s[c], c))[:7] for s in seen]


def spelling(word, accents):
    """What makes the word differ from its keys: None if nothing does, else a head byte and its details."""
    marks, at = [], 0
    for c in word.lower():
        if c == "'":
            marks.append(APOSTROPHE << 5 | at)
            continue
        if not "a" <= c <= "z":
            choices = accents[ord(fold(c)[0]) - 97]
            marks.append(choices.index(c) << 5 | at)
        at += len(WIDE.get(c, "x"))
    capitals = [i for i, c in enumerate(word) if c.isupper()]
    if not capitals:
        case, details = 0, b""
    elif capitals == [0]:
        case, details = 1, b""
    elif word.upper() == word and len(word) > 1:
        case, details = 2, b""
    else:
        case, details = 3, varint(sum(1 << i for i in capitals))
    count = min(len(marks), 3)
    return case, count, (bytes([len(marks)]) if count == 3 else b"") + bytes(marks) + details


class Trie:
    def __init__(self):
        self.next, self.records, self.cost = {}, [], 255

    def add(self, keys, record, cost):
        node = self
        node.cost = min(node.cost, cost)
        for key in keys:
            node = node.next.setdefault(key, Trie())
            node.cost = min(node.cost, cost)
        node.records.append(record)


def node(key, trie, only, last):
    """A key press and all words that go on from there, depth first.

    head       bits 0-4 the letter, 5: the last of its siblings, 6: a word ends here, 7: more letters follow
    cost       of the most common word from here on. Only if there are siblings and children
    skip       varint, bytes to the next sibling. Only if one follows and there are children
    records    if a word ends here: [11ccmmhn details] word number, u16.
               cc: 0 small letters, 1 first a capital, 2 all capitals, 3 a varint of bits says which. mm: how many
               marks (accent * 32 + position; accent 7 is an apostrophe), where 3 means that a count follows.
               h: never suggest. n: another record follows. No head byte if there would be nothing in it
    """
    body = bytearray()
    records = sorted(trie.records, key=lambda r: r[1] == (0, 0, b"") and not r[2])
    for i, (number, (case, count, details), hidden) in enumerate(records):
        more = i + 1 < len(records)
        if case or count or hidden or more:
            body.append(0xC0 | case << 4 | count << 2 | hidden << 1 | more)
            body += details
        body += struct.pack(">H", number)
    children = sorted(trie.next)
    for child in children:
        body += node(child, trie.next[child], len(children) == 1, child == children[-1])
    head = bytearray([ord(key) - 97 | last << 5 | bool(records) << 6 | bool(children) << 7])
    if children and not only:
        head.append(trie.cost)
    if children and not last:
        head += varint(len(body))
    return head + body


def letter_costs(words):
    """How usual each letter is after two others, from the words themselves with common ones counting more."""
    pairs, singles, alone = defaultdict(float), defaultdict(float), defaultdict(float)
    for word, share in words:
        weight = share**0.25
        keys = [0, 0] + [ord(k) - 96 for k in fold(word)] + [0]
        for a, b, c in zip(keys, keys[1:], keys[2:]):
            pairs[a, b, c] += weight
            singles[b, c] += weight
            alone[c] += weight
    after_two, after_one, total = defaultdict(float), defaultdict(float), sum(alone.values())
    for (a, b, c), n in pairs.items():
        after_two[a, b] += n
        after_one[b] += n
    scale = total / len(words) / 40
    out = bytearray()
    for a in range(27):
        for b in range(27):
            for c in range(27):
                p1 = (alone[c] + 0.1) / total
                p2 = (singles[b, c] + 5 * scale * p1) / (after_one[b] + 5 * scale)
                p3 = (pairs[a, b, c] + 5 * scale * p2) / (after_two[a, b] + 5 * scale)
                out.append(min(255, round(-math.log(p3) * STEP)))
    return out


def bits_of(word, size):
    """The bits of a word in a Bloom filter of `size` bits, from the FNV-1a hash of its UTF-16 letters."""
    h = 0xCBF29CE484222325
    for c in word:
        h = (h ^ ord(c)) * 0x100000001B3 & 0xFFFFFFFFFFFFFFFF
    first, second = h & 0x7FFFFFFF, h >> 33 | 1
    return [(first + i * second) % size for i in range(SEEN_HASHES)]


def bloom(words):
    bits = bytearray(max(8, (len(words) * SEEN_BITS + 7) // 8))
    for word in words:
        for bit in bits_of(word, len(bits) * 8):
            bits[bit >> 3] |= 1 << (bit & 7)
    return bits


def pack(words, followers, hidden, seen, kind):
    """words: (word, share of all words), the most common first. followers: word or "" -> {word: probability}.
    seen: more words, in small letters. kind: COMPOUNDS, BY_EAR or 0."""
    accents = accents_of(w for w, _ in words)
    number = {w: i for i, (w, _) in enumerate(words)}
    costs = [min(255, max(0, round(-math.log(share) * STEP))) for _, share in words]
    trie = Trie()
    for word, cost in zip(number, costs):
        trie.add(fold(word), (number[word], spelling(word, accents), word in hidden), cost)

    table = bytearray()
    for letters in accents:
        table.append(len(letters))
        for c in letters:
            table += struct.pack(">H", ord(c))
    for cost in range(256):
        table += struct.pack(">H", sum(1 for c in costs if c < cost))
    table += letter_costs(words)

    tree = bytearray()
    for child in sorted(trie.next):
        tree += node(child, trie.next[child], False, child == max(trie.next))

    lists = bytearray()
    for word in [""] + [w for w, _ in words]:
        entries, last = bytearray(), -1
        for n, p in sorted((number[w], p) for w, p in followers.get(word, {}).items()):
            entries += varint((n - last - 1) * 16 + min(15, round(-math.log(p) / FOLLOWER_STEP)))
            last = n
        lists += varint(len(entries)) + entries

    fronts = [number[w] for w in number if is_front(w)]
    fronts = struct.pack(">BB", kind, len(fronts)) + b"".join(struct.pack(">H", n) for n in fronts)
    parts = [table, tree, lists, fronts, bloom(seen)]
    at, starts = 4 + 6 * 4, []
    for part in parts:
        starts.append(at)
        at += len(part)
    head = b"CWL2" + struct.pack(">6I", starts[1], len(words), starts[2], starts[3], starts[4], at)
    return head + b"".join(parts), [len(part) for part in parts]
