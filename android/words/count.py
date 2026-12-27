"""Counts words and pairs of words in the corpora: count.py <folder with corpora> <work folder> [language...]

One sentence in a hundred is kept out of the counts and written to *.held-out, to measure with.
"""

import sys
import zlib
from array import array
from collections import Counter, defaultdict
from multiprocessing import Pool
from pathlib import Path

import sources
from languages import LANGUAGES, tokens

START, GAP = -1, -2


class Corpus:
    """All sentences as numbers: a word's number, START or GAP."""

    def __init__(self):
        self.forms, self.ids = [], {}
        self.stream, self.writers, self.starts = array("i"), array("i"), array("i")

    def id(self, form):
        if form not in self.ids:
            self.ids[form] = len(self.forms)
            self.forms.append(form)
        return self.ids[form]

    def read(self, folder, source, language, held_out):
        people = {}
        for writer, text in sources.read(folder, source, language):
            if zlib.crc32(text.encode()) % 100 == 0:
                held_out.write(text + "\n")
                continue
            self.writers.append(people.setdefault(writer, len(people)))
            self.starts.append(len(self.stream))
            self.stream.append(START)
            for token in tokens(text, language):
                if token is None:
                    if self.stream[-1] != START:
                        self.stream.append(START)
                else:
                    self.stream.append(GAP if token == 0 else self.id(token))
        self.starts.append(len(self.stream))


def settle_case(corpus):
    """Which form each form stands for: "The" is "the" at the start of a sentence, but "London" stays."""
    inside = Counter()
    before = START
    for word in corpus.stream:
        if word >= 0 and before != START:
            inside[word] += 1
        before = word
    groups = defaultdict(list)
    for form, word in corpus.ids.items():
        groups[form.lower()].append(word)
    at_start, elsewhere = {}, {}
    for lower, group in groups.items():
        total = sum(inside[w] for w in group)
        usual = max(group, key=lambda w: inside[w]) if total else corpus.id(lower)
        for word in group:
            share = inside[word] / total if total else 0
            elsewhere[word] = word if share >= 0.01 else usual
            at_start[word] = word if corpus.forms[word] == lower and share >= 0.01 or share > 0.5 else usual
    return at_start, elsewhere


class Counts:
    """How often words and pairs came up, and whether more than one person used them."""

    def __init__(self):
        self.by_writer, self.pairs, self.pair_writer = Counter(), Counter(), {}
        self.followed = defaultdict(float)

    def word(self, word, writer):
        self.by_writer[word * 1_000_000 + writer] += 1

    def pair(self, before, word, writer, weight):
        if before == GAP:
            return
        self.followed[before] += weight
        pair = (before + 1) * 10_000_000 + word
        self.pairs[pair] += weight
        if self.pair_writer.setdefault(pair, writer) != writer:
            self.pair_writer[pair] = -1

    def write(self, forms, name):
        score, people = defaultdict(float), Counter()
        for key, n in self.by_writer.items():
            word = key // 1_000_000
            score[word] += n**0.6
            people[word] += 1
        # What only one person used is mostly a mistake.
        with open(f"{name}.words", "w", encoding="utf8") as out:
            for word in sorted(score, key=lambda w: (-score[w], forms[w])):
                if people[word] > 1:
                    print(forms[word], round(score[word], 2), people[word], sep="\t", file=out)
        with open(f"{name}.pairs", "w", encoding="utf8") as out:
            for before, weight in self.followed.items():
                print(forms[before] if before >= 0 else "", "", round(weight, 3), sep="\t", file=out)
            for pair, weight in self.pairs.items():
                if self.pair_writer[pair] == -1:
                    before, word = divmod(pair, 10_000_000)
                    print(forms[before - 1] if before else "", forms[word], round(weight, 3), sep="\t", file=out)


def count(folder, work, source, language):
    name = f"{language}.{source}"
    corpus = Corpus()
    with open(work / f"{name}.held-out", "w", encoding="utf8") as held_out:
        corpus.read(folder, source, language, held_out)
    at_start, elsewhere = settle_case(corpus)
    counts, joined = Counts(), {}

    # A few people wrote most sentences, about the same few names. So the more somebody wrote, the less each
    # sentence of theirs counts.
    wrote = Counter(corpus.writers)
    for i, writer in enumerate(corpus.writers):
        weight = wrote[writer] ** -0.4
        earlier, before = GAP, START
        for word in corpus.stream[corpus.starts[i] : corpus.starts[i + 1]]:
            if word >= 0:
                word = at_start[word] if before == START else elsewhere[word]
                counts.word(word, writer)
                counts.pair(before, word, writer, weight)
                # l' and homme count as l'homme too, because that is what gets suggested.
                if before >= 0 and corpus.forms[before].endswith("'"):
                    whole = joined.get((before, word))
                    if whole is None:
                        whole = joined[before, word] = corpus.id(corpus.forms[before] + corpus.forms[word])
                    counts.word(whole, writer)
                    counts.pair(earlier, whole, writer, weight)
            earlier, before = before, word
    counts.write(corpus.forms, work / name)
    print(name, len(corpus.writers), "sentences", len(corpus.stream), "tokens", len(counts.pairs), "pairs", flush=True)


if __name__ == "__main__":
    folder, work = Path(sys.argv[1]), Path(sys.argv[2])
    work.mkdir(exist_ok=True)
    jobs = [(folder, work, s, l) for l in sys.argv[3:] or LANGUAGES for s in sources.available(folder, l)]
    with Pool(3) as pool:
        pool.starmap(count, jobs, chunksize=1)
