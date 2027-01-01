"""Makes the words that come with the 查词 plug-in, from ECDICT's table and `extra.txt`.

    python -I tools/words/build.py <ecdict.csv>             writes plugins/dictionary/data/words.bin
    python -I tools/words/build.py <ecdict.csv> --say WORD  shows what is kept of some words, and writes nothing

Only the standard library. The same input and the same zlib give the same bytes; see README.md.
"""

import csv
import hashlib
import os
import re
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "plugins", "dictionary", "data", "words.bin")

# A block is what one look opens. Larger is smaller on disk and slower to open.
BLOCK = 128 * 1024
LIMIT = 4_000_000

# --- Sound ---------------------------------------------------------------------------------------

VOWEL = "aeiouɑɒɔəɜɪʊʌæɛ"
SAME = {
    "ә": "ə", "є": "e", "ε": "ɛ", "ˊ": "ˈ", "'": "ˈ", "’": "ˈ", "ː": ":", "：": ":", "（": "(", "）": ")", "；": ";",
    "^": "ɡ", "g": "ɡ", "\xa0": " ", "[": "", "]": "", "?": "",
}
IPA = re.compile(r"[a-zæðŋəɚɛɜɝɑɒɔɡɪʃʊʌʒθˈˌ:() ]+")
AMERICAN = re.compile(r"[ɚɝ]|oʊ|ɛr|[ɑɔ]r(?![əɪiæ])|o(?![:ʊuiɪ])")


def sound(raw):
    """`(uk, us)` in IPA. ECDICT is British, but for a few words taken from an American dictionary."""
    s = "".join(SAME.get(c, c) for c in raw)
    # Whatever stood before a length mark and was lost, `ftәw\\:ld`, is the vowel of `bird`.
    s = re.sub(r"\\+(?=:)", "ɜ", s)
    s = re.sub(r"\\+", "ə", s)
    # `(@)` says that what follows is American; anything else in brackets is a sound that may be left out, or a note.
    s = s.replace("(@)", "@")
    s = re.sub(r"\([^)]*(?:for|\s)[^)]*\)?|=", "", s)
    british, american = [], []
    for one in re.split(r"[,;]\s+|;|\.\s+|,,|,(?=[ˈ-])", s.strip(" ,;.")):
        here = one.strip().startswith("@")
        one = one.strip(" ,;@")
        one = re.sub(r"^\.|(?<=\S)\.(?=\S)|,", "ˌ", one).strip(".")
        # The rest is how one end is said otherwise, `-əl`, or a note on it.
        if not one or "-" in one and (british or american):
            break
        one = one.replace("-", "").replace("c", "k")
        if not IPA.fullmatch(one) or one.count("(") != one.count(")"):
            break
        us = here or AMERICAN.search(one) is not None
        one = said(one, us)
        side = american if us else british
        if one and one not in side and len(side) < 2:
            side.append(one)
    return ", ".join(british), ", ".join(american)


def said(s, us):
    s = s.replace("ɒ:", "ɔ:").replace("a:", "ɑ:").replace("ə:", "ɜ:").replace("ɛə", "eə")
    # A `u` that was read as `j`: `kreiniəjˈfeiʃə`, `bjjlə`, `ænjjˈeiʃən`, `spu:nfjl`.
    s = s.replace("aj", "au").replace("əj", "əu").replace("jj", "ju")
    s = re.sub(r"j(?![ˈˌ(]?[%s])" % VOWEL, "u", s)
    if not us:
        s = s.replace("ɛ:", "ɜ:").replace("ɛ", "e").replace("ou", "əʊ").replace("o:", "ɔ:").replace("oi", "ɔɪ")
        s = re.sub(r"ɔ(?![:ɪi])", "ɒ", s)
    s = s.replace("ɒi", "ɔɪ").replace("ɒɪ", "ɔɪ").replace("ɑi", "aɪ").replace("ɑɪ", "aɪ").replace("ɑʊ", "aʊ").replace("ɑu", "aʊ")
    # Short i and u are those of `kit` and `foot`. At the end, and before a vowel, it is the i of `happy`.
    s = re.sub(r"(?<=[aeɔ])i(?!:)", "ɪ", s)
    s = re.sub(r"i(?=ə)|i(?=[ˈˌ][^%s])|i(?![:ˈˌ%s]|$)" % (VOWEL, VOWEL), "ɪ", s)
    s = re.sub(r"(?<![aeɔ])ɪ$", "i", s)
    s = re.sub(r"u(?!:)", "ʊ", s).replace(":", "ː")
    s = re.sub(r"([ˈˌ])[ˈˌ]+", r"\1", s)
    return re.sub(r"[ˈˌ ]+$", "", s).strip()


# --- Meaning -------------------------------------------------------------------------------------

PART = {
    "a": "adj.", "adj": "adj.", "ad": "adv.", "adv": "adv.", "n": "n.", "v": "v.", "vt": "vt.", "vi": "vi.",
    "int": "int.", "interj": "int.", "prep": "prep.", "conj": "conj.", "pron": "pron.", "num": "num.", "art": "art.",
    "aux": "aux.", "abbr": "abbr.", "pl": "n.", "pref": "pref.", "suf": "suf.", "suff": "suf.", "comb": "comb.",
    "na": "", "un": "", "vbl": "", "st": "",
}
PARTS = r"(?:%s)\." % "|".join(sorted(PART, key=len, reverse=True))
LEAD = re.compile(r"\s*(%s(?:\s*[,、&/;]?\s*%s)*)\s*" % (PARTS, PARTS))
CJK = re.compile(r"[\u3400-\u9fff]")

# How a word is used, which is worth a word of its own; every other label only names a field.
USED = {
    "口": "口语", "口语": "口语", "俚": "俚语", "俚语": "俚语", "美俚": "美俚", "美国俚语": "美俚", "英俚": "英俚",
    "古": "古语", "古语": "古语", "罕": "罕用", "诗": "诗歌", "诗歌用语": "诗歌", "美口": "美口", "贬": "贬义",
    "美": "美国", "英": "英国", "美国英语": "美国", "英国英语": "英国", "人名": "人名", "地名": "地名", "男子名": "男子名",
    "女子名": "女子名", "复": "复数", "复数": "复数",
}
LABEL = re.compile(r"\[([^\[\]]*)\]|〔([^〕]*)〕|【([^】]*)】|<([^<>]{0,12})>")

FORM = r"(?:过去式|过去分词|现在分词|第三人称|第一人称|第二人称|单数|复数|名词|动词|形容词|副词|比较级|最高级|变形|三单|单三|现在时|现在式|ing|-ing|-s)"
WORD = r"[A-Za-z][A-Za-z' -]*?"
# `go的过去式`, `( deprecate的过去式和过去分词 )`, `(joy-ride 的复数)`, `（study的ing形式）`.
OF = re.compile(
    r"[(（]?\s*[(（]?\s*(%s)\s*[)）]?\s*的\s*(%s[^()（）,，;；]{0,16})(?:\s*[)）]|(?=[,，;；])|$)" % (WORD, FORM))
KINDS = [("p", "过去式"), ("d", "过去分词"), ("i", "现在分词"), ("3", "第三人称单数"), ("r", "比较级"), ("t", "最高级"), ("s", "复数")]


def labels(text):
    def one(m):
        name = next((g for g in m.groups() if g is not None), "").strip()
        if name in USED:
            return "（%s）" % USED[name]
        return "（%s）" % name if m[0][0] == "<" and CJK.search(name) else ""
    text = LABEL.sub(one, LABEL.sub(one, text))
    return re.sub(r"[\[\]【】〔〕\\\t│☉\ufeff]", "", text).replace("二氮■", "二氮䓬")


# In the place of a character that was lost: `澳洲\ue236鳞`, `玛┩脂`.
LOST = re.compile(r"[■▽\u2500-\u257f\ue000-\uf8ff]")


# `[计] 副本; DOS内部命令:复制文件\n将几个文件合并成一个文件, 以及…`: it goes on to the next line that begins with a label.
COMMAND = re.compile(
    r"(?:MS-)?DOS(?:内部|外部|批处理|设备驱动|驱动)?(?:命令|程序)\s*[:：].*?(?=(?:\\r|\\n|\r|\n)+\s*(?:\[|%s)|$)" % PARTS, re.S)


def without_command(raw):
    """A command of DOS says nothing new of a word that means something else."""
    def one(m):
        before = LABEL.sub("", COMMAND.sub("", raw[:m.start()]))
        return "" if CJK.search(before) else re.sub(r"(?:\\r|\\n|\r|\n)+\s*", ", ", m[0])
    return COMMAND.sub(one, raw)


def items(text):
    """The meanings in a line and what divides them, not cut inside brackets."""
    out, at, deep = [], 0, 0
    text = text.replace("，", ",").replace("；", ";")
    for i, c in enumerate(text):
        if c in "(（《“":
            deep += 1
        elif c in ")）》”":
            deep = max(0, deep - 1)
        elif c in ",;" and not deep and not (text[i - 1:i].isdigit() and text[i + 1:i + 2].isdigit()):
            out.append((text[at:i], "；" if c == ";" else "，"))
            at = i + 1
    out.append((text[at:], ""))
    return out


def tidy(item):
    s = re.sub(r"\s+", " ", item).strip().strip("。.、:：;；,，").strip()
    s = re.sub(r"\.{2,}|…+", "…", s)
    if s.count("(") + s.count("（") != s.count(")") + s.count("）"):
        s = re.sub(r"[()（）]", "", s) if len(s) < 12 else re.sub(r"[(（][^()（）]*$", "", s).strip()
    if CJK.search(s):
        s = s.replace("(", "（").replace(")", "）")
        s = re.sub(r"\s*([（）])\s*", r"\1", s)
        s = s.replace(",", "，").replace(";", "；")
        s = re.sub(r"(?<=[\u3400-\u9fff]) (?=[\u3400-\u9fff])|(?<=[，；]) +", "", s)
    s = re.sub(r"^（）|（）$", "", s)
    s = re.sub(r"^[=＝]\s*", "同 ", s)
    if len(s) > ROOM:
        s = re.sub(r"（.*", "", s)
        s = s if len(s) <= ROOM else s[:ROOM - 1] + "…"
    if re.fullmatch(r"（(.*)）", s) and s.count("（") == 1 and s[1:-1] in USED.values():
        return ""
    return s


def bare(item):
    return re.sub(r"（[^）]*）|[的地得 ]", "", item)


class Line:
    __slots__ = ("parts", "field", "items", "form", "web")

    def __init__(self, parts, field, its, form, web):
        self.parts, self.field, self.items, self.form, self.web = parts, field, its, form, web


def lines(raw):
    """The lines of a translation, and the forms they say the word is: `[(of, how)]`."""
    out, of = [], []
    for text in re.split(r"(?:\\r|\\n|\r|\n)+", without_command(raw)):
        text = text.strip().strip('"')
        m = re.match(r"\[([^\]]*)\]", text)
        label = m[1].strip() if m else ""
        web = label == "网络"
        field = bool(m) and label not in USED
        here = [(a.strip().lower(), b) for a, b in OF.findall(text)]
        of += here
        text = OF.sub("", text)
        # `(Holdsworth)人名；(英)霍尔兹沃思`.
        text = re.sub(r"\([A-Z][^()]*\)\s*人名[；;]\s*(?:\([^()]*\))?", "[人名] ", text)
        text = labels(text).strip()
        m = LEAD.match(text)
        parts = []
        if m:
            parts = [PART[p] for p in re.findall(r"([a-z]+)\.", m[1])]
            text = text[m.end():]
        got = []
        for item, end in items(text):
            item = re.sub(r"^\s*(?:%s)\s*" % PARTS, "", item)
            item = tidy(item)
            # `foeship (uncountable)`: some were never put into Chinese.
            if CJK.search(item) and not LOST.search(item):
                got.append((item, end or "，"))
        if got or here:
            out.append(Line(parts, field, got, bool(here), web))
    return out, of


ROOM = 56  # Characters in a sense: two lines of the panel.
SENSES = 7


def senses(ls, plain=()):
    """`(said, more)`: a sense for each part of speech, and what the lists of a field add to them. `plain` is said already."""
    if any(not l.web for l in ls):
        ls = [l for l in ls if not l.web]
    seen, by = {bare(i) for _, t in plain for i, _ in items(t)}, {}
    for l in ls:
        if l.field:
            continue
        part = l.parts[0] if l.parts else ""
        here = by.setdefault(part, [])
        for item, end in l.items:
            b = bare(item) or item
            if all(b != bare(i) for i, _ in here) and (part or b not in seen):
                here.append((item, end))
                seen.add(b)
    more = []
    for l in ls:
        for item, end in l.items if l.field else ():
            b = bare(item) or item
            # `乘幂` where there is `幂` says nothing new.
            if not any(b in s or (s in b and len(s) > 1) for s in seen):
                more.append((item, end))
                seen.add(b)
    said = [(p, joined(its)) for p, its in by.items() if its]
    said.sort(key=lambda s: s[0] == "")
    more = [("", joined(more))] if more else []
    return said[:SENSES], more


def merged(found, anywhere=False):
    """Two lists under one part of speech as one, the first of them first: those side by side, or wherever they are."""
    out = []
    for part, text in found:
        at = next((i for i, s in enumerate(out) if s[0] == part and (part or i == len(out) - 1)), None)
        if at is None or not (anywhere or at == len(out) - 1) or not part and (" 的" in out[at][1] or " 的" in text):
            out.append((part, text))
            continue
        its = items(out[at][1])
        said = {bare(i) for i, _ in its}
        its[-1] = (its[-1][0], "；")
        out[at] = (part, joined(its + [i for i in items(text) if bare(i[0]) not in said]))
    return out


def joined(its):
    # ECDICT cut some lines where its field was full: `期望, 盼望; 瞩望; 属望; 企`.
    if len(its) > 3 and its[-2][1] == "；" and re.fullmatch(r"[\u3400-\u9fff]", its[-1][0]):
        its = its[:-1]
    text = last = ""
    for item, end in its:
        more = last + item
        if text and len(text) + len(more) > ROOM:
            break
        text += more
        last = end
    return text


def gist(found, kinds):
    """What a word means in a few characters, for the line that says another is a form of it."""
    want = {"p": "v", "d": "v", "i": "v", "3": "v", "r": "a", "t": "a", "s": "n"}
    first = want.get(kinds[:1], "")
    pick = next((t for p, t in found if first and p.startswith(first) and p != "abbr."), found[0][1] if found else "")
    text = ""
    for item, end in items(pick)[:4]:
        item = item.strip()
        if len(text) + len(item) > 20:
            break
        text += ("，" if text else "") + item
    if not text and pick:
        # `高等考证（对文学作品、尤指对《圣经》的科学研究）`: the first is longer than that by itself.
        first = items(pick)[0][0].strip()
        text = re.sub(r"（[^（）]*）", "", first) or first
        text = text if len(text) <= 20 else text[:19] + "…"
    return text


def from_word(base, how, kinds=""):
    """`leave 的过去式：离开`."""
    return "%s 的%s：%s" % (base.head, how, gist(base.senses, kinds))


NAMED = re.compile("人名(?!单)|地名|姓氏|男子名|女子名")


def unrelated(w, base, kinds):
    """Whether ECDICT only took `w`, which means something else, for a form: `sled` of `sle`, `James` of `jame`."""
    if all(part == "abbr." or NAMED.search(text) for part, text in base.senses):
        return True
    name = w.head[:1].isupper() or any(NAMED.search(text) for _, text in w.senses)
    # `banter` is not more `bant`. A name mostly ends in `s` or `ing` by chance; `Americanized` does not.
    return not base.rank and bool(set(kinds) & set("rt") or name and set(kinds) & set("s3i"))


# --- Forms ---------------------------------------------------------------------------------------

def guesses(w):
    """The words `w` may be a form of by rule, in the order `words.rs` tries them. The two must agree."""
    out = []
    if w.endswith("'s"):
        out.append(w[:-2])
    if w.endswith("ies"):
        out += [w[:-3] + "y", w[:-1]]
    elif w.endswith("s") and not w.endswith(("ss", "us", "is", "'s")):
        if w.endswith(("ses", "xes", "zes", "ches", "shes", "oes")):
            out.append(w[:-2])
        out.append(w[:-1])
    for end in ("ed", "ing"):
        if w.endswith(end):
            stem = w[:-len(end)]
            if end == "ed" and stem.endswith("i"):
                out.append(stem[:-1] + "y")
            if end == "ing" and stem.endswith("y"):
                out.append(stem[:-1] + "ie")
            out += [stem + "e", stem]
            if len(stem) > 2 and stem[-1] == stem[-2]:
                out.append(stem[:-1])
    return [g for g in out if len(g) > 2]


# --- What is kept --------------------------------------------------------------------------------

def number(s):
    return int(s) if s else 0


class Word:
    __slots__ = ("key", "head", "uk", "us", "senses", "of", "rank", "row")


def table(path):
    with open(path, encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f))


# Words so small that a field only knows them as abbreviations: `be`, in computing, `后端`.
SMALL = set(
    "a about after all am an and any are as at be been but by can come could did do does down for from get go good had has have he her "
    "him his how i if in into is it its just like make may me might mine more most must my no nor not now of off on one or our out "
    "over see she so some such than that the their them then there they this to too two under up us was we were what when which "
    "who will with would yes yet you your".split())
FIELD_ENDS = ("科", "属", "目", "亚科", "菌", "酸", "酶", "碱", "素", "病", "症", "炎", "术")
AFFIX = re.compile(r"^(?:un|re|non|pre|over|under|mis|dis|out|sub|super|multi|inter|anti|de|co|micro|self|auto|cyber|e)-?(.{3,})$")
TAIL = [("ness", ""), ("ly", ""), ("able", ""), ("able", "e"), ("er", ""), ("er", "e"), ("or", "e"), ("less", ""), ("ful", ""),
        ("ish", ""), ("ism", ""), ("ist", ""), ("ship", ""), ("like", ""), ("ize", ""), ("ise", ""), ("ization", ""),
        ("isation", ""), ("ability", ""), ("ability", "e"), ("iness", "y"), ("ily", "y"), ("ity", ""), ("ity", "e"), ("y", "")]


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    source = sys.argv[1]
    say = sys.argv[sys.argv.index("--say") + 1:] if "--say" in sys.argv else None
    rows = {}
    for row in table(source):
        key = re.sub(r"\s+", " ", row["word"].replace("’", "'")).strip().lower()
        if key and len(key.encode()) < 100 and row["translation"].strip():
            rows.setdefault(key, row)

    rank, common = {}, {}
    for key, row in rows.items():
        got = [n for n in (number(row["bnc"]), number(row["frq"])) if n]
        if got:
            rank[key] = common[key] = min(got)
    # A form is as common as its word, when it comes to telling common phrases.
    link, listed = {}, {}
    for key, row in rows.items():
        for part in row["exchange"].split("/"):
            kind, _, form = part.partition(":")
            form = form.strip().lower()
            if kind == "0" and form and form != key:
                link[key] = form
                if form in rank:
                    common[key] = min(common.get(key, 1 << 30), rank[form])
    for key, row in rows.items():
        for part in row["exchange"].split("/"):
            kind, _, form = part.partition(":")
            form = form.strip().lower()
            if kind in "pdi3s" and form and key in rank:
                common[form] = min(common.get(form, 1 << 30), rank[key])
                if form != key and rank[key] < rank.get(listed.get(form), 1 << 30):
                    listed[form] = key
    for w in "a an the to of in on at by for with from as is was were be been am are i's one's oneself somebody someone sb sth".split():
        common.setdefault(w, 1)

    extra = extras(os.path.join(HERE, "extra.txt"))
    parsed, made = {}, {}

    def read(key):
        if key not in parsed:
            parsed[key] = lines(rows[key]["translation"])
        return parsed[key]

    def kinds_of(key):
        """`(word, kinds)` where `key` is a form of another word."""
        row = rows[key]
        of, kinds = link.get(key), ""
        # `cached` is said to be of `cach`, and `does` of `doe`: the word that lists it and is far more common is meant.
        told = [a for a, _ in read(key)[1] if a in rank and a != key]
        by = min([listed.get(key), *told], key=lambda k: rank.get(k, 1 << 30))
        if by and by != of and of and (rank[by] * 20 < rank.get(of, 1 << 30) or by in told and rank[by] < rank.get(of, 1 << 30)):
            here = rows[by]["exchange"].split("/")
            return by, "".join(k for k, _ in KINDS if k + ":" + key in here)
        if of:
            for part in row["exchange"].split("/"):
                if part.startswith("1:"):
                    kinds = part[2:]
        said = [(a, b) for a, b in read(key)[1] if a != key and a in rows]
        if not of and said:
            of = said[0][0]
        if of not in rows or of == key:
            return None, ""
        if not kinds and said:
            how = said[0][1]
            kinds = "".join(k for k, name in KINDS if name[:3] in how) or ("i" if "ing" in how else "")
        return of, "".join(k for k, _ in KINDS if k in kinds)

    def make(key):
        """The word as it is written down, or None when nothing worth saying is left of it."""
        if key not in made:
            made[key] = None  # Two words that each say they are a form of the other.
            made[key] = build(key)
        return made[key]

    def build(key):
        row, more = rows.get(key), extra.get(key)
        w = Word()
        w.key, w.row, w.of, w.rank = key, row, "", rank.get(key, 0)
        if more and (more["alone"] or not row):
            w.head, w.uk, w.us, w.of, w.senses = more["head"], more["uk"], more["us"], more["of"], more["senses"]
            if row and not w.uk and not w.us:
                w.uk, w.us = sound(row["phonetic"])
            return w
        if not row:
            return None
        w.head = re.sub(r"\s+", " ", row["word"].replace("’", "'")).strip()
        # ECDICT keeps one of `Polish` and `polish`; a capital does not go with a verb.
        if w.head != key and re.search(r"(?:^|/)i:", row["exchange"]) and re.search(r"(?:^|\\n)\s*v[ti]?\.", row["translation"]):
            w.head = key
        w.uk, w.us = sound(row["phonetic"])
        ls, _ = read(key)
        if key in SMALL:
            ls = [l for l in ls if not l.field] or ls
        of, kinds = kinds_of(key)
        base = make(of) if of else None
        while base and base.of and not base.senses:
            base = make(base.of)
        if not base or base.key == key:
            plain, field = senses(ls)
            w.senses = plain + field
        else:
            stars, oxford = number(row["collins"]), number(row["oxford"])
            tested = stars >= 2 or oxford or row["tag"]
            # A line that ends `（study的复数）` gives the meanings of the word it is a form of.
            own = [l for l in ls if not l.form or oxford or stars >= 2]
            if set(kinds) <= set("s3") and re.fullmatch(r"\s*pl\.[^\\]*", row["translation"]):
                own = []
            plain, field = senses(own) if w.rank or tested else ([], [])
            w.senses = plain
            known = {bare(i) for _, t in base.senses for i, _ in items(t)}
            if all(bare(i) in known for _, t in plain for i, _ in items(t)):
                plain, field = [], []
            if not kinds:
                # `persecutory`, of which ECDICT says only `persecute的变形`.
                plain, field = senses(ls)
                part = next((p for l in ls for p in l.parts), "")
                w.senses = plain + field or [(part, from_word(base, "派生词"))]
            elif not plain:
                w.of, w.senses = base.key, []
            elif unrelated(w, base, kinds):
                w.senses = plain + field
            else:
                far = w.rank / base.rank if w.rank and base.rank else 1 << 30 if base.rank else 1
                if set(kinds) & set("rt"):
                    first = True
                elif not w.rank:
                    first = bool(oxford or stars >= 2) and not set(kinds) & set("pd")
                elif "p" in kinds and "d" not in kinds:
                    first = far < 3
                else:
                    first = far <= 3 or far <= 10 and (stars >= 3 or bool(oxford))
                if first:
                    how = "、".join(name for k, name in KINDS if k in kinds)
                    w.senses = plain + [("", from_word(base, how, kinds))] + field
                else:
                    w.of, w.senses = base.key, plain[:2]
        if more:
            said = {bare(i) for _, t in more["senses"] for i, _ in items(t)}
            old = [s for s in w.senses if not all(bare(i) in said for i, _ in items(s[1]))]
            w.senses = merged(more["senses"] + old if more["first"] else old + more["senses"], anywhere=True)
            w.uk, w.us = more["uk"] or w.uk, more["us"] or w.us
        w.senses = merged(w.senses)[:SENSES]
        return w if w.senses or w.of else None

    if say is not None:
        for key in " ".join(say).split(","):
            w = make(key.strip().lower())
            print(key, "->", w and (w.head, w.of, w.uk, w.us, w.senses))
        return

    # --- In the order they are wanted: what does not fit is left out from the end.
    name = re.compile(r"\[(?:人名|地名|男子名|女子名)\]|[（(](?:人名|姓氏)|人名；|姓氏")

    def tier(key):
        """Which are taken first: 0 is what a test or a dictionary for learners has, None is never taken."""
        row = rows[key]
        text = row["translation"]
        if key in extra or row["tag"] or number(row["collins"]) or number(row["oxford"]):
            return 0
        if key in rank:
            return 1
        words = key.split(" ")
        web = text.startswith("[网络]")
        field = text.lstrip().startswith("[") and not web
        if len(words) > 1:
            if len(words) > (4 if field else 6) or web or not re.fullmatch(r"[a-z' .-]+", key):
                return None
            # `words.rs` finds `looking forward to` as a form, and says so.
            if len(words) > 2 and words[0].endswith(("ing", "s")) and " ".join([link.get(words[0], ""), *words[1:]]) in rows:
                return None
            far = max(common.get(w, 1 << 30) for w in key.replace("-", " ").split())
            if not field:
                return 2 if far <= 8000 else 5 if far <= 20000 and len(words) <= 4 else None
            if text.lstrip().startswith("[计]"):
                return 3 if far <= 5000 else 6 if far <= 12000 and len(words) == 2 else None
            return None
        if web or name.search(text) or not re.fullmatch(r"[a-zà-ÿ][a-zà-ÿ'.-]*", key):
            return None
        if key in link and link[key] in rows:
            return 4 if link[key] in common else None
        if text.lstrip().startswith("[计]") or "\\n[计]" in text:
            return 3
        if field:
            return None
        pieces = key.split("-")
        if len(pieces) > 1:
            return 3 if all(common.get(p, 1 << 30) <= 12000 for p in pieces) else None
        m = AFFIX.match(key)
        stem = [m[1]] if m else []
        stem += [key[:-len(a)] + b for a, b in TAIL if key.endswith(a) and len(key) - len(a) > 2]
        if any(common.get(s, 1 << 30) <= 15000 for s in stem):
            return 3
        if any(common.get(key[:i], 1 << 30) <= 15000 and common.get(key[i:], 1 << 30) <= 15000 for i in range(3, len(key) - 2)):
            return 3
        if not row["phonetic"] or row["word"][:1].isupper() or not re.match(r"\s*(?:n|a|adj|v|vt|vi|adv|int)\.", text):
            return None
        # Plants, diseases and salts, in the tens of thousands.
        if re.search(r"\[(?!口|俚|美|英|古)", text) or text.split("\\n")[0].rstrip().endswith(FIELD_ENDS):
            return None
        # Those left over have no rank. The short ones are the likelier to be met.
        return 6 + len(key)

    tiers = {}
    for key in rows:
        t = tier(key)
        if t is not None:
            tiers.setdefault(t, []).append(key)
    for key in extra:
        if key not in rows:
            tiers.setdefault(0, []).append(key)

    keep, blob = {}, b""
    for t in sorted(tiers):
        for key in sorted(tiers[t]):
            w = make(key)
            if w:
                keep[key] = w
                if w.of:
                    base = make(w.of)
                    if not base:
                        sys.exit("%s is said to be a form of %s, of which there is nothing" % (key, w.of))
                    keep.setdefault(w.of, base)
        count, more = write(keep, rank)
        if len(more) > LIMIT:
            print("tier %2d: %6d words, %d bytes: too much, left out" % (t, len(tiers[t]), len(more)))
            break
        blob = more
        print("tier %2d: %6d words, %6d with it, %6d records, %d bytes" % (t, len(tiers[t]), len(keep), count, len(blob)))
    if not blob:
        sys.exit("The first tier alone is larger than LIMIT: %s stays as it was" % OUT)
    print("sha256", hashlib.sha256(blob).hexdigest(), "zlib", zlib.ZLIB_RUNTIME_VERSION)
    with open(OUT, "wb") as f:
        f.write(blob)


def extras(path):
    """Our own words; `extra.txt` says how they are written."""
    out = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n")
            if not line or line.startswith("#"):
                continue
            head, uk, us, text = (p.strip() for p in line.split("::"))
            mark = head[0] if head[0] in "+^" else ""
            head = head[len(mark):]
            of, got = "", []
            if text.startswith("="):
                of, text = text[1:], ""
            for s in text.split(" | ") if text else ():
                m = re.match(r"([a-z]+\.) (.*)", s)
                got.append((m[1], m[2]) if m else ("", s))
            assert head.lower() not in out, head
            out[head.lower()] = {
                "head": head, "uk": uk, "us": us, "of": of, "senses": got, "alone": not mark, "first": mark == "^"}
    return out


# --- The file ------------------------------------------------------------------------------------

def write(keep, rank):
    """`FTW1`, how many blocks, then of each its first word and where it begins; then the blocks. See `words.rs`."""
    records = {}
    for key, w in keep.items():
        records[key] = (w.head if w.head != key else "", w.of, w.uk if not w.of else "", w.us if not w.of else "", w.senses)

    whole = {k for k, w in keep.items() if not w.of}

    def rule(form):
        return next((g for g in guesses(form) if g in whole), None)

    # The forms the source knows that no rule finds, or for which a rule finds another word.
    forms = {}
    for key, w in keep.items():
        if w.of and not w.senses:
            forms[key] = w.of
        if not w.row or w.of:
            continue
        for part in w.row["exchange"].split("/"):
            kind, _, form = part.partition(":")
            form = form.strip().lower()
            if kind in "pdi3rts" and kind and re.fullmatch(r"[a-z' -]+", form) and form != key and form not in whole and form not in records:
                old = forms.get(form)
                if old is None or (rank.get(key, 1 << 30), key) < (rank.get(old, 1 << 30), old):
                    forms[form] = key
    for form, of in forms.items():
        if of not in whole:
            continue
        if rule(form) == of:
            records.pop(form, None)
        else:
            records[form] = ("", of, "", "", [])

    lines = {}
    for key, (head, of, uk, us, found) in records.items():
        lines[key] = "\x1f".join([head, of, uk, us] + ["%s\t%s" % s for s in found]).rstrip("\x1f")
    return len(lines), pack(lines)


def pack(lines):
    """The file: of each key what is said of it, in one line that the reader takes apart."""
    blocks, names, texts, size, before = [], bytearray(), [], 0, b""
    order = sorted(lines, key=lambda k: k.encode())

    def close():
        body = struct.pack("<H", len(texts)) + bytes(names) + "\x1e".join(texts).encode()
        press = zlib.compressobj(9, zlib.DEFLATED, -15, 9)
        blocks.append((first, len(body), press.compress(body) + press.flush()))

    first = None
    for key in order:
        raw = key.encode()
        text = lines[key]
        if first is not None and size > BLOCK:
            close()
            names, texts, size, before, first = bytearray(), [], 0, b"", None
        if first is None:
            first = raw
        shared = 0
        while shared < min(len(before), len(raw)) and before[shared] == raw[shared]:
            shared += 1
        names += bytes([shared, len(raw) - shared]) + raw[shared:]
        texts.append(text)
        size += len(raw) - shared + 3 + len(text.encode())
        before = raw
    close()
    index, at = bytearray(), 0
    for first, long, packed in blocks:
        index += struct.pack("<IIB", at, long, len(first)) + first
        at += len(packed)
    head = b"FTW1" + struct.pack("<II", len(blocks), len(index))
    return head + bytes(index) + b"".join(p for _, _, p in blocks)


if __name__ == "__main__":
    main()
