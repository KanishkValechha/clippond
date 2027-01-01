"""Makes the word list for Hinglish: build_hinglish.py <folder with corpora> <work folder of count.py> [<file to write>]

Open text in Hinglish is rare, but there is Hindi in its own letters. So this counts that, and then spells each word in
the ways people do in Latin letters, see hinglish/. The app uses the result together with the English list.
"""

import codecs
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

import build
import pack
import sources
from hinglish import verbs
from hinglish.romanize import Romanizer, normal, read_spellings
from languages import fold

HERE = Path(__file__).parent
TAG = "hi-Latn"
WORDS = 40_000

TOKEN = re.compile(r"[\u0900-\u0963\u0970-\u097F]+|[A-Za-z]+(?:'[A-Za-z]+)?|[0-9\u0966-\u096F]+|[.!?…:;\"“”„«»()।॥\n|]")
DIGITS = re.compile("[0-9\u0966-\u096F]")
# Some transcripts have an l for the line that ends a sentence in Hindi.
END = set(".!?…:;\"“”„«»()।॥\n|l")

# How much a word of each source counts. The transcripts are by far the largest, and spoken.
WEIGHTS = {"tatoeba": 1, "gv": 0.35, "spring": 0.3}

# The transcripts are of conversations, in which people may say private things. So a word or pair counts only if it came
# up this often and in this many conversations.
USES, CONVERSATIONS = 5, 3

# Nobody speaks of them as often as Tatoeba does.
TATOEBA_NAMES = {"टॉम", "मैरी", "सामी"}

# A telephone number may be said in words.
NUMBERS = set(normal("""
    शून्य एक दो तीन चार पांच छह छः छे सात आठ नौ दस ग्यारह बारह तेरह चौदह पंद्रह सोलह सत्रह अठारह उन्नीस बीस तीस चालीस पचास साठ
    सत्तर अस्सी नब्बे सौ हजार हज़ार लाख करोड़ इक्कीस बाईस तेईस चौबीस पच्चीस छब्बीस सत्ताईस अट्ठाईस अठाईस उनतीस इकतीस बत्तीस
    तैंतीस चौंतीस पैंतीस छत्तीस सैंतीस अड़तीस इकतालीस बयालीस तैंतालीस चवालीस पैंतालीस छियालीस सैंतालीस अड़तालीस इक्यावन बावन
    तिरपन चौवन पचपन छप्पन सत्तावन अट्ठावन बासठ तिरसठ चौंसठ पैंसठ सड़सठ अड़सठ पचहत्तर पचासी पंचानवे निन्यानवे
    जीरो ज़ीरो वन टू थ्री फोर फाइव सिक्स सेवन एट नाइन टेन ट्वेंटी थर्टी फोर्टी फिफ्टी डबल ट्रिपल
    zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen
    eighteen nineteen twenty thirty forty fifty sixty seventy eighty ninety hundred thousand double triple
""").split())

# What comes before one of these is somebody's first name.
SURNAMES = set(normal("""
    सिंह कुमार कुमारी शर्मा वर्मा गुप्ता यादव खान ख़ान पटेल जैन मिश्रा तिवारी पांडे पांडेय दुबे त्रिपाठी शुक्ला श्रीवास्तव चौहान
    चौधरी ठाकुर राजपूत अग्रवाल बंसल गोयल मित्तल मेहता शाह जोशी कपूर खन्ना मल्होत्रा चोपड़ा अरोड़ा भाटिया रेड्डी अय्यर नायर राव
    पिल्लई मेनन दास घोष बोस बनर्जी चटर्जी मुखर्जी सेन पाटिल देशमुख कुलकर्णी शिंदे पवार ठाकरे मोदी गांधी गाँधी नेहरू बच्चन कोहली
    धोनी तेंदुलकर अंसारी अहमद हुसैन शेख सिद्दीकी मलिक भट्ट सक्सेना सैनी रावत नेगी बिष्ट भाई बेन देवी
""").split())

# English writes a word this much more often with a capital: "India", "Monday". But if it is this much more common here,
# it is another word: "jo", "kal".
CAPITAL = 10
OTHER_WORD = 25


# The share of a word that is only in our own lists.
RARE = 3e-6


class Counts:
    """Words and pairs. "" stands before the first word of a sentence, and nothing before a word that follows a gap."""

    def __init__(self):
        self.words, self.pairs = Counter(), Counter()

    def add(self, text):
        before = ""
        for token in TOKEN.findall(normal(text)):
            if token in END:
                before = ""
                continue
            word = token.lower()
            if DIGITS.match(word) or word in TATOEBA_NAMES:
                before = None
                continue
            self.words[word] += 1
            if before is not None and word not in SURNAMES and not (before in NUMBERS and word in NUMBERS):
                self.pairs[before, word] += 1
            before = word

    def add_all(self, other, weight):
        for mine, theirs in (self.words, other.words), (self.pairs, other.pairs):
            for key, n in theirs.items():
                mine[key] += n * weight


def read_spring(folder):
    """The transcripts, without what only a few conversations have."""
    talks = defaultdict(Counts)
    for part in ("train", "dev", "eval"):
        # Each line names an utterance and its recording, which has one side of a conversation.
        recording = dict(line.split()[:2] for line in open(folder / "spring" / part / "segments", encoding="utf8"))
        for line in open(folder / "spring" / part / "text", encoding="utf8"):
            utterance, *text = line.split(None, 1)
            if not text or utterance not in recording:
                continue
            talk = re.sub("_(Left|Right)$", "", recording[utterance])
            # Noises are in brackets.
            talks[talk].add(re.sub(r"\[[^\]]*\]|<[^>]*>", " ", text[0]))
    kept = Counts()
    for name in ("words", "pairs"):
        uses, found = Counter(), Counter()
        for talk in talks.values():
            uses.update(getattr(talk, name))
            found.update(getattr(talk, name).keys())
        getattr(kept, name).update({k: n for k, n in uses.items() if n >= USES and found[k] >= CONVERSATIONS})
    return kept


def count(folder):
    counts = Counts()
    for source, weight in WEIGHTS.items():
        if source == "spring":
            found = read_spring(folder)
        else:
            found = Counts()
            for _, text in sources.read(folder, source, "hi"):
                found.add(text)
        print(source, sum(found.words.values()), "words,", len(found.words), "different", flush=True)
        counts.add_all(found, weight)
    for form, n in verbs.forms(counts.words).items():
        counts.words[normal(form)] = max(counts.words[normal(form)], n)
    return counts


def names(work, extra, keep, shares):
    """The words to write with a capital, by their small letters."""
    english, _ = build.read_words(work, "en")
    if not english:
        sys.exit(f"count.py hasn't counted English in {work}, and without it names get no capitals")
    found = {}
    for word, share in english.items():
        small = word.lower()
        if word != small and share > max(2e-6, CAPITAL * english.get(small, 0), shares.get(small, 0) / OTHER_WORD):
            found[small] = word
    found.update((word.lower(), word) for word in extra if word != word.lower())
    return {small: word for small, word in found.items() if small not in extra and small not in keep}


def spell(counts, romanizer):
    """Everything in Latin letters. A pair of words becomes a pair of each of their spellings."""
    shares, pairs, totals = defaultdict(float), defaultdict(lambda: defaultdict(float)), defaultdict(float)
    for word, n in counts.words.items():
        for spelling, share in romanizer.ways(word).items():
            shares[spelling] += n * share
    for (before, word), n in counts.pairs.items():
        for first, share in romanizer.ways(before).items() if before else [("", 1)]:
            totals[first] += n * share
            for second, part in romanizer.ways(word).items():
                pairs[first][second] += n * share * part
    everything = sum(shares.values())
    return {word: n / everything for word, n in shares.items()}, pairs, totals


def write_names(shares, pairs, totals, names):
    """Gives names their capital, and leaves out what was said about two of them, as that may be about a real person."""
    for small in names.keys() & shares.keys():
        shares[names[small]] = shares.get(names[small], 0) + shares.pop(small)
    named, sums = defaultdict(lambda: defaultdict(float)), defaultdict(float)
    for before, after in pairs.items():
        for word, n in after.items():
            if not (before in names and word in names):
                named[names.get(before, before)][names.get(word, word)] += n
    for before, n in totals.items():
        sums[names.get(before, before)] += n
    return named, sums


def read_hidden(words, keep):
    """The vulgar words of both languages. "sex" and "ho" are hidden in the English list, but one of them is Hindi."""
    lines = (HERE / "hinglish/hidden.txt").read_text().splitlines()
    ours = codecs.decode(" ".join(line for line in lines if not line.startswith("#")), "rot13").split()
    return set(ours) | build.read_hidden("en", words) - keep


def add_phrases(pairs, totals, shares):
    """What people write in chats, as nobody does in the corpora. Each phrase counts as if it came up twice."""
    for phrase in re.split(r"[.\n]+", re.sub("#.*", "", (HERE / "hinglish/phrases.txt").read_text("utf8"))):
        before = ""
        for word in phrase.split():
            shares.setdefault(word, RARE)
            totals[before] += 2
            pairs[before][word] += 2
            before = word


def main(folder, work):
    counts = count(folder)
    romanizer = Romanizer(read_spellings(HERE / "hinglish/spellings.txt"), counts.words)
    shares, pairs, totals = spell(counts, romanizer)
    extra, drop, keep = build.read_extra(TAG, shares)
    pairs, totals = write_names(shares, pairs, totals, names(work, extra, keep, shares))
    for word, share in extra.items():
        shares[word] = max(shares.get(word, 0), share)
    add_phrases(pairs, totals, shares)
    hidden = read_hidden(shares, keep)
    # Left out, they could be learned and suggested.
    for word in hidden:
        shares[word] = max(shares.get(word, 0), RARE)
    wanted = {w: share for w, share in shares.items() if w not in drop and 0 < len(fold(w) or "") <= pack.MAX_LENGTH}
    words = sorted(wanted.items(), key=lambda word: (-word[1], word[0]))
    listed, seen = words[:WORDS], [word for word, _ in words[WORDS : WORDS + build.SEEN]]
    assert hidden <= dict(listed).keys(), "a hidden word is missing"
    followers = build.choose_followers(pairs, totals, shares, dict(listed))
    data, sizes = pack.pack(listed, followers, hidden, seen, pack.BY_EAR)
    out = Path(sys.argv[3]) if len(sys.argv) > 3 else build.ASSETS / f"{TAG}.bin"
    out.write_bytes(data)
    print(f"{TAG}: {len(listed)} words of {len(wanted)}, {len(seen)} seen, {len(data)} bytes, parts {sizes}")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
