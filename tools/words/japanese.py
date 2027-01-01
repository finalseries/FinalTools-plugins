"""Makes the Japanese words that come with the 查词 plug-in.

    python -I tools/words/japanese.py <folder>             writes plugins/dictionary/data/japanese.bin
    python -I tools/words/japanese.py <folder> --say WORD  shows what is kept of some words, and writes nothing

The folder has what README.md says to put there. Only the standard library.
"""

import collections
import gzip
import html
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from build import pack  # noqa: E402

OUT = os.path.join(HERE, "..", "..", "plugins", "dictionary", "data", "japanese.bin")

KANA = re.compile(r"[\u3041-\u3096\u309d\u309e\u30a1-\u30fa\u30fc-\u30fe]")
HAN = re.compile(r"[\u3400-\u9fff\uf900-\ufaff々〇\U00020000-\U000323af]")
# What a word may be made of. What has none of these is no Japanese word to look for.
WORD = re.compile(r"[\u3041-\u3096\u309d\u309e\u30a1-\u30fe\u3400-\u9fff\uf900-\ufaff々〇〆\U00020000-\U000323afA-Za-z0-9]+")
# JMdict has Ｔシャツ and １日. Who looks for them is asked for with plain letters, as `plain` in terms.rs makes them.
PLAIN = {c: c - 0xfee0 for c in (*range(0xff10, 0xff1a), *range(0xff21, 0xff3b), *range(0xff41, 0xff5b))}
SENSES = 8
ROOM = 60  # Characters in a sense: two lines of the panel.
LINKS = 8

# --- Characters ----------------------------------------------------------------------------------


# Written as in Chinese, in traditional characters, with another meaning.
FRIENDS = set(
    "手紙 勉強 無理 新聞 愛人 湯 汽車 階段 先輩 結構 遠慮 見事 顔色 機嫌 非難 作業 質問 留守 野菜 喧嘩 約束 師匠 迷惑 無料 是非 見物 "
    "試験 用意 講義 教養 心中 無事 風船 雑誌 病気 請求 調子 貴方 相談 裏返 適當 適当 得意 勝手 迫力 無駄 無礼 大事 皮肉 "
    "親切 人間 真面目 浴衣 台風 頑丈 出張 着物 荷物 時計 会釈 経理 検討 演出 節目 絶対 給料 老婆 看病 工夫 平和 "
    "邪魔 風邪 我慢 面倒 仕方 番組 名前 家族 勘定 改札 看板 残念 上達 上品 下品".split())


class Simple:
    """Simplified Chinese for what is written in traditional characters or in Japan's own."""

    def __init__(self, folder):
        self.chars, self.phrases, self.new = {}, {}, {}
        for name, to in (("TSCharacters.txt", self.chars), ("TSPhrases.txt", self.phrases), ("JPShinjitaiCharacters.txt", self.new)):
            with open(os.path.join(folder, name), encoding="utf-8") as f:
                for line in f:
                    if line.startswith("#") or "\t" not in line:
                        continue
                    key, values = line.rstrip("\n").split("\t")
                    to[key] = values.split(" ")[0]
        self.longest = max(map(len, self.phrases))

    def of(self, text):
        out, at = [], 0
        while at < len(text):
            for long in range(min(self.longest, len(text) - at), 1, -1):
                if text[at:at + long] in self.phrases:
                    out.append(self.phrases[text[at:at + long]])
                    at += long
                    break
            else:
                out.append(self.chars.get(text[at], text[at]))
                at += 1
        return "".join(out)

    def of_japanese(self, word):
        # 並 is 竝 in that table, and 并 only in the other one.
        return self.of("".join(new if modern(self.of(new := self.new.get(c, c))) else c for c in word))


def modern(text):
    """Whether these are the characters of simplified Chinese: 竝, 衞 and 働 are not."""
    try:
        text.encode("gb2312")
    except UnicodeEncodeError:
        return False
    return True


# --- JMdict: how a word is written and read, what kind it is, and how common ---------------------

PARTS = [
    ("adj-na", "形动"), ("adj-i", "形"), ("adj-ix", "形"), ("adj-pn", "连体"), ("adj-t", "形动"), ("adj-f", "连体"), ("adj-no", "名"),
    ("adv-to", "副"), ("adv", "副"), ("aux-v", "助动"), ("aux-adj", "助动"), ("aux", "助动"), ("conj", "接续"), ("cop", "助动"), ("ctr", "量"),
    ("exp", "惯用"), ("int", "感"), ("n-pref", "接头"), ("n-suf", "接尾"), ("num", "数"), ("pn", "代"), ("pref", "接头"), ("prt", "助"),
    ("suf", "接尾"), ("n", "名"),
]


def part_of(tags):
    """`(label, class)`: how a dictionary names it, and what its forms are made by."""
    verb = next((t for t in tags if re.match(r"v[1-5ksz]", t)), "")
    if verb:
        way = "自" if "vi" in tags and "vt" not in tags else "他" if "vt" in tags and "vi" not in tags else "自他" if "vt" in tags else ""
        kind = {"1": "一", "5": "五", "k": "カ变", "s": "サ变", "z": "サ变"}.get(verb[1], "")
        if verb.startswith(("v2", "v4")):
            return "动", ""
        # `n` before `vs`: 勉強 is a noun that takes する.
        if verb == "vs":
            return ("名·%sサ" % way if tags[0] != "vs" else "%sサ变" % way), "s"
        return (way + kind if way or kind != "五" else "动五"), {"1": "1", "5": "5", "k": "k"}.get(verb[1], "s")
    for tag in tags:
        for name, label in PARTS:
            if tag == name:
                return label, "i" if label == "形" else ""
    return "", ""


ENGLISH = [
    ("adj-na", "na-adj."), ("adj-ix", "adj."), ("adj-i", "adj."), ("adj-pn", "adj."), ("adj-t", "adj."), ("adj-f", "adj."), ("adj-no", "n."), ("adv", "adv."),
    ("aux", "aux."), ("conj", "conj."), ("cop", "aux."), ("ctr", "counter"), ("exp", "phrase"), ("int", "int."), ("n-pref", "prefix"), ("n-suf", "suffix"),
    ("num", "num."), ("pn", "pron."), ("pref", "prefix"), ("prt", "particle"), ("suf", "suffix"), ("n", "n."),
]
# Characters in an English sense: two or three lines of the panel.
WIDE = 160
OF_OLD = {"arch", "obs", "rare", "dated", "hist"}

# `written` and `read`: the only ones it is a sense of, where not of all.
Gloss = collections.namedtuple("Gloss", "part text old written read")


def english(entry):
    """All that the editors of JMdict have of it."""
    all_, tags = [], []
    for sense in re.findall(r"<sense>(.*?)</sense>", entry, re.S):
        # One that names no kind of word is of the kind of the one before.
        tags = re.findall(r"<pos>&(.*?);", sense) or tags
        verb = next((t for t in tags if re.match(r"v[1-5ksz]", t)), "")
        if verb:
            way = "v.i." if "vi" in tags and "vt" not in tags else "v.t." if "vt" in tags and "vi" not in tags else "v."
            part = {"1": " ichidan", "5": " godan", "s": " suru"}.get(verb[1], "")
            part = "n./suru" if verb == "vs" and tags[0] != "vs" else way + part
        else:
            part = next((label for tag in tags for name, label in ENGLISH if tag.startswith(name)), "")
        text = ""
        for one in re.findall(r"<gloss[^>]*>(.*?)</gloss>", sense, re.S):
            one = html.unescape(one)
            if text and len(text) + len(one) > WIDE:
                break
            text += ("; " if text else "") + one
        text = text if len(text) <= WIDE else text[:WIDE - 1] + "…"
        if text:
            only = [{x.translate(PLAIN) for x in re.findall("<%s>(.*?)<" % name, sense)} for name in ("stagk", "stagr")]
            all_.append(Gloss(part, text, bool(OF_OLD & set(re.findall(r"<misc>&(.*?);", sense))), only[0], {hiragana(x) for x in only[1]}))
    return all_


# Of a noun that takes する, where only the verb is meant.
VERBS = {"s": "サ变"}

Item = collections.namedtuple("Item", "written read part kind kana common english")


def jmdict(path):
    text = gzip.open(path, "rt", encoding="utf-8").read()
    items, by = [], collections.defaultdict(list)
    for entry in re.findall(r"<entry>(.*?)</entry>", text, re.S):
        def elements(name, inner):
            for x in re.findall("<%s>(.*?)</%s>" % (name, name), entry, re.S):
                info = re.findall(r"_inf>&(.*?);", x)
                rank = [int(p[2:]) if p.startswith("nf") else 8 if p == "ichi1" else 99 for p in re.findall(r"_pri>(.*?)<", x)]
                yield re.search("<%s>(.*?)<" % inner, x)[1].translate(PLAIN), info, (min(rank) if rank else None)
        written = [(w, r) for w, info, r in elements("k_ele", "keb") if "sK" not in info]
        read = [(w, r) for w, info, r in elements("r_ele", "reb") if "sk" not in info]
        sense = re.search(r"<sense>(.*?)</sense>", entry, re.S)[1]
        tags = re.findall(r"<pos>&(.*?);", sense)
        part, kind = part_of(tags)
        ranks = [r for _, r in written + read if r is not None]
        item = Item([w for w, _ in written], [w for w, _ in read], part, kind, "<misc>&uk;" in sense, min(ranks) if ranks else None, english(entry))
        for word in dict.fromkeys(item.written + item.read):
            by[word].append(len(items))
        items.append(item)
    return items, by


# --- The Chinese Wiktionary, as wiktextract reads it ----------------------------------------------

# `unknown` is what a robot put there in November 2010, some 74,000 entries in the form of a printed dictionary and with no word on
# where they are from. They are not taken.
LEFT_OUT = {"unknown", "soft-redirect", "character", "romanization", "syllable", "symbol", "punct"}
KINDS = {
    "noun": "名", "verb": "动", "adj": "形", "adj_noun": "形动", "adv": "副", "name": "专名", "phrase": "惯用", "proverb": "谚语", "intj": "感",
    "pron": "代", "conj": "接续", "particle": "助", "prefix": "接头", "suffix": "接尾", "affix": "", "classifier": "量", "counter": "量", "num": "数",
    "adnominal": "连体",
}
OLD = {"archaic", "obsolete", "historical", "rare", "dated"}
NAMED = re.compile("^(?:(?:一个|日本)?(?:日本)?(?:姓氏?|人名|男性人名|女性人名|男子名|女子名|姓氏或人名|地名)[，；]?)+$")


def accent(sounds):
    """On which mora the voice goes down, after the first of the Tokyo ones: `[tàbéꜜrù]` is 2."""
    for s in sounds:
        roman, tags = s.get("roman"), s.get("tags") or []
        if not roman or not tags:
            continue
        if tags[0] == "Heiban":
            return "0"
        if tags[0] == "Atamadaka":
            return "1"
        import unicodedata
        before = unicodedata.normalize("NFD", roman.split("ꜜ")[0])
        if "ꜜ" not in roman:
            return ""
        # Every mora is marked but the first half of a doubled consonant.
        marks = sum(c in "\u0300\u0301" for c in before)
        return str(marks + len(re.findall(r"([bcdfghjkpstwz])(?=\1)|t(?=ch)", before)))
    return ""


def reading(forms, word):
    """The kana of the first form that has them over its characters."""
    for form in forms:
        ruby = form.get("ruby")
        if not ruby or "canonical" not in (form.get("tags") or []):
            continue
        text, out = form["form"], ""
        for over, kana in ruby:
            at = text.find(over)
            if at < 0:
                break
            out += text[:at] + kana
            text = text[at + len(over):]
        else:
            out += text
            if out.endswith("する") and not word.endswith("する"):
                out = out[:-2]
            if out.endswith("な") and not word.endswith("な"):
                out = out[:-1]
            out = out.replace(" ", "").replace("-", "")
            if out and not HAN.search(out):
                return out
    return word if sounded(word) else ""


def sounded(word):
    """Whether it is written as it is read, and not 猫 or Tシャツ."""
    return not re.search(HAN.pattern + "|[A-Za-z0-9]", word)


def gloss(text, simple):
    text = simple.of(text.replace("\u200b", "").split("\n")[0])
    # `猫车 (nekoguruma)`: how the Japanese words in it are read, in Latin letters.
    text = re.sub(r"\s*[（(](?:[a-zA-Zāīūēōâîûêôɕʑ' ,，\-.]+|[^（()）]*[ぁ-ヿ][^（()）]*)[)）]", "", text)
    text = re.sub(r"^[（(](?:及物|不及物|他动词|自动词|他动|自动)[)）]\s*", "", text)
    text = re.sub(r"\s*,\s*", "，", text) if HAN.search(text) else text
    text = re.sub(r"\s*;\s*", "；", text).replace("、", "，")
    text = re.sub(r"\s+", " ", text).strip(" 。，；：:.")
    if len(text) > ROOM:
        cut = max(text.rfind(c, 0, ROOM) for c in "，；。 ")
        text = text[:cut if cut > 20 else ROOM - 1] + "…"
    return text


class Word:
    __slots__ = ("word", "kana", "tone", "kind", "senses", "ours")

    def __init__(self, word, kana, tone, kind, senses, ours):
        self.word, self.kana, self.tone, self.kind, self.senses, self.ours = word, kana, tone, kind, senses, ours


def wiktionary(paths, simple):
    """`{word: [Word]}` and `{as it is also written: {word}}`."""
    words, links = collections.defaultdict(list), collections.defaultdict(list)
    for path in paths:
        with open(path, encoding="utf-8") as f:
            for line in f:
                d = json.loads(line)
                word, pos = d["word"], d["pos"]
                if not WORD.fullmatch(word):
                    continue
                if pos == "soft-redirect":
                    links[word] += d.get("redirects") or []
                if pos in LEFT_OUT:
                    continue
                now, old, names = [], [], []
                for s in d["senses"]:
                    tags = set(s.get("tags") or [])
                    if not s.get("glosses") or "form-of" in tags:
                        continue
                    text = gloss(s["glosses"][-1], simple)
                    # Another word it is written as, or no Chinese at all.
                    if not HAN.search(text) or re.search("的(?:另一种|替代|舊|旧|罗马字|错误|平假名|片假名|异体|其他)", text) or text.startswith(("请参", "参见", "请看")):
                        continue
                    to = names if NAMED.match(text) else old if tags & OLD else now
                    if text not in to:
                        to.append(text)
                texts = now or old or names
                texts = [t for t in texts if not t.startswith(("同上", "上面词源", "近义词", "反义词"))]
                if not texts:
                    continue
                kana = reading(d.get("forms") or [], word)
                label = KINDS.get(pos, "")
                if not now and not old:
                    label = "人名地名"
                words[word].append(Word(word, kana, accent(d.get("sounds") or []), "", [(label, t) for t in texts], False))
                for x in d.get("forms") or []:
                    if "alternative" in (x.get("tags") or []) and WORD.fullmatch(x["form"]):
                        links[x["form"]].append(word)
    return words, links


# Of the words that sound alike, which come first.
FIRST = {}


def extras(path, simple):
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n").translate(PLAIN)
            if not line or line.startswith("#"):
                continue
            if line.startswith("@ "):
                key, *first = line[2:].split()
                FIRST[key] = first
                continue
            if line.startswith("= "):
                for word in line[2:].split():
                    same = simple.of_japanese(word)
                    assert modern(same), word
                    yield word, "", same, ""
                continue
            head, _, text = line.partition(" ")
            m = re.fullmatch(r"([^\[{]+)(?:\[(.+)\])?(?:\{(.+)\})?", head)
            assert text and simple.of(text) == text, line
            yield m[1], m[2] or "", text, m[3] or ""


# --- Together ------------------------------------------------------------------------------------

def gaps(items, known, to, item):
    """The commonest words of JMdict that are not here, or not so read."""
    lacks = []
    for i, one in enumerate(items):
        if one.common is None or one.common > 12 and not (one.kana or not one.written) or not one.part:
            continue
        for word in (one.written or one.read)[:1]:
            read = one.read[0]
            here = known.get(word, []) or [w for k in to.get(word, ()) for w in known[k]] or (known.get(read, []) if one.kana else [])
            if not any(hiragana(w.kana) == hiragana(read) for w in here):
                lacks.append((one.common, word, read, bool(here)))
    lacks.sort()
    print("read otherwise:", " ".join("%s[%s]" % t[1:3] for t in lacks if t[3]))
    print("gone:", " ".join("%s[%s]" % t[1:3] for t in lacks if not t[3]))


def hiragana(text):
    return "".join(chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in text)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    folder = sys.argv[1]
    at = lambda name: os.path.join(folder, name)  # noqa: E731
    simple = Simple(folder)
    items, by = jmdict(at("JMdict_e.gz"))
    words, links = wiktionary([at("ja-1.jsonl"), at("ja-2.jsonl")], simple)

    rank = lambda i: (items[i].common is None, items[i].common or 0)  # noqa: E731

    def item(word, kana):
        """What JMdict has on the word so read, the commonest first."""
        found = [i for i in by.get(word, ()) if not kana or hiragana(kana) in map(hiragana, items[i].read)]
        # A word in kana is first the one that is written so.
        return min(found, key=lambda i: (rank(i), bool(items[i].written) and not items[i].kana), default=None)

    unread, twice, ours = [], [], set()
    for word, kana, text, part in extras(os.path.join(HERE, "extra-ja.txt"), simple):
        i = item(word, kana)
        if not kana:
            kana = word if sounded(word) else items[i].read[0] if i is not None else ""
            if not kana:
                unread.append(word)
        if (word, hiragana(kana)) in ours:
            twice.append("%s[%s]" % (word, kana))
        ours.add((word, hiragana(kana)))
        senses = [(part, t) for t in text.split(" | ")]
        # Ours is said instead of what the editors say, but how it sounds is theirs.
        tone = next((w.tone for w in words[word] if w.tone and hiragana(w.kana) == hiragana(kana)), "")
        words[word] = [w for w in words[word] if hiragana(w.kana) != hiragana(kana)]
        words[word].insert(0, Word(word, kana, tone, "", senses, True))
    print("no reading:", unread)
    assert not twice, "written twice: " + " ".join(twice)

    # One for each way to read it, the commonest first.
    known = {}
    for word, all_ in words.items():
        # 明日 is also a woman's name.
        all_ = [w for w in all_ if w.senses[0][0] != "人名地名"] or all_
        read = {}
        for w in all_:
            i = item(word, w.kana)
            if not w.kana and i is not None:
                w.kana = items[i].read[0]
            # が, which says what a sentence is about, and not the moth.
            if i is not None and not (w.ours and w.senses[0][0]):
                w.kind = items[i].kind
                # Wiktionary says only that it is a verb.
                own = items[i].part
                w.senses = [(own if not p else VERBS.get(items[i].kind, p) if p == "动" and "·" in own else own if p == "动" and items[i].kind in ("1", "5", "k", "s") else p, t) for p, t in w.senses]
            old = read.setdefault(hiragana(w.kana), w)
            if old is not w:
                old.senses += [s for s in w.senses if s[1] not in [t for _, t in old.senses]]
                old.tone, old.kind = old.tone or w.tone, old.kind or w.kind
        def order(w):
            i = item(word, w.kana)
            return (i is None, rank(i) if i is not None else (True, 0))
        # The order there is where JMdict does not know better.
        known[word] = sorted(read.values(), key=lambda w: (order(w), not w.ours))
        for w in known[word]:
            w.senses = w.senses[:SENSES]
        first = known[word][0]
        if len(known[word]) > 1 and item(word, first.kana) is not None and items[item(word, first.kana)].common is not None:
            # 猫 is also ねこま, which nobody says.
            known[word] = [w for w in known[word] if w is first or w.ours or (item(word, w.kana) is not None and items[item(word, w.kana)].common is not None)]

    # Every other way to write one of them.
    to = collections.defaultdict(dict)
    for key, all_ in links.items():
        for word in all_:
            if word in known:
                to[key].setdefault(word, None)
    for word, all_ in known.items():
        for w in all_:
            i = item(word, w.kana)
            others = ([w.kana] if w.kana else []) + (items[i].written + items[i].read if i is not None else [])
            for other in others:
                if other != word and WORD.fullmatch(other):
                    to[other].setdefault(word, None)

    with open(at("jieba.txt"), encoding="utf-8") as f:
        chinese = {line.split(" ")[0] for line in f}

    lines, chosen, count = {}, {}, collections.Counter()
    if "--gaps" in sys.argv:
        gaps(items, known, to, item)
    for key in sorted(set(known) | set(to)):
        own = known.get(key, [])
        there = []
        for word in to.get(key, ()):
            w = next((w for w in known[word] if hiragana(w.kana) == hiragana(key)), known[word][0])
            i = item(word, w.kana)
            place = (items[i].written + items[i].read).index(word) if i is not None and word in items[i].written + items[i].read else 99
            there.append((rank(i) if i is not None else (True, 1), place, word, i))
        first = FIRST.get(key, [])
        there.sort(key=lambda t: (first.index(t[2]) if t[2] in first else 99,) + t[:3])
        if first or there and not there[0][0][0]:
            there = [t for t in there if not t[0][0]]
        if own:
            # かく is 書く before it is anybody's name. かかる is there itself, and 罹る one more way to write it.
            def stands(w):
                i = item(key, w.kana)
                return not first and (w.ours or i is not None and items[i].common is not None and (items[i].kana or not items[i].written))
            if len(key) == 1 and KANA.search(key) and any(w.ours for w in own):
                # は is the particle first, and then a tooth and a leaf.
                pass
            elif HAN.search(key) or not there or there[0][0][0] and not first or any(map(stands, own)):
                there = []
            else:
                own = []
        # The same word written in two ways: one row is enough.
        seen, some = {item(key, w.kana) for w in own if not w.senses[0][0].startswith("助")}, []
        for t in there:
            if t[3] is None or t[3] not in seen:
                seen.add(t[3])
                some.append(t)
        chosen[key] = (own, some[:LINKS])

    def lent(key, some):
        """目 is only found in what an editor wrote on め, and there under `目：`, with 芽 and 女 after it."""
        w = next((known[t[2]][0] for t in some if not HAN.search(t[2])), None) if HAN.search(key) else None
        if w is None:
            return []
        parted = [(p, *m.groups()) for p, t in w.senses for m in [re.fullmatch("([^：]{1,20})：(.+)", t)] if m and re.search(KANA.pattern + "|" + HAN.pattern, m[1])]
        ours = [(p, text.strip()) for p, names, text in parted if simple.of(key) in re.split("[，；/ ]+", names)]
        senses = ours or [s for s in w.senses if s[1] not in ["%s：%s" % x[1:] for x in parted]]
        return [Word(key, w.kana, w.tone, w.kind, senses, w.ours)] if senses else []

    for key, (own, some) in chosen.items():
        if not own and some and not HAN.search(some[0][2]) and some[0][3] is not None and not items[some[0][3]].kana:
            chosen[key] = (lent(key, some), some)

    # あいだ stands for 間, and that may be all there is of it: nothing may lead to it then.
    before, changed = dict(chosen), True
    while changed:
        changed = False
        for key, (own, some) in list(chosen.items()):
            whole = [t for t in some if chosen.get(t[2], ([], []))[0]]
            if len(whole) < len(some):
                chosen[key] = (own, whole)
                changed = True
            if not own and not whole:
                word = lent(key, before[key][1])
                if key in known:
                    chosen[key] = (known[key], [])
                elif word:
                    chosen[key] = (word, [])
                else:
                    del chosen[key]
                changed = True

    # And who asks for め is to see 目 before 芽.
    for sound, first in FIRST.items():
        own, some = chosen.get(sound, (True, []))
        for at, key in enumerate(first):
            if not own and chosen.get(key, ([], []))[0] and key not in [t[2] for t in some]:
                some.insert(at, (None, 0, key, None))

    def in_english(key, w):
        """は is the particle where that is what is said of it, and not a tooth."""
        found = [i for i in by.get(key, ()) if hiragana(w.kana) in map(hiragana, items[i].read)]
        if w.ours and not HAN.search(key):
            found = [i for i in found if not items[i].written or items[i].kana] or found
        # ます is no trout, and これ no call.
        i = min(found, key=lambda i: (w.ours and items[i].part != w.senses[0][0], rank(i), bool(items[i].written) and not items[i].kana), default=None)
        if i is None:
            return []
        # What is only meant by another way to write or to read it is not said of this one.
        fits = [g for g in items[i].english if (not g.written or key in g.written or key not in items[i].written) and (not g.read or hiragana(w.kana) in g.read)]
        return [(g.part, g.text) for g in [g for g in fits if not g.old] or fits][:SENSES]

    for key, (own, some) in chosen.items():
        # A link says no more than what is here.
        some = some if not HAN.search(key) or not own else []
        parts = []
        for w in own:
            both = ["\x1f".join("%s\t%s" % s for s in senses) for senses in (w.senses, in_english(key, w))]
            parts.append("\x1f".join([w.kana if w.kana != key else "=", w.tone, w.kind, "\x1c".join(filter(None, both))]))
            count["english"] += bool(both[1])
        for _, _, word, i in some:
            # かわいい is how it is mostly written, whatever the head is.
            same = i is not None and items[i].kana and not HAN.search(key)
            parts.append(("~" if same else ">") + word)
        flag = ""
        if not KANA.search(key) and HAN.search(key):
            # Not how Chinese is written: 駅, 切手. Or it is, in traditional characters, and means something else: 手紙.
            # 1日 is a day of the month in Chinese too.
            plain = simple.of(re.sub("[A-Za-z0-9]", "", key))
            # A list of Chinese words has 歳 too, which is only written so in Japan.
            ours = plain not in chinese or any(c in simple.new and not modern(c) for c in plain)
            flag = "!" if ours or key in FRIENDS and simple.of(key) != key else ""
        lines[key] = flag + "\x1d".join(parts)
        count["own" if own else "link"] += 1
        count["flag"] += bool(flag)
    print(dict(count), "senses", sum(len(w.senses) for a in known.values() for w in a), "ours", sum(w.ours for a in known.values() for w in a))

    if "--say" in sys.argv:
        for word in " ".join(sys.argv[sys.argv.index("--say") + 1:]).split():
            print(word, "|", lines.get(word, "-").replace("\x1f", " / ").replace("\x1d", " || ").replace("\x1c", "\n     = ").replace("\t", " "))
        return
    blob = pack(lines)
    with open(OUT, "wb") as f:
        f.write(blob)
    print(len(lines), "records,", len(blob), "bytes")


if __name__ == "__main__":
    main()
