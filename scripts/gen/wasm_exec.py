"""Generates lib/wasm/src/opcodes.blood and lib/wasm/src/exec.blood.

Usage: uv run --no-project python -I scripts/gen/wasm_exec.py OUT_DIR

Internal instructions are u64 words: op in bits 0..10 (a few use 10..16 for a small operand), then the u16 fields a, b and c.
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
# Moves the registers to the frame at `st.fp`.
WINDOW = "r = part(mut all, st.fp & 0x7FFF, (st.fp & 0x7FFF) + WINDOW)"
LEAVE = ["pc = h >> 32", "st.fp -= h & 0xFFFF", "st.depth -= 1", WINDOW]
op("RET", ["let h: u64 = r[fp + b]"] + LEAVE)
op("RET1", ["let h: u64 = r[fp + b]", "r[0] = r[fp + a]"] + LEAVE)
op("RETN", ["let h: u64 = r[fp + b]", "for i in 0..c { r[i & 0xFFFF] = r[(a + i) & 0xFFFF] }"] + LEAVE)

# The driver takes over when the segment is full, near the stack limit, and at the deepest level.
ENTER = [
    "let next: u64 = st.fp + a",
    "if next >= st.limit || st.depth >= MAX_DEPTH {", "    st.func = code[e - 1]", "    st.base = a", "    st.fp = next", "    exit = X_CALL", "    break", "}",
    "st.fp = next",
    "st.depth += 1",
    WINDOW,
    "open(mut r[0..WINDOW], code[e], (pc << 32) | a)",
    "pc = e + 1",
]
op("CALL", ["st.func = w >> 32", "st.base = a", "st.fp += a", "exit = X_LINK", "break"], "a = first argument, then the function index. The driver turns it into ENTER.")
op("CALL1", ["r[fp + a] = r[fp + ((w >> 10) & 0x3F)]", "st.func = w >> 32", "st.base = a", "st.fp += a", "exit = X_LINK", "break"], "CALL with one argument, copied from the register in bits 10..16.")
op("ENTER", ["let e: u64 = w >> 32"] + ENTER, "CALL of a compiled function, with its entry point.")
op("ENTER1", ["let e: u64 = w >> 32", "r[fp + a] = r[fp + ((w >> 10) & 0x3F)]"] + ENTER)
op("CALL_INDIRECT", [
    "let k: u64 = r[fp + b]",
    "if k >= tab.len() {", "    return T_TABLE", "}",
    "let t: u64 = tab[k]",
    "if t == 0 {", "    return T_NULL", "}",
    "let info: u64 = fi[t - 1]",
    "if info >> 32 != code[pc] {", "    return T_SIG", "}",
    "pc += 1",
    "let e: u64 = info & 0xFFFF_FFFF",
    "if e == 0 {", "    st.func = t - 1", "    st.base = a", "    st.fp += a", "    exit = X_CALL", "    break", "}"] + ENTER, "a = first argument, b = table index, next word = signature. Table 0 only.")
op("MISC", ["exit = X_MISC", "break"], "Left to the driver in instance.blood.")
op("SIMD", ["let next: u64 = simd_exec(code, pc, w, mut r[0..WINDOW], 0, mut mem[0..len])", "if next >> 32 != 0 {", "    return T_OOB", "}", "pc = next"])
op("MEMORY_COPY", ["let d: u64 = r[fp + a]", "let s: u64 = r[fp + b]", "let n: u64 = r[fp + c]",
                   "if s + n > mem.len() || d + n > mem.len() {", "    return T_OOB", "}", "std.slice.copy_within(mut mem[0..len], d, s, n)"])
op("MEMORY_FILL", ["let d: u64 = r[fp + a]", "let v: u8 = r[fp + b].to_u8()", "let n: u64 = r[fp + c]",
                   "if d + n > mem.len() {", "    return T_OOB", "}", "fill(mut mem[0..len], d, n, v)"])

# Memory. The wide form keeps its offset in the next word.
LOADS = [
    ("LOAD32", 4, "std.bytes.load_u32_le(mem[ea..ea + 4], 0).to_u64()"),
    ("LOAD64", 8, "std.bytes.load_u64_le(mem[ea..ea + 8], 0)"),
    ("LOAD8", 1, "mem[ea].to_u64()"),
    ("LOAD16", 2, "std.bytes.load_u16_le(mem[ea..ea + 2], 0).to_u64()"),
    ("LOAD8S32", 1, "mem[ea].to_i8().to_i32().to_u32().to_u64()"),
    ("LOAD16S32", 2, "std.bytes.load_u16_le(mem[ea..ea + 2], 0).to_i16().to_i32().to_u32().to_u64()"),
    ("LOAD8S64", 1, "mem[ea].to_i8().to_i64().to_u64()"),
    ("LOAD16S64", 2, "std.bytes.load_u16_le(mem[ea..ea + 2], 0).to_i16().to_i64().to_u64()"),
    ("LOAD32S64", 4, "std.bytes.load_u32_le(mem[ea..ea + 4], 0).to_i32().to_i64().to_u64()"),
]
STORES = [
    ("STORE32", 4, "std.bytes.store_u32_le_slice(mut mem[ea..ea + 4], 0, {v}.to_u32())"),
    ("STORE64", 8, "std.bytes.store_u64_le_slice(mut mem[ea..ea + 8], 0, {v})"),
    ("STORE8", 1, "mem[ea] = {v}.to_u8()"),
    ("STORE16", 2, "std.bytes.store_u16_le_slice(mut mem[ea..ea + 2], 0, {v}.to_u16())"),
]
# Address and offset both have at most 32 bits here, so this cannot wrap around.
OUT = lambda n: [f"if ea + {n} > mem.len() {{", "    return T_OOB", "}"]
for wide in (False, True):
    for n, size, e in LOADS:
        ea = ["let ea: u64 = (r[fp + b] & 0xFFFF_FFFF) + (code[pc] & 0xFFFF_FFFF)", "pc += 1"] if wide else ["let ea: u64 = (r[fp + b] & 0xFFFF_FFFF) + c"]
        op(n + ("W" if wide else ""), ea + OUT(size) + [val(e)])
    for n, size, e in STORES:
        ea = ["let ea: u64 = (r[fp + a] & 0xFFFF_FFFF) + (code[pc] & 0xFFFF_FFFF)", "pc += 1"] if wide else ["let ea: u64 = (r[fp + a] & 0xFFFF_FFFF) + c"]
        op(n + ("W" if wide else ""), ea + OUT(size) + [e.replace("{v}", "r[fp + b]")])
for n, size, e in STORES:
    op(n + "I", ["let ea: u64 = (r[fp + a] & 0xFFFF_FFFF) + c", "let v: u64 = ((w << 16).to_i64() >> 48).to_u64()"] + OUT(size) + [e.replace("{v}", "v")], "b is the value.")

A32 = "let ea: u64 = w >> 32"
for n, size, e in LOADS[:3]:
    op(n + "A", [A32] + OUT(size) + [val(e)], "Absolute address.")
for n, size, e in STORES[:3]:
    op(n + "A", [A32] + OUT(size) + [e.replace("{v}", "r[fp + a]")], "Absolute address.")
for n, size, e in LOADS[:5]:
    op(n + "X", ["let ea: u64 = ((r[fp + b] + r[fp + c]) & 0xFFFF_FFFF) + ((w >> 10) & 0x3F)"] + OUT(size) + [val(e)], "Base and index, with a short offset in bits 10..16.")
op("ADDSHL", [val("(r[fp + b] + (r[fp + c] << ((w >> 10) & 31))) & 0xFFFF_FFFF")], "Shift amount in bits 10..16.")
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
    for n, o in (("ADD", "add"), ("SUB", "-"), ("MUL", "mul"), ("DIV", "/")):
        op(f"{t}_{n}", [X, Y, val(f"({F('x')} {o} {F('y')}){un}" if o in "-/" else f"{o}{t[1:]}({F('x')}, {F('y')}){un}")])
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
# where they are, so branches into the middle still work. "X+Y:b0" is an X whose result (that of instruction 0) is the operand b of
# the Y after it. It need not go through the register file, and with a small letter it is a temporary that nothing else reads, so
# it is not even stored. `d` is the register in the second word of a SELECT. Chosen by counting what plugins compiled from Rust, C
# and Zig execute; Translator.combine picks the best ones for each stretch of code.
RUNS = """
ADD32+ADD32 ADD32+ADD32:c0+ADDI32+LOAD8:b2+ADD32:c3 ADD32+ADDI32 ADD32+ADDI32+LOAD8:b1+ADD32:c2 ADD32+ADDI32:b0
ADD32+ADDI32:b0+LOAD8:b1 ADD32+BR ADD32+BR_LEU:B0 ADD32+BR_LTU:b0 ADD32+LOAD32 ADD32+LOAD32+ADD32:c1+SUB32:b0c2
ADD32+LOAD32:B0+ORI32:b1+STORE32:A0b2 ADD32+LOAD8:B0 ADD32+LOAD8X+STORE8:a0b1 ADD32+RET1:a0 ADD32+STORE32:B0 ADD32+STORE32:a0
ADD32+STORE32:b0 ADD32+STORE32:b0+CONST+RET1:a2 ADD32+STORE32:b0+GLOBAL_SET_ADD+RET ADD32+STORE32:b0+RET ADD32+STORE32A:A0
ADD32+STORE8:a0 ADD32+STORE8I:a0 ADD32+SUB32 ADD32+SUB32:c0 ADD64+ROTLI64+XOR64:B0c1 ADD64+STORE64:b0+RET ADD64+XOR64:C0
ADDI32+ADD32:b0 ADDI32+ADDI32 ADDI32+ADDI32+CALL ADDI32+ADDI32+LOAD32:b1 ADDI32+ADDI32+LOAD32:b1+STORE32:a0b2
ADDI32+ADDI32+LOAD64:b1+STORE64:a0b2 ADDI32+ADDI32+LOAD8:b1+STORE8:a0b2 ADDI32+ADDI32:b0+LOAD64:b1+STORE64:b2+ADDI32 ADDI32+ANDI32
ADDI32+ANDI32:b0 ADDI32+ANDI32:b0+BR_LTUI32:a1 ADDI32+ANDI32:b0+LOAD64X:c1 ADDI32+ANDI32:b0+LTUI32+CONST+SELECT:b3c1d2 ADDI32+BR
ADDI32+BR_GTUI32:A0 ADDI32+BR_LEU:B0+ADDI32 ADDI32+BR_LEU:B0+ADDI32+BR_GTUI32 ADDI32+BR_NE:A0 ADDI32+BR_NE:B0 ADDI32+BR_TABLE:a0
ADDI32+CALL ADDI32+CONST ADDI32+CONST+SHRS32:b1c0 ADDI32+COPY ADDI32+COPY+CALL ADDI32+COPY+CONST+CALL ADDI32+COPY2+CALL
ADDI32+LOAD32 ADDI32+LOAD32+COPY2:B0C1+COPY+CALL ADDI32+LOAD32:b0 ADDI32+LOAD32:b0+ANDI32:B1
ADDI32+LOAD32:b0+ANDI32:B1+ADD32:C2+BR_ANDI_NZ:A1 ADDI32+LOAD32:b0+CALL ADDI32+LOAD64:b0 ADDI32+LOAD8 ADDI32+LOAD8:b0
ADDI32+LOAD8:b0+ADD32:c1 ADDI32+RET1:a0 ADDI32+SHLI64:b0 ADDI32+STORE32:B0 ADDI32+STORE32:b0 ADDI32+STORE32:b0+LOAD8
ADDI32+STORE32:b0+LOAD8+BR ADDI32+STORE32:b0+LOAD8+EXT8_32:B2+BR_GTSI32:a3 ADDI64+COPY+COPY:B0+LTS64:B2c1
ADDI64+COPY+COPY:B0+LTS64:b2c1 ADDK32+LOAD32:b0 ADDK32+LOAD8:b0 ADDSHL+LOAD16:b0 ADDSHL+LOAD16S32:b0 ADDSHL+LOAD32:B0
ADDSHL+LOAD32:B0+LOAD32:B0+LOAD32+LOAD32:b3 ADDSHL+LOAD32:b0 ADDSHL+LOAD64:B0 ADDSHL+RET1:a0 AND32+ADD32:b0+STORE32:b1
AND32+BR_NZ:a0 ANDI32+ADDI32:b0+BR_TABLE:a1 ANDI32+ANDI32 ANDI32+BR_GTUI32:A0 ANDI32+BR_LTUI32:A0 ANDI32+BR_NZ:A0 ANDI32+BR_NZ:a0
ANDI32+BR_Z:a0 ANDI32+CONST+CONST+SELECT:b2c1D0 ANDI32+CONST+SELECT:c1d0+RET1:a2 ANDI32+RET1:a0 ANDI32+SHRU64:c0 ANDI32+STORE32:b0
ANDI32+SUB32:c0 ANDI32+XOR32:c0 ANDK+ANDK ANDK+ANDK+MUL64:B0C1+SHRUI64 ANDK+BR_NZ:a0 ANDK+BR_Z:a0 ANDK+SHL32:b0+OR32:b1
BR_EQ+ADD32+ADDI32:b1+LOAD8:b2+EQI32:b3 BR_EQ+CONST+COPY BR_EQI32+ADD32+ADDI32+LOAD8:B1+ADD32:c3 BR_GTUI32+COPY+BR BR_LEU+ADDI32
BR_LTU+ADD32 BR_LTU+ADD32+LOAD32X+STORE32:a1b2+ADDI32 BR_LTU+LOAD32 BR_NZ+BR_LTU+ADD32+SUB32+BR_GTUI32:A3 BR_Z+ADDI32
BR_Z+ADDI32+BR_LTU:a1 BR_Z+BR BR_Z+LOAD32 BR_Z+LOAD32+ADD32:b1 BR_Z+LOAD32+ADDI32+LOAD32:b2+CALL BR_Z+LOAD32+LOAD32 BR_Z+STORE8I
BR_Z+STORE8I+STEP2+BR CONST+ADDI32 CONST+BR CONST+BR_EQ CONST+BR_EQ:b0 CONST+BR_LEU:b0 CONST+BR_LTU:a0 CONST+BR_LTU:b0 CONST+BR_NE
CONST+BR_NE:b0 CONST+BR_Z CONST+CALL CONST+CONST CONST+CONST+CALL CONST+CONST+SELECT:b1c0 CONST+CONST+SELECT:b1c0+OR32:b2
CONST+COPY CONST+F32_COPYSIGN:b0+F32_ADD:c1+COPY:B2 CONST+F32_LE:b0+CONST+SELECT:c2d1 CONST+F32_LT:b0+CONST+SELECT:b2d1
CONST+F32_LT:b0+CONST+SELECT:b2d1+STORE8:b3 CONST+F32_LT:c0+CONST+SELECT:b2d1 CONST+F32_MUL:c0 CONST+F32_MUL:c0+CALL
CONST+F64_LT:c0+BR_Z:a1 CONST+GLOBAL_SET_ADD+RET1:A0 CONST+LOAD32 CONST+LOAD8X:B0+BR_EQI32:a1+ADDI32:B0+BR_NE:B3 CONST+RET1:a0
CONST+ROTL32:b0+AND32:c1 CONST+ROTL32:b0+AND32:c1+STORE32A:a2 CONST+SELECT:b0 CONST+SELECT:c0 CONST+SELECT:c0+ADD32:b1
CONST+SELECT:c0+BR_NZ:a1 CONST+SELECT:c0+RET1:a1 CONST+SHL32:b0 CONST+SHL32:b0+ANDK:b1 CONST+SHL32:b0+XORI32:b1
CONST+SHL32:b0+XORI32:b1+AND32:c2+ADD32:b3 CONST+STORE32:b0 CONST+STORE64:b0 CONST+SUB32:b0 CONST+SUB32:b0+ANDI32:b1
CONST+SUB32:b0+BR_LTU:a1 CONST+SUB32:b0+OR32:b1 CONST+SUB32:b0+OR32:b1+ANDK:b2 CONST+SUB32:b0+SHRU32:c1 CONSTS+SHL64:b0+XORI64:b1
CONSTW+F64_ADD:c0 CONSTW+F64_ADD:c0+F64_MUL:c1 CONSTW+F64_LT:c0+BR_NZ:a1 CONSTW+F64_MUL:c0 CONSTW+F64_MUL:c0+CONSTW+F64_ADD:b1c2
CONSTW+F64_MUL:c0+CONSTW+F64_ADD:b1c2+F64_MUL:c3 CONSTW+F64_MUL:c0+F64_ADD:c1 CONSTW+F64_SUB:b0 CONSTW+F64_SUB:b0+F64_MUL:c1
CONSTW+SELECT:b0 CONSTW+STORE64:b0 COPY+BR COPY+BR_EQI32 COPY+BR_NZ:A0 COPY+BR_Z COPY+BR_Z:A0 COPY+CALL COPY+CONST COPY+CONST+CALL
COPY+CONST+CONST COPY+CONST+CONST+CALL COPY+COPY COPY+COPY+STORE32:a0B1 COPY+COPY+STORE32:a0B1+ADDI32:B1+STORE32:b3
COPY+COPY:B0+LOAD8+BR_Z:a2 COPY+GLOBAL_SET_ADD+RET1:A0 COPY+LOAD32 COPY+LOAD32+COPY2+COPY COPY+RET1:A0 COPY+SHRUI64:B0
COPY+SHRUI64:B0+ANDK:B1 COPY+STORE32+STORE32:B0+GLOBAL_SET_ADD+RET COPY2+CALL COPY2+CONST+CALL COPY2+CONST+CONST+CALL COPY2+COPY
COPY2+COPY+CALL COPY2+COPY+CONST+CALL COPY2+COPY2+CALL CTZ64+WRAP:b0 DIVUI32+MULI32:B0 DIVUI32+REMUI32:b0+ORI32:b1+STORE8:b2
EXT16_32+MUL32:c0 EXT16_32+SHRUI32:b0+AND32:b1+ADD32:b2+EXT16_32:b3 EXT8_32+BR_GTSI32:a0 F64_ADD+CONSTW+F64_SUB:b1c0+F64_MUL:c2
F64_I64_S+CONSTW+F64_ADD:b0c1+F64_MUL:c2 F64_I64_U+CONSTW+F64_MUL:b0c1 F64_LT+BR_NZ:a0 F64_LT+BR_Z:a0 F64_LT+SELECT:d0
F64_MUL+CONSTW F64_MUL+CONSTW+F64_ADD:B0C1 F64_MUL+F64_ADD:c0 F64_MUL+F64_ADD:c0+F64_SQRT:b1 F64_MUL+F64_MUL F64_MUL+F64_SUB:c0
F64_MUL+LOAD64+F64_MUL:c1+F64_ADD:b0c2 F64_MUL+LOAD64+F64_MUL:c1+F64_ADD:b0c2+F64_ADD:c3 F64_NE+SELECT:d0 F64_SUB+F64_MUL:B0C0
F64_SUB+F64_MUL:B0C0+F64_ADD:c1+F64_SQRT:b2 F64_SUB+F64_MUL:c0 F64_SUB+F64_MUL:c0+F64_ADD:c1 GLOBAL_ADD+ADDI32:B0
GLOBAL_ADD+ADDI32:B0+COPY+CALL GLOBAL_ADD+ANDI32 GLOBAL_ADD+ANDI32+ADDSHL:c1+LOAD16S32:b2+BR_GTSI32:A3
GLOBAL_ADD+COPY+CONST+BR_ANDI_NZ GLOBAL_ADD+LOAD32 GLOBAL_ADD+LOAD32+BR_GTUI32:A1 GLOBAL_ADD+LOAD32+LOAD32
GLOBAL_ADD+STORE32:A0+STORE32:A0 GLOBAL_SET_ADD+RET GLOBAL_SET_ADD+RET1 LEU+CONST+SELECT:c1d0 LOAD16+COPY2+CALL LOAD16+STORE16:b0
LOAD32+ADD32:b0 LOAD32+ADD32:b0+STORE32:b1 LOAD32+ADD32:b0+STORE8:a1 LOAD32+ADD32:b0+STORE8I:a1 LOAD32+ADDI32:b0+STORE32:b1
LOAD32+ADDSHL:b0 LOAD32+ADDSHL:b0+LOAD16:b1+STORE16:b2+RET LOAD32+ANDK:b0+RET1:a1 LOAD32+BR_ANDI_NZ:A0 LOAD32+BR_EQI32:A0
LOAD32+BR_LEU:a0 LOAD32+BR_LTSI32:A0 LOAD32+BR_LTSI32:A0+ADDI32:B0+STORE32:b2 LOAD32+BR_LTSI32:A0+ADDI32:B0+STORE32:b2+RET
LOAD32+BR_LTU:B0 LOAD32+BR_LTUI32:a0 LOAD32+BR_NE:a0 LOAD32+BR_NE:b0 LOAD32+BR_NEI32:a0 LOAD32+BR_NEI32:a0+LOAD8 LOAD32+BR_NZ:A0
LOAD32+BR_TABLE:a0 LOAD32+BR_Z:A0 LOAD32+BR_Z:A0+LOAD32 LOAD32+CONST+BR_EQ:A0b1 LOAD32+COPY+COPY:B0+STORE32:a1B2 LOAD32+LOAD16:B0
LOAD32+LOAD32 LOAD32+LOAD32+ADDSHL:b0c1 LOAD32+LOAD32+BR_F32_EQ:a0b1 LOAD32+LOAD32+BR_LEU:A1B0 LOAD32+LOAD32+BR_NE:A0b1
LOAD32+LOAD32+COPY LOAD32+LOAD32+COPY+BR_EQ:A0B1 LOAD32+LOAD32+COPY+CALL LOAD32+LOAD32+EQ:B0c1 LOAD32+LOAD32+LOAD32
LOAD32+LOAD32+LOAD32+LOAD32:b2+COPY LOAD32+LOAD32+LOAD32:b1+COPY2 LOAD32+LOAD32+SUB32:b0C1 LOAD32+LOAD32+SUB32:b0C1+BR_LEU:b2
LOAD32+MUL32+ADD32:b0c1+RET1:a2 LOAD32+MULI32+ADD32:b0c1 LOAD32+RET1:a0 LOAD32+SHL32+ADD32:b0c1+RET1:a2 LOAD32+STORE32:b0
LOAD32+STORE32:b0+STEP2+BR_LTU LOAD32+SUB32:C0 LOAD32+SUB32:C0+SHRU32:C0 LOAD32A+BR_EQ:b0 LOAD32A+BR_LEU:B0 LOAD32A+BR_NE:b0
LOAD64+ANDI32+SHRU64:b0c1+AND64:c2 LOAD64+F64_ADD:c0 LOAD64+F64_MUL:c0+F64_ADD:c1 LOAD64+LOAD64 LOAD64+LOAD64+ADD64:B0c1
LOAD64+LOAD64+F64_SUB:b0c1 LOAD64+LOAD64+OR64:b0c1 LOAD64+OR64:b0 LOAD64+STORE64:b0 LOAD64+STORE64:b0+ADDI32
LOAD64+STORE64:b0+LOAD64+STORE64:b2 LOAD64+WRAP:b0+BR_LEU:B1+SHLI32:B1 LOAD64X+F64_LT:c0+BR_Z:a1 LOAD8+ADD32:c0 LOAD8+BR_EQI32:a0
LOAD8+BR_NEI32:a0 LOAD8+BR_NZ:a0 LOAD8+BR_TABLE:a0 LOAD8+BR_Z:a0 LOAD8+COPY+BR_Z:a0 LOAD8+LOAD8 LOAD8+LOAD8+BR_NE:A0B1
LOAD8+LOAD8+BR_NE:A0B1+STEP2+ADDI32 LOAD8+STORE8:b0 LOAD8+STORE8:b0+LOAD32 LOAD8+STORE8:b0+STEP2+BR_LTU LOAD8+XOR32:c0
LOAD8S32X+BR_LTSI32:a0 LOAD8S32X+BR_LTSI32:a0+ADDI32+BR_NE:B2 LOAD8X+BR_EQ:a0 LOAD8X+BR_EQ:a0+COPY+BR LOAD8X+BR_EQI32:a0
LOAD8X+BR_EQI32:a0+ADDI32+BR_NE:B2 LOAD8X+BR_NEI32:a0 LOAD8X+EXT8_32:B0 LOAD8X+EXT8_32:B0+BR_LTSI32:A1 LOAD8X+STORE8:b0
LTS64+OR32:c0 LTS64+OR32:c0+BR_Z:a1 LTU+ADD64:c0 LTU+SELECT:d0 LTU+SHLI64:b0+SHRUI64+OR64:b1c2+ADD64:c3 LTUI32+CONST+SELECT:b1d0
LTUI32+CONST+SELECT:b1d0+AND32:b2+RET1:A3 MUL32+ADD32:c0+RET1:a1 MUL64+ADD64:c0 MUL64+SHRUI64 MUL64+SHRUI64+MUL64:C1+ADD64:B0c2
MUL64+SHRUI64:B0+BR_NZ:a1+WRAP:B0 MULI32+ADD32:c0 MULI32+ADD32:c0+RET1:a1 NEI32+SUB32:c0 OR32+BR_NZ:a0 OR32+BR_Z:a0
OR32+DIVUI32+REMUI32:b1+ORI32:b2+STORE8:a0b3 OR32+STORE32:b0 OR32+STORE32A:a0 ORI32+STORE32:b0 ORI32+STORE32:b0+ADD32+STORE32:a2
ORI32+STORE8:b0 REMUI32+ORI32:b0+STORE8:b1 ROTLI64+ADD64:c0 ROTLI64+ROTLI64+XOR64:b1+ROTLI64+ADD64:B2c3 ROTLI64+XOR64:b0
ROTLI64+XOR64:c0 SHL32+ADD32:c0+RET1:a1 SHL32+OR32:b0 SHLI32+ADDK32:b0 SHLI32+LOAD64X:C0 SHLI32+OR32:c0 SHLI64+ADD64:c0+STORE64:B1
SHLI64+ANDK:b0 SHLI64+OR64:c0 SHLI64+OR64:c0+OR64:c1 SHLI64+SHRUI64+OR64:b0c1 SHRU64+WRAP:b0+ADDI32:b1 SHRUI32+ADD32:c0
SHRUI32+ANDI32:b0 SHRUI32+ANDI32:b0+BR_GTUI32:A1 SHRUI32+CONST+SHL32:b1c0 SHRUI32+COPY:B0 SHRUI32+SHRU32:C0 SHRUI32+SUB32:c0
SHRUI64+ANDI32:b0 SHRUI64+ANDK:b0 SHRUI64+BR_NZ:a0 SHRUI64+OR64:c0 SHRUI64+XOR64:b0+MULK64:b1 SHRUI64+XOR64:c0 STEP2+ADDI32
STEP2+ADDI32+BR_NZ:A1 STEP2+BR STEP2+BR_EQ STEP2+BR_LTU STEP2+BR_NE STEP2+BR_NZ STORE32+ADDI32 STORE32+ADDI32+BR_LTU:A1
STORE32+GLOBAL_SET_ADD+RET STORE32+LOAD32 STORE32+RET STORE32+STORE32 STORE32+STORE32+GLOBAL_SET_ADD+RET STORE32+STORE32+RET
STORE32I+ADDI32 STORE64+ADDI32 STORE64+BR STORE64+RET STORE64+STEP2 STORE64+STORE64 STORE64+STORE64+RET STORE8+ADDI32
STORE8+NE+STORE8:b1+RET STORE8+RET STORE8+STORE8 STORE8I+STEP2+BR SUB32+ADD32 SUB32+ADD32+STORE8 SUB32+BR_GTUI32:A0
SUB32+BR_LEU:b0 SUB32+BR_LTUI32:a0 SUB32+STORE32:b0 SUB32+STORE32:b0+ADD32+STORE32:b2+RET WRAP+ADDI32:b0
XOR32+CONST+SUB32:b1C0+OR32:b2C0 XOR64+MULK64:b0 XOR64+SHRUI64:B0+XOR64:b1C0+MULK64:b2 XORK+STORE64:b0
XORK+STORE64:b0+XORK+STORE64:b2
""".split()


def decoded(body):
    """Prepends the fields of `w` that a body uses."""
    text = " ".join(body)
    for v, e in (("c", "w >> 48"), ("b", "(w >> 32) & 0xFFFF"), ("a", "(w >> 16) & 0xFFFF")):
        if re.search(rf"\b{v}\b", text):
            body = [f"let {v}: u64 = {e}"] + body
    return body


def placed(body, k, last):
    """Reads the words behind an instruction from the views `code1`.. at the checked index `at`, and sets `pc` once. `k` words were read before."""
    n = k + sum(l == "pc += 1" for l in body)
    # Instructions that leave the loop need `pc` even if they usually go somewhere else.
    last = last and (any("exit = " in l for l in body) or not any(re.match("pc = |return ", l) for l in body))
    out = [f"pc = at + {n}"] if last and k == n else []
    for l in body:
        if l == "pc += 1":
            k += 1
            if last and k == n:
                out.append(f"pc = at + {n}")
            continue
        l = l.replace("code[pc]", f"code{k}[at]")
        out.append(re.sub(r"(?<!\.)\bpc\b(?! = )", f"(at + {k})", l))
    return out, k


def renamed(body, k):
    """The body of the k-th instruction of a run, with variables of its own."""
    names = {"w", "a", "b", "c"} | set(re.findall(r"\blet (?!out)(\w+):", " ".join(body)))
    return [re.sub(r"\b(" + "|".join(names) + r")\b", rf"\g<1>{k}", l) for l in decoded(body)]


single = {n: body for n, _, body in ops}


def forwarded(body, k, uses, kept, needed):
    """Lets the k-th instruction take operands from the results of earlier ones (`uses`: field to number) and keep its own."""
    for x, i in uses.items():
        reg = "r[code[pc] & 0xFFFF]" if x == "d" else f"r[fp + {x}]"
        assert any(reg in l for l in body)
        body = [re.sub(re.escape(reg) + "(?! = )", f"out{i}", l) for l in body]
    if not needed:
        return body
    out = []
    for l in body:
        if l.startswith("r[fp + a] = "):
            out.append(f"let out{k}: u64 = " + l[len("r[fp + a] = "):])
            if kept:
                out.append(f"r[fp + a] = out{k}")
        else:
            out.append(l)
    assert out != body
    return out


def parsed(run):
    """The instructions of a run with their forwarded operands: (name, {field: (number, dropped)})."""
    out = []
    for p in run.split("+"):
        n, _, m = p.partition(":")
        out.append((n, {m[i].lower(): (int(m[i + 1]), m[i].islower()) for i in range(0, len(m), 2)}))
    return out


# What a run saves, in half machine instructions: a dispatch, a load, a store.
def saved(run):
    return sum(20 + sum(13 if dropped else 6 for _, dropped in uses.values()) for _, uses in parsed(run)) - 20


longest = 0
for run in RUNS:
    parts = parsed(run)
    body = []
    words = 1
    for k, (n, uses) in enumerate(parts):
        later = [u for _, us in parts for u in us.values() if u[0] == k]
        part = single[n]
        if n in ("CALL", "CALL1"):
            part = [f"if w & 0x3FF != {[i for i, o in enumerate(ops) if o[0] == n][0] + 2} {{"] + ["    " + l for l in part] + ["}"] + single[n.replace("CALL", "ENTER")]
        if k + 1 < len(parts):
            # A taken branch leaves the run.
            part = [re.sub(r"(pc = jump\(.*\)) \}$", r"\1; continue }", l) for l in part]
        part = forwarded(part, k, {x: u[0] for x, u in uses.items()}, not any(d for _, d in later), bool(later))
        if k:
            body.append(f"let w{k + 1}: u64 = code{words}[at]")
            words += 1
        part, words = placed(renamed(part, k + 1) if k else decoded(part), words, k + 1 == len(parts))
        body += part
    longest = max(longest, words)
    ops.append((run, "", body))

# These call other functions. They run outside of the inner loop, so that it can keep everything in registers.
SLOW = ["SIMD", "MEMORY_COPY", "MEMORY_FILL", "ROUND", "SAT"]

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
        if n in single:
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
    f.write("""/// The op of an instruction word, and where its small operand starts if it has one.
pub const OP_MASK: u64 = 0x3FF
pub const SMALL: u32 = 10
pub const SMALL_MAX: u64 = 63
""")
    f.write("pub const SINGLE_COUNT: u64 = " + str(len(single)) + "\n")
    f.write("""
// What `OPERANDS` says about an instruction: the fields that name registers it reads, in the order of the bits; whether its result
// can be handed on; the registers it changes otherwise; and how it can take part in a run.
pub const READS_A: u16 = 1
pub const READS_B: u16 = 2
pub const READS_C: u16 = 4
/// The register is in the next word.
pub const READS_D: u16 = 8
pub const RESULT_A: u16 = 16
pub const WRITES_A: u16 = 32
/// Also a + 1.
pub const WRITES_A1: u16 = 64
pub const WRITES_B: u16 = 128
/// A conditional branch: what the taken side finds in the registers has to be complete.
pub const BRANCHES: u16 = 256
/// Reads its operands without using them up.
pub const COPIES: u16 = 512
/// The most instructions in a run.
pub const MAX_RUN: u64 = """ + str(max(len(r.split("+")) for r in RUNS)) + """
""")
    flags = []
    for n, body in single.items():
        text = " ".join(body)
        x = 0
        if n not in ("STEP2", "COPYV", "SELECTV", "CALL_INDIRECT", "CALL1", "CALL", "ENTER", "ENTER1") + tuple(SLOW):
            x |= sum(1 << i for i, v in enumerate("abc") if re.search(rf"r\[fp \+ {v}\](?! = )", text)) | (8 if "r[code[pc] & 0xFFFF]" in text else 0)
        if n in ("COPY2", "COPYV", "SELECTV"):
            x |= 32 | 64
        elif n == "STEP2":
            x |= 32 | 128
        elif any(l.startswith("r[fp + a] = ") for l in body):
            x |= 16
        elif "r[fp + a] = " in text:
            x |= 32
        x |= 256 if n.startswith("BR_") and n != "BR_TABLE" else 0
        x |= 512 if n in ("COPY", "COPY2") else 0
        flags.append(x)
    f.write("pub const OPERANDS: [u16; " + str(len(single)) + "] = [\n")
    for i in range(0, len(flags), 24):
        f.write("    " + ", ".join(map(str, flags[i:i + 24])) + ",\n")
    f.write("]\n\n/// What each run saves, in half machine instructions.\npub const SAVED: [u8; " + str(len(RUNS)) + "] = [\n")
    gains = [saved(r) for r in RUNS]
    for i in range(0, len(gains), 32):
        f.write("    " + ", ".join(map(str, gains[i:i + 32])) + ",\n")
    f.write("]\n")
    # States: the instructions and runs themselves, then beginnings of runs that are none.
    state = {((n, ()),): i for n, i in num.items() if n in single}
    state.update({tuple((n, tuple(sorted(u.items()))) for n, u in parsed(r)): num[r] for r in RUNS})
    steps = {}
    for r in RUNS:
        parts = tuple((n, tuple(sorted(u.items()))) for n, u in parsed(r))
        for k in range(2, len(parts) + 1):
            x = state.setdefault(parts[:k], len(state))
            n, uses = parts[k - 1]
            key = num[n] | sum((i + 1 + (8 if dropped else 0)) << (10 + 4 * "abcd".index(v)) for v, (i, dropped) in uses)
            steps[(state[parts[:k - 1]], key)] = x
    follow = [0] * len(state)
    for x, key in steps:
        follow[x] |= 1 << (key & 63)
    f.write(f"""
/// For each state, which ops may go on: a bit for the low six bits of the op.
pub const FOLLOW: [u64; {len(follow)}] = [
""")
    for i in range(0, len(follow), 8):
        f.write("    " + ", ".join(map(str, follow[i:i + 8])) + ",\n")
    f.write("]\n")
    # An open-addressing table: the key above 16 bits, the next state below. The factor is the one with the shortest searches.
    def table(factor):
        out = [0] * 2048
        cost = 0
        for (x, key), y in sorted(steps.items()):
            k = x << 26 | key
            h = (k * factor % 2 ** 64) >> 53
            while out[h]:
                h = (h + 1) % 2048
                cost += 1
            out[h] = k << 16 | y
        return cost, factor, out
    cost, factor, out = min(table(0x9E3779B97F4A7C15 + 2 * i) for i in range(500))
    f.write(f"""
priv const STEPS: [u64; 2048] = [
""")
    for i in range(0, 2048, 8):
        f.write("    " + ", ".join(map(str, out[i:i + 8])) + ",\n")
    f.write(f"""]

/// The state after `state` followed by `next`; 0 if no run goes on like that. States below `OP_COUNT` are instructions. `next` is an op
/// and for each of the fields a to d, from bit 10 on, 0 or which earlier result it takes, counted from 1, plus 8 if that is not stored.
@inline
@overflow(wrap)
pub fn combined(state: u64, next: u64) -> u64 {{
    let key: u64 = (state << 26) | next
    let at: u64 = (key * {factor}) >> 53
    while true {{
        let x: u64 = STEPS[at & 2047]
        if x >> 16 == key {{ return x & 0xFFFF }}
        if x == 0 {{ break }}
        at += 1
    }}
    0
}}
""")

PAD = 6
n2 = 1024
assert len(ops) <= n2
L = []
PAD = 6
assert longest <= PAD + 1
VIEWS = "".join(f"    let code{k}: [u64] = code[{k}..{k} + span]\n" for k in range(longest))
L.append(("""/// The interpreter loop.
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

/// Words behind the last instruction, so that all words of a run can be checked at once.
pub const PAD: u64 = """ + str(PAD) + """

/// `used` counts the slots in earlier stack segments. `limit` is set by `exec`.
pub struct Frame { used: u64 = 0, pc: u64 = 0, fp: u64 = 0, depth: u64 = 0, func: u64 = 0, base: u64 = 0, limit: u64 = 0 }

@inline(never)
priv fn fill(mut mem: [u8], at: u64, n: u64, v: u8) {
    std.slice.fill(mut mem[at..at + n], v)
}

/// A mutable part of a mutable slice.
@inline(always)
priv fn part<T>(mut s: [T], from: u64, to: u64) -> [T] from { s } { s[from..to] }

/// Sets up the frame `r` of a function whose first word is `head`: the way back goes to the slot after the arguments, and the other
/// locals become zero, four at a time since what lies behind them is not in use yet.
@inline(always)
priv fn open(mut r: [u64], head: u64, link: u64) {
    let i: u64 = head & 0xFFFF
    r[i] = link
    let end: u64 = i + ((head >> 16) & 0xFFFF)
    while i < end {
        r[(i + 1) & 0xFFFF] = 0
        r[(i + 2) & 0xFFFF] = 0
        r[(i + 3) & 0xFFFF] = 0
        r[(i + 4) & 0xFFFF] = 0
        i += 4
    }
}

/// Keeps a taken branch a real branch. As a conditional move, which LLVM prefers, the next instruction would wait for the
/// comparison instead of being predicted.
@inline(always)
priv fn jump(pc: u64) -> u64 { pc.black_box() }

@overflow(wrap)
@inline(never)
pub fn exec(code: [u64], mut stack: [u64], mut memory: [u8], mut g: [u64], fi: [u64], tab: [u64], mut st: Frame) -> u64 {
    let pc: u64 = st.pc
    // `Instance.start` decides exactly when the remaining stack could be too small.
    st.limit = if st.used + SEGMENT <= STACK_LIMIT { FRAME_LIMIT } else { 0 }
    let exit: u64 = 0
    let w: u64 = 0
    let at: u64 = 0
    // One check of `at` covers all words of the longest instruction, since these views have the same length.
    let span: u64 = code.len() - PAD
VIEWS    while true {
        // Views of their own stay in machine registers.
        let len: u64 = memory.len()
        let mem: [u8] = part(mut memory, 0, len)
        let all: [u64] = part(mut stack, 0, SEGMENT)
        // The registers of the current frame. A call or return moves this window.
        let r: [u64] = part(mut all, st.fp & 0x7FFF, (st.fp & 0x7FFF) + WINDOW)
        while true {
            at = pc
            w = code0[at]
            match w & """ + str(n2 - 1) + """ {
""").replace("VIEWS", VIEWS))

def inlined(body):
    """Puts operand fields and registers that are used once where they are used. The function would have too many variables."""
    i = 0
    while i < len(body):
        m = re.match(r"let ([abcxyz]\d*): u64 = (.*)$", body[i])
        rest = "\n".join(body[i + 1:])
        if m and len(re.findall(rf"\b{m[1]}\b", rest)) == 1:
            j = next(j for j in range(i + 1, len(body)) if re.search(rf"\b{m[1]}\b", body[j]))
            if m[1][0] in "abc" or not any(re.match(r" *r\[.*?\] = ", l) for l in body[i + 1:j]):
                e = m[2] if re.fullmatch(r"r\[[^]]*\]|r\[\([^]]*\]|out\d+", m[2]) else f"({m[2]})"
                body[j] = re.sub(rf"\b{m[1]}\b", lambda _: e, body[j]).replace("[(" + m[2] + ")]", "[" + m[2] + "]")
                del body[i]
                continue
        i += 1
    return body


def arm(n, body):
    """The match arm of an instruction."""
    L.append(f"                {num[n]} => {{ // {n}\n")
    if n in single:
        body = placed(decoded(body), 1, True)[0]
    body = [re.sub(r"\br\[fp \+ ", "r[", l) for l in body]
    joined = []
    for b in inlined(body):
        if joined and re.match("let \\w+: ", b) and re.match("let \\w+: ", joined[-1]) and len(joined[-1]) + len(b) < 130:
            joined[-1] += "; " + b
        else:
            joined.append(b)
    for b in joined:
        L.append("                    " + b + "\n")
    L.append("                }\n")


for i, (n, _, body) in enumerate(ops):
    if n in SLOW:
        L.append(f"                {i} => {{ break }} // {n}\n")
    else:
        arm(n, body)
# Covering every number spares a range check in each dispatch.
for i in range(len(ops), n2, 32):
    L.append("                " + " | ".join(map(str, range(i, min(i + 32, n2)))) + " => { return T_UNREACHABLE.black_box() }\n")
L.append("""                _ => { return T_SIG }
            }
        }
        if exit != 0 { break }
        match w & """ + str(n2 - 1) + """ {
""")
for n in SLOW:
    arm(n, single[n])
L.append("""                _ => {}
        }
    }
    st.pc = pc
    exit
}
""")
with open(out_dir + "/exec.blood", "w") as f:
    f.write("".join(L))
print(len(ops), "ops")
