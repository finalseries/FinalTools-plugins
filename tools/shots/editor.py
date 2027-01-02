"""The store's pictures of 文件编辑器: its window with made-up files, on a desktop nobody sees. Needs Pillow, and Edge to make the
PDF. The Chinese pictures in the store are older than this, and
in SHOTS what is clicked on a page is where the English words are.

    cargo build -p editor
    python tools/shots/editor.py <zh | en> <folder of pictures> [word pdf sign document]

Or anything else of it, with the steps of `storyboard.py` and the ones below, after the kind of file:

    python tools/shots/editor.py en <folder> "docx; size 800 600; click 300 300; shot narrow"
"""
from __future__ import annotations

import ctypes
import os
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

from storyboard import Window
from window import built, point, user
from window import language as language_of

PROGRAM = built("editor-plugin")
EDGE = Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)"), "Microsoft/Edge/Application/msedge.exe")
ENGLISH = {
    "font": "Calibri",
    "docx": [
        ("Title", "Spring Book Talks"), ("Subtitle", "Harbor Book Club  ·  March 6, 2027"), ("Heading1", "Program"),
        ("", "Three members will each present a book for twenty minutes, with ten minutes for questions. "
             "**Doors open at 1:30 PM**, so please arrive early. ==Send in your slides by March 1==."),
        [("Time", "What", "Who"), ("1:30 PM", "Sign-in and seating", "Emma"), ("2:00 PM", "Three book talks", "Noah"),
         ("3:30 PM", "Discussion and book swap", "Mia")],
        ("Heading1", "What to Bring"), ("List", "Projector and adapter"), ("List", "Forty name cards"),
        ("List", "Tea and coffee for every table"),
    ],
    "pdf": """<h1>Venue Rental Agreement</h1><p>Owner: Greenstone Arts Center<p>Renter: Harbor Book Club
<h2>1. Venue and Time</h2><p>The Owner rents the lecture hall on the second floor to the Renter for an afternoon of book talks.
The rental is from 1:30 PM to 5:30 PM on March 6, 2027, including setup and cleanup.
<table><tr><th>Item<th>Quantity<th>Unit Price<th>Amount<tr><td>Lecture hall<td>4 hours<td>$75<td>$300<tr><td>Projector and sound
<td>1 set<td>$50<td>$50<tr><td>Tea and coffee<td>40 cups<td>$2<td>$80</table>
<h2>2. Fees and Payment</h2><p>The total is $430. The Renter pays within three days of signing, and the Owner then gives a receipt.
Cancellations seven days ahead get a full refund. After that, half is refunded.
<h2>3. Responsibilities</h2><p>The Owner makes sure that the hall, lights, projector, and sound system work, and has one person on
site. The Renter looks after the guests, puts the tables and chairs back afterward, and pays for any damage.
<p class=s><span>Owner (signature):</span><span>Renter (signature):</span>
<section><h1>Appendix A: Lecture Hall</h1><p>The hall seats sixty. The entrance is on the east side, next to the stairs.</section>
<section><h1>Appendix B: Equipment</h1><p>One projector, two wireless microphones, one set of speakers, and forty chairs.</section>""",
    "md": "# Weekly Report\n\nWe finished **two things** this week, with one to go.\n\n- [x] Test the new sign-in page\n"
          "- [ ] Write the help page\n\n| Project | Progress |\n| --- | --- |\n| Mobile app | 80% |\n| Website | Done |\n\n"
          "> Review on Monday\n",
    "signs": "Anna Reed", "says": "Please sign by March 1",
}
CHINESE = {
    "font": "微软雅黑",
    "docx": [
        ("Title", "读书分享会活动方案"), ("Subtitle", "山海读书会  ·  2027 年 3 月 6 日"), ("Heading1", "活动安排"),
        ("", "这次请三位成员各讲一本书，每人二十分钟，留十分钟提问。**签到从 13:30 开始**，请提前十分钟到场；==讲稿请在 3 月 1 日前发来==。"),
        [("时间", "内容", "负责人"), ("13:30", "签到、领座位牌", "小林"), ("14:00", "三本书的分享", "阿远"), ("15:30", "自由交流与换书", "小满")],
        ("Heading1", "要准备的东西"), ("List", "投影仪和转接头"), ("List", "座位牌四十个"), ("List", "每桌一壶茶水"),
    ],
    "pdf": """<h1>场地租用协议</h1><p>甲方：青石文化活动中心<p>乙方：山海读书会
<h2>一、场地与时间</h2><p>甲方将二楼报告厅租给乙方，用于举办读书分享活动。租用时间为 2027 年 3 月 6 日 13:30 至 17:30，含布置和收场的时间。
<table><tr><th>项目<th>数量<th>单价（元）<th>小计（元）<tr><td>报告厅<td>4 小时<td>300<td>1,200<tr><td>投影与音响<td>1 套<td>200<td>200
<tr><td>茶水<td>40 份<td>8<td>320</table>
<h2>二、费用与付款</h2><p>费用合计 1,720 元。乙方在签署本协议后三天内付清，甲方收款后开具收据。乙方在活动开始七天前取消的，甲方全额退款；七天以内取消的，退回一半。
<h2>三、双方的责任</h2><p>甲方保证场地、照明、投影和音响能正常使用，并安排一位工作人员在场。乙方负责参加者的秩序和安全，活动结束后将桌椅放回原处；损坏设施的，照价赔偿。
<p class=s><span>甲方（签字）：</span><span>乙方（签字）：</span>
<section><h1>附件一　报告厅平面图</h1><p>报告厅可坐六十人，入口在东侧，靠近楼梯。</section>
<section><h1>附件二　设备清单</h1><p>投影仪一台，无线话筒两支，音箱一组，椅子四十把。</section>""",
    "md": "# 周报\n\n这周做完了 **两件事**，还剩一件。\n\n- [x] 接口联调\n- [ ] 写说明\n\n| 名称 | 进度 |\n| --- | --- |\n| 甲 | 80% |\n"
          "| 乙 | 完成 |\n\n> 下周一评审\n",
    "signs": "An", "says": "请在 3 月 1 日前签好",
}
SHOTS = {
    "word": "docx; size 1040 680; click 560 347; move 700 690; shot word",
    "pdf": "pdf; size 1100 700; click 500 18; click 700 382; move 800 650; shot pdf",
    "sign": "pdf; size 1100 700; wheel 600 400 -3; drag 614 200 796 200; click 312 18; click 408 18; click 283 475; type {says};"
            "key escape; key escape; click 615 18; wait 1; click 660 75; click 872 408; move 700 620; shot sign",
    "document": "md; size 1000 680; move 500 600; shot document",
}
STYLE = """<meta charset=utf-8><style>@page{size:%s;margin:0}body{margin:0;font:11.5pt/1.75 %s}h1{font:bold 20pt %s;
text-align:center;margin:0 0 22pt}h2{font:bold 12.5pt %s;margin:14pt 0 3pt}p{margin:0 0 3pt}body,section{padding:72pt 68pt 0}
section{padding-left:0;padding-right:0;break-before:page}table{border-collapse:collapse;width:100%%;margin:8pt 0}td,th{border:.8pt solid
#555;padding:3.5pt 9pt;text-align:left}th{background:#edf0f9;text-align:center;font-family:%s}.s{margin-top:34pt;display:flex}
.s span{width:50%%}</style>"""
W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
OFFICE = "application/vnd.openxmlformats-officedocument.wordprocessingml."
RELATIONS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def word(of: dict, file: Path) -> None:
    """A document with the styles that Word's own new ones have."""
    def run(words: str, how: str = "") -> str:
        return f'<w:r><w:rPr>{how}</w:rPr><w:t xml:space="preserve">{words}</w:t></w:r>'

    def paragraph(style: str, words: str) -> str:
        runs = ""
        for n, part in enumerate(words.split("**")):
            for m, piece in enumerate(part.split("==")):
                runs += run(piece, "<w:b/>" * (n % 2) + '<w:highlight w:val="yellow"/>' * (m % 2)) if piece else ""
        return f'<w:p><w:pPr><w:pStyle w:val="{style or "Normal"}"/></w:pPr>{runs}</w:p>'

    def table(rows: list) -> str:
        cell = lambda words, n: f'<w:tc><w:tcPr><w:tcW w:w="3008" w:type="dxa"/></w:tcPr><w:p><w:pPr><w:spacing w:after="0"/></w:pPr>{run(words, "" if n else "<w:b/>")}</w:p></w:tc>'
        lines = "".join(f'<w:{s} w:val="single" w:sz="6" w:color="000000"/>' for s in ("top", "left", "bottom", "right", "insideH", "insideV"))
        rows_ = "".join("<w:tr>" + "".join(cell(w, n) for w in row) + "</w:tr>" for n, row in enumerate(rows))
        return f'<w:tbl><w:tblPr><w:tblW w:w="9024" w:type="dxa"/><w:tblInd w:w="0" w:type="dxa"/><w:tblBorders>{lines}</w:tblBorders></w:tblPr><w:tblGrid>' \
               + '<w:gridCol w:w="3008"/>' * 3 + f"</w:tblGrid>{rows_}</w:tbl>"

    def style(name: str, called: str, p: str, r: str) -> str:
        return f'<w:style w:type="paragraph" w:styleId="{name}"><w:name w:val="{called}"/><w:pPr>{p}</w:pPr><w:rPr>{r}</w:rPr></w:style>'

    body = "".join(table(of_) if isinstance(of_, list) else paragraph(*of_) for of_ in of["docx"])
    page = '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>'
    font, blue = of["font"], '<w:color w:val="1F3864"/>'
    styles = (
        f'<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:eastAsia="{font}"/><w:sz w:val="22"/>'
        "</w:rPr></w:rPrDefault></w:docDefaults>"
        + style("Normal", "Normal", '<w:spacing w:after="120" w:line="276" w:lineRule="auto"/>', "").replace("<w:style ", '<w:style w:default="1" ')
        + style("Title", "Title", '<w:pBdr><w:bottom w:val="single" w:sz="8" w:space="4" w:color="4F81BD"/></w:pBdr><w:spacing w:after="240"/>'
                                  '<w:jc w:val="center"/>', f'{blue}<w:sz w:val="52"/>')
        + style("Subtitle", "Subtitle", '<w:spacing w:after="480"/><w:jc w:val="center"/>', '<w:i/><w:color w:val="7F7F7F"/>')
        + style("Heading1", "heading 1", '<w:spacing w:before="360" w:after="60"/>', f'<w:b/>{blue}<w:sz w:val="28"/>')
        + style("List", "List Bullet", '<w:numPr><w:numId w:val="1"/></w:numPr><w:spacing w:after="60"/>', "")
    )
    numbers = ('<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/><w:pPr>'
               '<w:ind w:left="360" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>')
    parts = {"document": f"<w:body>{body}{page}</w:body>", "styles": styles, "numbering": numbers}
    with zipfile.ZipFile(file, "w", zipfile.ZIP_DEFLATED) as out:
        types = "".join(f'<Override PartName="/word/{n}.xml" ContentType="{OFFICE}{n}{".main" * (n == "document")}+xml"/>' for n in parts)
        out.writestr("[Content_Types].xml", '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default '
                     'Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' + types + "</Types>")
        tie = lambda n, kind, to: f'<Relationship Id="rId{n}" Type="{RELATIONS}/{kind}" Target="{to}"/>'
        ties = '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>'
        out.writestr("_rels/.rels", ties.format(tie(1, "officeDocument", "word/document.xml")))
        out.writestr("word/_rels/document.xml.rels", ties.format(tie(1, "styles", "styles.xml") + tie(2, "numbering", "numbering.xml")))
        for name, inside in parts.items():
            out.writestr(f"word/{name}.xml", f'<w:{name} xmlns:w="{W}">{inside}</w:{name}>')


def samples(of: dict, language: str, folder: Path) -> None:
    word(of, folder / "a.docx")
    (folder / "a.md").write_text(of["md"], encoding="utf-8", newline="\n")
    plain, bold = ("Cambria", "Arial") if language == "en" else ("SimSun", "SimHei")
    page = folder / "a.html"
    page.write_text(STYLE % ("Letter" if language == "en" else "A4", plain, bold, bold, bold) + of["pdf"], encoding="utf-8")
    subprocess.run([EDGE, "--headless=new", "--disable-gpu", "--no-pdf-header-footer", f"--user-data-dir={folder / 'edge'}",
                    f"--print-to-pdf={folder / 'a.pdf'}", page.as_uri()], check=True, capture_output=True, timeout=120)
    # The signature that was kept from last time.
    kept = folder / "data/signatures/1.png"
    kept.parent.mkdir(parents=True)
    hand = ImageFont.truetype("C:/Windows/Fonts/Inkfree.ttf", 150)
    picture = Image.new("RGBA", (round(hand.getlength(of["signs"])) + 30, 200))
    ImageDraw.Draw(picture).text((15, 10), of["signs"], font=hand, fill="black", stroke_width=2)
    picture.crop(picture.getbbox()).save(kept)


class Editor(Window):
    def __init__(self, folder: Path, kind: str) -> None:
        super().__init__(f'"{PROGRAM}" --data "{folder / "data"}" "{folder / f"a.{kind}"}"', "ft-editor-shots")

    def begin(self) -> None:
        time.sleep(3)

    def do(self, steps: str, out: Path) -> None:
        """Also `drag <from> <to>`, `type <words>` and `wheel <x> <y> <turns, down below 0>`."""
        for step in steps.split(";"):
            what, *more = step.split()
            if what == "drag":
                self.drag([*map(float, more)], 8, 0.8)
            elif what == "type":
                for letter in step.strip().removeprefix("type "):
                    self.send(0x102, ord(letter), 1)
            elif what == "wheel":
                # Where it is on the screen, and not in the window.
                inside, corner = self.at(*map(float, more[:2])), self.inside()[2]
                place = point((inside & 0xFFFF) + corner.x, (inside >> 16) + corner.y)
                for _ in range(abs(int(more[2]))):
                    self.send(0x20A, (120 if int(more[2]) > 0 else 0xFF88) << 16, place)
                time.sleep(0.8)
            else:
                super().do(step, out)


def main() -> None:
    language, out, which = language_of(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:]
    out.mkdir(parents=True, exist_ok=True)
    user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    os.environ["FT_PLUGIN_LANGUAGE"] = language
    of = ENGLISH if language == "en" else CHINESE
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        samples(of, language, Path(folder))
        for steps in which or SHOTS:
            kind, steps = SHOTS.get(steps, steps).split(";", 1)
            with Editor(Path(folder), kind) as window:
                window.do(steps.replace("{says}", of["says"]), out)


if __name__ == "__main__":
    main()
