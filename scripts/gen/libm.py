#!/usr/bin/env python3
"""Transliterate the scalar f64 functions of the Rust `libm` crate (0.2.16, MIT) into engine/src/found/libm.blood.
usage: python3 -I scripts/gen/libm.py <libm/src/math>   (prints to stdout)"""
import re, sys
from pathlib import Path
SRC = Path(sys.argv[1])
FILES = "exp exp2 log log2 log10 log1p expm1 pow k_sin k_cos k_tan sin cos tan asin acos atan atan2 k_expo2 sinh cosh tanh asinh acosh atanh erf".split()
TY = {"u32": "to_u32", "i32": "to_i32", "u64": "to_u64", "i64": "to_i64", "usize": "to_u64", "f64": "to_f64"}

def casts(s):
    """EXPR as T -> EXPR.to_T() where EXPR is the postfix/unary operand before `as`."""
    while True:
        m = re.search(r"\s+as\s+(u32|i32|u64|i64|usize|f64)\b", s)
        if not m: return s
        i = m.start()
        j = i
        while j > 0:
            c = s[j - 1]
            if c in ")]":
                d, j = 1, j - 1
                while d:
                    j -= 1
                    d += (s[j] in ")]") - (s[j] in "([")
            elif c.isalnum() or c in "_.": j -= 1
            else: break
        neg = j > 0 and s[j - 1] in "-!" and (j < 2 or s[j - 2] in "( =,")
        e = s[j:i]
        if neg: e = "(" + s[j - 1] + e + ")"; j -= 1
        if re.fullmatch(r"\d+", e): e += {"i64": "i64"}.get(m[1], "")
        s = s[:j] + e + "." + TY[m[1]] + "()" + s[m.end():]

def convert(name):
    t = (SRC / (name + ".rs")).read_text()
    t = t.split("#[cfg(test)]")[0]
    t = re.sub(r"#\[test\]\nfn .*?\n}\n", "", t, flags=re.S)
    t = re.sub(r"/\*.*?\*/", "", t, flags=re.S)
    t = re.sub(r"//.*", "", t)
    t = re.sub(r"^(use|#!?\[).*\n", "", t, flags=re.M)
    t = re.sub(r"^ *#\[.*\n", "", t, flags=re.M)
    while (k := t.find("force_eval!(")) >= 0:
        d, j = 1, k + 12
        while d: d += (t[j] == "(") - (t[j] == ")"); j += 1
        t = t[:k] + t[j + 1:]
    t = re.sub(r"^ *let (x1p120|x1p_149|_0x1p_149|x1p52) = .*\n", "", t, flags=re.M)
    t = re.sub(r" *if x <= -1075.0 \|\| x - x1p52 .*?\{\s*\}\n", "", t, flags=re.S)
    t = t.replace("pub(crate) ", "pub ").replace("static ", "const ").replace("TBLSIZE * 2", "512").replace("TBLSIZE", "256")
    t = re.sub(r"const 256.*\n", "", t)
    t = re.sub(r"i!\((\w+), ([^()]*(?:\([^()]*\))?[^()]*)\)", r"\1[\2]", t)
    t = re.sub(r"div!\((.*?), (256 as i32)\)", r"\1 / 256", t)
    t = re.sub(r"f64::to_bits\(([^()]*)\)", r"(\1).to_bits()", t)
    t = t.replace("f64::from_bits", "std.f64.from_bits").replace(".wrapping_add(", " + (").replace(".wrapping_sub(", " - (")
    t = t.replace("get_high_word(", "high(").replace("get_low_word(", "low(")
    t = re.sub(r"(?<![\w.])fabs\((\w+(?: / \w+)?)\)", r"(\1).abs()", t)
    t = re.sub(r"(?<![\w.])sqrt\(", "std.f64.sqrt(", t)
    t = t.replace("ui &= (-1i64 as u64) << 32", "ui &= 0xffff_ffff_0000_0000").replace("!1 / 2", "0x7fff_ffff_ffff_ffff").replace("(!0) >> 1", "0x7fff_ffff_ffff_ffff")
    t = re.sub(r"(?<![\w.])(\d+)\.(?![\d\w.])", r"\1.0", t)
    t = casts(t)
    t = re.sub(r"\blet mut ", "let ", t)
    t = re.sub(r"(?<![\w])expo2\(", "k_expo2(", t).replace(": usize", ": u64")
    zero = {"f64": "0.0", "bool": "false"}
    t = re.sub(r"\blet (\w+): (\w+);", lambda m: f"let {m[1]}: {m[2]} = {zero.get(m[2], '0')}", t)
    t = re.sub(r"!\((0x000fffff[^()]*)\)", r"(~(\1))", t)
    t = re.sub(r"(\w+) (&|\|)= ", r"\1 = \1 \2 ", t)
    t = t.replace("256.to_f64()", "256.0").replace("256.to_u32()", "256")
    t = re.sub(r"[ ]+$", "", t, flags=re.M)
    t = t.replace("as usize", "").replace("x.is_nan()", "(x != x)").replace("y.is_nan()", "(y != y)")
    t = re.sub(r";(\s*)$", r"\1", t, flags=re.M).replace("; }", " }")
    t = t.replace("k.into()", "k.to_f64()").replace("(hx & 0x7fffffff).to_i32()", "hx & 0x7fffffff").replace("(hy & 0x7fffffff).to_i32()", "hy & 0x7fffffff")
    t = t.replace("((u >> 52).to_u64())", "(u >> 52)").replace("let (n, y0, y1) =", "let Rem { n, y0, y1 } =").replace("let id = if", "let id: i32 = if")
    t = t.replace("ly >> (52 - k)", "ly >> (52 - k).to_u32()")
    t = t.replace("(0x7fffffff.to_i32())", "0x7fffffff")
    # mutable parameters
    def fn(m):
        ps, pre = [], ""
        for p in m[3].split(","):
            p = p.strip()
            if p.startswith("mut "): n = p[4:].split(":")[0]; pre += f"\n    let {n}: f64 = {n}_in"; p = p[4:].replace(":", "_in:", 1)
            ps.append(p)
        return f"@overflow(wrap)\n{m[1]}fn {m[2]}({', '.join(ps)}) -> f64 {{" + pre
    t = re.sub(r"^((?:pub )?)fn (\w+)\((.*?)\) -> f64 \{", fn, t, flags=re.M)
    pre = {"k_sin": "KS", "k_cos": "KC", "k_tan": "KT", "k_expo2": "KE"}.get(name, name.upper())
    for c in re.findall(r"^(?:const|fn) (\w+)", t, flags=re.M):
        t = re.sub(rf"(?<![\w.]){c}\b(?!\s*:\s*f64\s*=\s*z)", f"{pre}_{c}" if c.isupper() or c[-1].isdigit() and c[0].isupper() else f"{name}_{c}", t)
    t = re.sub(r"^const ", "priv const ", t, flags=re.M)
    t = re.sub(r"^fn ", "priv fn ", t, flags=re.M)
    t = re.sub(r"\n\s*\n+", "\n", t)
    return t.strip() + "\n"

big = (SRC / "rem_pio2_large.rs").read_text()
nums = re.findall(r"0x[0-9A-F]+", re.search(r"const IPIO2: \[i32; 690\] = \[(.*?)\];", big, re.S)[1])
assert len(nums) == 690
rows = "\n".join("    " + ", ".join(nums[i:i + 14]) + "," for i in range(0, 690, 14))
print(Path(__file__).with_name("libm_head.blood").read_text().replace("//IPIO2//", rows))
for f in FILES:
    print(f"// ---- {f}\n" + convert(f))
