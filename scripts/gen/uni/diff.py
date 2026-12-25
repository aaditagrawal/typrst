"""Compares two `oracle` outputs line by line and counts matches per result kind."""
import re, sys
from collections import Counter

TRIVIAL = re.compile(r"( p\d+ \d+ 0( \d+-\d+l){0,2})+")
ok, bad, shown = Counter(), Counter(), Counter()
with open(sys.argv[1]) as a, open(sys.argv[2]) as b:
    for x, y in zip(a, b, strict=True):
        k = x.split(" ", 1)[0]
        if x == y: ok[k] += 1
        elif k == "bidi" and y.count(" ") == 2 and x.startswith(y[:-1] + " p") and TRIVIAL.fullmatch(x[len(y) - 1:].rstrip()):
            ok["bidi, all left-to-right"] += 1  # `Info.pure_ltr`: no paragraphs are listed.
        else:
            bad[k] += 1
            if shown[k] < 3:
                shown[k] += 1
                print("-", x[:300].rstrip(), "\n+", y[:300].rstrip())
for k in ok | bad: print(f"{k:6} {ok[k]:8} equal {bad[k]:6} different")
