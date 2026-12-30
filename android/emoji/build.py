#!/usr/bin/env python3
"""Turns Unicode's emoji list and CLDR's names and keywords into the small files the keyboard reads.

Both sources are from the Unicode Consortium, under the Unicode License v3. LICENSE-UNICODE.txt has to stay with the
data, also in the app.

- emoji-test.txt, version 18.0: all emoji, their order, groups and skin tones
- CLDR, release-49, common/annotations, common/annotationsDerived and common/main/da.xml: names and keywords

We took only those parts, left out long keywords and those that a search finds anyway, and wrote the rest in another
form. feelings.py, unwanted.py and the text faces in TextFaces.kt are our own.

To make the files again, in this folder:

    mkdir -p data/annotations data/annotationsDerived
    curl -fLo data/emoji-test.txt https://unicode.org/Public/18.0.0/emoji/emoji-test.txt
    cldr=https://raw.githubusercontent.com/unicode-org/cldr/release-49/common
    curl -fLo data/main-da.xml $cldr/main/da.xml
    for l in en es fr de it pt nl sv fi da no pl cs ro tr ru uk el hi_Latn; do
      for d in annotations annotationsDerived; do curl -fLo data/$d/$l.xml $cldr/$d/$l.xml; done
    done
    python3 build.py data ../app/src/main/assets/emoji

Don't commit the downloads. It stops if the skin tones it writes don't give exactly Unicode's own list. It writes:

- list.txt: one emoji of each recent version of Unicode, to notice a new font. Then the groups, and in each line an
  emoji and its forms with skin tones, where * stands for a tone. The second form is for two people with different tones
- names-<language>.txt: the names of the five tones, then for each emoji of the list its name and keywords
- words-<language>.txt: words that surely mean an emoji, for the suggestions. Only for the languages that have those
"""

import re
import sys
import xml.etree.ElementTree as ET
from collections import defaultdict
from pathlib import Path

import feelings
import unwanted

# The file at CLDR, and how the app calls the language.
LANGUAGES = {"no": "nb", "hi_Latn": "hi-Latn"}
LANGUAGES.update({tag: tag for tag in "en es fr de it pt nl sv fi da pl cs ro tr ru uk el".split()})

TONES = "\U0001F3FB\U0001F3FC\U0001F3FD\U0001F3FE\U0001F3FF"
TONE = re.compile(f"[{TONES}]")
VS16 = "\uFE0F"
SLOT = "*"
GROUPS = {
    "Smileys & Emotion": "SMILEYS", "People & Body": "PEOPLE", "Animals & Nature": "ANIMALS",
    "Food & Drink": "FOOD", "Travel & Places": "PLACES", "Activities": "ACTIVITIES",
    "Objects": "OBJECTS", "Symbols": "SYMBOLS", "Flags": "FLAGS",
}
# Every Android we run on has what is older.
FIRST_NEW_VERSION = 14


def plain(emoji):
    return emoji.replace(VS16, "")


class Emoji:
    def __init__(self, text, group, name, version):
        self.text, self.group, self.name, self.version = text, group, name, version
        self.one = self.two = None
        self.variants = {}

    def template(self, slots):
        """The emoji with a `*` for each tone, which must give exactly Unicode's own list."""
        found = {TONE.sub(SLOT, v) for tones, v in self.variants.items() if len(tones) == slots}
        same = {TONE.sub(SLOT, v) for tones, v in self.variants.items() if tones in [(t, t) for t in TONES]}
        if slots == 1 and not found:
            found = same
        if not found:
            return None
        assert len(found) == 1, (self.text, found)
        return found.pop()

    def finish(self):
        self.one, self.two = self.template(1), self.template(2)
        made = {self.one.replace(SLOT, t) for t in TONES} if self.one else set()
        if self.two:
            made |= {self.two.replace(SLOT, a, 1).replace(SLOT, b, 1) for a in TONES for b in TONES if a != b}
        assert made == set(self.variants.values()), self.text


def without_tones(name, known):
    """ "woman: light skin tone, red hair" is a "woman: red hair", and "kiss: person, person, ..." a "kiss"."""
    head, _, details = name.partition(": ")
    rest = ", ".join(detail for detail in details.split(", ") if not detail.endswith("skin tone"))
    whole = f"{head}: {rest}" if rest else head
    return whole if whole in known else head


def read_list(path):
    emoji, by_name, group = [], {}, None
    for line in path.read_text("utf8").splitlines():
        if line.startswith("# group:"):
            group = GROUPS.get(line[8:].strip())
        if "; fully-qualified" not in line or group is None:
            continue
        text = "".join(chr(int(code, 16)) for code in line.split(";")[0].split())
        version, name = re.search(r"E(\d+)\.\d+ (.+)$", line).groups()
        tones = tuple(TONE.findall(text))
        if not tones:
            by_name[name] = Emoji(text, group, name, int(version))
            emoji.append(by_name[name])
        else:
            by_name[without_tones(name, by_name)].variants[tones] = text
    for one in emoji:
        one.finish()
    return emoji


def read_words(folder, tag):
    names, keywords = {}, {}
    # CLDR has no names for flags in Danish, but it has the countries.
    if tag == "da":
        for country in ET.parse(folder / "main-da.xml").iter("territory"):
            code = country.get("type")
            if len(code) == 2 and not country.get("alt"):
                names["".join(chr(0x1F1E6 + ord(letter) - 65) for letter in code)] = f"flag: {country.text}"
    for kind in ("annotations", "annotationsDerived"):
        for entry in ET.parse(folder / kind / f"{tag}.xml").iter("annotation"):
            # The same as in English.
            if entry.text == "↑↑↑":
                continue
            if entry.get("type") == "tts":
                names[entry.get("cp")] = entry.text.strip()
            else:
                keywords[entry.get("cp")] = [word.strip() for word in entry.text.split("|")]
    return names, keywords


def parts(text):
    return [word for word in re.split(r"[^\w+]+", text.lower()) if word]


def needed(name, keywords):
    """Search goes by the start of a word, so "grin" adds nothing to "grinning"."""
    kept = parts(name)
    for keyword in sorted(keywords, key=len, reverse=True):
        # Few people search for a whole phrase, and they are half of the file.
        if len(keyword.split()) > 2:
            continue
        words = [word for word in parts(keyword) if not any(k.startswith(word) for k in kept)]
        if words:
            kept += words
            yield " ".join(words)


def concept(emoji):
    """The same for a runner, a woman running and somebody running to the right."""
    return plain(emoji.text).split("\u200D")[0]


def suggestions(tag, emoji, names, keywords):
    """The words that surely mean an emoji: its name, or a keyword that is also in its short name."""
    found = defaultdict(dict)
    for one in emoji:
        if one.group in ("SYMBOLS", "FLAGS") or concept(one) != plain(one.text):
            continue
        name = names[plain(one.text)].lower()
        in_name = parts(name)
        for word in {name, *(k.lower() for k in keywords.get(plain(one.text), []))}:
            if len(word) < 3 or not re.fullmatch(r"[^\W\d_]+(-[^\W\d_]+)?", word):
                continue
            # "Hund" is in "Hundegesicht".
            joined = tag == "de" and len(word) > 3 and any(n.startswith(word) for n in in_name)
            if len(in_name) <= 3 and (word in in_name or joined or word == name):
                found[word][one.text] = len(in_name) + (word != name)
    feels = feelings.words(tag)
    known = {one.text for one in emoji}
    assert all(e in known for list_ in feels.values() for e in list_), "feelings.py has an unknown emoji"
    clear = {
        word: sorted(options, key=options.get)[:3]
        for word, options in found.items()
        if len(options) <= 4 and word not in unwanted.words(tag)
    }
    return {**clear, **feels}


def main(downloads, assets):
    emoji = read_list(downloads / "emoji-test.txt")
    assets.mkdir(parents=True, exist_ok=True)

    newest = {}
    for one in emoji:
        if one.version >= FIRST_NEW_VERSION:
            newest.setdefault(one.version, one.text)
    lines, group = [" ".join(newest[version] for version in sorted(newest))], None
    for one in emoji:
        if one.group != group:
            group = one.group
            lines.append(f"={group}")
        lines.append("\t".join(filter(None, [one.text, one.one, one.two])))
    (assets / "list.txt").write_text("\n".join(lines) + "\n", "utf8")

    names_in_english, keywords_in_english = read_words(downloads, "en")
    for tag, ours in LANGUAGES.items():
        names, keywords = read_words(downloads, tag)
        rows = [names.get(tone, names_in_english[tone]) for tone in TONES]
        for one in emoji:
            name = names.setdefault(plain(one.text), names_in_english[plain(one.text)])
            rows.append("|".join([name, *needed(name, keywords.get(plain(one.text), []))]))
        (assets / f"names-{ours}.txt").write_text("\n".join(rows) + "\n", "utf8")
        if tag not in feelings.LANGUAGES:
            continue
        words = suggestions(tag, emoji, names, keywords)
        if tag == "hi_Latn":
            # Half of it is English, whose words are looked up as well.
            english = suggestions("en", emoji, names_in_english, keywords_in_english).keys() | unwanted.words("en")
            unneeded = english - feelings.words(tag).keys()
            words = {word: options for word, options in words.items() if word not in unneeded}
        (assets / f"words-{ours}.txt").write_text(
            "".join(f"{word}\t{' '.join(words[word])}\n" for word in sorted(words)), "utf8"
        )
    print(f"{len(emoji)} emoji, {len(LANGUAGES)} languages")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
