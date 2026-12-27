"""What the scripts need to know about each language: how its words are cut and spelled."""

import re
import unicodedata

LANGUAGES = ["en", "de", "fr", "es", "it", "pt"]

# French and Italian put short words in front with an apostrophe: l'homme, dell'acqua. Each half is a word of
# its own in the list, except where the whole is one word.
ELISION = {
    "fr": re.compile(r"(?:[cdjlmnst]|qu|jusqu|lorsqu|puisqu|quoiqu)'(?=\w)", re.I),
    "it": re.compile(r"\w+'(?=\w)", re.I),
}
WHOLE = {"aujourd'hui", "quelqu'un", "quelqu'une", "d'accord", "presqu'île", "prud'homme"}

TOKEN = re.compile(r"[^\W\d_]+(?:'[^\W\d_]+)*'?|\d+|[.!?…:;\"“”„«»()\n]")
END = set(".!?…:;\"“”„«»()\n")

# Two letters on the keyboard, one in the word.
WIDE = {"œ": "oe", "æ": "ae", "ß": "ss"}


def fold(word):
    """The keys that spell the word: lower case without accents or apostrophes. None if a-z are not enough."""
    keys = []
    for c in word.lower():
        if c == "'":
            continue
        base = WIDE.get(c) or unicodedata.normalize("NFD", c)[0]
        if not all("a" <= b <= "z" for b in base):
            return None
        keys.append(base)
    return "".join(keys)


def cut(token, language):
    """The parts of a token, so l' and homme for l'homme."""
    rule = ELISION.get(language)
    if not rule or token.lower() in WHOLE:
        return [token]
    head = rule.match(token)
    return [token[: head.end()], token[head.end() :]] if head else [token]


def tokens(text, language):
    """Words of a sentence, with None where another sentence or quote starts and 0 where a number was."""
    text = unicodedata.normalize("NFC", text).replace("’", "'").replace("ʼ", "'")
    for token in TOKEN.findall(text):
        if token in END:
            yield None
        elif token[0].isdigit():
            yield 0
        else:
            # A closing quotation mark looks like an apostrophe, but only a few words end in one.
            if token.endswith("'") and token.lower() not in ("po'", "mo'", "di'", "fa'", "va'", "sta'", "da'"):
                token = token[:-1]
            yield from cut(token, language)
