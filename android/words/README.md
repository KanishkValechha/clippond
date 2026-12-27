# The keyboard's words

This folder makes the word lists in `app/src/main/assets/words`, one file for each language. They hold words, how often each is used, which words follow each other and which letters do. They hold no sentences.

- `count.py` counts words and pairs in the corpora. `languages.py` knows how each language cuts and spells its words, and `sources.py` reads the files
- `build.py` picks the words and `pack.py` writes them. The format is described at the top of `pack.py`, and `WordList.kt` reads it: change the two together, and rebuild every list
- `extra/` has our own words, written by us: `[4000]` means "about as common as the 4000th word", `[keep]` keeps a word that looks like a mistake, `[drop]` leaves one out
- `hidden.txt` has the slurs and vulgar words that are known but never suggested, as hashes. To add some, type them into `python3 build.py --hash`
- `held-out/` has 120 sentences a language for the tests. The app doesn't contain them

## Sources

| Source | Languages | Licence | What it gives |
| --- | --- | --- | --- |
| [Tatoeba](https://tatoeba.org), by its contributors | all six | [CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/) | words, pairs, `held-out/` |
| [Global Voices](https://globalvoices.org), by its authors and translators, from [OPUS](https://opus.nlpl.eu/legacy/GlobalVoices.php) v2018q4 | all six | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) | words, pairs |
| [Common Voice](https://github.com/common-voice/common-voice/tree/main/server/data), the sentences collected for it | all six | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | words, pairs |
| Wikinews in [German](https://de.wikinews.org), [Spanish](https://es.wikinews.org), [Italian](https://it.wikinews.org) and [Portuguese](https://pt.wikinews.org), by its contributors | de, es, it, pt | [CC BY 2.5](https://creativecommons.org/licenses/by/2.5/), newer texts [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | words, pairs |
| [SCOWL](http://wordlist.aspell.net) 2020.12.07, by Kevin Atkinson and others | en | [its own notice](SCOWL-Copyright.txt), which has to go with the app | whether an English word is spelled right |

We changed all of it: counted, weighed, merged, filtered, and added words of our own.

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

## How the engine works

It weighs two things for every word: how well the touches fit it, and how likely it is after the words before. Both are costs, -ln of a probability, so they add up. The code is our own. The ideas are from:

- M. Kernighan, K. Church, W. Gale, 1990, *A Spelling Correction Program Based on a Noisy Channel Model*
- F. Damerau, 1964, *A technique for computer detection and correction of spelling errors*, and V. Levenshtein, 1966, for counting mistakes
- J. Goodman, G. Venolia, K. Steury, C. Parker, 2002, *Language modeling for soft keyboards*, for touch positions
- P.-O. Kristensson, S. Zhai, 2004, *SHARK²: A Large Vocabulary Shorthand Writing System for Pen-based Computers*, for swiping
- D. MacKay, L. Bauman Peto, 1995, *A hierarchical Dirichlet language model*, for pairs that are rare
- B. Bloom, 1970, *Space/time trade-offs in hash coding with allowable errors*, for the words that are known but not listed
