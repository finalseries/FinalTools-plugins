"""Makes the Chinese words with their pinyin and English meanings that come with the 查词 plug-in.

    python -I tools/words/chinese.py <folder>             writes plugins/dictionary/data/chinese.bin
    python -I tools/words/chinese.py <folder> --say WORD  shows what is kept of some words, and writes nothing

The folder has what README.md says to put there. Only the standard library.
"""

import collections
import gzip
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from build import pack  # noqa: E402

OUT = os.path.join(HERE, "..", "..", "plugins", "dictionary", "data", "chinese.bin")

LINE = re.compile(r"(\S+) (\S+) \[([^\]]*)\] /(.*)/")
SENSES = 12
ROOM = 160  # Characters in a sense: two or three lines of the panel.

# --- Pinyin --------------------------------------------------------------------------------------

MARKS = {"a": "āáǎà", "e": "ēéěè", "i": "īíǐì", "o": "ōóǒò", "u": "ūúǔù", "ü": "ǖǘǚǜ", "m": "m̄ḿm̌m̀", "n": "n̄ńňǹ"}
SYLLABLE = re.compile(r"[A-Za-zü]+[1-5]")


def marked(syllable):
    """`lu:4` is lǜ, and `r5` r. What is no syllable, as the T in `T xu4`, stays."""
    syllable = syllable.replace("u:", "ü").replace("U:", "Ü").replace("v", "ü")
    if not SYLLABLE.fullmatch(syllable):
        return syllable
    letters, tone = syllable[:-1], int(syllable[-1])
    if tone == 5:
        return letters
    small = letters.lower()
    # The mark is on a or e, on the o of ou, and else on the last vowel. Of 嗯 and 呣 it is on the consonant.
    at = next((small.index(v) for v in ("a", "e", "ou") if v in small), None)
    if at is None:
        at = max((i for i, c in enumerate(small) if c in "iouü"), default=next((i for i, c in enumerate(small) if c in "mn"), None))
    if at is None:
        return letters
    mark = {k: [v[i:i + 1] for i in range(4)] for k, v in MARKS.items()}
    mark["m"], mark["n"] = ["m̄", "ḿ", "m̌", "m̀"], ["n̄", "ń", "ň", "ǹ"]
    to = mark[small[at]][tone - 1]
    return letters[:at] + (to.upper() if letters[at].isupper() else to) + letters[at + 1:]


def pinyin(raw):
    """`Bei3 jing1` is Běijīng: a word is written together, with ' before a, o and e, and a longer expression one by one."""
    # `Lu:3liang2` is written so in places.
    out, syllables = "", re.sub(r"(?<=[1-5])(?=[A-Za-z])", " ", raw).split(" ")
    if raw == raw.lower() and len(syllables) > 3:
        return re.sub(r" (?=,)", "", " ".join(map(marked, syllables)).replace(" · ", " "))
    for syllable in syllables:
        one = marked(syllable)
        if one == "," or one == "·":
            out = out.rstrip(" ") + (", " if one == "," else " ")
            continue
        apart = out and out[-1].isalpha() and re.match(r"[aoeāáǎàōóǒòēéěè]", one)
        # Another word begins with a capital. In 卡拉OK each letter is a syllable of its own.
        letters = re.search(r"(?:^| )[A-Z]+$", out) and re.fullmatch("[A-Z]", one)
        space = out and out[-1].isalpha() and not letters and (one[:1].isupper() or re.search(r"(?:^| )[A-Z]+$", out))
        out += (" " if space else "'" if apart else "") + one
    return re.sub(r"\s+", " ", out).strip()


# --- Meanings ------------------------------------------------------------------------------------

def named(m):
    """`愛|爱[ai4]` is 爱 (ài)."""
    word = m[1].split("|")[-1]
    return "%s (%s)" % (word, pinyin(m[2])) if m[2] else word


def said(text):
    text = re.sub(r"([^\s\[\]/(),;:\"]+)\[([^\]]+)\]", named, text)
    text = re.sub(r"\[([^\]]+)\]", lambda m: pinyin(m[1]), text)
    text = re.sub(r"([^\s\[\]/(),;:\"|]*[\u3400-\u9fff\U00020000-\U000323af][^\s\[\]/(),;:\"|]*)\|([^\s\[\]/(),;:\"|]+)", r"\2", text)
    text = re.sub(r"\bCL:", "measure word: ", text)
    text = re.sub(r"\s+", " ", text).strip()
    if len(text) > ROOM:
        cut = max(text.rfind(c, 0, ROOM) for c in ",;. ")
        text = text[:cut if cut > 60 else ROOM - 1].rstrip(" ,;.") + "…"
    return text


def meanings(raw):
    """What it means, and after that what it is counted with."""
    senses, counted = [], ""
    for one in raw.split("/"):
        if one.startswith("CL:"):
            counted = "measure word: " + ", ".join(said(c) for c in one[3:].split(","))
        elif one.strip():
            text = said(one)
            if text not in senses:
                senses.append(text)
    return senses[:SENSES] + ([counted] if counted else [])


# --- Together ------------------------------------------------------------------------------------

ABOUT = re.compile(r"(?:(?:old|archaic|erroneous|Japanese) )?variant of|see |used in|surname |\(?(?:bound form\)|used in)")
# The reading that comes first, where counting the words they are in says another.
FIRST = {"都": "dou1", "长": "chang2", "得": "de5", "花儿": "hua1 r5", "便宜": "pian2 yi5", "大夫": "dai4 fu5"}

Word = collections.namedtuple("Word", "old new raw senses")


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    folder = sys.argv[1]
    words, by, old = [], collections.defaultdict(list), collections.defaultdict(list)
    with gzip.open(os.path.join(folder, "cedict.txt.gz"), "rt", encoding="utf-8") as f:
        for line in f:
            if line.startswith("#"):
                continue
            m = LINE.match(line)
            assert m, line
            words.append(Word(m[1], m[2], m[3], meanings(m[4])))
    with open(os.path.join(folder, "jieba.txt"), encoding="utf-8") as f:
        common = {line.split(" ")[0]: int(line.split(" ")[1]) for line in f}

    # How often a character is read so in the words it is in: 行 is xíng before it is háng.
    read = collections.Counter()
    for w in words:
        parts = w.raw.lower().split(" ")
        if len(w.new) > 1 and len(parts) == len(w.new):
            for c, part in zip(w.new, parts):
                read[c, part] += common.get(w.new, 0) + 1

    def order(w):
        first = FIRST.get(w.new)
        name = w.raw[:1].isupper()
        return (w.raw != first if first else False, name, bool(ABOUT.match(w.senses[0])) if w.senses else True, -read[w.new, w.raw.lower()] if len(w.new) == 1 else -len(w.senses))

    for w in words:
        # 乹 is another way to write 干, and says nothing more of it.
        itself = "variant of %s (%s)" % (w.new, pinyin(w.raw))
        senses = [s for s in w.senses if not s.endswith(itself)]
        if w.senses:
            if senses:
                by[w.new].append(w._replace(senses=senses))
            if w.old != w.new:
                old[w.old].append(w.new)
    lines = {}
    for new, all_ in by.items():
        items = ["\x1f".join(["=" if w.old == w.new else w.old, pinyin(w.raw), *w.senses]) for w in sorted(all_, key=order)]
        lines[new] = "\x1d".join(items)
    # 髮 leads to 发, and there to what is written so. 乾 is a word of its own and stands for 干 as well.
    for key, news in old.items():
        news = "\x1d".join(">" + new for new in dict.fromkeys(news) if new in by)
        if not news:
            continue
        lines[key] = news + ("\x1d" + lines[key] if key in lines else "")
    if "--say" in sys.argv:
        for word in " ".join(sys.argv[sys.argv.index("--say") + 1:]).split():
            print(word, "|", lines.get(word, "-").replace("\x1f", " / ").replace("\x1d", "\n     || "))
        return
    blob = pack(lines)
    with open(OUT, "wb") as f:
        f.write(blob)
    print(len(words), "words,", len(lines), "records,", len(blob), "bytes")


if __name__ == "__main__":
    main()
