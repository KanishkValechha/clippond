# The keyboard's words

This folder makes the word lists in `app/src/main/assets/words`, one file for each language. They hold words, how often each is used, which words follow each other and which letters do. They hold no sentences.

- `count.py` counts words and pairs in the corpora. `languages.py` knows how each language cuts and spells its words, and `sources.py` reads the files
- `build.py` picks the words and `pack.py` writes them. The format is described at the top of `pack.py`, and `WordList.kt` reads it: change the two together, and rebuild every list
- `extra/` has our own words, written by us: `[4000]` means "about as common as the 4000th word", `[keep]` keeps a word that looks like a mistake, `[drop]` leaves one out
- `hidden.txt` has the slurs and vulgar words that are known but never suggested, as hashes. To add some, type them into `python3 build.py --hash`
- `build_hinglish.py` and `hinglish/` make the list for Hinglish, see below
- `held-out/` has 120 sentences a language for the tests, and 200 of our own in Hinglish. The app doesn't contain them

## Sources

| Source | Languages | Licence | What it gives |
| --- | --- | --- | --- |
| [Tatoeba](https://tatoeba.org), by its contributors | all six, Hindi | [CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/) | words, pairs, `held-out/` |
| [Global Voices](https://globalvoices.org), by its authors and translators, from [OPUS](https://opus.nlpl.eu/legacy/GlobalVoices.php) v2018q4 | all six, Hindi | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) | words, pairs |
| [Common Voice](https://github.com/common-voice/common-voice/tree/main/server/data), the sentences collected for it | all six | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | words, pairs |
| Wikinews in [German](https://de.wikinews.org), [Spanish](https://es.wikinews.org), [Italian](https://it.wikinews.org) and [Portuguese](https://pt.wikinews.org), by its contributors | de, es, it, pt | [CC BY 2.5](https://creativecommons.org/licenses/by/2.5/), newer texts [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | words, pairs |
| [SPRING-INX](https://asr.iitm.ac.in/dataset), by [SPRING Lab](https://asr.iitm.ac.in), IIT Madras, funded by the Ministry of Electronics and Information Technology, Government of India | Hindi | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | words and pairs of its transcripts |
| [SCOWL](http://wordlist.aspell.net) 2020.12.07, by Kevin Atkinson and others | en | [its own notice](SCOWL-Copyright.txt), which has to go with the app | whether an English word is spelled right |

We changed all of it: counted, weighed, merged, filtered, turned Hindi into Latin letters, and added words of our own. The sources are provided as is, without warranties, see their licences, and none of their authors endorses this app. The app shows this in `Word data.txt` among its licences. The word lists are made from these sources, so whoever passes the lists on has to keep these notices with them. The project's MIT licence covers only what we wrote.

OPUS asks to name J. Tiedemann, 2012, *Parallel Data, Tools and Interfaces in OPUS*, LREC 2012.

Left out on purpose: French Wikinews (CC BY-SA), Europarl (no clear licence), and the words or layouts of any other keyboard or spelling checker.

## Building

The corpora are about 250 MB and don't belong in the repository. Put them in one folder like this, with `<l>` for en, de, fr, es, it and pt, and `<lll>` for eng, deu, fra, spa, ita and por:

| File | From |
| --- | --- |
| `tatoeba/<l>.tsv.bz2` | `https://downloads.tatoeba.org/exports/per_language/<lll>/<lll>_sentences_detailed.tsv.bz2` |
| `gv/<l>.txt.gz` | `https://object.pouta.csc.fi/OPUS-GlobalVoices/v2018q4/mono/<l>.txt.gz` |
| `cv/<l>.txt` | `https://raw.githubusercontent.com/common-voice/common-voice/main/server/data/<l>/sentence-collector.txt` |
| `news/<l>.xml.bz2` | `https://dumps.wikimedia.org/<l>wikinews/latest/<l>wikinews-latest-pages-articles.xml.bz2`, not for en and fr |
| `scowl/`, unpacked | `https://downloads.sourceforge.net/wordlist/scowl-2020.12.07.tar.gz` |

```sh
python3 count.py <corpora> <work>    # some minutes, only needed again for new corpora or other rules for cutting words
python3 build.py <corpora> <work>    # seconds
```

Python 3.9 or later is enough. The same corpora give the same bytes. Tatoeba and Wikinews grow, so a later download gives slightly other lists.

`count.py` keeps one sentence in a hundred out of the counts and writes it to `<work>/*.held-out`. `held-out/` is a small sample of those from Tatoeba, with the author's name beside each.

## Hinglish

There is little open text in Hinglish, but enough in Hindi. So `build_hinglish.py` counts Hindi in its own letters and then spells each word in the ways people do in Latin letters. Hindi in Latin letters has no right spelling, so the list has several of a word, with how common each is. The app uses the list together with the English one, and the engine treats it a little differently, see `isSpelledByEar`.

- `hinglish/spellings.txt` has the common words and how people spell them, by our own judgement: `नहीं: nahi 52, nhi 24`. `romanize.py` has rules for all others, and `verbs.py` makes the forms of verbs
- `hinglish/phrases.txt` has short phrases of chats, for the next words. We wrote them
- `hinglish/hidden.txt` has the vulgar words, in ROT13 so that nobody has to read them
- `extra/hi-Latn.txt` is like the others there. Its `[keep]` has words that stay small although they are names in English, such as lena

SPRING-INX has transcripts of recorded conversations and monologues, mostly staged, in which people may still say private things. So a word or a pair of words counts only if it came up at least five times in at least three recordings. Pairs of two numbers are left out, and so are those of two known names or with a common surname at the end.

| File | From |
| --- | --- |
| `tatoeba/hi.tsv.bz2`, `gv/hi.txt.gz` | as above, with `hin` and `hi` |
| `spring/<part>/text` and `segments`, for train, dev and eval | `https://asr.iitm.ac.in/SPRING_INX/data/SPRING_INX_Hindi_R1/<part>/`. The same files are in the archive that their page links to, after 27 GB of sound |

```sh
python3 build_hinglish.py <corpora> <work>    # seconds, once count.py has run for English
```

## How the engine works

It weighs two things for every word: how well the touches fit it, and how likely it is after the words before. Both are costs, -ln of a probability, so they add up. The code is our own. The ideas are from:

- M. Kernighan, K. Church, W. Gale, 1990, *A Spelling Correction Program Based on a Noisy Channel Model*
- F. Damerau, 1964, *A technique for computer detection and correction of spelling errors*, and V. Levenshtein, 1966, for counting mistakes
- J. Goodman, G. Venolia, K. Steury, C. Parker, 2002, *Language modeling for soft keyboards*, for touch positions
- P.-O. Kristensson, S. Zhai, 2004, *SHARK²: A Large Vocabulary Shorthand Writing System for Pen-based Computers*, for swiping
- D. MacKay, L. Bauman Peto, 1995, *A hierarchical Dirichlet language model*, for pairs that are rare
- B. Bloom, 1970, *Space/time trade-offs in hash coding with allowable errors*, for the words that are known but not listed
