"""Generates lib/csl/src/archive_table.blood and archive_data_*.blood from hayagriva's archive.
Every CBOR file is rewritten as minimal XML (serde defaults dropped) and stored as one raw deflate stream.
usage: uv run --no-project python -I scripts/gen/csl_archive.py <hayagriva dir> <out dir>"""
import re, sys, os, zlib
def dec(b, p=0):
    ib = b[p]; mt = ib >> 5; ai = ib & 31; p += 1
    if ai < 24: n = ai
    elif ai == 24: n = b[p]; p += 1
    elif ai == 25: n = int.from_bytes(b[p:p+2], 'big'); p += 2
    elif ai == 26: n = int.from_bytes(b[p:p+4], 'big'); p += 4
    elif ai == 27: n = int.from_bytes(b[p:p+8], 'big'); p += 8
    elif ai == 31: n = None
    if mt == 0: return n, p
    if mt == 1: return -1 - n, p
    if mt in (2, 3):
        assert n is not None
        s = b[p:p+n]; return (s if mt == 2 else s.decode()), p+n
    if mt == 4:
        out = []
        if n is None:
            while b[p] != 0xff: v, p = dec(b, p); out.append(v)
            return out, p+1
        for _ in range(n): v, p = dec(b, p); out.append(v)
        return out, p
    if mt == 5:
        out = []
        i = 0
        while (b[p] != 0xff) if n is None else i < n:
            k, p = dec(b, p); v, p = dec(b, p); out.append((k, v)); i += 1
        if n is None: p += 1
        return out, p
    if mt == 7:
        return {20: False, 21: True, 22: None}[n], p
    raise Exception(mt)
def esc(s, attr):
    s = s.replace('&', '&amp;').replace('<', '&lt;')
    out = ''
    for i, c in enumerate(s):
        if c in '\t\n\r' or (not attr and c == ' ' and (i == 0 or i == len(s)-1)): out += '&#%d;' % ord(c)
        elif c == '"' and attr: out += '&quot;'
        else: out += c
    return out
def val(v):
    if v is True: return 'true'
    if v is False: return 'false'
    if isinstance(v, list): return ' '.join(val(x) for x in v)
    return str(v)
DROP = {('quotes', 'false'), ('strip-periods', 'false'), ('sort', 'ascending'), ('hanging-indent', 'false'),
        ('disambiguate-add-givenname', 'false'), ('disambiguate-add-names', 'false'), ('disambiguate-add-year-suffix', 'false'),
        ('givenname-disambiguation-rule', 'by-cite'), ('plural', 'false'), ('plural', 'contextual')}
def dropped(tag, k, s):
    if (k, s) in DROP: return True
    if k == 'match' and s == 'all' and tag in ('if', 'else-if'): return True
    return k == 'form' and ((s == 'long' and tag in ('text', 'label', 'term')) or (s == 'numeric' and tag == 'number'))
def xml(name, m, out):
    if isinstance(m, str): m = [('$text', m)]
    out.append('<' + name)
    for k, v in m:
        if k[0] == '@' and v is not None:
            s = val(v)
            if not dropped(name, k[1:], s): out.append(' %s="%s"' % (k[1:], esc(s, True)))
    at = len(out)
    out.append('>')
    for k, v in m:
        if k[0] == '@' or v is None: continue
        if k in ('$value', '$text'):
            if isinstance(v, str): out.append(esc(v, False))
            else:
                for c in v:
                    assert len(c) == 1, c
                    xml(c[0][0], c[0][1], out)
        elif isinstance(v, list) and (not v or isinstance(v[0], list)):
            for c in v: xml(k, c, out)
        else: xml(k, v, out)
    if len(out) == at + 1: out[at] = '/>'
    else: out.append('</%s>' % name)
def info(m):
    d = dict(m)
    cats = [c for c in d.get('category', []) if '@citation-format' in dict(c)]
    return [('category', cats)] if cats else None
def pack(path, root):
    b = open(path, 'rb').read(); m, p = dec(b); assert p == len(b)
    out = []
    m = [(k, info(v) if k == 'info' else v) for k, v in m]
    xml(root, m, out)
    x = ''.join(out).encode()
    c = zlib.compressobj(9, zlib.DEFLATED, -15, 9)
    return x, c.compress(x) + c.flush()
def blit(b):
    out = []
    for c in b:
        if c == 34: out.append('\\"')
        elif c == 92: out.append('\\\\')
        elif 32 <= c < 127: out.append(chr(c))
        else: out.append('\\x%02x' % c)
    return ''.join(out)
def q(s): return '"' + s.replace('\\', '\\\\').replace('"', '\\"') + '"'
base, outdir = sys.argv[1], sys.argv[2]
rs = open(base + '/src/csl/archive.rs').read()
def body(start):
    i = rs.index(start); return rs[i:rs.index('\n    }\n', i)]
def arms(s): return re.findall(r'Self::(\w+)\s*=>\s*(.*?)(?=,\s*Self::|,?\s*\}\s*$)', s, re.S)
order = re.findall(r'Self::(\w+)', body('pub fn all()'))
strs = lambda s: re.findall(r'"([^"]*)"', s)
names = {k: strs(v) for k, v in arms(body('pub fn names(self)') + '\n}')}
disp = {k: strs(v)[0] for k, v in arms(body('pub fn display_name(self)') + '\n}')}
ids = {k: strs(v)[0] for k, v in arms(body('pub fn csl_id(self)') + '\n}')}
files = {k: strs(v)[0] for k, v in arms(body('fn bytes(self)') + '\n}')}
assert len(order) == len(names) == len(disp) == len(ids) == len(files), (len(order), len(names), len(disp), len(ids), len(files))
locs = strs(rs[rs.index('pub const LOCALES'):rs.index('pub fn locales')])
arch = base + '/archive/'
fix = lambda f: arch + f.split('archive/')[-1]
chunks, cur, items = [], b'', []
def add(path, root):
    global cur
    x, z = pack(path, root)
    if len(cur) + len(z) > 120000: chunks.append(cur); cur = b''
    items.append((len(chunks), len(cur), len(z), len(x))); cur += z
for k in order: add(fix(files[k]), 'style')
for f in locs: add(fix(f), 'locale')
chunks.append(cur)
head = '// Generated by scripts/gen/csl_archive.py from hayagriva 0.10.1 (src/csl/archive.rs, archive/). Do not edit.\n'
for old in os.listdir(outdir):
    if old.startswith('archive_data_'): os.remove(outdir + '/' + old)
for i, c in enumerate(chunks):
    open('%s/archive_data_%d.blood' % (outdir, i), 'w').write(
        head + 'namespace csl\n\nconst ARCHIVE_%d: [u8; %d] = b"%s"\n' % (i, len(c), blit(c)))
o = [head + 'namespace csl', '']
o.append('/// One row per style in ArchivedStyle::all() order: names separated by `|`, display name, CSL id.')
o.append('const STYLE_ROWS: [(str, str, str); %d] = [' % len(order))
o.append(',\n'.join('    (%s, %s, %s)' % (q('|'.join(names[k])), q(disp[k]), q(ids[k])) for k in order)); o.append(']'); o.append('')
o.append('/// Language tags of the archived locale files, in archive order.')
o.append('const LOCALE_TAGS: [str; %d] = [' % len(locs))
o.append(',\n'.join('    ' + q(os.path.basename(f)[:-5]) for f in locs)); o.append(']'); o.append('')
o.append('/// (chunk, offset, packed length, plain length) of every style, then of every locale.')
o.append('const ARCHIVE_ITEMS: [(u32, u32, u32, u32); %d] = [' % len(items))
o.append(',\n'.join('    (%d, %d, %d, %d)' % t for t in items)); o.append(']'); o.append('')
o.append('fn archive_item(chunk: u32, at: u64, len: u64, plain: u64) -> str fails { StyleError } {'); o.append('    match chunk {')
for i in range(1, len(chunks)): o.append('        %d => unpack_item(ARCHIVE_%d, at, len, plain)?,' % (i, i))
o.append('        _ => unpack_item(ARCHIVE_0, at, len, plain)?'); o.append('    }'); o.append('}')
open(outdir + '/archive_table.blood', 'w').write('\n'.join(o) + '\n')
print(len(order), len(locs), len(chunks), sum(t[2] for t in items), sum(t[3] for t in items))
