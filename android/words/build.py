"""Makes the word lists of the app from the counts: build.py <folder with corpora> <work folder> [language...]"""

import hashlib
import math
import sys
from collections import defaultdict
from multiprocessing import Pool
from pathlib import Path

import pack
import sources
from languages import ELISION, LANGUAGES, fold

HERE = Path(__file__).parent
ASSETS = HERE.parent / "app/src/main/assets/words"

WORDS = 49_000
FOLLOWERS = 55_000
SEEN = 60_000

# How many times a word has to be followed before that says as much as the words alone.
PRIOR = 1.5

LETTERS_ALONE = {"en": "aI", "de": "", "fr": "aàyôA", "es": "aeouy", "it": "aeioèE", "pt": "aeoàéóE"}

# A spelling that has another one on the same keys and is this much rarer is a mistake, such as "dont" or "cafe".
RARE_VARIANT = 0.04

# So much more usual in another language that it is only a quote in this one.
FOREIGN = 60

# "May" is a word of its own beside "may", but "Works" isn't one beside "works".
RARE_CASE = 0.15


def read_words(work, language):
    """Every word's share of what is written, over all sources, and in how many sources it is."""
    shares, found = defaultdict(float), defaultdict(int)
    weights = 0
    for source, (_, _, weight) in sources.SOURCES.items():
        file = work / f"{language}.{source}.words"
        if not file.exists():
            continue
        lines = [line.rstrip("\n").split("\t") for line in open(file, encoding="utf8")]
        total = sum(float(score) for word, score, _ in lines if "'" not in word[:-1] or language == "en")
        weights += weight
        for word, score, people in lines:
            shares[word] += weight * float(score) / total
            found[word] += 1 if int(people) < 4 else 2
    return {word: share / weights for word, share in shares.items()}, found


def read_extra(language, shares):
    """Our own lists: words that the corpora lack, under the rank that they should have about."""
    ranked = sorted(shares.values(), reverse=True)
    extra, drop, keep, share = {}, set(), set(), 0
    for name in ("shared", language):
        for line in open(HERE / "extra" / f"{name}.txt", encoding="utf8"):
            line = line.split("#")[0].strip()
            if line.startswith("["):
                section = line.strip("[]")
                share = ranked[int(section)] if section.isdigit() else section
            elif share == "drop":
                drop.update(line.split())
            elif share == "keep":
                keep.update(line.split())
            elif line:
                extra.update((word, max(share, extra.get(word, 0))) for word in line.split())
    return extra, drop, keep


def read_hidden(language, words):
    """Words that are known but never suggested. They are kept as hashes, so that nobody has to read them here."""
    section = (HERE / "hidden.txt").read_text().split(f"[{language}]")[1].split("[")[0]
    hashes = set(section.split())
    return {word for word in words if hidden_hash(word) in hashes}


def hidden_hash(word):
    return hashlib.sha256(word.lower().encode()).hexdigest()[:12]


def read_spellings(folder):
    """Every English word up to the size that a large dictionary has."""
    known = set()
    for file in (folder / "scowl").glob("**/final/*"):
        if file.suffix[1:].isdigit() and int(file.suffix[1:]) <= 80:
            known.update(file.read_text(encoding="iso-8859-1").split())
    return known


def is_lazy(word, group):
    """Whether it may be another word of the group without its marks: "cafe" for "café", "grösser" for "größer"."""
    return word == fold(word) or "ss" in word and word.replace("ss", "ß") in group


def read_foreign(work, language):
    """Words that are much more usual in another of the languages: quotes, as the English "the" is in all of them."""
    foreign = defaultdict(float)
    for other in LANGUAGES:
        if other != language:
            for word, share in read_words(work, other)[0].items():
                if share > FOREIGN * 1e-6:
                    foreign[word] = max(foreign[word], share)
    return foreign


def is_rare_case(word, group, shares, language):
    """Whether the word is nearly always written with other capitals: "Works" and "One" are only in titles."""
    alike = sum(shares[w] for w in group if w.lower() == word.lower())
    return shares[word] < alike * (0.02 if language == "de" else RARE_CASE)


def is_known_front(word, share):
    return pack.is_front(word) and word.islower() and share > 2e-5


def choose(language, shares, found, extra, drop, keep, spellings, foreign):
    wanted = {}
    groups = defaultdict(list)
    for word, share in shares.items():
        keys = fold(word)
        if keys and len(keys) <= pack.MAX_LENGTH and word not in drop:
            groups[keys].append(word)
    for keys, group in groups.items():
        best = max(shares[w] for w in group)
        for word in group:
            share = shares[word]
            if is_known_front(word, share):
                wanted[word] = share
                continue
            if word.endswith("'") and pack.is_front(word):
                continue
            if word not in keep and is_rare_case(word, group, shares, language):
                continue
            if word not in keep and word not in extra:
                if len(keys) == 1 and word not in LETTERS_ALONE[language]:
                    continue
                if share < best * (RARE_VARIANT if is_lazy(word, group) else 0.004):
                    continue
                if spellings and not spelled(word, spellings) and (word.islower() or found[word] < 4):
                    continue
                if found[word] < 2 or foreign.get(word, 0) > share * FOREIGN:
                    continue
            wanted[word] = share
    return wanted


def choose_seen(language, shares, drop, wanted, spellings):
    """Words that are left out of the list, but that nobody should be corrected for. In small letters."""
    known = {w.lower() for w in wanted}
    mistakes = {w.lower() for w in drop}
    seen = defaultdict(float)
    for word, share in shares.items():
        small = word.lower()
        if small in known or small in mistakes or not fold(word) or len(word) > pack.MAX_LENGTH or len(word) < 3:
            continue
        if word.endswith("'") or is_joined(word, language):
            continue
        if spellings and word.islower() and not spelled(word, spellings):
            continue
        seen[small] += share
    return sorted(seen, key=lambda w: (-seen[w], w))[:SEEN]


def is_joined(word, language):
    return language in ELISION and "'" in word


def spelled(word, spellings):
    return word in spellings or word.lower() in spellings or word.endswith("'s") and word[:-2] in spellings


def read_pairs(work, language, shares):
    """before -> {word: how often}, and how often anything came after `before`, in sentences of Tatoeba's size."""
    pairs, totals = defaultdict(lambda: defaultdict(float)), defaultdict(float)
    for source, (_, _, weight) in sources.SOURCES.items():
        file = work / f"{language}.{source}.pairs"
        if not file.exists():
            continue
        lines = [line.rstrip("\n").split("\t") for line in open(file, encoding="utf8")]
        size = sum(float(n) for _, word, n in lines if not word)
        largest = size if source == "tatoeba" else largest
        scale = weight * min(1, largest / size)
        for before, word, n in lines:
            if before and before not in shares:
                continue
            if not word:
                totals[before] += float(n) * scale
            elif word in shares:
                pairs[before][word] += float(n) * scale
    return pairs, totals


def damp_names(pairs, shares):
    """Tatoeba is full of Tom and Mary. The shares have that evened out, so make the pairs agree with them."""
    seen = defaultdict(float)
    for after in pairs.values():
        for word, n in after.items():
            seen[word] += n
    everything = sum(seen.values())
    for after in pairs.values():
        for word in after:
            if word[0].isupper():
                after[word] *= min(1, shares[word] / (seen[word] / everything))


def choose_followers(pairs, totals, shares, wanted):
    """The pairs that say most beyond what the words say alone."""
    scored = []
    for before, after in pairs.items():
        if before not in wanted and before:
            continue
        for word, n in after.items():
            if word in wanted and not word.endswith("'"):
                p = (n + PRIOR * shares[word]) / (totals[before] + PRIOR)
                gain = n * math.log(p / shares[word])
                if gain > 0:
                    scored.append((gain, before, word, p))
    scored.sort(reverse=True)
    followers = defaultdict(dict)
    for _, before, word, p in scored[:FOLLOWERS]:
        followers[before][word] = p
    return followers


def build(folder, work, language):
    shares, found = read_words(work, language)
    extra, drop, keep = read_extra(language, shares)
    spellings = read_spellings(folder) if language == "en" else None
    for word, share in extra.items():
        shares[word] = max(shares.get(word, 0), share)
    wanted = choose(language, shares, found, extra, drop, keep, spellings, read_foreign(work, language))
    words = sorted(wanted.items(), key=lambda w: (-w[1], w[0]))[:WORDS]
    pairs, totals = read_pairs(work, language, shares)
    damp_names(pairs, shares)
    followers = choose_followers(pairs, totals, shares, dict(words))
    seen = choose_seen(language, shares, drop, dict(words), spellings)
    kind = pack.COMPOUNDS if language == "de" else 0
    data, sizes = pack.pack(words, followers, read_hidden(language, wanted), seen, kind)
    ASSETS.mkdir(parents=True, exist_ok=True)
    # In one step, as somebody may be building the app.
    new = work / f"{language}.bin"
    new.write_bytes(data)
    new.replace(ASSETS / new.name)
    print(f"{language}: {len(words)} words of {len(wanted)}, {len(seen)} seen, {len(data)} bytes, parts {sizes}", flush=True)


if __name__ == "__main__":
    if sys.argv[1] == "--hash":
        print("\n".join(sorted({hidden_hash(word) for word in sys.stdin.read().split()})))
        sys.exit()
    folder, work = Path(sys.argv[1]), Path(sys.argv[2])
    with Pool(3) as pool:
        pool.starmap(build, [(folder, work, language) for language in sys.argv[3:] or LANGUAGES], chunksize=1)
