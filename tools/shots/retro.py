"""Makes the store's pictures of 复古游戏 (`docs/store.md`): the plug-in's own window as the graphics card draws it, in FinalTools' window.
No game that is sold is in them. The covers of the other consoles' games are drawn here, and there are no such games. The
games themselves are not in this repository; these may be shown, and go into one folder:

    Skyland.gba                      Evan Bowman, MPL-2.0            https://github.com/evanbowman/skyland-gba
    Tobu Tobu Girl.gb                Tangram Games, CC BY 4.0        https://github.com/SimonLarsen/tobutobugirl
    Tobu Tobu Girl Deluxe.gbc        Tangram Games, CC BY 4.0        https://github.com/SimonLarsen/tobutobugirl-dx
    Shock Lobster.gb                 Dave VanEe, zlib                https://github.com/tbsp/shock-lobster
    Libbet and the Magic Floor.gb    Damian Yerrick, zlib            https://github.com/pinobatch/libbet

    python tools/shots/retro.py deck <new folder> <folder with the games> <folder with ES-DE's es_systems.xml and es_find_rules.xml>
    FT_STORE=1 FT_DECK=<new folder>/appdata FT_LOOK=<folder> cargo test -p retro --lib -- --ignored pictures
    python tools/shots/retro.py store <that folder>

In English (`<name>-en.png`): `FT_PLUGIN_LANGUAGE=en` for the last two of these.

Needs Pillow, Chrome or Edge, and Windows' own fonts.
"""
import math
import os
import pathlib
import random
import shutil
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw

from window import language

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
GAMES = ["Skyland.gba", "Tobu Tobu Girl.gb", "Tobu Tobu Girl Deluxe.gbc", "Shock Lobster.gb", "Libbet and the Magic Floor.gb"]
ENDS = {"ps2": "iso", "psp": "iso", "snes": "sfc", "nds": "nds", "psx": "chd", "gc": "rvz", "switch": "xci", "n64": "z64"}


def lg(i,*c,x=0): 
    n=len(c)-1
    return f'<linearGradient id="{i}" x2="{x}" y2="{1-x}">'+''.join(f'<stop offset="{k/n}" stop-color="{v}"/>' for k,v in enumerate(c))+'</linearGradient>'
def rect(x,y,w,h,f,r=0,e=''): return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{f}" {e}/>'
def circ(x,y,r,f,e=''): return f'<circle cx="{x}" cy="{y}" r="{r}" fill="{f}" {e}/>'
def poly(p,f,e=''): return f'<polygon points="{p}" fill="{f}" {e}/>'
def path(d,f,e=''): return f'<path d="{d}" fill="{f}" {e}/>'
def hill(w,h,y,a,l,p,f):
    q=' '.join(f'L{x} {y+a*math.sin(x/l+p)+a*.4*math.sin(x/l*2.3+p*2):.1f}' for x in range(0,w+11,10)); return path(f'M0 {h}{q}L{w} {h}Z',f)
def peaks(w,h,ps,f,snow=None):
    o=''
    for x,y,b in ps:
        o+=poly(f'{x-b},{h} {x},{y} {x+b},{h}',f)
        if snow:
            s=.2; t=(h-y)*s; o+=poly(f'{x-b*s},{y+t} {x},{y} {x+b*s},{y+t} {x+b*s*.45},{y+t*.72} {x},{y+t*1.12} {x-b*s*.45},{y+t*.72}',snow)
    return o
def stars(w,h,n,s,f='#fff'): 
    r=random.Random(s); return ''.join(circ(r.randrange(w),r.randrange(h),r.choice([1.5,2,3]),f,f'opacity="{r.uniform(.4,1):.2f}"') for _ in range(n))
def text(x,y,ls,s,f='#fff',font='Segoe UI Black',sp=0,e='',lh=.95): 
    return ''.join(f'<text x="{x}" y="{y+k*s*lh}" font-family="{font}" font-size="{s}" fill="{f}" text-anchor="middle" letter-spacing="{sp}" {e}>{t}</text>' for k,t in enumerate(ls))
def cloud(x,y,s,f,o=1): return f'<g transform="translate({x} {y}) scale({s})" opacity="{o}">'+circ(0,0,40,f)+circ(48,-22,52,f)+circ(104,-4,42,f)+rect(-40,-2,186,42,f,20)+'</g>'
C=[]
def add(sys_,name,w,h,defs,body): C.append((sys_,name,w,h,f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><defs>{defs}</defs>{body}</svg>'))
# --- PlayStation 2
w,h=500,710
add('ps2','Harbor Lights',w,h,lg('a1','#0e1a3f','#27407c','#e58a6b','#ffd08a')+lg('a2','#fff3b8','#fff3b800',x=1)+lg('a3','#2c4a83','#101b3d'),
 rect(0,0,w,h,'url(#a1)')+stars(w,300,50,1)+poly('300,300 0,190 0,330','#ffe9a0','opacity=".45"')+poly('330,300 500,250 500,340','#ffe9a0','opacity=".35"')
 +rect(0,520,w,190,'url(#a3)')+''.join(rect(180+k*7,530+k*19,260-k*14,6,'#ffd08a',3,f'opacity="{.8-k*.08}"') for k in range(8))
 +path('M210 540 Q300 440 420 540Z','#0b1330')+poly('290,540 298,320 332,320 340,540','#f6efe2')+poly('294,430 296,380 334,380 336,430','#d9503f')+poly('291,515 293,475 337,475 339,515','#d9503f')
 +rect(290,308,50,12,'#0b1330',3)+rect(298,278,34,32,'#ffe9a0',4)+poly('292,280 315,252 338,280','#d9503f')
 +path('M60 580 h110 l-18 34 h-74z','#0b1330')+rect(110,520,4,60,'#0b1330')+poly('116,524 160,572 116,572','#f6efe2')+text(250,120,['HARBOR','LIGHTS'],78,'#fff3dc','Bahnschrift',6,'font-weight="700"'))
add('ps2','Iron Orchard',w,h,lg('b1','#f2c14e','#e8743b','#8d2f3c'),
 rect(0,0,w,h,'url(#b1)')+circ(250,360,140,'#ffe3a1','opacity=".85"')+hill(w,h,560,18,90,1,'#5c1f33')+hill(w,h,620,14,70,2,'#3a1226')
 +''.join(f'<g transform="translate({x} {y}) scale({s})">'+rect(-9,0,18,150,'#2a0d1d')+rect(-60,-6,120,10,'#2a0d1d',5)+circ(0,-50,72,c)+circ(0,-50,72,'none','stroke="#2a0d1d" stroke-width="7"')+circ(0,-50,14,'#2a0d1d')+''.join(f'<g transform="rotate({k*45} 0 -50)">'+rect(-9,-136,18,20,'#2a0d1d',4)+rect(-3,-122,6,60,'#2a0d1d')+'</g>' for k in range(8))+'</g>' for x,y,s,c in[(110,470,.8,'#c6482f'),(390,480,.75,'#d9622f'),(250,480,1.25,'#e23f2f')])
 +text(250,128,['IRON'],100,'#3a1226','Impact',10)+text(250,180,['O R C H A R D'],38,'#3a1226','Impact',4))
add('ps2','Night Tram',w,h,lg('c1','#1b0f3b','#4a1d6e','#c03a7c')+lg('c2','#ffd76e','#ff9d5c'),
 rect(0,0,w,h,'url(#c1)')+circ(400,240,46,'#ffe7c2')+stars(w,320,40,3)
 +''.join(rect(x,y,b,h-y,'#150a30')+''.join(rect(x+10+i*18,y+14+j*26,8,12,'#ffcf6b',1,f'opacity="{(i*7+j*3+x)%5/5+.1:.1f}"') for i in range((b-14)//18) for j in range(9)) for x,y,b in[(0,300,86),(84,360,70),(330,330,80),(408,270,92),(150,400,60),(270,410,64)])
 +poly('200,710 240,470 262,470 500,710','#0d0620')+rect(150,380,200,230,'#ef4f6b',28)+rect(150,480,200,130,'#c42f5b')+rect(150,580,200,40,'#8c1f4b',10)+rect(172,412,156,92,'url(#c2)',12)+rect(247,412,6,92,'#ef4f6b')+circ(182,550,15,'#fff3c4')+circ(318,550,15,'#fff3c4')+rect(196,388,108,16,'#1b0f3b',8)
 +path('M210 380 L250 330 L290 380','none','stroke="#0d0620" stroke-width="6"')+rect(0,326,w,3,'#0d0620')+text(250,92,['Night','Tram'],92,'#ffe7c2','Georgia',0,'font-weight="700" font-style="italic"',.88))
# --- PSP
w,h=413,710
add('psp','Sky Courier',w,h,lg('d1','#2f80d8','#8fd0f5','#fdf0d0'),
 rect(0,0,w,h,'url(#d1)')+circ(320,250,48,'#fff6d8')+cloud(50,300,.9,'#fff',.9)+cloud(270,420,1.1,'#fff',.95)+cloud(20,600,1.7,'#fff')+cloud(240,650,1.7,'#fff')+rect(0,660,413,50,'#fff')
 +'<g transform="translate(206 390) rotate(-14)">'+rect(-120,-18,236,42,'#e8503a',21)+poly('-116,-10 -150,-62 -112,-62 -80,-14','#b8321f')+rect(-60,14,150,16,'#f9c846',8)+rect(-60,-52,150,16,'#f9c846',8)+rect(-44,-40,6,56,'#7a2114')+rect(66,-40,6,56,'#7a2114')+circ(10,-24,18,'#35312e')+circ(15,-26,8,'#9fe0ff')+circ(120,3,12,'#35312e')+rect(124,-52,8,110,'#35312e',4,'opacity=".55"')+'</g>'
 +text(206,112,['SKY','COURIER'],70,'#fff','Bahnschrift',2,'font-weight="700"'))
add('psp','Tide Runner',w,h,lg('e1','#062a3f','#0c6b7d','#46c8b0'),
 rect(0,0,w,h,'url(#e1)')+''.join(poly(f'{x},0 {x+40},0 {x-60},710 {x-170},710','#fff','opacity=".07"') for x in(90,210,330,450))
 +hill(w,h,610,20,60,0,'#063747')+hill(w,h,655,14,45,2,'#04222f')+''.join(path(f'M{x} 710 q-16 -60 0 -110 q16 -40 0 -90',"none",'stroke="#e8825b" stroke-width="12" stroke-linecap="round"') for x in(50,90,350))
 +'<g transform="translate(206 390)">'+path('M-140 0 Q-40 -86 90 -20 L150 -62 L138 4 L152 62 L90 22 Q-40 82 -140 0Z','#ffb84d')+path('M-60 -44 Q0 -100 40 -40Z','#f28a2e')+path('M-90 0 Q0 -30 86 0 Q0 40 -90 0Z','#fff0d0','opacity=".6"')+circ(-92,-10,11,'#062a3f')+circ(-95,-13,4,'#fff')+'</g>'
 +''.join(circ(x,y,r,'none','stroke="#dffcf3" stroke-width="3" opacity=".7"') for x,y,r in[(40,330,9),(60,290,14),(44,240,8),(340,520,10),(362,480,7)])+text(206,120,['TIDE','RUNNER'],76,'#dffcf3','Impact',3))
# --- SNES
w,h=700,510
add('snes','Moss Knight',w,h,lg('f1','#d8efb0','#7fbf7a','#2d6a4f'),
 rect(0,0,w,h,'url(#f1)')+circ(650,84,36,'#fbffe6')+''.join(rect(x,0,b,h,'#24543f',0,'opacity=".45"') for x,b in((30,34),(120,22),(420,26),(630,40)))+hill(w,h,400,20,90,0,'#1f4d3a')+hill(w,h,450,14,60,2,'#143528')
 +'<g transform="translate(545 300)">'+path('M-70 130 Q-74 10 0 0 Q74 10 70 130Z','#5d7d6b')+path('M-52 0 Q-54 -92 0 -96 Q54 -92 52 0 Q0 26 -52 0Z','#8ea89a')+rect(-40,-50,80,16,'#10261d',6)+circ(-16,-42,5,'#ffe27a')+circ(16,-42,5,'#ffe27a')+path('M-54 -66 Q-30 -124 0 -100 Q30 -126 54 -66 Q20 -84 0 -74 Q-20 -84 -54 -66Z','#6cbf4a')+circ(-20,-112,9,'#ff9eb5')+circ(22,-108,7,'#fff')+rect(84,-90,14,190,'#e4ece6',4)+rect(64,60,54,12,'#c79a3c',5)+rect(85,72,12,44,'#6b4a22',4)+path('M-100 20 h64 v44 q0 40 -32 56 q-32 -16 -32 -56z','#c7503b')+circ(-68,60,14,'#ffe27a')+'</g>'
 +text(238,220,['MOSS','KNIGHT'],112,'#fbffe6','Impact',4,'stroke="#143528" stroke-width="10" paint-order="stroke"'))
add('snes','Paper Rocket',w,h,lg('g1','#2b1d5e','#6a3fa0','#f08a7d'),
 rect(0,0,w,h,'url(#g1)')+stars(w,380,60,8)+circ(130,390,150,'#f6c56f')+circ(80,350,26,'#e0a94f')+circ(170,430,36,'#e0a94f')+circ(190,340,14,'#e0a94f')
 +'<ellipse cx="130" cy="390" rx="220" ry="34" fill="none" stroke="#ffe9c7" stroke-width="9" transform="rotate(-14 130 390)" opacity=".8"/>'
 +'<g transform="translate(490 300) rotate(38)">'+poly('0,-170 -86,60 0,26','#ffffff')+poly('0,-170 86,60 0,26','#d9d3ee')+poly('0,26 -22,86 0,-170','#b9b0db')+poly('-20,70 0,150 20,70','#ffb347')+'</g>'
 +text(300,120,['PAPER','ROCKET'],96,'#fff','Segoe UI Black',0,'',.92))
# --- Nintendo DS
w,h=560,500
add('nds','Tiny Museum',w,h,lg('h1','#fbe3c8','#f4b8a0'),
 rect(0,0,w,h,'url(#h1)')+rect(0,410,w,90,'#c9705e')+poly('120,230 280,140 440,230','#fff7ea')+rect(120,228,320,20,'#e9d7bf')+rect(140,248,280,150,'#f7e6cf')+''.join(rect(x,248,26,150,'#fff')+rect(x-5,248,36,10,'#e9d7bf')+rect(x-5,388,36,10,'#e9d7bf') for x in(152,214,320,382))+rect(258,300,44,98,'#7b3f4c',20)+rect(100,398,360,14,'#e9d7bf')+circ(280,196,16,'#e9a13b')
 +''.join(rect(x,440,s,s*1.1,'#7b3f4c',s/3)+circ(x+s/2,434,s*.42,'#ffd9b8') for x,s in((90,22),(130,18),(410,24),(450,18)))+text(280,92,['Tiny Museum'],68,'#7b3f4c','Georgia',0,'font-weight="700"'))
add('nds','Cloud Bakery',w,h,lg('i1','#ffb7c8','#ffd9b0','#c6ecff'),
 rect(0,0,w,h,'url(#i1)')+cloud(-20,430,2.2,'#fff')+cloud(290,450,2.2,'#fff')+cloud(400,180,.7,'#fff',.8)+cloud(60,210,.6,'#fff',.8)
 +rect(190,250,180,140,'#fff3df',12)+path('M170 262 q0 -60 60 -60 h100 q60 0 60 60z','#ef6f7b')+''.join(rect(170+k*44,250,22,34,'#fff',11)+rect(192+k*44,250,22,34,'#ef6f7b',11) for k in range(5))+rect(214,310,52,80,'#b5673c',8)+rect(290,310,58,44,'#9adcf5',8)+rect(330,160,24,50,'#b5673c')+cloud(330,140,.42,'#fff')
 +text(280,100,['CLOUD BAKERY'],60,'#a8384f','Segoe UI Black',0))
# --- PlayStation
w,h=600,600
add('psx','Seventh Dune',w,h,lg('j1','#f7d9a0','#ef9b5a','#b5483a')+lg('j2','#e0803f','#8c2f2f',x=1),
 rect(0,0,w,h,'url(#j1)')+''.join(circ(440-k*2,270+k,100-k*14,'#fff2cf',f'opacity="{.18+.12*k:.2f}"') for k in range(6))+path('M0 400 Q180 300 330 390 T600 340 V600 H0Z','#cf6a3c')+path('M330 390 Q470 420 600 340 V600 H180 Q300 470 330 390Z','#a63f33')+path('M0 500 Q200 420 420 520 T600 500 V600 H0Z','#6b2230')
 +'<g transform="translate(200 452)">'+''.join(f'<g transform="translate({x} {y}) scale(.9)">'+path('M-30 0 q0 -26 16 -26 q8 -24 18 0 q22 0 24 -30 l10 -4 l12 6 l-12 6 q-2 40 -20 46 z','#2b0d1b')+rect(-24,-4,5,34,'#2b0d1b')+rect(-10,-4,5,34,'#2b0d1b')+rect(8,-4,5,34,'#2b0d1b')+rect(18,-4,5,34,'#2b0d1b')+'</g>' for x,y in((0,0),(80,8),(160,22)))+'</g>'
 +text(300,112,['SEVENTH'],86,'#6b2230','Bahnschrift',14,'font-weight="300"')+text(300,180,['D U N E'],60,'#6b2230','Bahnschrift',14,'font-weight="700"'))
fox=[('300,250 210,150 220,300','#ff9a4d'),('300,250 390,150 380,300','#f5792e'),('210,150 160,300 220,300','#e8602a'),('390,150 440,300 380,300','#c9481f'),('220,300 300,250 300,400','#ffb878'),('380,300 300,250 300,400','#ff9a4d'),('160,300 220,300 300,400','#ffe3cc'),('440,300 380,300 300,400','#f3c7a8'),('160,300 300,470 300,400','#ffffff'),('440,300 300,470 300,400','#dfe6f2'),('300,470 280,440 320,440','#1d2440')]
add('psx','Glass Fox',w,h,lg('k1','#101a3c','#1f4f7a','#5ec3c9'),
 rect(0,0,w,h,'url(#k1)')+stars(w,h,50,12)+''.join(poly(p,c,'opacity=".16"') for p,c in(('0,600 220,120 330,600','#fff'),('600,600 420,60 260,600','#9ff'),('0,0 280,0 60,380','#fff')))+'<g transform="translate(-24 -10) scale(1.08)">'+''.join(poly(p,c,'stroke="#fff" stroke-opacity=".5" stroke-width="1.5"') for p,c in fox)+poly('238,300 268,312 244,320','#101a3c')+poly('362,300 332,312 356,320','#101a3c')+'</g>'
 +text(300,572,['GLASS FOX'],78,'#fff','Bahnschrift',10,'font-weight="700"'))
# --- GameCube, Switch, Nintendo 64
w,h=500,700
def kite(x,y,s,a,b,r): return f'<g transform="translate({x} {y}) rotate({r}) scale({s})">'+poly('0,-90 -56,0 0,0',a)+poly('0,-90 56,0 0,0',b)+poly('-56,0 0,100 0,0',b)+poly('56,0 0,100 0,0',a)+path('M0 100 q30 40 0 80 q-30 40 0 80','none',f'stroke="{a}" stroke-width="5"')+'</g>'
add('gc','Kite Festival',w,h,lg('l1','#6fd3e8','#c9f2e4','#fff4c9'),
 rect(0,0,w,h,'url(#l1)')+cloud(40,250,.7,'#fff',.9)+cloud(350,190,.6,'#fff',.9)+kite(250,360,1.25,'#f2545b','#ffcf56',12)+kite(110,390,.7,'#7a5cc9','#f7a6d0',-18)+kite(400,430,.75,'#19a974','#fff3b0',24)+hill(w,h,600,16,80,0,'#7cc36a')+hill(w,h,645,12,60,2,'#3f9a5a')
 +text(250,110,['KITE','FESTIVAL'],80,'#1f4f7a','Segoe UI Black',0,'',.9))
w,h=440,710
add('switch','Quiet Peaks',w,h,lg('m1','#32407b','#8f7fc0','#f6b8a8','#fde4c4'),
 rect(0,0,w,h,'url(#m1)')+stars(w,220,26,9)+circ(310,290,44,'#fff5df')+peaks(w,h,[(90,360,190),(350,340,220)],'#7f7bb5','#fdf3ee')+peaks(w,h,[(220,410,230)],'#575a99','#fff')+peaks(w,h,[(40,560,170),(390,540,180)],'#363c74')+hill(w,h,650,10,50,1,'#1f2450')
 +''.join(poly(f'{x-s},{y} {x},{y-s*2.6} {x+s},{y}','#151a3d') for x,y,s in((60,670,16),(96,682,20),(140,676,14),(320,680,18),(362,672,22),(404,684,16)))+poly('205,664 226,636 247,664','#ffb35c')+text(220,118,['quiet','peaks'],84,'#fff','Georgia',0,'font-style="italic"',.86))
w,h=700,500
add('n64','Bumper Bay',w,h,lg('n1','#18a7d8','#8fe3e8','#fff0b8'),
 rect(0,0,w,h,'url(#n1)')+circ(610,220,42,'#fff6c9')+rect(0,300,w,60,'#1f86c4')+path('M0 360 Q200 320 420 370 T700 350 V500 H0Z','#f6d58b')+path('M-20 470 Q220 380 720 430 V520 H-20Z','#4d5470')+path('M0 484 Q240 402 720 456','none','stroke="#fff" stroke-width="6" stroke-dasharray="40 26"')
 +''.join(f'<g transform="translate({x} {y}) scale({s})">'+path('M-110 20 q-6 -46 40 -50 q20 -50 70 -50 q60 0 76 50 q48 4 42 50z',c)+path('M-52 -32 q16 -34 48 -34 v34z','#c9f3ff')+path('M8 -66 q38 0 50 34 h-50z','#c9f3ff')+rect(-124,8,250,22,'#2a2f45',11)+circ(-62,30,27,'#20243a')+circ(-62,30,11,'#e8ecf5')+circ(66,30,27,'#20243a')+circ(66,30,11,'#e8ecf5')+circ(4,-14,17,'#fff')+f'<text x="4" y="-6" font-family="Segoe UI Black" font-size="22" text-anchor="middle" fill="#2a2f45">{n}</text></g>' for x,y,s,c,n in((210,350,.95,'#ff5a4e',7),(500,372,1.15,'#ffc531',3)))
 +text(345,130,['BUMPER BAY'],86,'#fff','Segoe UI Black',-2,'stroke="#134b7a" stroke-width="14" paint-order="stroke"'))


def covers(into):
    """All of them on one page, of which a browser takes a picture."""
    page, y, at = "<!doctype html><meta charset=utf8><style>*{margin:0}svg{position:absolute}</style>", 0, []
    for console, name, w, h, svg in C:
        page += svg.replace("<svg ", f'<svg style="left:0;top:{y}px" ', 1)
        at.append((console, name, w, h, y))
        y += h
    places = [r"C:\Program Files\Google\Chrome\Application\chrome.exe", r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"]
    browser = next(p for p in places if os.path.exists(p))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as own:
        html, png = os.path.join(own, "covers.html"), os.path.join(own, "covers.png")
        with open(html, "w", encoding="utf8") as file:
            file.write(page)
        subprocess.run([browser, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--user-data-dir=" + os.path.join(own, "browser"),
            f"--window-size=700,{y}", "--screenshot=" + png, pathlib.Path(html).resolve().as_uri()], check=True, capture_output=True, timeout=60)
        with Image.open(png) as shot:
            page = shot.convert("RGB")
            for console, name, w, h, top in at:
                os.makedirs(os.path.join(into, console, "covers"), exist_ok=True)
                page.crop((0, top, w, top + h)).save(os.path.join(into, console, "covers", name + ".png"))


def deck(into, games, systems):
    """A folder like that of `APPDATA`, with an EmuDeck in it, and its games."""
    into = os.path.abspath(into).replace("\\", "/")
    os.makedirs(into)
    own = into + "/appdata/EmuDeck"
    esde = own + "/EmulationStation-DE"
    os.makedirs(esde + "/ES-DE/gamelists")
    os.makedirs(esde + "/resources/systems/windows")
    for name in ("es_systems.xml", "es_find_rules.xml"):
        shutil.copy(os.path.join(systems, name), esde + "/resources/systems/windows")
    with open(own + "/settings.ps1", "w", encoding="utf8") as file:
        file.write(f'$romsPath="{into}/roms"\n$toolsPath="{into}/tools"\n')
    covers(esde + "/ES-DE/downloaded_media")
    for console, name, *_ in C:
        os.makedirs(f"{into}/roms/{console}", exist_ok=True)
        with open(f"{into}/roms/{console}/{name}.{ENDS[console]}", "w", encoding="utf8") as file:
            file.write("nothing")
    for name in GAMES:
        folder = f"{into}/roms/{name.rsplit('.')[-1]}"
        os.makedirs(folder, exist_ok=True)
        shutil.copy(os.path.join(games, name), folder)


def store(look):
    """The window of FinalTools, and what it stands on, are as in the pictures of the other plug-ins."""
    end = "-en.png" if language() == "en" else ".png"
    frame = Image.open(os.path.join(ROOT, "tools", "shots", "samples", "retro-frame" + end)).convert("RGB")
    ground = Image.open(os.path.join(ROOT, "plugins", "currency", "store", "common.png")).convert("RGB")
    left, top, head = 105, 40, 72
    mask = Image.new("L", (frame.width * 4, frame.height * 4), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, mask.width - 1, mask.height - 1), 32, fill=255)
    mask = mask.resize(frame.size, Image.LANCZOS)
    for name in ("wall", "play", "pause", "consoles", "far"):
        window, panel = frame.copy(), Image.open(os.path.join(look, name + "-light.png")).convert("RGB")
        assert panel.size == (frame.width, 828), panel.size
        window.paste(panel, (0, head))
        shot = ground.copy()
        shot.paste(window, (left, top), mask)
        into = os.path.join(ROOT, "plugins", "retro", "store", name + end)
        os.makedirs(os.path.dirname(into), exist_ok=True)
        shot.save(into, optimize=True)
        print(into, os.path.getsize(into))


if __name__ == "__main__":
    {"deck": deck, "store": store}[sys.argv[1]](*sys.argv[2:])
