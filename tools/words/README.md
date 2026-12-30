# The words of 查词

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

That is 187,615 records, 80,519 of them phrases, in 69 blocks and 3,954,997 bytes.

Single names, ECDICT's 42,000 meanings gathered from the net, and the lists of medicine, chemistry, law and trade are never
taken, unless the word is in one of the first two groups.

A form is not an entry: `went` only says `go`. Where the form is a word too, the commoner of the two comes first: `left` is
左边的 and then `leave 的过去式`, and `saw` is `see` and then the tool. Regular forms are found by rule (`guesses`, here and
in `words.rs`: the two must stay the same), and one that the rule would get wrong has a record of its own.

Some of what ECDICT says is dropped: what a command of DOS does, where the word means something else as well; a meaning in
which a character was lost; and the word it takes a name or another word for a form of, as `sled` for one of `sle`
(`unrelated`). Its `j` for `u` is put right (`said`). `what_the_source_has_wrong_is_put_right` in `words.rs` has examples.

`sample.txt` and `sample-2.txt` are lists to measure with; the test prints what is missing.
