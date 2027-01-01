# The words of 查词

The English ones first; the [Japanese](#the-japanese-words) and the [Chinese](#the-chinese-words) are below.

`build.py` makes `plugins/dictionary/data/words.bin` from [ECDICT](https://github.com/skywind3000/ECDICT) (MIT, its
license is `plugins/dictionary/LICENSE-ECDICT`) and `extra.txt`, which is ours. It needs Python and nothing else.

```sh
curl -LO https://raw.githubusercontent.com/skywind3000/ECDICT/master/ecdict.csv   # 63 MB; not kept here
python -I tools/words/build.py ecdict.csv
python -I tools/words/build.py ecdict.csv --say "went, look up"                   # shows, and writes nothing
cargo test -p dictionary --lib words
```

The file that is kept was made from an `ecdict.csv` with SHA-256
`d1ecbdf9ee2b920afb6f430ca6b6bb9f559588cf0dff86e04bd255f9390843cc`. The same table makes the same bytes, with the same
zlib: that was 1.2.12, of Python 3.11 on Windows. Another zlib may pack the same text otherwise.

## What is kept

The limit is 4,000,000 bytes. The words are taken in this order, a group at a time, until one does not fit:

| | | words |
| --- | --- | --- |
| 0 | in a test (`tag`), in Oxford's 3000, with Collins' stars, or in `extra.txt` | 19,619 |
| 1 | with a rank in the BNC or in the contemporary corpus | 39,730 |
| 2 | phrases of 2 to 6 words, each word among the 8,000 commonest or a form of one | 44,591 |
| 3 | words made of common ones, words of computing, and its phrases of up to 4 common words | 74,781 |
| 4 | forms of the words above, most of which a rule finds and which then take no room | 31,333 |
| 5 | phrases of 2 to 4 words, each among the 20,000 commonest | 9,917 |
| 6 | phrases of computing with a rarer word | left out |
| 7… | other words that have a sound and a part of speech, the short ones first | left out |

That is 187,615 records, 80,519 of them phrases, in 69 blocks and 3,955,030 bytes.

Single names, ECDICT's 42,000 meanings gathered from the net, and the lists of medicine, chemistry, law and trade are never
taken, unless the word is in one of the first two groups.

A form is not an entry: `went` only says `go`. Where the form is a word too, the commoner of the two comes first: `left` is
左边的 and then `leave 的过去式`, and `saw` is `see` and then the tool. Regular forms are found by rule (`guesses`, here and
in `words.rs`: the two must stay the same), and one that the rule would get wrong has a record of its own.

Some of what ECDICT says is dropped: what a command of DOS does, where the word means something else as well; a meaning in
which a character was lost; and the word it takes a name or another word for a form of, as `sled` for one of `sle`
(`unrelated`). Its `j` for `u` is put right (`said`). `what_the_source_has_wrong_is_put_right` in `words.rs` has examples.

`sample.txt` and `sample-2.txt` are lists to measure with; the test prints what is missing.

## The Japanese words

`japanese.py` makes `plugins/dictionary/data/japanese.bin`, a file of the same form. It needs a folder with these, none of
which is kept here:

| file | from | SHA-256 |
| --- | --- | --- |
| `ja-1.jsonl` | the 日語 of <https://kaikki.org/zhwiktionary/> | `e47873e3a86273cf449d8bd272d22ba65173f84039840ac533cd7a64620fd5df` |
| `ja-2.jsonl` | the 日语 of the same | `9330d9c8027d11f9bfa8be3b6a788e29317643be27d02acfbb97e0af9206a6ed` |
| `JMdict_e.gz` | <https://www.edrdg.org/pub/Nihongo/JMdict_e.gz> | `def591ce3c5a6f8416411ca6098239cbdbae49b0dde4fd89b86c9e3a65935db0` |
| `TSCharacters.txt` | OpenCC, `data/dictionary` | `9ff46a7d30e5765375eb13d33f2b03a34d298913caf2b120380679f33ae1642d` |
| `TSPhrases.txt` | OpenCC, `data/dictionary` | `1b1e60a3d50492bc088bcd4372152570b5f0ccbe2ded0b66c90b6b8eeb5f849f` |
| `JPShinjitaiCharacters.txt` | OpenCC, `data/dictionary` | `12cec7250b873ef52b36d8f92218d4f92c0aaf5d8cd7c58fe42d9785bdcdc43a` |
| `jieba.txt` | jieba, `jieba/dict.txt` | `7197c3211ddd98962b036cdf40324d1ea2bfaa12bd028e68faa70111a88e12a8` |

```sh
python -I -X utf8 tools/words/japanese.py <folder>
python -I -X utf8 tools/words/japanese.py <folder> --say "食べる 手紙"   # shows, and writes nothing
python -I -X utf8 tools/words/japanese.py <folder> --gaps              # the common words that have no meaning yet
cargo test -p dictionary --lib japanese
```

All of them change from day to day, but for the hashes above the file is the same byte for byte. The licences are in
`plugins/dictionary/LICENSE-Japanese-words`: this file is under CC BY-SA 4.0, unlike the program.

The meanings are those that the editors of the Chinese Wiktionary wrote, about 28,000 words. **Half of its Japanese entries are
left out**: a robot put some 74,000 there in November 2010, in the words of a printed dictionary and with no word on where they
are from (`unknown` in the data). Whoever wants more words has to look for them elsewhere.

What common words lacked by that is in `extra-ja.txt`, about 5,400 words that are ours. They were written by an AI for this
plug-in and no one who knows Japanese has read all of them: put right what is wrong there.

For FinalTools in English there is what JMdict says of a word as well, behind the Chinese in each item. 29,625 of the 33,411 words have
it; the rest are not in JMdict as they are read there.

JMdict has the rest: how a word is read and written, its part of speech, what its forms are made by, and how common it is, by
which words that sound alike are put in order. Where that is not what people expect, a line with `@` in `extra-ja.txt` says so.

`!` before a word says that it is no Chinese as it is written, and that copying it may bring up its meaning: its simplified form
is not in jieba's list (駅, 切手), or it is one of `FRIENDS`, which mean something else in Chinese (手紙, 勉強). The other words
of kanji are only shown to whoever asks for them.

## The Chinese words

`chinese.py` makes `plugins/dictionary/data/chinese.bin`, which is for FinalTools in English: what a Chinese word means and how it
is said. It has the same form again, and needs a folder with two files:

| file | from | SHA-256 |
| --- | --- | --- |
| `cedict.txt.gz` | [CC-CEDICT](https://www.mdbg.net/chinese/export/cedict/cedict_1_0_ts_utf-8_mdbg.txt.gz), of 2026-12-31T09:07:32Z | unpacked: `c237e651caddc691b5343e618d42be41e4d3999b0014b49245f1f7c5140ed335` |
| `jieba.txt` | the same as for the Japanese | above |

```sh
python -I tools/words/chinese.py <folder>
python -I tools/words/chinese.py <folder> --say 爱 长   # shows, and writes nothing
cargo test -p dictionary --lib chinese
```

All 125,686 entries are kept, in 199,109 records and 4,460,549 bytes. A record is a word in simplified characters; the traditional
form leads to it (`>`), and where one stands for two words, as 发 does, both are there. The pinyin has marks for the tones, and a
word of up to three syllables is written together. The licence is in `plugins/dictionary/LICENSE-CC-CEDICT`: CC BY-SA 4.0.

Of the readings of one character the one that common words have comes first, by jieba's counts; `FIRST` puts right what that gets
wrong. What only calls a word a variant, a surname or a part of others comes last.

No list goes from English to Chinese. `given` in `chinese.rs` takes the Chinese that ECDICT has for the word, keeps what
is a word here, and else puts one together out of words.
