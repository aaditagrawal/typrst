"""Generates lib/wasm/src/opcodes.blood and lib/wasm/src/exec.blood.

Usage: uv run --no-project python -I scripts/gen/wasm_exec.py OUT_DIR

Internal instructions are u64 words: op in bits 0..9 (a few use 9..16 for a small operand), then the u16 fields a, b and c.
`a` is the result register of every value instruction. See translate.blood for how they are chosen.
"""
import re, sys

out_dir = sys.argv[1]
ops = []        # (name, doc, body)


def op(name, body, doc=""):
    ops.append((name, doc, body))


X = "let x: u64 = r[fp + b]"
Y = "let y: u64 = r[fp + c]"
IMM = "let y: u64 = (w.to_i64() >> 48).to_u64()"
IMM32 = "let y: u64 = (w.to_i64() >> 48).to_u64() & 0xFFFF_FFFF"


def val(e):
    return f"r[fp + a] = {e}"


def bool01(e):
    return f"if {e} {{ 1 }} else {{ 0 }}"


S32 = lambda v: f"{v}.to_u32().to_i32()"
S64 = lambda v: f"{v}.to_i64()"

op("HALT", ["return X_DONE.black_box()"], "Return target of the outermost frame.")
op("NOP", [], "")
op("COPY", ["r[fp + a] = r[fp + b]"])
op("COPY2", [X, Y, "r[fp + a] = x", "r[(a + 1) & 0xFFFF] = y"], "a, a+1 = b, c")
op("COPYV", [X, "let y: u64 = r[(b + 1) & 0xFFFF]", "r[fp + a] = x", "r[(a + 1) & 0xFFFF] = y"])
op("CONST", ["r[fp + a] = w >> 32"])
op("CONSTS", ["r[fp + a] = (w.to_i64() >> 32).to_u64()"])
op("CONSTW", ["r[fp + a] = code[pc]", "pc += 1"])
op("SELECT", ["let z: u64 = r[code[pc] & 0xFFFF]", "pc += 1", "r[fp + a] = if z & 0xFFFF_FFFF != 0 { r[fp + b] } else { r[fp + c] }"])
op("SELECTV", ["let z: u64 = r[code[pc] & 0xFFFF]", "pc += 1", "let s: u64 = if z & 0xFFFF_FFFF != 0 { b } else { c }",
               "let x: u64 = r[s]", "let y: u64 = r[(s + 1) & 0xFFFF]", "r[fp + a] = x", "r[(a + 1) & 0xFFFF] = y"])
op("GLOBAL_GET", ["r[fp + a] = g[w >> 32]"])
op("GLOBAL_SET", ["g[w >> 32] = r[fp + a]"])

# Control
op("BR", ["pc = w >> 32"])
op("BR_NZ", ["if r[fp + a] != 0 { pc = jump(w >> 32) }"])
op("BR_Z", ["if r[fp + a] == 0 { pc = jump(w >> 32) }"])
op("BR_TABLE", ["let i: u64 = r[fp + a]", "let n: u64 = w >> 32", "pc = code[pc + (if i < n { i } else { n })] >> 32"], "Then n+1 BR words.")
LEAVE = ["pc = h >> 32", "fp = fp - (h & 0xFFFF)", "depth -= 1", "link = 0", "break"]
op("RET", ["let h: u64 = r[fp + b]"] + LEAVE)
op("RET1", ["let h: u64 = r[fp + b]", "r[0] = r[fp + a]"] + LEAVE)
op("RETN", ["let h: u64 = r[fp + b]", "for i in 0..c { r[i & 0xFFFF] = r[(a + i) & 0xFFFF] }"] + LEAVE)

# The driver takes over when the segment is full, near the stack limit, and at the deepest level.
ENTER = [
    "let next: u64 = fp + a",
    "if next >= limit || depth >= MAX_DEPTH {", "    st.func = code[e - 1]", "    st.base = a", "    fp = next", "    exit = X_CALL", "    break", "}",
    "fp = next",
    "head = code[e]",
    "link = (pc << 32) | a",
    "pc = e + 1",
    "depth += 1",
    "break",
]
op("CALL", ["st.func = w >> 32", "st.base = a", "fp = fp + a", "exit = X_LINK", "break"], "a = first argument, then the function index. The driver turns it into ENTER.")
op("CALL1", ["r[fp + a] = r[fp + ((w >> 9) & 0x7F)]", "st.func = w >> 32", "st.base = a", "fp = fp + a", "exit = X_LINK", "break"], "CALL with one argument, copied from the register in bits 9..16.")
op("ENTER", ["let e: u64 = w >> 32"] + ENTER, "CALL of a compiled function, with its entry point.")
op("ENTER1", ["let e: u64 = w >> 32", "r[fp + a] = r[fp + ((w >> 9) & 0x7F)]"] + ENTER)
op("CALL_INDIRECT", [
    "let i: u64 = r[fp + b]",
    "if i >= tab.len() {", "    return T_TABLE", "}",
    "let t: u64 = tab[i]",
    "if t == 0 {", "    return T_NULL", "}",
    "let info: u64 = fi[t - 1]",
    "if info >> 32 != code[pc] {", "    return T_SIG", "}",
    "pc += 1",
    "let e: u64 = info & 0xFFFF_FFFF",
    "if e == 0 {", "    st.func = t - 1", "    st.base = a", "    fp = fp + a", "    exit = X_CALL", "    break", "}"] + ENTER, "a = first argument, b = table index, next word = signature. Table 0 only.")
op("MISC", ["exit = X_MISC", "break"], "Left to the driver in instance.blood.")
op("SIMD", ["pc = simd_exec(code, pc, w, mut r[0..WINDOW], 0, mut mem[0..len])", "if pc >> 32 != 0 {", "    return T_OOB", "}"])
op("MEMORY_COPY", ["let d: u64 = r[fp + a]", "let s: u64 = r[fp + b]", "let n: u64 = r[fp + c]",
                   "if s + n > mem.len() || d + n > mem.len() {", "    return T_OOB", "}", "std.slice.copy_within(mut mem[0..len], d, s, n)"])
op("MEMORY_FILL", ["let d: u64 = r[fp + a]", "let v: u8 = r[fp + b].to_u8()", "let n: u64 = r[fp + c]",
                   "if d + n > mem.len() {", "    return T_OOB", "}", "fill(mut mem[0..len], d, n, v)"])

# Memory. The wide form keeps its offset in the next word.
LOADS = [
    ("LOAD32", 4, "std.bytes.load_u32_le(mem, ea).to_u64()"),
    ("LOAD64", 8, "std.bytes.load_u64_le(mem, ea)"),
    ("LOAD8", 1, "mem[ea].to_u64()"),
    ("LOAD16", 2, "std.bytes.load_u16_le(mem, ea).to_u64()"),
    ("LOAD8S32", 1, "mem[ea].to_i8().to_i32().to_u32().to_u64()"),
    ("LOAD16S32", 2, "std.bytes.load_u16_le(mem, ea).to_i16().to_i32().to_u32().to_u64()"),
    ("LOAD8S64", 1, "mem[ea].to_i8().to_i64().to_u64()"),
    ("LOAD16S64", 2, "std.bytes.load_u16_le(mem, ea).to_i16().to_i64().to_u64()"),
    ("LOAD32S64", 4, "std.bytes.load_u32_le(mem, ea).to_i32().to_i64().to_u64()"),
]
STORES = [
    ("STORE32", 4, "std.bytes.store_u32_le_slice(mut mem, ea, {v}.to_u32())"),
    ("STORE64", 8, "std.bytes.store_u64_le_slice(mut mem, ea, {v})"),
    ("STORE8", 1, "mem[ea] = {v}.to_u8()"),
    ("STORE16", 2, "std.bytes.store_u16_le_slice(mut mem, ea, {v}.to_u16())"),
]
OOB = lambda n: ["let ml: u64 = mem.len()", "if ea >= ml {" if n == 1 else f"if ml < {n} || ea > ml - {n} {{", "    return T_OOB", "}"]
# For addresses that cannot wrap around.
OUT = lambda n: [f"if ea + {n} > mem.len() {{", "    return T_OOB", "}"]
for wide in (False, True):
    for n, size, e in LOADS:
        ea = ["let ea: u64 = r[fp + b] + code[pc]", "pc += 1"] if wide else ["let ea: u64 = (r[fp + b] & 0xFFFF_FFFF) + c"]
        op(n + ("W" if wide else ""), ea + (OOB if wide else OUT)(size) + [val(e)])
    for n, size, e in STORES:
        ea = ["let ea: u64 = r[fp + a] + code[pc]", "pc += 1"] if wide else ["let ea: u64 = (r[fp + a] & 0xFFFF_FFFF) + c"]
        op(n + ("W" if wide else ""), ea + (OOB if wide else OUT)(size) + [e.replace("{v}", "r[fp + b]")])
for n, size, e in STORES:
    op(n + "I", ["let ea: u64 = (r[fp + a] & 0xFFFF_FFFF) + c", "let v: u64 = ((w << 16).to_i64() >> 48).to_u64()"] + OUT(size) + [e.replace("{v}", "v")], "b is the value.")

A32 = "let ea: u64 = w >> 32"
for n, size, e in LOADS[:3]:
    op(n + "A", [A32] + OUT(size) + [val(e)], "Absolute address.")
for n, size, e in STORES[:3]:
    op(n + "A", [A32] + OUT(size) + [e.replace("{v}", "r[fp + a]")], "Absolute address.")
for n, size, e in LOADS[:5]:
    op(n + "X", ["let ea: u64 = ((r[fp + b] + r[fp + c]) & 0xFFFF_FFFF) + ((w >> 9) & 0x7F)"] + OUT(size) + [val(e)], "Base and index, with a short offset in bits 9..16.")
op("ADDSHL", [val("(r[fp + b] + (r[fp + c] << ((w >> 9) & 31))) & 0xFFFF_FFFF")], "Shift amount in bits 9..16.")
op("STEP2", ["r[fp + a] = (r[fp + a] + ((w << 8).to_i64() >> 56).to_u64()) & 0xFFFF_FFFF", "r[fp + b] = (r[fp + b] + (w.to_i64() >> 56).to_u64()) & 0xFFFF_FFFF"], "Two i32 additions of the signed bytes in c.")
op("GLOBAL_ADD", ["let x: u64 = (g[b] + (w.to_i64() >> 48).to_u64()) & 0xFFFF_FFFF", "g[b] = x", "r[fp + a] = x"], "global b += c, also to a.")
op("GLOBAL_SET_ADD", ["g[b] = (r[fp + a] + (w.to_i64() >> 48).to_u64()) & 0xFFFF_FFFF"], "global b = a + c")
op("SHRUI64W", ["r[fp + a] = (r[fp + b] >> (c & 63)) & 0xFFFF_FFFF"])
for n, e in (("ANDK", "x & y"), ("ORK", "x | y"), ("XORK", "x ^ y"), ("ADDK32", "(x + y) & 0xFFFF_FFFF"), ("ADDK64", "x + y"), ("MULK32", "(x * y) & 0xFFFF_FFFF"), ("MULK64", "x * y")):
    op(n, [X, "let y: u64 = code[pc]", "pc += 1", val(e)], "Immediate in the next word.")

# Comparisons: rr, ri, then the same order again as branches.
CMP_RR = [("EQ", "x == y"), ("NE", "x != y"), ("LTU", "x < y"), ("LEU", "x <= y"),
          ("LTS32", f"{S32('x')} < {S32('y')}"), ("LES32", f"{S32('x')} <= {S32('y')}"),
          ("LTS64", f"{S64('x')} < {S64('y')}"), ("LES64", f"{S64('x')} <= {S64('y')}")]
F32 = lambda v: f"f32.from_bits({v}.to_u32())"
F64 = lambda v: f"f64.from_bits({v})"
for t, F in (("F32", F32), ("F64", F64)):
    for n, o in (("EQ", "=="), ("NE", "!="), ("LT", "<"), ("LE", "<=")):
        CMP_RR.append((f"{t}_{n}", f"{F('x')} {o} {F('y')}"))
CMP_RI = []
for wd in ("32", "64"):
    CMP_RI += [("EQI" + wd, "x == y"), ("NEI" + wd, "x != y"), ("LTUI" + wd, "x < y"), ("GTUI" + wd, "x > y"),
               ("LTSI" + wd, f"{(S32 if wd == '32' else S64)('x')} < {(S32 if wd == '32' else S64)('y')}"),
               ("GTSI" + wd, f"{(S32 if wd == '32' else S64)('x')} > {(S32 if wd == '32' else S64)('y')}")]
JUMP = "if {e} {{ pc = jump(pc + (w.to_i64() >> 48).to_u64()) }}"
BIMM = "let y: u64 = ((w << 16).to_i64() >> 48).to_u64()"
for n, e in CMP_RR:
    op(n, [X, Y, val(bool01(e))])
for n, e in CMP_RI:
    op(n, [X, IMM32 if n.endswith("32") else IMM, val(bool01(e))])
BX = ["let x: u64 = r[fp + a]", "let y: u64 = r[fp + b]"]
for n, e in CMP_RR:
    op("BR_" + n, BX + [JUMP.format(e=e)], "a, b compared; c = distance from the next word.")
for n, e in CMP_RI:
    op("BR_" + n, ["let x: u64 = r[fp + a]", BIMM + (" & 0xFFFF_FFFF" if n.endswith("32") else ""), JUMP.format(e=e)])
for t, F in (("F32", F32), ("F64", F64)):
    for n, o in (("LT", "<"), ("LE", "<=")):
        op(f"BR_NOT_{t}_{n}", BX + [JUMP.format(e=f"!({F('x')} {o} {F('y')})")])
op("BR_AND_NZ", BX + [JUMP.format(e="x & y != 0")])
op("BR_AND_Z", BX + [JUMP.format(e="x & y == 0")])
op("BR_ANDI_NZ", ["let x: u64 = r[fp + a]", BIMM, JUMP.format(e="x & y != 0")])
op("BR_ANDI_Z", ["let x: u64 = r[fp + a]", BIMM, JUMP.format(e="x & y == 0")])

# Integer arithmetic in wasm opcode order, first rr and then ri.
for form in ("", "I"):
    for wd, M in (("32", " & 0xFFFF_FFFF"), ("64", "")):
        S = S32 if wd == "32" else S64
        un = ".to_u32().to_u64()" if wd == "32" else ".to_u64()"
        U = (lambda v: f"{v}.to_u32()") if wd == "32" else (lambda v: v)
        m = 31 if wd == "32" else 63
        get = [X, Y if form == "" else (IMM32 if wd == "32" else IMM)]
        zero = ["if y == 0 {", "    return T_DIV", "}"]
        smin = "-2147483648" if wd == "32" else "-9223372036854775808"
        lst = [
            ("ADD", [val(f"(x + y){M}")]), ("SUB", [val(f"(x - y){M}")]), ("MUL", [val(f"(x * y){M}")]),
            ("DIVS", zero + [f"let p: i{wd} = {S('x')}", f"let q: i{wd} = {S('y')}", "if q == -1 {", f"    if p == {smin} {{", "        return T_OVERFLOW", "    }", "    " + val(f"(0 - p){un}"), "} else {", "    " + val(f"(p / q){un}"), "}"]),
            ("DIVU", zero + [val("x / y")]),
            ("REMS", zero + [f"let q: i{wd} = {S('y')}", val(f"if q == -1 {{ 0 }} else {{ ({S('x')} % q){un} }}")]),
            ("REMU", zero + [val("x % y")]),
            ("AND", [val("x & y")]), ("OR", [val("x | y")]), ("XOR", [val("x ^ y")]),
            ("SHL", [val(f"(x << (y & {m})){M}")]),
            ("SHRS", [val(f"({S('x')} >> {S(f'(y & {m})')}){un}")]),
            ("SHRU", [val(f"x >> (y & {m})")]),
            ("ROTL", [val(f"{U('x')}.rotate_left({U('y')}){'.to_u64()' if wd == '32' else ''}")]),
            ("ROTR", [val(f"{U('x')}.rotate_right({U('y')}){'.to_u64()' if wd == '32' else ''}")]),
        ]
        for n, e in lst:
            op(n + form + wd, get + e)

# Unary integer, float arithmetic and conversions, in wasm opcode order.
for n in ("leading_zeros", "trailing_zeros", "popcount"):
    op({"l": "CLZ32", "t": "CTZ32", "p": "POPCNT32"}[n[0]], [val(f"r[fp + b].to_u32().{n}().to_u64()")])
for n in ("leading_zeros", "trailing_zeros", "popcount"):
    op({"l": "CLZ64", "t": "CTZ64", "p": "POPCNT64"}[n[0]], [val(f"r[fp + b].{n}()")])
for t, F, sg, un in (("F32", F32, "0x8000_0000", ".to_bits().to_u64()"), ("F64", F64, "0x8000_0000_0000_0000", ".to_bits()")):
    op(t + "_ABS", [val(f"r[fp + b] & ({sg} - 1)")])
    op(t + "_NEG", [val(f"r[fp + b] ^ {sg}")])
    op(f"{t}_SQRT", [val(f"{F('r[fp + b]')}.sqrt(){un}")])
    for n, o in (("ADD", "+"), ("SUB", "-"), ("MUL", "*"), ("DIV", "/")):
        op(f"{t}_{n}", [X, Y, val(f"({F('x')} {o} {F('y')}){un}")])
    op(f"{t}_MIN", [X, Y, val(f"{'min32' if t == 'F32' else 'min64f'}({F('x')}, {F('y')}){un}")])
    op(f"{t}_MAX", [X, Y, val(f"{'max32' if t == 'F32' else 'max64f'}({F('x')}, {F('y')}){un}")])
    op(f"{t}_COPYSIGN", [X, Y, val(f"(x & ({sg} - 1)) | (y & {sg})")])
op("WRAP", [val("r[fp + b] & 0xFFFF_FFFF")])


def trunc(name, F, to, lo, hi, un):
    op(name, [f"let x: f64 = {F('r[fp + b]')}" + (".to_f64()" if F is F32 else ""),
              "if x.is_nan() {", "    return T_NAN", "}",
              f"if !(x {lo} && x < {hi}) {{", "    return T_OVERFLOW", "}", val(f"x.to_{to}(){un}")])


L32S, L64S = "> -2147483649.0", ">= -9223372036854775808.0"
for t, F in (("F32", F32), ("F64", F64)):
    trunc(f"I32_{t}_S", F, "i32", L32S, "2147483648.0", ".to_u32().to_u64()")
    trunc(f"I32_{t}_U", F, "u32", "> -1.0", "4294967296.0", ".to_u64()")
for t, F in (("F32", F32), ("F64", F64)):
    trunc(f"I64_{t}_S", F, "i64", L64S, "9223372036854775808.0", ".to_u64()")
    trunc(f"I64_{t}_U", F, "u64", "> -1.0", "18446744073709551616.0", "")
op("EXTEND32", [val("r[fp + b].to_u32().to_i32().to_i64().to_u64()")])
for t, un in (("f32", ".to_bits().to_u64()"), ("f64", ".to_bits()")):
    for n, s in (("I32_S", "r[fp + b].to_u32().to_i32()"), ("I32_U", "r[fp + b].to_u32()"), ("I64_S", "r[fp + b].to_i64()"), ("I64_U", "r[fp + b]")):
        op(f"{t.upper()}_{n}", [val(f"{s}.to_{t}(){un}")])
op("DEMOTE", [val(f"{F64('r[fp + b]')}.to_f32().to_bits().to_u64()")])
op("PROMOTE", [val(f"{F32('r[fp + b]')}.to_f64().to_bits()")])
op("EXT8_32", [val("r[fp + b].to_u8().to_i8().to_i32().to_u32().to_u64()")])
op("EXT16_32", [val("r[fp + b].to_u16().to_i16().to_i32().to_u32().to_u64()")])
op("EXT8_64", [val("r[fp + b].to_u8().to_i8().to_i64().to_u64()")])
op("EXT16_64", [val("r[fp + b].to_u16().to_i16().to_i64().to_u64()")])
op("ROUND", ["r[fp + a] = round(c, r[fp + b])"], "Rounding function c: ceil, floor, trunc, nearest of f32, then of f64.")
op("SAT", ["r[fp + a] = truncate(c, r[fp + b])"], "Saturating conversion with wasm opcode 0xFC c.")

# Combined forms of frequent sequences: one dispatch instead of several. Only the op of the first word says so and all words stay
# where they are, so branches into the middle still work. Every prefix of a sequence has to be listed too. Chosen by counting what
# plugins compiled from Rust and C execute.
RUNS = """
ADD32+ADDI32 ADD32+LOAD32 ADD32+STORE32 ADD32+SUB32 ADDI32+ANDI32 ADDI32+BR ADDI32+CONSTW ADDI32+COPY ADDI32+LOAD32 ADDI32+LOAD64
ADDI32+STORE32 ADDI32+STORE32+LOAD8 ANDI32+ADDSHL ANDI32+BR_NZ ANDI32+BR_Z BR_EQI32+ADDI32 BR_LTUI32+COPY BR_Z+LOAD8 CONST+BR
CONST+CONST CONST+SELECT CONST+SHL32 CONST+SUB32 COPY+ADDI32 COPY+ADDI32+BR_NEI32 COPY+BR COPY+CONST COPY+COPY COPY+COPY+BR_Z
COPY2+CONST COPY2+COPY COPY2+COPY2 EXT8_32+BR_GTSI32 GLOBAL_ADD+ADDI32 GLOBAL_ADD+ADDI32+COPY GLOBAL_ADD+LOAD32 GLOBAL_ADD+LOAD32+LOAD32
GLOBAL_SET_ADD+RET LOAD16S32+BR_GTSI32 LOAD32+ADD32 LOAD32+ADD32+LOAD32 LOAD32+ADDI32 LOAD32+ADDI32+COPY LOAD32+BR_EQI32
LOAD32+BR_EQI32+LOAD32 LOAD32+BR_NE LOAD32+BR_Z LOAD32+COPY LOAD32+COPY+COPY LOAD32+LOAD32 LOAD32+LOAD32+COPY LOAD32+STORE32
LOAD64+SHRUI64 LOAD64+SHRUI64+BR_LTUI32 LOAD64+STORE64 LOAD8+ADDI32 LOAD8+ADDI32+BR_TABLE LOAD8X+STORE8 LTU+CONST SHRUI64+BR_LTUI32
STORE32+BR_EQ STORE32+STORE32 STORE32+STORE32+RET STORE64+ADDI32 STORE64+ADDI32+BR STORE8+ADDI32 STORE8+ADDI32+STORE32 SUB32+SHRU32
""".split()


def decoded(body):
    """Prepends the fields of `w` that a body uses."""
    text = " ".join(body)
    for v, e in (("c", "w >> 48"), ("b", "(w >> 32) & 0xFFFF"), ("a", "(w >> 16) & 0xFFFF")):
        if re.search(rf"\b{v}\b", text):
            body = [f"let {v}: u64 = {e}"] + body
    return body


def renamed(body, k):
    """The body of the k-th instruction of a run, with variables of its own."""
    names = {"w", "a", "b", "c"} | set(re.findall(r"\blet (\w+):", " ".join(body)))
    return [re.sub(r"\b(" + "|".join(names) + r")\b", rf"\g<1>{k}", l) for l in decoded(body)]


single = {n: body for n, _, body in ops}
for run in RUNS:
    parts = run.split("+")
    assert len(parts) == 2 or "+".join(parts[:-1]) in RUNS, run
    body = []
    for k, n in enumerate(parts):
        part = single[n]
        if k + 1 < len(parts):
            # A taken branch leaves the run.
            part = [re.sub(r"(pc = jump\(.*\)) \}$", r"\1; continue }", l) for l in part]
        body += ([f"let w{k + 1}: u64 = code[pc]", "pc += 1"] if k else []) + (renamed(part, k + 1) if k else decoded(part))
    ops.append((run.replace("+", "__"), "", body))

num = {n: i for i, (n, _, _) in enumerate(ops)}
GEN = "// Generated by scripts/gen/wasm_exec.py; do not edit.\n"

# Wasm opcode to instruction, for 0x45..=0xC4.
simple = {}
names32 = ["ADD", "SUB", "MUL", "DIVS", "DIVU", "REMS", "REMU", "AND", "OR", "XOR", "SHL", "SHRS", "SHRU", "ROTL", "ROTR"]
for i, n in enumerate(names32):
    simple[0x6A + i] = n + "32"
    simple[0x7C + i] = n + "64"
simple.update({0x67: "CLZ32", 0x68: "CTZ32", 0x69: "POPCNT32", 0x79: "CLZ64", 0x7A: "CTZ64", 0x7B: "POPCNT64"})
fl = ["ABS", "NEG", "CEIL", "FLOOR", "TRUNC", "NEAREST", "SQRT", "ADD", "SUB", "MUL", "DIV", "MIN", "MAX", "COPYSIGN"]
for i, n in enumerate(fl):
    simple[0x8B + i] = "F32_" + n
    simple[0x99 + i] = "F64_" + n
conv = ["WRAP", "I32_F32_S", "I32_F32_U", "I32_F64_S", "I32_F64_U", "EXTEND32", None, "I64_F32_S", "I64_F32_U", "I64_F64_S", "I64_F64_U",
        "F32_I32_S", "F32_I32_U", "F32_I64_S", "F32_I64_U", "DEMOTE", "F64_I32_S", "F64_I32_U", "F64_I64_S", "F64_I64_U", "PROMOTE",
        None, None, None, None, "EXT8_32", "EXT16_32", "EXT8_64", "EXT16_64", "EXTEND32"]
for i, n in enumerate(conv):
    if n:
        simple[0xA7 + i] = n

with open(out_dir + "/opcodes.blood", "w") as f:
    f.write("/// Internal instruction numbers and the wasm opcode mapping.\n" + GEN + "namespace wasm\n\n")
    for i, (n, d, _) in enumerate(ops):
        if d:
            f.write(f"/// {d}\n")
        f.write(f"pub const OP_{n}: u64 = {i}\n")
    f.write("\n/// Instruction for the wasm opcodes 0x45..=0xC4 that take registers one for one; 0 for the rest.\n")
    f.write("pub const RR: [u16; 128] = [\n")
    row = [num.get(simple.get(0x45 + i), 0) for i in range(128)]
    for i in range(0, 128, 16):
        f.write("    " + ", ".join(map(str, row[i:i + 16])) + ",\n")
    f.write("]\n")
    f.write(f"/// Added to an rr integer instruction to get its ri form, and to a comparison to get its branch.\n")
    f.write(f"pub const TO_IMM: u64 = {num['ADDI32'] - num['ADD32']}\npub const TO_BRANCH: u64 = {num['BR_EQ'] - num['EQ']}\n")
    f.write(f"pub const OP_COUNT: u64 = {len(ops)}\n")
    f.write("\n/// The combined form of `op`, itself possibly combined, followed by `next`; 0 if there is none.\n")
    f.write("pub fn combined(op: u64, next: u64) -> u64 {\n    match (op << 9) | next {\n")
    for run in RUNS:
        x, _, y = run.replace("+", "__").rpartition("__")
        f.write(f"        {num[x] << 9 | num[y]} => {num[run.replace('+', '__')]},\n")
    f.write("        _ => 0,\n    }\n}\n")

n2 = 512
assert len(ops) <= n2
L = []
L.append("""/// The interpreter loop.
""" + GEN + """namespace wasm

/// Slots of one stack segment. Frames start below `FRAME_LIMIT` and are seen through a window of 2^16 slots, so that
/// register accesses need no bounds checks. A call beyond that continues on the next segment, through the driver.
pub const SEGMENT: u64 = 98304
pub const WINDOW: u64 = 65536
pub const FRAME_LIMIT: u64 = 32768
/// wasmi's default `max_stack_height`, over all segments.
pub const STACK_LIMIT: u64 = 1000000
pub const MAX_DEPTH: u64 = 1000

// What `exec` returns: a trap below 16, else a reason to run the driver.
pub const T_UNREACHABLE: u64 = 1
pub const T_OOB: u64 = 2
pub const T_TABLE: u64 = 3
pub const T_NULL: u64 = 4
pub const T_DIV: u64 = 5
pub const T_OVERFLOW: u64 = 6
pub const T_NAN: u64 = 7
pub const T_STACK: u64 = 8
pub const T_SIG: u64 = 9
pub const T_COPY: u64 = 10
pub const T_INIT: u64 = 11
pub const T_FILL: u64 = 12
pub const X_DONE: u64 = 16
/// `st.func` has no code yet, is imported or finds the stack (segment) full; `fp` already points at its arguments and `st.base` is the caller's distance.
pub const X_CALL: u64 = 17
/// The word before `pc` is a MISC instruction.
pub const X_MISC: u64 = 18
/// Like `X_CALL`, for the CALL or CALL1 before `pc`.
pub const X_LINK: u64 = 19

/// `used` counts the slots in earlier stack segments.
pub struct Frame { used: u64 = 0, pc: u64 = 0, fp: u64 = 0, depth: u64 = 0, func: u64 = 0, base: u64 = 0 }

@inline(never)
priv fn fill(mut mem: [u8], at: u64, n: u64, v: u8) {
    std.slice.fill(mut mem[at..at + n], v)
}

/// Keeps a taken branch a real branch. As a conditional move, which LLVM prefers, the next instruction would wait for the
/// comparison instead of being predicted.
@inline(always)
priv fn jump(pc: u64) -> u64 { pc.black_box() }

@overflow(wrap)
@inline(never)
pub fn exec(code: [u64], mut stack: Vec<u64>, mut memory: Vec<u8>, mut globals: Vec<u64>, fi: [u64], tab: [u64], mut st: Frame) -> u64 {
    let pc: u64 = st.pc
    let fp: u64 = st.fp
    // `Instance.start` decides exactly when the remaining stack could be too small.
    let limit: u64 = if st.used + SEGMENT <= STACK_LIMIT { FRAME_LIMIT } else { 0 }
    let depth: u64 = st.depth
    let exit: u64 = 0
    // The return link of a frame to be set up, and its function's header.
    let link: u64 = 0
    let head: u64 = 0
    // The views `mem`, `g` and `r` stay in machine registers because no call takes them by `mut`, only parts of them.
    let len: u64 = memory.len()
    let mem: [u8] = std.Vec.slice_mut<u8>(mut memory, 0, len)
    let slots: u64 = globals.len()
    let g: [u64] = std.Vec.slice_mut<u64>(mut globals, 0, slots)
    while exit == 0 {
        fp = fp & 0x7FFF
        // The registers of the current frame. Calls and returns leave the inner loop to move this window.
        let r: [u64] = std.Vec.slice_mut<u64>(mut stack, fp, fp + WINDOW)
        if link != 0 {
            let z: u64 = head & 0xFFFF
            r[z] = link
            // Four at a time: what lies behind the locals is not in use yet.
            let i: u64 = z + 1
            let end: u64 = i + ((head >> 16) & 0xFFFF)
            while i < end {
                r[i & 0xFFFF] = 0
                r[(i + 1) & 0xFFFF] = 0
                r[(i + 2) & 0xFFFF] = 0
                r[(i + 3) & 0xFFFF] = 0
                i += 4
            }
        }
        while true {
            let w: u64 = code[pc]
            pc += 1
            match w & """ + str(n2 - 1) + """ {
""")
for i, (n, _, body) in enumerate(ops):
    if not body:
        L.append(f"                {i} => {{}} // {n}\n")
        continue
    L.append(f"                {i} => {{ // {n}\n")
    if n in single:
        body = decoded(body)
    body = [re.sub(r"\br\[fp \+ ", "r[", l) for l in body]
    joined = []
    for b in body:
        if joined and re.match("let \\w+: ", b) and re.match("let \\w+: ", joined[-1]) and len(joined[-1]) + len(b) < 130:
            joined[-1] += "; " + b
        else:
            joined.append(b)
    for b in joined:
        L.append("                    " + b + "\n")
    L.append("                }\n")
L.append("                " + " | ".join(map(str, range(len(ops), n2))) + " => { return T_UNREACHABLE.black_box() }\n")
L.append("""                _ => { return T_SIG }
            }
        }
    }
    st.pc = pc
    st.fp = fp
    st.depth = depth
    exit
}
""")
with open(out_dir + "/exec.blood", "w") as f:
    f.write("".join(L))
print(len(ops), "ops")
