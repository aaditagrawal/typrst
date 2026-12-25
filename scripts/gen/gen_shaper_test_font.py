# Builds the small font embedded in lib/shaper/src/shape_tests.blood.
# uv run --no-project --with fonttools python -I gen_shaper_test_font.py OUT.ttf
import sys
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString as fea
names=".notdef space A V T f i l o one slash two onesup twoinf fraction acute grave dotbelow aacute f_i f_f_i A.sc o.alt beh beh.init beh.medi beh.fina alef alef.fina lam lam.init lam_alef fatha shadda tatweel".split()
cm={0x20:"space",0x41:"A",0x56:"V",0x54:"T",0x66:"f",0x69:"i",0x6c:"l",0x6f:"o",0x31:"one",0x32:"two",0x2f:"slash",0x2044:"fraction",0x301:"acute",0x300:"grave",0x323:"dotbelow",0x628:"beh",0x627:"alef",0x644:"lam",0x64e:"fatha",0x651:"shadda",0x640:"tatweel",0x61:"o",0xe1:"aacute"}
fb=FontBuilder(1000,isTTF=True); fb.setupGlyphOrder(names); fb.setupCharacterMap(cm)
g={}
marks={"acute","grave","dotbelow","fatha","shadda"}
adv={}
for k,n in enumerate(names):
    p=TTGlyphPen(None)
    if n!="space":
        w=100+k*10; h=300+k*7
        p.moveTo((20,0));p.lineTo((20,h));p.lineTo((w,h));p.lineTo((w,0));p.closePath()
    g[n]=p.glyph(); adv[n]=0 if n in {"acute","fatha"} else 300+k*11
fb.setupGlyf(g); fb.setupHorizontalMetrics({n:(adv[n],20) for n in names}); fb.setupHorizontalHeader(ascent=800,descent=-200)
fb.setupMaxp() if hasattr(fb,'setupMaxp') else None
F=fb.font
fea(F,"""
languagesystem DFLT dflt; languagesystem latn dflt; languagesystem latn TRK; languagesystem arab dflt;
@TOP=[A V T o f i]; markClass [acute grave] <anchor 90 400> @top; markClass [dotbelow] <anchor 80 10> @bot;
markClass [fatha shadda] <anchor 60 420> @atop;
feature ccmp { sub aacute by o acute; } ccmp;
feature liga { script latn; language dflt; sub f f i by f_f_i; sub f i by f_i; language TRK exclude_dflt; } liga;
feature smcp { sub A by A.sc; } smcp;
feature calt { sub T o' lookup ALT V; } calt;
lookup ALT { sub o by o.alt; } ALT;
feature numr { sub one by onesup; } numr; feature dnom { sub two by twoinf; } dnom;
feature init { script arab; sub beh by beh.init; sub lam by lam.init; } init;
feature medi { script arab; sub beh by beh.medi; } medi;
feature fina { script arab; sub beh by beh.fina; sub alef by alef.fina; } fina;
feature rlig { script arab; lookupflag IgnoreMarks; sub lam.init alef.fina by lam_alef; } rlig;
feature kern { pos A V -80; pos V A <-70 0 -75 0>; pos [T V] [o o.alt] -40; } kern;
feature mark { pos base @TOP <anchor 200 500> mark @top <anchor 190 0> mark @bot;
 pos base [beh beh.init beh.medi beh.fina alef alef.fina] <anchor 150 450> mark @atop;
 pos ligature lam_alef <anchor 220 480> mark @atop ligComponent <anchor 100 460> mark @atop; } mark;
feature mkmk { pos mark [acute grave] <anchor 95 640> mark @top; pos mark shadda <anchor 70 600> mark @atop; } mkmk;
feature vert { sub one by two; } vert;
""".replace("lookup ALT { sub o by o.alt; } ALT;\n","").replace("feature calt","lookup ALT { sub o by o.alt; } ALT;\nfeature calt"))
for t in ("post","name","OS/2"):
    if t in F: del F[t]
F.recalcTimestamp=False; F['head'].created=F['head'].modified=0
F.save(sys.argv[1]); 
