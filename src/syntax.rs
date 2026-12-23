//! Markup parser: source text -> Vec<Node> (see ir.rs / SPEC.md).
use crate::ir::{
    Arg, ArithOp, Cmp, CmpOp, Diag, Expr, Length, Node, Param, Pattern, Rhs, Severity, Span, Value,
};

// Counts nested content, calls, groups and code blocks together.
const MAX_DEPTH: u32 = 64;

#[derive(Clone, Copy, PartialEq)]
enum Args {
    Call,
    Group,
}

struct ListMarker {
    /// `-`, `/`, or `+` (including explicitly numbered items).
    kind: u8,
    number: Option<usize>,
    end: usize,
}

/// Parse Typst markup. Recovering: returns whatever nodes parsed plus
/// diagnostics; never panics on bad input.
pub fn parse(src: &str) -> (Vec<Node>, Vec<Diag>) {
    let mut p = P {
        src,
        bytes: src.as_bytes(),
        pos: 0,
        diags: Vec::new(),
        depth: 0,
        returns: 0,
    };
    let nodes = p.body(false, 0);
    (nodes, p.diags)
}

struct P<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    diags: Vec<Diag>,
    depth: u32,
    /// Count exits in the current function, so ordinary blocks stay lazy.
    returns: usize,
}

/// Bytes that can end a `*...*` / `_..._` scan, not counting the marker
/// itself. The marker is tested beside the table.
const INTERESTING: [u8; 256] = {
    let mut t = [0u8; 256];
    t[b'\n' as usize] = 1;
    t[b'\\' as usize] = 1;
    t[b'`' as usize] = 1;
    t[b'/' as usize] = 1;
    t[b']' as usize] = 1;
    t
};

/// Printable ASCII and space, excluding markup sigils. `]` is excluded so
/// a content block still stops on the closer instead of swallowing it.
const fn plain_byte(c: u8) -> bool {
    c == b' '
        || (c > b' '
            && c < 0x7f
            && !matches!(
                c,
                b'*' | b'_'
                    | b'`'
                    | b'\\'
                    | b'#'
                    | b'$'
                    | b'<'
                    | b'@'
                    | b'/'
                    | b':'
                    | b']'
                    | b'"'
                    | b'\''
                    | b'~'
                    | b'-'
                    | b'.'
            ))
}

const PLAIN: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut c = 0;
    while c < 256 {
        if plain_byte(c as u8) {
            t[c] = 1;
        }
        c += 1;
    }
    t
};

/// True when any byte of `w` equals `b`. SWAR zero-byte detect; correct
/// for every `u8`, which the parser tests against the scalar scan.
#[inline(always)]
fn contains_byte(w: u64, b: u8) -> bool {
    let x = w ^ (b as u64 * 0x0101_0101_0101_0101);
    (x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080) != 0
}

/// Return the end of the plain text run starting at `i`.
#[inline(always)]
fn plain_end(bytes: &[u8], mut i: usize) -> usize {
    // Most prose chunks contain only letters and spaces. For 7-bit lanes
    // these additions cannot carry; the high bit flips only in a..=z.
    // Reject high bytes independently, then use the scalar classification
    // for mixed chunks instead of comparing against every markup sigil.
    while i + 8 <= bytes.len() {
        let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        let lower = w | 0x2020_2020_2020_2020;
        let letters =
            lower.wrapping_add(0x1f1f_1f1f_1f1f_1f1f) ^ lower.wrapping_add(0x0505_0505_0505_0505);
        let nonspace = (w ^ 0x2020_2020_2020_2020).wrapping_add(0x7f7f_7f7f_7f7f_7f7f);
        let mixed = (w | (!letters & nonspace)) & 0x8080_8080_8080_8080;
        if mixed != 0 {
            // The first flagged lane is exact even if a non-ASCII byte
            // caused a carry into later lanes. Don't rescan the prefix.
            i += mixed.trailing_zeros() as usize / 8;
            break;
        }
        i += 8;
    }
    while i < bytes.len() && PLAIN[bytes[i] as usize] != 0 {
        i += 1;
    }
    i
}

/// Eight bytes containing a newline, escape, raw, comment, `]`, or `m`.
#[inline(always)]
fn chunk_has_special(w: u64, m: u8) -> bool {
    contains_byte(w, b'\n')
        || contains_byte(w, b'\\')
        || contains_byte(w, b'`')
        || contains_byte(w, b'/')
        || contains_byte(w, b']')
        || contains_byte(w, m)
}

fn flush(out: &mut Vec<Node>, text: &mut String) {
    if !text.is_empty() {
        if let Some(Node::Quoted { text: run, .. }) = out.last_mut() {
            run.push_str(text);
            text.clear();
        } else {
            out.push(Node::Text(std::mem::take(text)));
        }
    }
}

/// Only quoted runs need a side table. Keep the original ASCII mark so a
/// disabled smartquote style can use the entire string unchanged.
#[inline(never)]
fn smart_quote(out: &mut Vec<Node>, text: &mut String, c: u8) {
    if let Some(Node::Quoted { text: run, marks }) = out.last_mut() {
        run.push_str(text);
        text.clear();
        marks.push(run.len());
        run.push(c as char);
    } else {
        let offset = text.len();
        text.push(c as char);
        out.push(Node::Quoted {
            text: std::mem::take(text),
            marks: vec![offset],
        });
    }
}

/// Paragraph continuation: a single newline becomes a space.
fn pad(t: &mut String, nodes: &[Node]) {
    if !t.is_empty() {
        if !t.ends_with(' ') {
            t.push(' ');
        }
    } else if !nodes.is_empty() && !matches!(nodes.last(), Some(Node::LineBreak)) {
        t.push(' ');
    }
}

fn is_label(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b':')
}

/// Arguments and collection elements keep expressions unevaluated. In
/// particular, a bare `center` or `blue` is a name, not a string literal.
fn rhs_value(r: Rhs) -> Value {
    match r {
        Rhs::Lit(v) => v,
        other => Value::Expr(Box::new(other)),
    }
}

// A group only becomes a parameter list once we see `=>`. Convert the
// already parsed expressions instead of scanning ahead and parsing twice.
fn pattern(value: Value) -> Option<Pattern> {
    let fields = match value {
        Value::Array(items) => items.into_iter().map(pattern).collect::<Option<Vec<_>>>()?,
        Value::Dict(items) => items
            .into_iter()
            .map(|(k, v)| Some(Pattern::Field(k, Box::new(pattern(v)?))))
            .collect::<Option<_>>()?,
        Value::Expr(r) => match *r {
            Rhs::Var(name) if !name.contains('.') => return Some(Pattern::Bind(name)),
            Rhs::Collection { items, .. } => items
                .into_iter()
                .map(|a| {
                    let p = pattern(a.value)?;
                    Some(match a.name {
                        None => p,
                        Some(k) if k == ".." => {
                            let Pattern::Bind(name) = p else { return None };
                            Pattern::Sink(name)
                        }
                        Some(k) => Pattern::Field(k, Box::new(p)),
                    })
                })
                .collect::<Option<_>>()?,
            _ => return None,
        },
        _ => return None,
    };
    (fields
        .iter()
        .filter(|p| matches!(p, Pattern::Sink(_)))
        .count()
        <= 1)
        .then_some(Pattern::Destructure(fields))
}

/// A bare test and an explicit comparison with `none` are distinct.
fn condition(r: Rhs) -> Box<Cmp> {
    match r {
        Rhs::Condition(c) => c,
        lhs => Box::new(Cmp {
            lhs,
            op: CmpOp::Truthy,
            rhs: Rhs::Lit(Value::None),
            negated: false,
        }),
    }
}

/// Turn a code statement or grouped markup expression into an output node.
fn rhs_expr(r: Rhs) -> Expr {
    match r {
        Rhs::Lit(v) => Expr::Lit(v),
        Rhs::Var(name) => Expr::Var { name },
        Rhs::Call { name, args } => Expr::Func {
            name,
            args,
            content: None,
        },
        Rhs::Bin { lhs, op, rhs } => Expr::Bin { lhs, op, rhs },
        other => Expr::Lit(rhs_value(other)),
    }
}

impl<'a> P<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }
    fn at(&self, k: usize) -> Option<u8> {
        self.bytes.get(self.pos + k).copied()
    }
    fn eof(&self) -> bool {
        self.pos >= self.src.len()
    }
    fn span(&self, a: usize) -> Span {
        Span::new(a, self.pos)
    }
    fn diag(&mut self, sev: Severity, a: usize, msg: impl Into<String>) {
        self.diags.push(Diag::new(sev, Some(self.span(a)), msg));
    }
    fn adv(&mut self) {
        self.pos += self.src[self.pos..]
            .chars()
            .next()
            .map_or(1, |c| c.len_utf8());
    }
    fn skip_hspace(&mut self) {
        while matches!(self.peek(), Some(b' ') | Some(b'\t') | Some(b'\r')) {
            self.pos += 1;
        }
    }
    /// Comments and spaces in code, stopping at a statement boundary.
    fn skip_inline_ws(&mut self) {
        loop {
            self.skip_hspace();
            match self.peek() {
                Some(b'/') if self.at(1) == Some(b'*') => self.block_comment(),
                Some(b'/') if self.at(1) == Some(b'/') => self.line_comment(),
                _ => break,
            }
        }
    }
    fn line_comment(&mut self) {
        while !matches!(self.peek(), None | Some(b'\n')) {
            self.pos += 1;
        }
    }
    fn block_comment(&mut self) {
        let a = self.pos;
        self.pos += 2;
        let mut d = 1u32;
        while let Some(c) = self.peek() {
            if c == b'/' && self.at(1) == Some(b'*') {
                d += 1;
                self.pos += 2;
            } else if c == b'*' && self.at(1) == Some(b'/') {
                self.pos += 2;
                d -= 1;
                if d == 0 {
                    return;
                }
            } else {
                self.adv();
            }
        }
        self.diag(Severity::Warning, a, "unclosed block comment");
    }
    fn skip_to_eol(&mut self) {
        while !matches!(self.peek(), None | Some(b'\n')) {
            self.pos += 1;
        }
    }
    /// Whitespace + comments, inside `#(..)` argument lists.
    fn skip_ws(&mut self) {
        loop {
            match self.peek() {
                Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') => self.pos += 1,
                Some(b'/') if self.at(1) == Some(b'/') => self.line_comment(),
                Some(b'/') if self.at(1) == Some(b'*') => self.block_comment(),
                _ => break,
            }
        }
    }
    /// Inter-line gap: spaces, newlines, comments. Returns newline count.
    fn gap(&mut self) -> usize {
        let mut nls = 0;
        loop {
            match self.peek() {
                Some(b' ') | Some(b'\t') | Some(b'\r') => self.pos += 1,
                Some(b'\n') => {
                    nls += 1;
                    self.pos += 1;
                }
                Some(b'/') if self.at(1) == Some(b'/') => self.line_comment(),
                Some(b'/') if self.at(1) == Some(b'*') => self.block_comment(),
                _ => break,
            }
        }
        nls
    }

    /// Only a dot followed by whitespace turns a decimal number into a
    /// marker. In particular `1.2`, `1)` and overflowing numbers are prose.
    fn list_marker(&self, i: usize) -> Option<ListMarker> {
        let mut end = i + 1;
        let (kind, number) = match *self.bytes.get(i)? {
            m @ (b'-' | b'+' | b'/') => (m, None),
            b'0'..=b'9' => {
                while self.bytes.get(end).is_some_and(u8::is_ascii_digit) {
                    end += 1;
                }
                if self.bytes.get(end) != Some(&b'.') {
                    return None;
                }
                let number = self.src[i..end].parse().ok()?;
                end += 1;
                (b'+', Some(number))
            }
            _ => return None,
        };
        self.bytes
            .get(end)?
            .is_ascii_whitespace()
            .then_some(ListMarker { kind, number, end })
    }

    /// Does a block construct start at byte offset `i` (line start)?
    fn block_at(&self, i: usize) -> bool {
        let s = self.bytes;
        let at = |k: usize| s.get(i + k).copied();
        match s.get(i).copied() {
            Some(b'=') => {
                let mut n = 0;
                while at(n) == Some(b'=') {
                    n += 1;
                }
                n <= 6 && matches!(at(n), None | Some(b' ') | Some(b'\t') | Some(b'\n'))
            }
            Some(b'`') => {
                at(1) == Some(b'`')
                    && at(2) == Some(b'`')
                    && !self.src[i + 3..]
                        .split('\n')
                        .next()
                        .unwrap()
                        .contains("```")
            }
            _ => self.list_marker(i).is_some(),
        }
    }
    fn starts_block(&self) -> bool {
        self.block_at(self.pos)
    }

    /// Parse a stream of block + inline nodes. `in_bracket` stops at the
    /// matching `]` (consumed); `bstart` is its `[` offset for diagnostics.
    fn body(&mut self, in_bracket: bool, bstart: usize) -> Vec<Node> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            self.diag(Severity::Error, bstart, "content nested too deeply");
            self.skip_balanced(b'[', b']');
            return Vec::new();
        }
        let out = self.markup(in_bracket, None);
        if in_bracket {
            if self.peek() == Some(b']') {
                self.pos += 1;
            } else {
                self.diag(Severity::Warning, bstart, "unclosed `[`");
            }
        }
        self.depth -= 1;
        out
    }

    /// List bodies use the same markup as content blocks, but leave the
    /// enclosing `]` and the gap before a dedented line to their caller.
    fn markup(&mut self, in_bracket: bool, item_indent: Option<usize>) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::new();
        let mut text = String::with_capacity(if item_indent.is_some() { 0 } else { 128 });
        let mut in_para = false;
        let mut first = true;
        loop {
            let gap = self.pos;
            let nls = self.gap();
            // Spaces on either side of an inline content literal can
            // separate successive values, including loop iterations.
            if first
                && in_bracket
                && item_indent.is_none()
                && (nls == 1 || nls == 0 && matches!(self.bytes.get(gap), Some(b' ' | b'\t')))
            {
                text.push(' ');
            }
            if self.eof() || (in_bracket && self.peek() == Some(b']')) {
                if in_bracket && item_indent.is_none() && nls == 1 && in_para {
                    pad(&mut text, &out);
                }
                break;
            }
            if nls > 0 && item_indent.is_some_and(|indent| self.indent() <= indent) {
                self.pos = gap;
                break;
            }
            let line_start = first || nls > 0;
            first = false;
            let cont = in_para && nls == 1 && !self.starts_block();
            if nls >= 2 {
                flush(&mut out, &mut text);
                if !out.is_empty() && !matches!(out.last(), Some(Node::Parbreak)) {
                    out.push(Node::Parbreak);
                }
            } else if cont {
                pad(&mut text, &out);
            }
            in_para = false;
            // `cont` already proved this line is not a block start.
            if line_start && !cont && self.block(&mut out, &mut text, in_bracket, item_indent) {
                continue;
            }
            self.inline(&mut out, &mut text, in_bracket, None);
            // The newline terminating a declaration isn't also a space in
            // the output. An explicit `;` leaves the newline in markup.
            in_para = !text.is_empty()
                || !matches!(
                    out.last(),
                    Some(Node::Expr(
                        Expr::Let { .. }
                            | Expr::Destructure { .. }
                            | Expr::Function { .. }
                            | Expr::Show { .. }
                            | Expr::Set { .. }
                            | Expr::Import { .. }
                    ))
                )
                || self.bytes[self.pos - 1] == b';';
        }
        flush(&mut out, &mut text);
        out
    }

    /// One block construct at line start. Returns false if none matched.
    fn block(
        &mut self,
        out: &mut Vec<Node>,
        text: &mut String,
        in_bracket: bool,
        item_indent: Option<usize>,
    ) -> bool {
        match self.peek() {
            Some(b'=') if self.starts_block() => {
                let mut n = 0u8;
                while self.peek() == Some(b'=') {
                    n += 1;
                    self.pos += 1;
                }
                self.skip_hspace();
                let mut body = Vec::new();
                let mut t = String::new();
                self.inline(&mut body, &mut t, in_bracket, None);
                // Unlike spaces inside `#heading[...]`, trailing whitespace
                // on a markup heading isn't part of its bookmark title.
                t.truncate(t.trim_end_matches(' ').len());
                flush(&mut body, &mut t);
                flush(out, text);
                out.push(Node::Heading { level: n, body });
                true
            }
            Some(b'`') if self.starts_block() => {
                self.fence(out, text);
                true
            }
            _ => {
                let Some(marker) = self.list_marker(self.pos) else {
                    return false;
                };
                if self.depth >= MAX_DEPTH {
                    self.diag(Severity::Error, self.pos, "list nested too deeply");
                    return false;
                }
                flush(out, text);
                out.push(self.list(marker, in_bracket, item_indent));
                true
            }
        }
    }

    /// ``` fenced raw block; optional language tag is ignored.
    fn fence(&mut self, out: &mut Vec<Node>, text: &mut String) {
        let a = self.pos;
        self.pos += 3;
        self.skip_to_eol();
        if self.peek() == Some(b'\n') {
            self.pos += 1;
        }
        let cs = self.pos;
        let s = self.src.as_bytes();
        let mut i = self.pos;
        let (end, close) = loop {
            if i >= s.len() {
                break (s.len(), None);
            }
            let mut j = i;
            while matches!(s.get(j), Some(b' ') | Some(b'\t')) {
                j += 1;
            }
            if s[j..].starts_with(b"```")
                && matches!(s.get(j + 3), None | Some(b'\n') | Some(b' ') | Some(b'\t'))
            {
                let mut k = j + 3;
                while matches!(s.get(k), Some(b' ') | Some(b'\t')) {
                    k += 1;
                }
                break (i, Some(k));
            }
            i = match s[i..].iter().position(|&b| b == b'\n') {
                Some(d) => i + d + 1,
                None => s.len(),
            };
        };
        let mut body_txt = &self.src[cs..end];
        if body_txt.ends_with('\n') {
            body_txt = &body_txt[..body_txt.len() - 1];
        }
        match close {
            Some(k) => self.pos = k,
            None => {
                self.pos = end;
                self.diag(Severity::Warning, a, "unclosed raw block");
            }
        }
        flush(out, text);
        out.push(Node::Raw {
            text: body_txt.into(),
            block: true,
        });
    }

    /// Count from the start of the line or content literal, including any
    /// parent marker for immediately nested items like `2. 1. Nested`.
    fn indent(&self) -> usize {
        self.src[..self.pos]
            .chars()
            .rev()
            .take_while(|&c| c != '\n' && c != '[')
            .count()
    }

    /// A dedented marker is still a sibling if it's past the parent marker.
    /// Leave the gap before any other block for the enclosing parser.
    fn list(&mut self, mut marker: ListMarker, in_bracket: bool, parent: Option<usize>) -> Node {
        let mut items = Vec::new();
        let mut terms = Vec::new();
        self.depth += 1;
        loop {
            let indent = self.indent();
            self.pos = marker.end;
            self.skip_hspace();
            if marker.kind == b'/' {
                let term = self.term(in_bracket);
                terms.push((term, self.markup(in_bracket, Some(indent))));
            } else {
                items.push((marker.number, self.markup(in_bracket, Some(indent))));
            }

            let gap = self.pos;
            if self.gap() > 0 && parent.is_none_or(|p| self.indent() > p) {
                if let Some(next) = self.list_marker(self.pos).filter(|m| m.kind == marker.kind) {
                    marker = next;
                    continue;
                }
            }
            self.pos = gap;
            break;
        }
        self.depth -= 1;
        if marker.kind == b'/' {
            Node::Terms(terms)
        } else if items.iter().any(|(n, _)| n.is_some()) {
            Node::Enumerated(items)
        } else {
            Node::List {
                ordered: marker.kind == b'+',
                items: items.into_iter().map(|(_, body)| body).collect(),
            }
        }
    }

    /// Only a top-level, unescaped colon separates term and description.
    fn term(&mut self, in_bracket: bool) -> Vec<Node> {
        let mut term = Vec::new();
        let mut text = String::new();
        loop {
            self.inline(&mut term, &mut text, in_bracket, Some(b':'));
            if self.peek() != Some(b'/') {
                break;
            }
            self.skip_inline_ws();
        }
        text.truncate(text.trim_end_matches(' ').len());
        flush(&mut term, &mut text);
        if self.peek() == Some(b':') {
            self.pos += 1;
        } else {
            self.diag(Severity::Error, self.pos, "expected colon after term");
        }
        term
    }

    /// One line of inline content; stops at `\n`, `]` (in bracket), the
    /// `stop` marker, a comment opener, or EOF — all left unconsumed.
    fn inline(
        &mut self,
        out: &mut Vec<Node>,
        text: &mut String,
        in_bracket: bool,
        stop: Option<u8>,
    ) {
        let bytes = self.bytes;
        loop {
            let pos = self.pos;
            if pos >= bytes.len() {
                return;
            }
            let c = bytes[pos];
            if c == b'\n' || (in_bracket && c == b']') {
                return;
            }
            if stop == Some(c) && self.at_marker(c) {
                return;
            }
            if c == b'/' && matches!(bytes.get(pos + 1), Some(&b'/') | Some(&b'*')) {
                // The fast scan has already copied the scheme. Only check
                // for a URL here, not at every `h` in ordinary prose.
                if let Some(url) = self.url(pos) {
                    let scheme = pos - url.start;
                    if text.ends_with(&self.src[url.start..pos]) {
                        text.truncate(text.len() - scheme);
                        flush(out, text);
                        self.pos = url.end;
                        out.push(Node::Expr(Expr::Func {
                            name: "link".into(),
                            args: vec![Arg {
                                name: None,
                                value: Value::Str(self.src[url].into()),
                            }],
                            content: None,
                        }));
                        continue;
                    }
                }
                return;
            }
            // simdjson-style stage split: copy a plain run, then handle one sigil.
            if PLAIN[c as usize] != 0 {
                let i = plain_end(bytes, pos + 1);
                text.push_str(&self.src[pos..i]);
                self.pos = i;
                continue;
            }
            match c {
                b'*' => {
                    if !self.marker(b'*', out, text, in_bracket) {
                        text.push('*');
                        self.pos += 1;
                    }
                }
                b'_' => {
                    let boundary =
                        self.pos == 0 || !self.src.as_bytes()[self.pos - 1].is_ascii_alphanumeric();
                    if boundary && self.marker(b'_', out, text, in_bracket) {
                    } else {
                        text.push('_');
                        self.pos += 1;
                    }
                }
                b'`' => self.raw_inline(out, text),
                b'\\' => self.escape(out, text),
                b'#' => self.hash(out, text),
                b'$' => {
                    if let Some(symbol) = self.equation() {
                        flush(out, text);
                        out.push(symbol);
                    }
                }
                b'"' | b'\'' => {
                    smart_quote(out, text, c);
                    self.pos += 1;
                }
                b'~' => {
                    text.push('\u{a0}');
                    self.pos += 1;
                }
                b'-' if self.at(1) == Some(b'-') => {
                    let em = self.at(2) == Some(b'-');
                    text.push(if em { '—' } else { '–' });
                    self.pos += if em { 3 } else { 2 };
                }
                b'-' if self.at(1) == Some(b'?') => {
                    text.push('\u{ad}');
                    self.pos += 2;
                }
                b'.' if self.at(1) == Some(b'.') && self.at(2) == Some(b'.') => {
                    text.push('…');
                    self.pos += 3;
                }
                b'<' => {
                    let start = self.pos;
                    if self.label().is_some() {
                        self.diag(
                            Severity::NotImplemented,
                            start,
                            "attaching labels is not implemented",
                        );
                    } else {
                        text.push('<');
                        self.pos += 1;
                    }
                }
                b'@' => {
                    if !self.at_ref() {
                        text.push('@');
                        self.pos += 1;
                    }
                }
                b'.' | b'-' => {
                    text.push(c as char);
                    self.pos += 1;
                }
                b' ' | b'\t' | b'\r' => {
                    text.push(' ');
                    self.pos += 1;
                }
                _ => {
                    text.push(self.src[self.pos..].chars().next().unwrap());
                    self.adv();
                }
            }
        }
    }

    /// Given a slash after a plain run, recognize a literal web link.
    /// Keep balanced parentheses but leave surrounding punctuation in prose.
    fn url(&self, slash: usize) -> Option<std::ops::Range<usize>> {
        let s = self.bytes;
        let start = if s[..slash].ends_with(b"https:") {
            slash - 6
        } else if s[..slash].ends_with(b"http:") {
            slash - 5
        } else {
            return None;
        };
        if s.get(slash + 1) != Some(&b'/') {
            return None;
        }
        let mut parens = 0;
        let mut end = slash + 2;
        while let Some(&c) = s.get(end) {
            match c {
                b'(' => parens += 1,
                b')' if parens > 0 => parens -= 1,
                b')' => break,
                c if c.is_ascii_alphanumeric() || b"-._~:/?#@!$&'*+,;=%".contains(&c) => {}
                _ => break,
            }
            end += 1;
        }
        while b".,;:!?".contains(&s[end - 1]) {
            end -= 1;
        }
        (end > slash + 2).then_some(start..end)
    }

    fn at_marker(&self, m: u8) -> bool {
        self.peek() == Some(m)
            && match m {
                b'_' => !self.at(1).is_some_and(|c| c.is_ascii_alphanumeric()),
                b':' => self.at(1) != Some(b'/') || self.url(self.pos + 1).is_none(),
                _ => true,
            }
    }

    /// `*strong*` / `_emph_`. Only entered when a closer exists in this
    /// paragraph; the closer may span single newlines.
    fn marker(&mut self, m: u8, out: &mut Vec<Node>, text: &mut String, in_bracket: bool) -> bool {
        // Common case: one plain run, no nested markup. The same scanner
        // stops before quotes and shorthand so they still take the full path.
        let open = self.pos;
        let limit = (open + (1 << 16)).min(self.bytes.len());
        self.pos = plain_end(&self.bytes[..limit], open + 1);
        if self.pos > open + 1 && self.pos < limit && self.at_marker(m) {
            let nodes = vec![Node::Text(self.src[open + 1..self.pos].into())];
            self.pos += 1;
            flush(out, text);
            out.push(if m == b'*' {
                Node::Strong(nodes)
            } else {
                Node::Emph(nodes)
            });
            return true;
        }
        self.pos = open;
        if self.find_close(m, in_bracket).is_none() {
            return false;
        }
        if self.depth >= MAX_DEPTH {
            self.diag(Severity::Error, open, "markup nested too deeply");
            return false;
        }
        self.depth += 1;
        self.pos += 1;
        let mut nodes = Vec::new();
        let mut t = String::new();
        loop {
            self.inline(&mut nodes, &mut t, in_bracket, Some(m));
            if self.at_marker(m) {
                self.pos += 1;
                break;
            }
            if self.eof() || (in_bracket && self.peek() == Some(b']')) {
                break;
            }
            let gs = self.pos;
            let nls = self.gap();
            if self.at_marker(m) {
                continue;
            }
            if self.eof() || (in_bracket && self.peek() == Some(b']')) {
                break;
            }
            if nls > 0 && (nls >= 2 || self.starts_block()) {
                self.pos = gs;
                break;
            }
            if nls > 0 {
                pad(&mut t, &nodes);
            }
        }
        self.depth -= 1;
        flush(&mut nodes, &mut t);
        flush(out, text);
        out.push(if m == b'*' {
            Node::Strong(nodes)
        } else {
            Node::Emph(nodes)
        });
        true
    }

    /// Look for a closing `*`/`_` before the paragraph ends. Bounded scan.
    fn find_close(&self, m: u8, in_bracket: bool) -> Option<usize> {
        let s = self.bytes;
        let mut i = self.pos + 1;
        let limit = (self.pos + (1 << 16)).min(s.len());
        while i < limit {
            let c = s[i];
            if INTERESTING[c as usize] == 0 && c != m {
                i += 1;
                while i + 8 <= limit {
                    let w = u64::from_le_bytes(s[i..i + 8].try_into().unwrap());
                    if chunk_has_special(w, m) {
                        break;
                    }
                    i += 8;
                }
                while i < limit && INTERESTING[s[i] as usize] == 0 && s[i] != m {
                    i += 1;
                }
                continue;
            }
            match c {
                b'\n' => {
                    // paragraph ends at a blank line or a block-start line
                    let mut j = i + 1;
                    loop {
                        match s.get(j).copied() {
                            Some(b' ') | Some(b'\t') | Some(b'\r') => j += 1,
                            Some(b'/') if s.get(j + 1) == Some(&b'/') => {
                                while j < s.len() && s[j] != b'\n' {
                                    j += 1;
                                }
                            }
                            Some(b'/') if s.get(j + 1) == Some(&b'*') => {
                                j += 2;
                                let mut d = 1;
                                while j < s.len() && d > 0 {
                                    if s[j] == b'/' && s.get(j + 1) == Some(&b'*') {
                                        d += 1;
                                        j += 2;
                                    } else if s[j] == b'*' && s.get(j + 1) == Some(&b'/') {
                                        d -= 1;
                                        j += 2;
                                    } else {
                                        j += 1;
                                    }
                                }
                            }
                            _ => break,
                        }
                    }
                    if j >= s.len() || s[j] == b'\n' {
                        return None;
                    }
                    if in_bracket && s[j] == b']' {
                        return None;
                    }
                    if self.block_at(j) {
                        return None;
                    }
                    i += 1;
                }
                b'\\' => i += 2,
                b'`' => {
                    i += 1;
                    while i < s.len() && s[i] != b'`' && s[i] != b'\n' {
                        i += 1;
                    }
                }
                b'/' if s.get(i + 1) == Some(&b'/') => {
                    if let Some(url) = self.url(i) {
                        i = url.end;
                        continue;
                    }
                    while i < s.len() && s[i] != b'\n' {
                        i += 1;
                    }
                }
                b'/' if s.get(i + 1) == Some(&b'*') => {
                    i += 2;
                    let mut d = 1;
                    while i < s.len() && d > 0 {
                        if s[i] == b'/' && s.get(i + 1) == Some(&b'*') {
                            d += 1;
                            i += 2;
                        } else if s[i] == b'*' && s.get(i + 1) == Some(&b'/') {
                            d -= 1;
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                }
                b']' if in_bracket => return None,
                c if c == m => {
                    if m == b'*' || !s.get(i + 1).map_or(false, |n| n.is_ascii_alphanumeric()) {
                        return Some(i);
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
        None
    }

    /// `` `inline` `` raw; an unclosed backtick is literal text.
    fn raw_inline(&mut self, out: &mut Vec<Node>, text: &mut String) {
        if self.src[self.pos..].starts_with("```") {
            let start = self.pos + 3;
            let line = self.src[start..].split('\n').next().unwrap();
            if let Some(end) = line.find("```") {
                let raw = &line[..end];
                let body =
                    raw.trim_start_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-'));
                let body = body.strip_prefix(' ').unwrap_or(body);
                let body = body
                    .strip_suffix("` ")
                    .map_or(body, |_| &body[..body.len() - 1]);
                self.pos = start + end + 3;
                flush(out, text);
                out.push(Node::Raw {
                    text: body.to_owned(),
                    block: false,
                });
                return;
            }
        }
        let s = self.src.as_bytes();
        let mut i = self.pos + 1;
        while i < s.len() {
            match s[i] {
                b'`' => {
                    let t = self.src[self.pos + 1..i].to_string();
                    self.pos = i + 1;
                    flush(out, text);
                    out.push(Node::Raw {
                        text: t,
                        block: false,
                    });
                    return;
                }
                b'\n' => break,
                _ => i += 1,
            }
        }
        text.push('`');
        self.pos += 1;
    }

    /// A backslash before whitespace forces a break. Other escapes emit
    /// a literal character, including Unicode scalar escapes.
    fn escape(&mut self, out: &mut Vec<Node>, text: &mut String) {
        self.pos += 1;
        match self.peek() {
            Some(b'u') if self.at(1) == Some(b'{') => text.push(self.unicode_escape()),
            Some(c) if !c.is_ascii_whitespace() => {
                text.push(self.src[self.pos..].chars().next().unwrap());
                self.adv();
            }
            _ => {
                self.skip_hspace();
                flush(out, text);
                out.push(Node::LineBreak);
            }
        }
    }

    fn unicode_escape(&mut self) -> char {
        let a = self.pos - 1;
        self.pos += 2; // u{
        let digits = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
            self.pos += 1;
        }
        if self.peek() == Some(b'}') {
            let hex = &self.src[digits..self.pos];
            self.pos += 1;
            if let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                return c;
            }
        }
        self.diag(Severity::Error, a, "invalid Unicode escape");
        char::REPLACEMENT_CHARACTER
    }

    fn equation(&mut self) -> Option<Node> {
        let a = self.pos;
        self.pos += 1;
        let mut quoted = false;
        while let Some(c) = self.peek() {
            if c == b'$' && !quoted {
                let body = &self.src[a + 1..self.pos];
                self.pos += 1;
                // Existing single-symbol CVs don't require a math font.
                if matches!(
                    body,
                    "dash.em"
                        | "dash.en"
                        | "dot.c"
                        | "arrow.r"
                        | "arrow.l"
                        | "arrow.r.long"
                        | "arrow.l.r"
                        | "arrow.r.double"
                        | "arrow.tr"
                ) {
                    return Some(Node::Expr(Expr::MathSymbol(format!("sym.{body}"))));
                }
                return match crate::math::parse(body) {
                    Ok(eq) => Some(Node::Expr(Expr::Equation(eq.into()))),
                    Err(why) => {
                        self.diag(
                            Severity::NotImplemented,
                            a,
                            format!("unsupported math: {why}"),
                        );
                        None
                    }
                };
            }
            if c == b'"' {
                quoted = !quoted;
            } else if c == b'\\' && self.at(1).is_some() {
                self.pos += 1;
            }
            self.adv();
        }
        self.diag(Severity::Error, a, "unclosed math equation");
        None
    }

    /// `<name>` label.
    fn label(&mut self) -> Option<&'a str> {
        let a = self.pos;
        let s = self.src.as_bytes();
        let mut i = self.pos + 1;
        while i < s.len() && is_label(s[i]) {
            i += 1;
        }
        if i > a + 1 && s.get(i) == Some(&b'>') {
            self.pos = i + 1;
            Some(&self.src[a + 1..i])
        } else {
            None
        }
    }

    /// `@name` reference.
    fn at_ref(&mut self) -> bool {
        let a = self.pos;
        let s = self.src.as_bytes();
        let mut i = self.pos + 1;
        while i < s.len() && is_label(s[i]) {
            i += 1;
        }
        if i > a + 1 {
            self.pos = i;
            self.diag(
                Severity::NotImplemented,
                a,
                "references are not implemented",
            );
            true
        } else {
            false
        }
    }

    /// `#expr`.
    fn hash(&mut self, out: &mut Vec<Node>, text: &mut String) {
        let a = self.pos;
        self.pos += 1;
        if let Some(expr) = self.statement(a, true) {
            flush(out, text);
            out.push(Node::Expr(expr));
        } else if self.pos == a + 1 {
            text.push('#');
        }
    }

    /// Markup consumes a single atom (`#x + 4` leaves ` + 4` in the
    /// document). Statements and code blocks consume full expressions.
    fn statement(&mut self, a: usize, markup: bool) -> Option<Expr> {
        let start = self.pos;
        let before = self.diags.len();
        let name = self.dotted();
        let expr = match name {
            Some("let") => self.parse_let(a),
            Some("set") => self.parse_set(a),
            Some("show") => self.parse_show(a),
            Some("import") => self.parse_import(a),
            Some("include") => self.parse_include(a),
            Some("if") => self.parse_if(a, !markup),
            Some("for") => self.parse_for(a, !markup),
            Some("context") if markup => self.parse_context(a, true),
            Some("return") => self.parse_return(a).map(rhs_expr),
            Some(
                word @ ("while" | "else" | "in" | "not" | "and" | "or" | "break" | "continue"
                | "as"),
            ) if markup || word != "not" => {
                self.diag(
                    Severity::NotImplemented,
                    a,
                    format!("`{word}` is not implemented"),
                );
                None
            }
            Some(n) if markup && matches!(self.peek(), Some(b'(' | b'[')) => {
                let (args, content) = self.call_args(!matches!(n, "table" | "grid"));
                let name = n.into();
                if self.starts_field() || (content.is_none() && self.peek() == Some(b'(')) {
                    self.methods(Rhs::Call { name, args }, false).map(rhs_expr)
                } else {
                    Some(Expr::Func {
                        name,
                        args,
                        content,
                    })
                }
            }
            Some(n) if markup => Some(match n {
                "true" | "false" => Expr::Lit(Value::Bool(n == "true")),
                "none" => Expr::Lit(Value::None),
                "auto" => Expr::Lit(Value::Auto),
                _ => Expr::Var { name: n.into() },
            }),
            _ if markup => self.rhs_term(false).map(rhs_expr),
            _ => {
                self.pos = start;
                self.rhs(false).map(rhs_expr)
            }
        };
        let Some(expr) = expr else {
            if self.diags.len() == before {
                self.diag(Severity::Error, a, "expected an expression");
            }
            if markup && self.pos == start {
                return None;
            }
            self.recover_statement();
            return None;
        };

        if !markup || matches!(name, Some("let" | "set" | "show" | "import" | "return")) {
            self.skip_inline_ws();
            if !matches!(self.peek(), None | Some(b';' | b'\n' | b']' | b'}')) {
                // Don't apply e.g. an unsupported conditional set rule
                // unconditionally, or leak the suffix into markup.
                self.diag(
                    Severity::NotImplemented,
                    self.pos,
                    "unsupported statement suffix; expected `;` or line break",
                );
                self.recover_statement();
                return None;
            }
        } else if self.starts_field() {
            self.diag(
                Severity::NotImplemented,
                self.pos,
                "field access after an expression is not implemented",
            );
            self.recover_statement();
            return None;
        }
        if self.peek() == Some(b';') {
            self.pos += 1;
        }
        Some(expr)
    }

    /// In markup only the last trailing content block occupies `content`.
    /// Prior blocks, table cells and all code arguments are positional.
    fn call_args(&mut self, keep_last: bool) -> (Vec<Arg>, Option<Vec<Node>>) {
        let mut args = if self.peek() == Some(b'(') {
            self.args(Args::Call).0
        } else {
            Vec::new()
        };
        while self.peek() == Some(b'[') {
            let value = rhs_value(self.block_value());
            if keep_last && self.peek() != Some(b'[') && !self.starts_field() {
                if let Value::Content(body) = value {
                    return (args, Some(body));
                }
            }
            args.push(Arg { name: None, value });
        }
        (args, None)
    }

    fn block_value(&mut self) -> Rhs {
        let before = self.returns;
        let markup = self.peek() == Some(b'[');
        let nodes = if markup {
            self.pos += 1;
            self.body(true, self.pos - 1)
        } else {
            self.code()
        };
        if self.returns != before {
            Rhs::Flow { nodes, markup }
        } else if markup {
            Rhs::Lit(Value::Content(nodes))
        } else {
            Rhs::Code(nodes)
        }
    }

    fn code(&mut self) -> Vec<Node> {
        let start = self.pos;
        self.pos += 1;
        if self.depth >= MAX_DEPTH {
            self.diag(Severity::Error, start, "code nested too deeply");
            self.skip_balanced(b'{', b'}');
            return Vec::new();
        }
        self.depth += 1;
        let mut nodes = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                None | Some(b']') => {
                    self.diag(Severity::Error, start, "unclosed `{`");
                    break;
                }
                _ => {
                    if let Some(expr) = self.statement(self.pos, false) {
                        nodes.push(Node::Expr(expr));
                    }
                }
            }
        }
        self.depth -= 1;
        nodes
    }

    /// `#import "path" [: a, b as c | *]` — or `"@ns/name:ver"` package spec.
    fn parse_import(&mut self, a: usize) -> Option<Expr> {
        self.skip_hspace();
        if self.peek() != Some(b'"') {
            self.diag(Severity::Error, a, "expected a string after `#import`");
            return None;
        }
        let path = self.string(self.pos);
        self.skip_hspace();
        let alias = if self.keyword("as") {
            self.skip_hspace();
            let Some(name) = self.ident() else {
                self.diag(Severity::Error, a, "expected a module name after `as`");
                return None;
            };
            self.skip_hspace();
            Some(name.into())
        } else {
            None
        };
        let mut items = Vec::new();
        let mut all = false;
        if self.peek() == Some(b':') {
            self.pos += 1;
            self.skip_hspace();
            if self.peek() == Some(b'*') {
                self.pos += 1;
                all = true;
            } else {
                let grouped = self.peek() == Some(b'(');
                if grouped {
                    self.pos += 1;
                }
                loop {
                    if grouped {
                        self.skip_ws()
                    } else {
                        self.skip_hspace()
                    }
                    let Some(original) = self.ident() else { break };
                    self.skip_hspace();
                    let local = if self.keyword("as") {
                        self.skip_hspace();
                        let Some(alias) = self.ident() else {
                            self.diag(Severity::Error, a, "expected an import name after `as`");
                            return None;
                        };
                        self.skip_hspace();
                        alias
                    } else {
                        original
                    };
                    items.push((original.into(), local.into()));
                    if self.peek() == Some(b',') {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if items.is_empty() {
                    self.diag(Severity::Error, a, "expected import names or `*`");
                    return None;
                }
                if grouped {
                    self.skip_ws();
                    if self.peek() != Some(b')') {
                        self.diag(Severity::Error, a, "expected `)` after import names");
                        return None;
                    }
                    self.pos += 1;
                }
            }
        }
        Some(Expr::Import {
            path,
            alias,
            items,
            all,
        })
    }

    /// `#include "path"` — emits `#include("path")` with no parens in source.
    fn parse_include(&mut self, a: usize) -> Option<Expr> {
        self.skip_hspace();
        if self.peek() != Some(b'"') {
            self.diag(Severity::Error, a, "expected a string after `#include`");
            return None;
        }
        let path = self.string(self.pos);
        Some(Expr::Func {
            name: "include".into(),
            args: vec![Arg {
                name: None,
                value: Value::Str(path),
            }],
            content: None,
        })
    }

    fn branch(&mut self, as_value: bool) -> Option<Vec<Node>> {
        self.skip_ws();
        match self.peek() {
            Some(b'[' | b'{') => Some(match self.block_value() {
                Rhs::Code(nodes) => nodes,
                Rhs::Lit(Value::Content(nodes)) if !as_value => nodes,
                // A content-valued arm like `[#n]` must not turn into `n`.
                block => vec![Node::Expr(rhs_expr(block))],
            }),
            _ => {
                self.diag(
                    Severity::Error,
                    self.pos,
                    "expected a content or code block",
                );
                None
            }
        }
    }

    /// `#if cond [..] else if cond [..] else [..]`.
    fn parse_if(&mut self, a: usize, as_value: bool) -> Option<Expr> {
        let mut arms = Vec::new();
        let mut els = None;
        loop {
            arms.push((*self.cmp()?, self.branch(as_value)?));
            let save = self.pos;
            self.gap();
            if self.ident() != Some("else") {
                self.pos = save;
                break;
            }
            self.gap();
            if let Some(word) = self.ident() {
                if word == "if" {
                    continue;
                }
                self.diag(Severity::Error, a, "expected a block or `if` after `else`");
                return None;
            }
            els = Some(self.branch(as_value)?);
            break;
        }
        Some(Expr::If { arms, els })
    }

    /// `#for x in expr [..]` / `#for (k, v) in expr [..]`.
    fn parse_for(&mut self, a: usize, as_value: bool) -> Option<Expr> {
        self.skip_hspace();
        let mut vars = Vec::new();
        if self.peek() == Some(b'(') {
            self.pos += 1;
            loop {
                self.skip_ws();
                if let Some(n) = self.ident() {
                    vars.push(n.into());
                }
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b')') => {
                        self.pos += 1;
                        break;
                    }
                    _ => break,
                }
            }
        } else if let Some(n) = self.ident() {
            vars.push(n.into());
        }
        if vars.is_empty() {
            self.diag(Severity::Error, a, "expected a variable after `#for`");
            return None;
        }
        if vars.len() > 2 {
            self.diag(
                Severity::NotImplemented,
                a,
                "more than two loop bindings are not implemented",
            );
            return None;
        }
        self.skip_hspace();
        if self.ident() != Some("in") {
            self.diag(Severity::Error, a, "expected `in` in `#for`");
            return None;
        }
        let Some(iter) = self.rhs(false) else {
            self.diag(Severity::Error, a, "expected an expression after `in`");
            return None;
        };
        let body = self.branch(as_value)?;
        Some(Expr::For {
            vars,
            iter: Box::new(iter),
            body,
        })
    }

    fn parse_return(&mut self, start: usize) -> Option<Rhs> {
        self.returns += 1;
        self.skip_inline_ws();
        if matches!(
            self.peek(),
            None | Some(b';' | b'\n' | b'}' | b']' | b')' | b',')
        ) {
            return Some(Rhs::Return(None));
        }
        if self.depth >= MAX_DEPTH {
            self.diag(Severity::Error, start, "return nested too deeply");
            return None;
        }
        self.depth += 1;
        let value = self.rhs(false);
        self.depth -= 1;
        Some(Rhs::Return(Some(Box::new(value?))))
    }

    fn function_body(&mut self, multiline: bool) -> Option<Rhs> {
        let outer = self.returns;
        let body = self.rhs(multiline);
        self.returns = outer;
        body
    }

    /// In markup only the next atom is contextual. In code the whole
    /// expression, including any arithmetic, is deferred until placement.
    fn parse_context(&mut self, start: usize, markup: bool) -> Option<Expr> {
        if self.depth >= MAX_DEPTH {
            self.diag(Severity::Error, start, "context nested too deeply");
            return None;
        }
        self.skip_ws();
        self.depth += 1;
        let outer = self.returns;
        let body = if self.keyword("if") {
            self.parse_if(start, false).map(|e| vec![Node::Expr(e)])
        } else {
            let value = if markup {
                self.rhs_term(false)
            } else {
                self.rhs(false)
            };
            value.map(|r| match r {
                Rhs::Lit(Value::Content(nodes)) | Rhs::Code(nodes) => nodes,
                other => vec![Node::Expr(rhs_expr(other))],
            })
        };
        self.returns = outer;
        self.depth -= 1;
        body.map(Expr::Context)
    }

    fn cmp(&mut self) -> Option<Box<Cmp>> {
        let start = self.pos;
        let before = self.diags.len();
        let Some(value) = self.rhs(false) else {
            self.diag(Severity::Error, start, "expected a condition after `if`");
            return None;
        };
        // Do not apply a rule using a partially recovered condition.
        (self.diags.len() == before).then(|| condition(value))
    }

    fn rhs(&mut self, multiline: bool) -> Option<Rhs> {
        let lhs = self.logical(multiline, true)?;
        if self.peek() != Some(b'=') {
            return Some(lhs);
        }
        if self.depth >= MAX_DEPTH {
            self.diag(Severity::Error, self.pos, "expressions nested too deeply");
            return None;
        }
        if self.at(1) != Some(b'>') {
            let target = match lhs {
                Rhs::Var(k) if k.contains('.') => {
                    let (base, field) = k.rsplit_once('.')?;
                    Pattern::At {
                        base: base.into(),
                        key: Box::new(Value::Str(field.into())),
                        insert: true,
                    }
                }
                Rhs::Call { name, mut args }
                    if name.ends_with(".at") && args.len() == 1 && args[0].name.is_none() =>
                {
                    Pattern::At {
                        base: name.strip_suffix(".at")?.into(),
                        key: Box::new(args.pop()?.value),
                        insert: false,
                    }
                }
                value => pattern(rhs_value(value))?,
            };
            self.pos += 1;
            self.depth += 1;
            let value = self.rhs(multiline);
            self.depth -= 1;
            return Some(Rhs::Assign {
                target,
                value: Box::new(value?),
            });
        }
        let params = match lhs {
            Rhs::Var(name) if !name.contains('.') => vec![Param::Pos(Pattern::Bind(name))],
            Rhs::Collection { items, .. } => self.parameters(items)?,
            _ => {
                self.diag(Severity::Error, self.pos, "invalid closure parameters");
                return None;
            }
        };
        self.pos += 2;
        self.depth += 1;
        let body = self.function_body(multiline);
        self.depth -= 1;
        Some(Rhs::Lambda {
            params,
            body: body?.into(),
        })
    }

    fn parameters(&mut self, items: Vec<Arg>) -> Option<Vec<Param>> {
        let mut sink = false;
        let mut params = Vec::with_capacity(items.len());
        for a in items {
            params.push(match a.name {
                Some(k) if k != ".." => Param::Named(k, a.value),
                name => {
                    let Some(mut p) = pattern(a.value) else {
                        self.diag(Severity::Error, self.pos, "invalid parameter pattern");
                        return None;
                    };
                    if name.is_some() {
                        let Pattern::Bind(k) = p else { return None };
                        if sink {
                            self.diag(Severity::Error, self.pos, "multiple argument sinks");
                            return None;
                        }
                        sink = true;
                        p = Pattern::Sink(k);
                    }
                    Param::Pos(p)
                }
            });
        }
        Some(params)
    }

    /// `and` binds more tightly than `or`. The recursive call parses
    /// only a conjunction, so long boolean chains don't grow the stack.
    fn logical(&mut self, multiline: bool, allow_or: bool) -> Option<Rhs> {
        let mut lhs = self.comparison(multiline)?;
        let mut ops = 0;
        loop {
            let op = if self.keyword("and") {
                CmpOp::And
            } else if allow_or && self.keyword("or") {
                CmpOp::Or
            } else {
                return Some(lhs);
            };
            ops += 1;
            if ops > MAX_DEPTH {
                self.diag(Severity::Error, self.pos, "condition nested too deeply");
                return None;
            }
            let rhs = if op == CmpOp::Or {
                self.logical(multiline, false)?
            } else {
                self.comparison(multiline)?
            };
            lhs = Rhs::Condition(Box::new(Cmp {
                lhs: Rhs::Condition(condition(lhs)),
                op,
                rhs: Rhs::Condition(condition(rhs)),
                negated: false,
            }));
        }
    }

    /// `not` applies to a comparison or to a grouped condition.
    fn comparison(&mut self, multiline: bool) -> Option<Rhs> {
        self.skip_ws();
        let mut negated = false;
        while self.keyword("not") {
            negated = !negated;
            self.skip_ws();
        }
        let lhs = self.binary(multiline, 0)?;
        let (op, adv) = match self.peek() {
            Some(b'=') if self.at(1) == Some(b'=') => (CmpOp::Eq, 2),
            Some(b'!') if self.at(1) == Some(b'=') => (CmpOp::Ne, 2),
            Some(b'<') if self.at(1) == Some(b'=') => (CmpOp::Le, 2),
            Some(b'>') if self.at(1) == Some(b'=') => (CmpOp::Ge, 2),
            Some(b'<') => (CmpOp::Lt, 1),
            Some(b'>') => (CmpOp::Gt, 1),
            _ if self.keyword("in") => (CmpOp::In, 0),
            _ if self.keyword("not") => {
                self.skip_ws();
                if !self.keyword("in") {
                    self.diag(Severity::Error, self.pos, "expected `in` after `not`");
                    return None;
                }
                negated = !negated;
                (CmpOp::In, 0)
            }
            _ if negated => {
                let mut c = condition(lhs);
                c.negated = !c.negated;
                return Some(Rhs::Condition(c));
            }
            _ => return Some(lhs),
        };
        self.pos += adv;
        Some(Rhs::Condition(Box::new(Cmp {
            lhs,
            op,
            rhs: self.binary(multiline, 0)?,
            negated,
        })))
    }

    /// Only inside parentheses can a new line start with a continuation
    /// operator. In particular, `#let x = 1` must not eat the next list.
    fn binary(&mut self, multiline: bool, min_prec: u8) -> Option<Rhs> {
        self.skip_ws();
        let sign = match self.peek() {
            Some(b'-') => Some(-1),
            Some(b'+') => Some(1),
            _ => None,
        };
        if sign.is_some() {
            self.pos += 1;
            self.skip_ws();
        }
        let mut lhs = self.rhs_term(true)?;
        // A sign in code applies after method calls: -2.bit-not() is 3.
        // Fold literals directly so a signed em length stays relative.
        if let Some(sign) = sign {
            match &mut lhs {
                Rhs::Lit(Value::Int(n)) => *n *= sign,
                Rhs::Lit(
                    Value::Float(n)
                    | Value::Angle(n)
                    | Value::Fraction(n)
                    | Value::Percent(n)
                    | Value::Length(Length::Pt(n) | Length::Em(n)),
                ) => *n *= sign as f64,
                _ => lhs = Rhs::Signed(sign, Box::new(lhs)),
            }
        }
        let mut ops = 0;
        loop {
            if multiline {
                self.skip_ws();
            } else {
                self.skip_inline_ws();
            }
            let (op, prec) = match self.peek() {
                Some(b'+') => (ArithOp::Add, 1),
                Some(b'-') => (ArithOp::Sub, 1),
                Some(b'*') => (ArithOp::Mul, 2),
                Some(b'/') => (ArithOp::Div, 2),
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            ops += 1;
            if ops > MAX_DEPTH {
                self.diag(Severity::Error, self.pos, "expression nested too deeply");
                return None;
            }
            self.pos += 1;
            let Some(rhs) = self.binary(multiline, prec + 1) else {
                self.diag(Severity::Error, self.pos, "expected an operand");
                return None;
            };
            lhs = Rhs::Bin {
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
            };
        }
        Some(lhs)
    }

    /// One operand, starting exactly at the cursor (also used after `#`).
    fn rhs_term(&mut self, code: bool) -> Option<Rhs> {
        let value = match self.peek()? {
            b'(' => self.paren_value(code),
            b'<' => Some(Rhs::Lit(Value::Label(self.label()?.to_owned()))),
            b'$' => Some(Rhs::Lit(Value::Content(vec![self.equation()?]))),
            b'"' => Some(Rhs::Lit(Value::Str(self.string(self.pos)))),
            b'[' | b'{' => Some(self.block_value()),
            c if c.is_ascii_digit()
                || (c == b'.' && self.at(1).is_some_and(|d| d.is_ascii_digit())) =>
            {
                self.number().map(Rhs::Lit)
            }
            _ => {
                let name = self.dotted()?;
                Some(match name {
                    "and" | "or" | "not" => return None,
                    "return" => return self.parse_return(self.pos - name.len()),
                    "context" => {
                        let expr = self.parse_context(self.pos - name.len(), false)?;
                        Rhs::Lit(Value::Content(vec![Node::Expr(expr)]))
                    }
                    "if" => {
                        let start = self.pos - name.len();
                        if self.depth >= MAX_DEPTH {
                            self.diag(Severity::Error, start, "condition nested too deeply");
                            return None;
                        }
                        self.skip_ws();
                        self.depth += 1;
                        let branch = self.parse_if(start, true);
                        self.depth -= 1;
                        Rhs::Code(vec![Node::Expr(branch?)])
                    }
                    _ if matches!(self.peek(), Some(b'(' | b'[')) => Rhs::Call {
                        name: name.into(),
                        args: self.call_args(false).0,
                    },
                    n @ ("true" | "false") => Rhs::Lit(Value::Bool(n == "true")),
                    "none" => Rhs::Lit(Value::None),
                    "auto" => Rhs::Lit(Value::Auto),
                    n => Rhs::Var(n.into()),
                })
            }
        }?;
        self.methods(value, code)
    }

    fn starts_field(&self) -> bool {
        self.peek() == Some(b'.')
            && self.src[self.pos + 1..]
                .chars()
                .next()
                .is_some_and(|c| c == '_' || c.is_alphabetic())
    }

    /// Fields and methods after a call or group need the preceding value
    /// as their receiver. Plain dotted names stay a single variable or callee.
    fn methods(&mut self, mut receiver: Rhs, code: bool) -> Option<Rhs> {
        let mut count = 0;
        loop {
            let end = self.pos;
            let apply = self.peek() == Some(b'(');
            if code && !apply && matches!(self.peek(), Some(b'\n' | b'\r' | b' ' | b'\t' | b'/')) {
                self.skip_ws();
            }
            if !apply && !self.starts_field() {
                self.pos = end;
                break;
            }
            count += 1;
            if count > MAX_DEPTH {
                self.diag(Severity::Error, self.pos, "field access nested too deeply");
                return None;
            }
            if apply {
                receiver = Rhs::Apply {
                    callee: Box::new(receiver),
                    args: self.call_args(false).0,
                };
                continue;
            }
            self.pos += 1;
            let name = self.ident()?;
            if !matches!(self.peek(), Some(b'(' | b'[')) {
                if let Rhs::Var(ref mut root) = receiver {
                    root.push('.');
                    root.push_str(name);
                    continue;
                }
                receiver = Rhs::Field {
                    receiver: Box::new(receiver),
                    name: name.into(),
                };
                continue;
            }
            receiver = Rhs::Method {
                receiver: Box::new(receiver),
                name: name.into(),
                args: self.call_args(false).0,
            };
        }
        Some(receiver)
    }

    /// `( a, b, ... )` literal: dict if any item is `name: value`, array
    /// if >1 items or a trailing comma, otherwise a plain group.
    fn paren_value(&mut self, code: bool) -> Option<Rhs> {
        let (mut items, trailing, colon) = self.args(Args::Group);
        let dict = colon
            || items
                .iter()
                .any(|a| matches!(&a.name, Some(k) if k != ".."));
        // Keep the outer group of `((x, y)) => ...`: that's one argument
        // with a pair pattern, not two arguments as in `(x, y) => ...`.
        if (code && self.bytes[self.pos..].trim_ascii_start().starts_with(b"=>"))
            || items
                .iter()
                .any(|a| a.name.as_deref() == Some("..") || dict && a.name.is_none())
        {
            Some(Rhs::Collection { items, dict })
        } else if dict {
            Some(Rhs::Lit(Value::Dict(
                items
                    .into_iter()
                    .map(|a| (a.name.unwrap(), a.value))
                    .collect(),
            )))
        } else if items.len() == 1 && !trailing {
            Some(match items.pop().unwrap().value {
                Value::Expr(r) => *r,
                literal => Rhs::Lit(literal),
            })
        } else {
            Some(Rhs::Lit(Value::Array(
                items.into_iter().map(|a| a.value).collect(),
            )))
        }
    }

    fn parse_let(&mut self, a: usize) -> Option<Expr> {
        self.skip_hspace();
        if self.peek() == Some(b'(') {
            let Some(pattern) = pattern(rhs_value(self.paren_value(false)?)) else {
                self.diag(Severity::Error, a, "invalid binding pattern");
                return None;
            };
            return Some(Expr::Destructure {
                pattern,
                value: Box::new(self.initializer(a, false)?),
            });
        }
        let Some(name) = self.ident() else {
            self.diag(Severity::Error, a, "expected a name after `#let`");
            return None;
        };
        if self.peek() == Some(b'(') {
            let items = self.args(Args::Group).0;
            return Some(Expr::Function {
                name: name.into(),
                params: self.parameters(items)?,
                body: self.initializer(a, true)?.into(),
            });
        }
        Some(Expr::Let {
            name: name.into(),
            value: self.initializer(a, false)?,
        })
    }

    fn initializer(&mut self, a: usize, function: bool) -> Option<Rhs> {
        self.skip_hspace();
        if self.peek() != Some(b'=') {
            self.diag(Severity::Error, a, "expected `=` in `#let`");
            return None;
        }
        self.pos += 1;
        let value = if function {
            self.function_body(false)
        } else {
            self.rhs(false)
        };
        let Some(value) = value else {
            self.diag(Severity::Error, a, "expected a value in `#let`");
            return None;
        };
        Some(value)
    }

    fn parse_set(&mut self, a: usize) -> Option<Expr> {
        self.skip_hspace();
        let Some(target) = self.dotted() else {
            self.diag(Severity::Error, a, "expected a target after `#set`");
            return None;
        };
        self.skip_hspace();
        if self.peek() != Some(b'(') {
            self.diag(Severity::Error, a, "expected `(..)` after `#set` target");
            return None;
        }
        let args = self.args(Args::Call).0;
        self.skip_inline_ws();
        let condition = if self.keyword("if") {
            Some(self.cmp()?)
        } else {
            None
        };
        Some(Expr::Set {
            target: target.into(),
            args,
            condition,
        })
    }

    fn parse_show(&mut self, a: usize) -> Option<Expr> {
        self.skip_hspace();
        let mut selector = self.dotted();
        let mut level = None;
        if selector == Some("heading.where") && self.peek() == Some(b'(') {
            let before = self.diags.len();
            let args = self.args(Args::Call).0;
            if self.diags.len() != before {
                return None;
            }
            match args.as_slice() {
                [Arg {
                    name: Some(k),
                    value: Value::Int(n),
                }] if k == "level" && (1..=255).contains(n) => {
                    selector = Some("heading");
                    level = Some(*n as u8);
                }
                _ => {
                    self.diag(
                        Severity::NotImplemented,
                        a,
                        "expected `heading.where(level: <positive integer>)`",
                    );
                    return None;
                }
            }
        }
        self.skip_hspace();
        if self.peek() != Some(b':') {
            self.diag(
                Severity::NotImplemented,
                a,
                "expected a simple `#show` selector followed by `:`",
            );
            return None;
        }
        self.pos += 1;
        self.skip_ws();
        let Some(name) = self.dotted() else {
            self.diag(Severity::NotImplemented, a, "unsupported `#show` transform");
            return None;
        };
        self.skip_hspace();
        let transform = if name == "set" {
            self.parse_set(a)?
        } else if !name.contains('.') && self.bytes[self.pos..].starts_with(b"=>") {
            self.pos += 2;
            let Some(body) = self.function_body(false) else {
                self.diag(Severity::Error, a, "expected a transform body after `=>`");
                return None;
            };
            Expr::Function {
                name: String::new(),
                params: vec![Param::Pos(Pattern::Bind(name.into()))],
                body: body.into(),
            }
        } else if name.ends_with(".with") && self.peek() == Some(b'(') {
            Expr::Func {
                name: name.into(),
                args: self.args(Args::Call).0,
                content: None,
            }
        } else {
            Expr::Var { name: name.into() }
        };
        Some(Expr::Show {
            selector: selector.map(String::from),
            level,
            transform: Box::new(transform),
        })
    }

    /// Match whole keywords only: `notable` is not `not able`.
    fn keyword(&mut self, word: &str) -> bool {
        let start = self.pos;
        if self.src[start..].starts_with(word) && self.ident() == Some(word) {
            true
        } else {
            self.pos = start;
            false
        }
    }

    fn ident(&mut self) -> Option<&'a str> {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c == b'_'
                || c.is_ascii_alphabetic()
                || (self.pos > start && (c == b'-' || c.is_ascii_digit()))
            {
                self.pos += 1;
            } else if !c.is_ascii() {
                let ch = self.src[self.pos..].chars().next().unwrap();
                if !ch.is_alphabetic() && !(self.pos > start && ch.is_numeric()) {
                    break;
                }
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        (self.pos > start).then(|| &self.src[start..self.pos])
    }

    fn dotted(&mut self) -> Option<&'a str> {
        let start = self.pos;
        self.ident()?;
        while self.peek() == Some(b'.') {
            self.pos += 1;
            if self.ident().is_none() {
                self.pos -= 1; // punctuation, not a field
                break;
            }
        }
        Some(&self.src[start..self.pos])
    }

    /// Calls, function parameters and parenthesized values share the same
    /// comma syntax. A trailing comma distinguishes `(x,)` from `(x)`.
    fn args(&mut self, kind: Args) -> (Vec<Arg>, bool, bool) {
        let open = self.pos;
        self.pos += 1;
        if self.depth >= MAX_DEPTH {
            self.diag(Severity::Error, open, "arguments nested too deeply");
            self.skip_balanced(b'(', b')');
            return (Vec::new(), false, false);
        }
        self.depth += 1;
        let mut args = Vec::new();
        let mut trailing = false;
        self.skip_ws();
        let colon = kind == Args::Group && self.peek() == Some(b':');
        if colon {
            self.pos += 1;
        }
        loop {
            self.skip_ws();
            match self.peek() {
                None | Some(b']' | b'}' | b';') => {
                    self.diag(Severity::Error, open, "unclosed `(`");
                    break;
                }
                Some(b')') => {
                    self.pos += 1;
                    break;
                }
                _ => {}
            }
            let start = self.pos;
            let arg = self.arg(kind);
            self.skip_ws();
            match arg {
                Some(arg) if matches!(self.peek(), Some(b',' | b')')) => args.push(arg),
                _ => {
                    self.diag(
                        Severity::Error,
                        start,
                        "expected an argument followed by `,` or `)`",
                    );
                    self.recover_until(b",)]};");
                }
            }
            trailing = self.peek() == Some(b',');
            if trailing {
                self.pos += 1;
            }
        }
        self.depth -= 1;
        (args, trailing, colon)
    }

    fn arg(&mut self, kind: Args) -> Option<Arg> {
        let start = self.pos;
        let mut name = None;
        if self.bytes[start..].starts_with(b"..") {
            self.pos += 2;
            self.skip_ws();
            name = Some("..".into());
            if kind == Args::Group && matches!(self.peek(), Some(b',' | b')')) {
                return Some(Arg {
                    name,
                    value: rhs_value(Rhs::Var("_".into())),
                });
            }
        } else if let Some(n) = self.ident() {
            self.skip_hspace();
            if self.peek() == Some(b':') {
                self.pos += 1;
                name = Some(n.into());
            } else {
                self.pos = start;
            }
        }
        let before = self.returns;
        let mut value = self.rhs(true)?;
        if kind == Args::Group
            && name.is_some()
            && self.returns != before
            && !matches!(value, Rhs::Flow { .. })
        {
            // A default can exit the defining function, not the callee.
            value = Rhs::Flow {
                nodes: vec![Node::Expr(rhs_expr(value))],
                markup: false,
            };
        }
        Some(Arg {
            name,
            value: rhs_value(value),
        })
    }

    fn recover_statement(&mut self) {
        self.recover_until(b";\n]}");
        if self.peek() == Some(b';') {
            self.pos += 1;
        }
    }

    /// Resume at a delimiter in the current scope, not inside a string or
    /// nested argument. Callers handle (and make progress past) the delimiter.
    fn recover_until(&mut self, stops: &[u8]) {
        while let Some(c) = self.peek() {
            match c {
                c if stops.contains(&c) => break,
                b'(' | b'[' | b'{' => {
                    self.pos += 1;
                    let close = match c {
                        b'(' => b')',
                        b'[' => b']',
                        _ => b'}',
                    };
                    self.skip_balanced(c, close);
                }
                b'"' => {
                    self.string(self.pos);
                }
                _ => self.adv(),
            }
        }
    }

    /// Consume through the `close` that balances an already-eaten `open`.
    fn skip_balanced(&mut self, open: u8, close: u8) {
        let mut d = 1i32;
        while let Some(c) = self.peek() {
            if c == b'"' {
                self.pos += 1;
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == b'"' || c == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if c == open {
                d += 1;
            } else if c == close {
                self.pos += 1;
                d -= 1;
                if d == 0 {
                    return;
                }
                continue;
            }
            self.pos += 1;
        }
    }

    /// `"..."` string literal with backslash escapes.
    fn string(&mut self, a: usize) -> String {
        self.pos += 1;
        let mut s = String::new();
        loop {
            match self.peek() {
                None | Some(b'\n') => {
                    self.diag(Severity::Error, a, "unclosed string");
                    break;
                }
                Some(b'"') => {
                    self.pos += 1;
                    break;
                }
                Some(b'\\') => {
                    self.pos += 1;
                    match self.peek() {
                        Some(b'n') => {
                            s.push('\n');
                            self.pos += 1;
                        }
                        Some(b't') => {
                            s.push('\t');
                            self.pos += 1;
                        }
                        Some(b'r') => {
                            s.push('\r');
                            self.pos += 1;
                        }
                        Some(b'u') if self.at(1) == Some(b'{') => s.push(self.unicode_escape()),
                        Some(c @ (b'\\' | b'"')) => {
                            s.push(c as char);
                            self.pos += 1;
                        }
                        Some(_) => s.push('\\'), // unknown escapes keep the slash
                        None => {
                            self.diag(Severity::Error, a, "unclosed string");
                            break;
                        }
                    }
                }
                Some(_) => {
                    let ch = self.src[self.pos..].chars().next().unwrap();
                    s.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        s
    }

    fn decimal_digits(&mut self) {
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    /// Consume invalid digits and suffixes too, even in markup.
    fn number_tail(&mut self) -> &'a str {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'%')
        {
            self.pos += 1;
        }
        &self.src[start..self.pos]
    }

    /// Prefixed integers, or decimal numbers with an optional exponent and unit.
    fn number(&mut self) -> Option<Value> {
        let a = self.pos;
        let radix = match (self.peek(), self.at(1)) {
            (Some(b'0'), Some(b'x')) => Some(16),
            (Some(b'0'), Some(b'o')) => Some(8),
            (Some(b'0'), Some(b'b')) => Some(2),
            _ => None,
        };
        if let Some(radix) = radix {
            self.pos += 2;
            return match i64::from_str_radix(self.number_tail(), radix) {
                Ok(n) => Some(Value::Int(n)),
                Err(_) => {
                    self.diag(Severity::Error, a, format!("invalid base {radix} integer"));
                    None
                }
            };
        }

        self.decimal_digits();
        if self.peek() == Some(b'.') && self.at(1) != Some(b'.') && !self.starts_field() {
            self.pos += 1;
            self.decimal_digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) && !self.bytes[self.pos..].starts_with(b"em") {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            self.decimal_digits();
        }
        let number = &self.src[a..self.pos];
        let us = self.pos;
        let unit = self.number_tail();
        // Typst 0.15.1 falls back to float for out-of-range decimal literals,
        // but not prefixed integers. Never round a valid integer through f64.
        if unit.is_empty() {
            if let Ok(n) = number.parse::<i64>() {
                return Some(Value::Int(n));
            }
        }
        let Ok(v) = number.parse::<f64>() else {
            self.diag(Severity::Error, a, "invalid floating point number");
            return None;
        };
        let value = match unit {
            "" => Value::Float(v),
            "%" => Value::Percent(v / 100.0),
            "pt" => Value::Length(Length::Pt(v)),
            "em" => Value::Length(Length::Em(v)),
            // Keep the full scale for comparisons after to-absolute().
            "mm" => Value::Length(Length::Pt(v * (72.0 / 25.4))),
            "cm" => Value::Length(Length::Pt(v * 10.0 * (72.0 / 25.4))),
            "in" => Value::Length(Length::Pt(v * 72.0)),
            "fr" => Value::Fraction(v),
            "deg" => Value::Angle(v.to_radians()),
            "rad" => Value::Angle(v),
            _ => {
                self.diag(
                    Severity::Error,
                    us,
                    format!("invalid number suffix `{unit}`"),
                );
                return None;
            }
        };
        if !v.is_finite() || matches!(value, Value::Length(Length::Pt(p)) if !p.is_finite()) {
            self.diag(Severity::NotImplemented, a, "non-finite number");
            return None;
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(s: &str) -> Vec<Node> {
        parse(s).0
    }

    fn t(s: &str) -> Node {
        Node::Text(s.into())
    }

    #[test]
    fn swar_matches_plain_table() {
        for b in 0..=255u8 {
            for pos in 0..8 {
                let mut bytes = [b'a'; 8];
                bytes[pos] = b;
                let w = u64::from_le_bytes(bytes);
                assert_eq!(
                    contains_byte(w, b),
                    bytes.contains(&b),
                    "contains {b} at {pos}"
                );
                let expect = bytes
                    .iter()
                    .take_while(|&&c| PLAIN[c as usize] != 0)
                    .count();
                assert_eq!(plain_end(&bytes, 0), expect, "plain {bytes:?}");
            }
        }
        // Two varying bytes, the shape a real chunk has.
        for a in (0..=255u8).step_by(3) {
            for b in (0..=255u8).step_by(5) {
                let bytes = [a, b, b' ', b'.', b'e', b',', b'z', b'0'];
                let expect = bytes
                    .iter()
                    .take_while(|&&c| PLAIN[c as usize] != 0)
                    .count();
                assert_eq!(plain_end(&bytes, 0), expect, "pair {bytes:?}");
            }
        }
    }

    #[test]
    fn headings() {
        assert_eq!(
            nodes("= A"),
            vec![Node::Heading {
                level: 1,
                body: vec![t("A")]
            }]
        );
        assert_eq!(
            nodes("====== A"),
            vec![Node::Heading {
                level: 6,
                body: vec![t("A")]
            }]
        );
        assert_eq!(nodes("======= A"), vec![t("======= A")]);
        assert_eq!(nodes("=x"), vec![t("=x")]);
    }

    #[test]
    fn strong_emph_nesting() {
        assert_eq!(
            nodes("*a _b_ c*"),
            vec![Node::Strong(vec![
                t("a "),
                Node::Emph(vec![t("b")]),
                t(" c")
            ])]
        );
        assert_eq!(
            nodes("_a *b* c_"),
            vec![Node::Emph(vec![
                t("a "),
                Node::Strong(vec![t("b")]),
                t(" c")
            ])]
        );
    }

    #[test]
    fn unclosed_marker() {
        assert_eq!(nodes("a *b"), vec![t("a *b")]);
        assert_eq!(nodes("a_b_c"), vec![t("a_b_c")]);
        assert_eq!(nodes("*a\n\nb*"), vec![t("*a"), Node::Parbreak, t("b*")]);
    }

    #[test]
    fn lists() {
        assert_eq!(
            nodes("- a\n- b\n\n+ c\n+ d"),
            vec![
                Node::List {
                    ordered: false,
                    items: vec![vec![t("a")], vec![t("b")]],
                },
                Node::Parbreak,
                Node::List {
                    ordered: true,
                    items: vec![vec![t("c")], vec![t("d")]],
                },
            ]
        );
        let (n, d) = parse("  - a\n    cont\n  - b");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            n,
            vec![Node::List {
                ordered: false,
                items: vec![vec![t("a cont")], vec![t("b")]],
            }]
        );
    }

    #[test]
    fn indented_lists_belong_to_the_preceding_item() {
        let (n, d) = parse("- a\n  cont\n  - b\n    + c\n    + d\n  - e\n- f\n== End");
        assert!(d.is_empty(), "{d:?}");
        let inner = Node::List {
            ordered: true,
            items: vec![vec![t("c")], vec![t("d")]],
        };
        let nested = Node::List {
            ordered: false,
            items: vec![vec![t("b"), inner], vec![t("e")]],
        };
        assert_eq!(
            n,
            vec![
                Node::List {
                    ordered: false,
                    items: vec![vec![t("a cont"), nested], vec![t("f")]],
                },
                Node::Heading {
                    level: 2,
                    body: vec![t("End")]
                },
            ]
        );
        let (n, d) = parse("#[+ a\n  - b] next");
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::Lit(Value::Content(body))) = &n[0] else {
            panic!()
        };
        assert!(matches!(&body[0], Node::List { ordered: true, items }
            if matches!(items[0].last(), Some(Node::List { ordered: false, .. }))));
        assert_eq!(n[1], t(" next"));
    }

    #[test]
    fn explicit_and_automatic_numbers_share_one_list() {
        let (n, d) = parse("Intro\n+ First\n3. Item,\n  continued.\n7. *Seven*!\n+ Next.\nAfter");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            n,
            vec![
                t("Intro"),
                Node::Enumerated(vec![
                    (None, vec![t("First")]),
                    (Some(3), vec![t("Item, continued.")]),
                    (Some(7), vec![Node::Strong(vec![t("Seven")]), t("!")]),
                    (None, vec![t("Next.")]),
                ]),
                t("After"),
            ]
        );
        assert_eq!(
            nodes("0. Zero\n\n010.\tTen"),
            vec![Node::Enumerated(vec![
                (Some(0), vec![t("Zero")]),
                (Some(10), vec![t("Ten")]),
            ])]
        );
        for prose in [
            "1.2",
            "2.No",
            "10) text",
            "18446744073709551616. text",
            "/Nope",
        ] {
            let (n, d) = parse(prose);
            assert!(d.is_empty(), "{d:?}");
            assert_eq!(n, vec![t(prose)]);
        }
    }

    #[test]
    fn terms_keep_inline_markup_and_indented_paragraphs() {
        let (n, d) =
            parse("/ *A:B* :First: _one_.\n/ C\\:D:\n  Two\n  lines.\n\n  More!\n/ End:\nOutside");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            n,
            vec![
                Node::Terms(vec![
                    (
                        vec![Node::Strong(vec![t("A:B")])],
                        vec![t("First: "), Node::Emph(vec![t("one")]), t(".")]
                    ),
                    (
                        vec![t("C:D")],
                        vec![t("Two lines."), Node::Parbreak, t("More!")]
                    ),
                    (vec![t("End")], vec![]),
                ]),
                t("Outside"),
            ]
        );
        for term in [
            "#word",
            "#text(size: 9pt)[a:b]",
            "`x:y`",
            "https://example.org",
        ] {
            let (n, d) = parse(&format!("/ {term}: desc."));
            assert!(d.is_empty(), "{d:?}");
            assert_eq!(n, vec![Node::Terms(vec![(nodes(term), vec![t("desc.")])])]);
        }
    }

    #[test]
    fn mixed_nested_lists_leave_the_content_closer() {
        let (n, d) = parse("#[- a\n  3. b\n    / c: d\n  + e\n- f] next.");
        assert!(d.is_empty(), "{d:?}");
        let terms = Node::Terms(vec![(vec![t("c")], vec![t("d")])]);
        let numbered = Node::Enumerated(vec![(Some(3), vec![t("b"), terms]), (None, vec![t("e")])]);
        let list = Node::List {
            ordered: false,
            items: vec![vec![t("a"), numbered], vec![t("f")]],
        };
        assert_eq!(
            n,
            vec![
                Node::Expr(Expr::Lit(Value::Content(vec![list]))),
                t(" next.")
            ]
        );
        assert_eq!(
            nodes("2. 1. B\n   2. C\n + D"),
            vec![Node::Enumerated(vec![(
                Some(2),
                vec![Node::Enumerated(vec![
                    (Some(1), vec![t("B")]),
                    (Some(2), vec![t("C")]),
                    (None, vec![t("D")]),
                ])]
            )])]
        );
    }

    #[test]
    fn malformed_and_unsupported_list_content_is_diagnosed() {
        let (n, d) = parse("#[/ No colon] outside: ok");
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].severity, Severity::Error);
        assert!(d[0].message.contains("colon"));
        assert_eq!(n[1], t(" outside: ok"));
        for src in ["- a\n  3. $hat(x)$", "/ T: $hat(x)$"] {
            assert!(parse(src).1.is_empty());
        }
        for src in [
            "- a\n  3. $hat(x, size: #120%)$",
            "/ T: $hat(x, size: #120%)$",
        ] {
            let (_, d) = parse(src);
            assert_eq!(d.len(), 1, "{d:?}");
            assert_eq!(d[0].severity, Severity::NotImplemented);
            let span = d[0].span.unwrap();
            assert_eq!(&src[span.start..span.end], "$hat(x, size: #120%)$");
        }
        let deep = format!("{}end", "3. / T: ".repeat(100));
        assert!(parse(&deep)
            .1
            .iter()
            .any(|d| d.message.contains("too deeply")));
    }

    #[test]
    fn smart_quotes_are_distinct_from_literal_text() {
        assert_eq!(
            nodes(r#"“a” \"\'\u{22} *"Work"---now...* don't"#),
            vec![
                t("“a” \"'\" "),
                Node::Strong(vec![Node::Quoted {
                    text: "\"Work\"—now…".into(),
                    marks: vec![0, 5],
                }]),
                Node::Quoted {
                    text: " don't".into(),
                    marks: vec![4],
                },
            ]
        );
    }

    #[test]
    fn shorthands_only_in_markup() {
        assert_eq!(
            nodes("A~B -- C --- D ... ---- .... a-b 1.2 a-?b"),
            vec![t("A\u{a0}B – C — D … —- …. a-b 1.2 a\u{ad}b")]
        );
        assert_eq!(nodes(r#"\"\'\~ \-- \..."#), vec![t("\"'~ -- ...")]);
        assert_eq!(
            nodes(r#"`"x"~--...`"#),
            vec![Node::Raw {
                text: "\"x\"~--...".into(),
                block: false
            }]
        );
        assert_eq!(
            nodes(r#"#"'x'~--...""#),
            vec![Node::Expr(Expr::Lit(Value::Str("'x'~--...".into())))]
        );
        assert_eq!(
            nodes(r#"#["x"~--...]"#),
            vec![Node::Expr(Expr::Lit(Value::Content(vec![Node::Quoted {
                text: "\"x\"\u{a0}–…".into(),
                marks: vec![0, 2],
            }])))]
        );
    }

    #[test]
    fn comments() {
        assert_eq!(nodes("a // hi\nb"), vec![t("a b")]);
        assert_eq!(nodes("a /* x /* y */ z */ b"), vec![t("a b")]);
        let (n, d) = parse("a /* never closed");
        assert_eq!(n, vec![t("a ")]);
        assert_eq!(d[0].severity, Severity::Warning);
    }

    #[test]
    fn escapes_and_breaks() {
        assert_eq!(nodes("\\* \\` \\# \\\\ \\/"), vec![t("* ` # \\ /")]);
        assert_eq!(nodes("a\\ b"), vec![t("a"), Node::LineBreak, t("b")]);
        assert_eq!(nodes("a\\\nb"), vec![t("a"), Node::LineBreak, t("b")]);
        assert_eq!(nodes(r"A\u{2192}B\é"), vec![t("A→Bé")]);
        assert_eq!(
            nodes(r#"#"\u{1f600}\q""#),
            vec![Node::Expr(Expr::Lit(Value::Str("😀\\q".into())))]
        );
        assert_eq!(parse(r"\u{d800}").1[0].severity, Severity::Error);
    }

    #[test]
    fn literal_links_are_not_comments() {
        let url = "https://example.org/a_b(x)/~a--b...c'd?q=OK#top";
        let (nodes, diags) = parse(&format!("See ({url}). // comment\nNext"));
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(
            nodes,
            vec![
                t("See ("),
                Node::Expr(Expr::Func {
                    name: "link".into(),
                    args: vec![Arg {
                        name: None,
                        value: Value::Str(url.into())
                    }],
                    content: None,
                }),
                t("). Next"),
            ]
        );
    }

    #[test]
    fn raw() {
        assert_eq!(
            nodes("`x`"),
            vec![Node::Raw {
                text: "x".into(),
                block: false
            }]
        );
        assert_eq!(
            nodes("```rust\nfn main() {}\n```"),
            vec![Node::Raw {
                text: "fn main() {}".into(),
                block: true
            }]
        );
        let (n, d) = parse("```\nabc");
        assert_eq!(
            n,
            vec![Node::Raw {
                text: "abc".into(),
                block: true
            }]
        );
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].severity, Severity::Warning);
    }

    #[test]
    fn paragraphs() {
        assert_eq!(nodes("a\nb"), vec![t("a b")]);
        assert_eq!(nodes("a\n\n\nb"), vec![t("a"), Node::Parbreak, t("b")]);
    }

    #[test]
    fn exprs() {
        let (n, d) = parse("#set page(paper: \"a4\", margin: 2cm)");
        assert!(d.is_empty());
        assert_eq!(
            n,
            vec![Node::Expr(Expr::Set {
                target: "page".into(),
                condition: None,
                args: vec![
                    Arg {
                        name: Some("paper".into()),
                        value: Value::Str("a4".into())
                    },
                    Arg {
                        name: Some("margin".into()),
                        value: Value::Length(Length::Pt(20.0 * (72.0 / 25.4))),
                    },
                ],
            })]
        );

        assert_eq!(
            nodes("#let x = \"hi\"\n#x"),
            vec![
                Node::Expr(Expr::Let {
                    name: "x".into(),
                    value: Rhs::Lit(Value::Str("hi".into())),
                }),
                Node::Expr(Expr::Var { name: "x".into() }),
            ]
        );

        assert_eq!(
            nodes("#lorem(10)"),
            vec![Node::Expr(Expr::Func {
                name: "lorem".into(),
                args: vec![Arg {
                    name: None,
                    value: Value::Int(10)
                }],
                content: None,
            })]
        );

        assert_eq!(
            nodes("#text(size: 9pt)[hi]"),
            vec![Node::Expr(Expr::Func {
                name: "text".into(),
                args: vec![Arg {
                    name: Some("size".into()),
                    value: Value::Length(Length::Pt(9.0)),
                }],
                content: Some(vec![t("hi")]),
            })]
        );

        assert_eq!(
            nodes("#align(center)[x]"),
            vec![Node::Expr(Expr::Func {
                name: "align".into(),
                args: vec![Arg {
                    name: None,
                    value: Value::Expr(Box::new(Rhs::Var("center".into())))
                }],
                content: Some(vec![t("x")]),
            })]
        );

        assert_eq!(
            nodes("#12 #1.5pt #\"s\""),
            vec![
                Node::Expr(Expr::Lit(Value::Int(12))),
                t(" "),
                Node::Expr(Expr::Lit(Value::Length(Length::Pt(1.5)))),
                t(" "),
                Node::Expr(Expr::Lit(Value::Str("s".into()))),
            ]
        );
    }

    #[test]
    fn numeric_literals_preserve_integer_precision_and_float_units() {
        for (src, value) in [
            ("#9007199254740993", Value::Int(9_007_199_254_740_993)),
            ("#9223372036854775807", Value::Int(i64::MAX)),
            ("#9223372036854775808", Value::Float(9223372036854775808.0)),
            ("#0x7FFFFFFFFFFFFFFF", Value::Int(i64::MAX)),
            ("#(-0xFe)", Value::Int(-254)),
            ("#0o10", Value::Int(8)),
            ("#(+0b1001)", Value::Int(9)),
            ("#1.", Value::Float(1.0)),
            ("#1e4", Value::Float(10000.0)),
            ("#(-.9E+2)", Value::Float(-90.0)),
            ("#2.5e-1pt", Value::Length(Length::Pt(0.25))),
            ("#(-1em)", Value::Length(Length::Em(-1.0))),
            ("#1e1em", Value::Length(Length::Em(10.0))),
            ("#5e1%", Value::Percent(0.5)),
        ] {
            let (nodes, diags) = parse(src);
            assert!(diags.is_empty(), "{src}: {diags:?}");
            assert_eq!(nodes, [Node::Expr(Expr::Lit(value))], "{src}");
        }
    }

    #[test]
    fn invalid_and_unsupported_numbers_are_diagnosed() {
        for src in [
            "#-1",
            "#0x",
            "#0Xff",
            "#0b102",
            "#0o78",
            "#0x123z4",
            "#0xff%",
            "#0b1pt",
            "#0x8000000000000000",
            "#(-0x8000000000000000)",
            "#1e",
            "#1e+",
            "#.9E-",
            "#1e2e3",
            "#1e309",
            "#1e308in",
            "#3.8d",
        ] {
            assert!(!parse(src).1.is_empty(), "{src}");
        }
    }

    #[test]
    fn set_margin_dict() {
        // `margin: (x: 1in, top: 2cm)` -> Value::Dict of named pairs.
        let (n, d) = parse("#set page(margin: (x: 1in, top: 2cm))");
        assert!(d.is_empty());
        let Node::Expr(Expr::Set { args, .. }) = &n[0] else {
            panic!()
        };
        assert_eq!(args[0].name.as_deref(), Some("margin"));
        assert_eq!(
            args[0].value,
            Value::Dict(vec![
                ("x".into(), Value::Length(Length::Pt(72.0))),
                (
                    "top".into(),
                    Value::Length(Length::Pt(20.0 * (72.0 / 25.4)))
                ),
            ])
        );
    }

    #[test]
    fn import_include() {
        assert_eq!(
            nodes("#import \"lib.typ\" as cv"),
            vec![Node::Expr(Expr::Import {
                path: "lib.typ".into(),
                alias: Some("cv".into()),
                items: vec![],
                all: false,
            })]
        );
        assert_eq!(
            nodes("#import \"lib.typ\""),
            vec![Node::Expr(Expr::Import {
                path: "lib.typ".into(),
                alias: None,
                items: vec![],
                all: false,
            })]
        );
        assert_eq!(
            nodes("#import \"lib.typ\": a as alpha, b, c as delta"),
            vec![Node::Expr(Expr::Import {
                path: "lib.typ".into(),
                alias: None,
                items: vec![
                    ("a".into(), "alpha".into()),
                    ("b".into(), "b".into()),
                    ("c".into(), "delta".into())
                ],
                all: false,
            })]
        );
        assert_eq!(
            nodes("#import \"lib.typ\": *"),
            vec![Node::Expr(Expr::Import {
                path: "lib.typ".into(),
                alias: None,
                items: vec![],
                all: true,
            })]
        );
        assert_eq!(
            nodes("#import \"@preview/cetz:0.3.1\": canvas"),
            vec![Node::Expr(Expr::Import {
                path: "@preview/cetz:0.3.1".into(),
                alias: None,
                items: vec![("canvas".into(), "canvas".into())],
                all: false,
            })]
        );
        assert_eq!(
            nodes("#include \"ch.typ\""),
            vec![Node::Expr(Expr::Func {
                name: "include".into(),
                args: vec![Arg {
                    name: None,
                    value: Value::Str("ch.typ".into())
                }],
                content: None,
            })]
        );
    }

    #[test]
    fn ifs() {
        let (n, d) = parse("#if x [yes]");
        assert!(d.is_empty());
        assert_eq!(
            n,
            vec![Node::Expr(Expr::If {
                arms: vec![(
                    Cmp {
                        lhs: Rhs::Var("x".into()),
                        op: CmpOp::Truthy,
                        rhs: Rhs::Lit(Value::None),
                        negated: false,
                    },
                    vec![t("yes")],
                )],
                els: None,
            })]
        );

        let (n, d) = parse("#if a == 1 [x] else if not b [y] else [z]");
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::If { arms, els }) = &n[0] else {
            panic!("{n:?}")
        };
        assert_eq!(arms.len(), 2);
        assert_eq!(arms[0].0.op, CmpOp::Eq);
        assert_eq!(arms[0].0.rhs, Rhs::Lit(Value::Int(1)));
        assert!(arms[1].0.negated);
        assert_eq!(els.as_ref().unwrap()[0], t("z"));

        for (src, op) in [
            ("#if a != b [x]", CmpOp::Ne),
            ("#if a < b [x]", CmpOp::Lt),
            ("#if a <= b [x]", CmpOp::Le),
            ("#if a > b [x]", CmpOp::Gt),
            ("#if a >= b [x]", CmpOp::Ge),
        ] {
            let (n, d) = parse(src);
            assert!(d.is_empty(), "{src}: {d:?}");
            let Node::Expr(Expr::If { arms, .. }) = &n[0] else {
                panic!("{src}")
            };
            assert_eq!(arms[0].0.op, op, "{src}");
        }
    }

    #[test]
    fn conditional_rules_and_boolean_precedence() {
        let (n, d) = parse(
            "#if notable or n + 2 >= 3 and not url != none [yes]\n#set text(size: 10pt) if not (a or b) and c\n- next",
        );
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::If { arms, .. }) = &n[0] else {
            panic!("{n:?}")
        };
        let c = &arms[0].0;
        assert_eq!(c.op, CmpOp::Or);
        let (Rhs::Condition(a), Rhs::Condition(b)) = (&c.lhs, &c.rhs) else {
            panic!()
        };
        assert_eq!(a.op, CmpOp::Truthy);
        assert_eq!(a.lhs, Rhs::Var("notable".into()));
        assert_eq!(b.op, CmpOp::And);
        let (Rhs::Condition(l), Rhs::Condition(r)) = (&b.lhs, &b.rhs) else {
            panic!()
        };
        assert_eq!(l.op, CmpOp::Ge);
        assert!(matches!(
            l.lhs,
            Rhs::Bin {
                op: ArithOp::Add,
                ..
            }
        ));
        assert_eq!(r.op, CmpOp::Ne);
        assert!(r.negated);
        assert_eq!(r.rhs, Rhs::Lit(Value::None));

        assert_eq!(n[1], t(" "));
        let Node::Expr(Expr::Set {
            condition: Some(c), ..
        }) = &n[2]
        else {
            panic!("{n:?}")
        };
        assert_eq!(c.op, CmpOp::And);
        assert!(matches!(&c.lhs, Rhs::Condition(l) if l.negated && l.op == CmpOp::Or));
        assert!(matches!(&c.rhs, Rhs::Condition(r) if r.op == CmpOp::Truthy));
        assert!(matches!(n[3], Node::List { .. }));
    }

    #[test]
    fn fors() {
        let (n, d) = parse("#for x in xs [#x]");
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::For { vars, iter, body }) = &n[0] else {
            panic!("{n:?}")
        };
        assert_eq!(vars, &["x"]);
        assert_eq!(**iter, Rhs::Var("xs".into()));
        assert_eq!(*body, vec![Node::Expr(Expr::Var { name: "x".into() })]);

        let (n, d) = parse("#for (k, v) in dict [#k = #v]");
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::For { vars, .. }) = &n[0] else {
            panic!("{n:?}")
        };
        assert_eq!(vars, &["k", "v"]);

        // iterating an array literal
        let (n, d) = parse("#for x in (1, 2) [#x]");
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::For { iter, .. }) = &n[0] else {
            panic!("{n:?}")
        };
        assert_eq!(
            **iter,
            Rhs::Lit(Value::Array(vec![Value::Int(1), Value::Int(2)]))
        );
    }

    #[test]
    fn let_rhs_literals() {
        let (n, d) = parse(
            "#let n = 1 + 2\n#let a = (1, 2pt, \"s\")\n#let d = (k: 1)\n#let g = (5,)\n#let h = (5)\n#let f = m.x",
        );
        assert!(d.is_empty(), "{d:?}");
        let lets: Vec<&Rhs> = n
            .iter()
            .filter_map(|n| {
                if let Node::Expr(Expr::Let { value, .. }) = n {
                    Some(value)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(lets.len(), 6);
        let Rhs::Bin {
            op: ArithOp::Add, ..
        } = lets[0]
        else {
            panic!("{lets:?}")
        };
        let Rhs::Lit(Value::Array(v)) = lets[1] else {
            panic!("{lets:?}")
        };
        assert_eq!(v.len(), 3);
        let Rhs::Lit(Value::Dict(p)) = lets[2] else {
            panic!("{lets:?}")
        };
        assert_eq!(p, &[("k".into(), Value::Int(1))]);
        let Rhs::Lit(Value::Array(v)) = lets[3] else {
            panic!("{lets:?}")
        };
        assert_eq!(v, &[Value::Int(5)]);
        let Rhs::Lit(Value::Int(5)) = lets[4] else {
            panic!("{lets:?}")
        };
        assert_eq!(lets[5], &Rhs::Var("m.x".into()));
    }

    #[test]
    fn markup_bin() {
        let (n, d) = parse("#let a = 1\n#a + 2 end #(a + 2)");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(n[1], Node::Expr(Expr::Var { name: "a".into() }));
        assert_eq!(n[2], t(" + 2 end "));
        assert_eq!(
            n[3],
            Node::Expr(Expr::Bin {
                lhs: Box::new(Rhs::Var("a".into())),
                op: ArithOp::Add,
                rhs: Box::new(Rhs::Lit(Value::Int(2))),
            })
        );
    }

    #[test]
    fn function_parameters_spread_and_code() {
        let (n, d) = parse("#let wrap(body, size: 11pt, ..opts) = { let x = upper(body); text(size: size, ..opts)[#x] }\n#wrap[Work]");
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::Function { name, params, body }) = &n[0] else {
            panic!("{n:?}")
        };
        assert_eq!(name, "wrap");
        assert_eq!(
            params,
            &[
                Param::Pos(Pattern::Bind("body".into())),
                Param::Named("size".into(), Value::Length(Length::Pt(11.0))),
                Param::Pos(Pattern::Sink("opts".into())),
            ]
        );
        let Rhs::Code(code) = &**body else {
            panic!("{body:?}")
        };
        assert!(
            matches!(&code[0], Node::Expr(Expr::Let { value: Rhs::Call { name, .. }, .. }) if name == "upper")
        );
        let Node::Expr(Expr::Func { args, .. }) = &code[1] else {
            panic!("{code:?}")
        };
        assert_eq!(args[1].name.as_deref(), Some(".."));
        assert_eq!(
            args[1].value,
            Value::Expr(Box::new(Rhs::Var("opts".into())))
        );
        assert!(matches!(args[2].value, Value::Content(_)));
        assert!(
            matches!(&n[1], Node::Expr(Expr::Func { name, content: Some(_), .. }) if name == "wrap")
        );
    }

    #[test]
    fn show_rules() {
        let (n, d) = parse(
            r#"#show link: set text(fill: blue)
#show heading: it => upper(it.body)
#show: body => [BEGIN #body END]
#show: wrap.with(name: "Y")
#show: wrap"#,
        );
        assert!(d.is_empty(), "{d:?}");
        let rule = |i: usize, expected: Option<&str>| {
            let Node::Expr(Expr::Show {
                selector,
                level: None,
                transform,
            }) = &n[i]
            else {
                panic!("{n:?}")
            };
            assert_eq!(selector.as_deref(), expected);
            &**transform
        };
        assert!(
            matches!(rule(0, Some("link")), Expr::Set { target, args, condition: None } if target == "text"
            && args[0].value == Value::Expr(Box::new(Rhs::Var("blue".into()))))
        );
        let Expr::Function { name, params, body } = rule(1, Some("heading")) else {
            panic!()
        };
        assert!(name.is_empty());
        assert_eq!(params[0], Param::Pos(Pattern::Bind("it".into())));
        let Rhs::Call { name, args } = &**body else {
            panic!()
        };
        assert_eq!(name, "upper");
        assert_eq!(
            args[0].value,
            Value::Expr(Box::new(Rhs::Var("it.body".into())))
        );
        assert!(
            matches!(rule(2, None), Expr::Function { body, .. } if matches!(**body, Rhs::Lit(Value::Content(_))))
        );
        assert!(matches!(rule(3, None), Expr::Func { name, .. } if name == "wrap.with"));
        assert!(matches!(rule(4, None), Expr::Var { name } if name == "wrap"));

        let (n, d) = parse("#show heading.where(level: 2): it => [#smallcaps(it.body)]");
        assert!(d.is_empty(), "{d:?}");
        assert!(
            matches!(&n[0], Node::Expr(Expr::Show { selector: Some(s), level: Some(2), transform })
            if s == "heading" && matches!(**transform, Expr::Function { .. }))
        );
    }

    #[test]
    fn predicate_closures_and_chained_calls() {
        let src = r#"items.filter(x => x != none).join(" | ")"#;
        let (n, d) = parse(&format!("#let joined = {src}\n#{src}."));
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::Let { value, .. }) = &n[0] else {
            panic!()
        };
        let Rhs::Method {
            receiver,
            name,
            args,
        } = value
        else {
            panic!("{value:?}")
        };
        assert_eq!(name, "join");
        assert_eq!(args[0].value, Value::Str(" | ".into()));
        let Rhs::Call { name, args } = &**receiver else {
            panic!()
        };
        assert_eq!(name, "items.filter");
        let Value::Expr(f) = &args[0].value else {
            panic!()
        };
        let Rhs::Lambda { params, body } = &**f else {
            panic!()
        };
        assert_eq!(params, &[Param::Pos(Pattern::Bind("x".into()))]);
        let Rhs::Condition(c) = &**body else { panic!() };
        assert_eq!(c.lhs, Rhs::Var("x".into()));
        assert_eq!(c.op, CmpOp::Ne);
        assert_eq!(c.rhs, Rhs::Lit(Value::None));
        assert!(matches!(&n[1], Node::Expr(Expr::Lit(Value::Expr(v))) if **v == *value));
        assert_eq!(n[2], t("."));

        // The receiver's type (and therefore the available fields) is only
        // known at evaluation time. Don't treat the suffix as literal text.
        let (n, d) = parse("#items.filter(x => x).field");
        assert!(d.is_empty(), "{d:?}");
        let [Node::Expr(Expr::Lit(Value::Expr(rhs)))] = n.as_slice() else {
            panic!("{n:?}");
        };
        assert!(
            matches!(&**rhs, Rhs::Field { receiver, name } if name == "field"
            && matches!(&**receiver, Rhs::Call { name, .. } if name == "items.filter"))
        );
    }

    #[test]
    fn expression_arguments_and_trailing_content() {
        let (n, d) = parse("#mod.card(upper(title), gap: (n + 2) * 4pt, data: (id: n))[A][B]");
        assert!(d.is_empty(), "{d:?}");
        let Node::Expr(Expr::Func {
            name,
            args,
            content,
        }) = &n[0]
        else {
            panic!()
        };
        assert_eq!(name, "mod.card");
        assert!(
            matches!(&args[0].value, Value::Expr(r) if matches!(&**r, Rhs::Call { name, .. } if name == "upper"))
        );
        assert!(
            matches!(&args[1].value, Value::Expr(r) if matches!(&**r, Rhs::Bin { op: ArithOp::Mul, .. }))
        );
        assert_eq!(
            args[2].value,
            Value::Dict(vec![(
                "id".into(),
                Value::Expr(Box::new(Rhs::Var("n".into())))
            )])
        );
        assert_eq!(args[3].value, Value::Content(vec![t("A")]));
        assert_eq!(content, &Some(vec![t("B")]));

        for call in ["table", "grid"] {
            let (n, d) = parse(&format!("#{call}(columns: (auto, 1.5fr, 50%))[A][B][C]"));
            assert!(d.is_empty(), "{d:?}");
            let Node::Expr(Expr::Func {
                args,
                content: None,
                ..
            }) = &n[0]
            else {
                panic!()
            };
            assert_eq!(
                args[0].value,
                Value::Array(vec![Value::Auto, Value::Fraction(1.5), Value::Percent(0.5)])
            );
            assert_eq!(args.len(), 4);
            assert_eq!(args[3].value, Value::Content(vec![t("C")]));
        }
    }

    #[test]
    fn code_content_and_terminators() {
        let (n, d) = parse("#let π = 2;#π;#[OK]#{let n = 3\nn + 2 * π}");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(n[1], Node::Expr(Expr::Var { name: "π".into() }));
        assert_eq!(n[2], Node::Expr(Expr::Lit(Value::Content(vec![t("OK")]))));
        let Node::Expr(Expr::Lit(Value::Expr(r))) = &n[3] else {
            panic!()
        };
        let Rhs::Code(code) = &**r else { panic!() };
        assert!(matches!(
            &code[1],
            Node::Expr(Expr::Bin {
                op: ArithOp::Add,
                rhs,
                ..
            }) if matches!(**rhs, Rhs::Bin { op: ArithOp::Mul, .. })
        ));
        let (n, d) = parse("#let x = 1\n- list");
        assert!(d.is_empty(), "{d:?}");
        assert!(matches!(n[1], Node::List { .. }));
    }

    #[test]
    fn math_boundaries_and_recovery() {
        let (n, d) = parse("first $x^2$\n$\n (alpha + y) / 2\n$ end");
        assert!(d.is_empty(), "{d:?}");
        let equations: Vec<_> = n
            .iter()
            .filter_map(|node| match node {
                Node::Expr(Expr::Equation(eq)) => Some(eq.display),
                _ => None,
            })
            .collect();
        assert_eq!(equations, [false, true]);
        for source in [
            "$a_$",
            "$x^^2$",
            "$frac(a)$",
            "$x/$",
            "$a/b/c$",
            "$x+unknown(a)$",
            "$#x$",
            "$ x & = y $",
            "$x",
        ] {
            assert!(!parse(source).1.is_empty(), "{source}");
        }
        let deep = format!("${}x{}$", "(".repeat(1000), ")".repeat(1000));
        assert!(parse(&deep).1[0].message.contains("deeply"));
        let (n, d) = parse("$ mat(1,\n 2; 3) $ after");
        assert_eq!(d.len(), 1);
        assert_eq!(n, [t(" after")]);
    }

    #[test]
    fn context_preserves_markup_suffix_and_rejects_missing_or_deep_operands() {
        assert!(matches!(nodes("#context text.size + 2pt").as_slice(),
            [Node::Expr(Expr::Context(body)), Node::Text(t)] if t == " + 2pt"
                && matches!(body.as_slice(), [Node::Expr(Expr::Var {name})] if name == "text.size")));
        assert!(!parse("#context").1.is_empty());
        let deep = format!("#{}text.size", "context ".repeat(1000));
        assert!(parse(&deep).1[0].message.contains("deeply"));
    }

    #[test]
    fn not_implemented() {
        for (src, what) in [
            ("#while true {}", "while"),
            ("<lbl>", "labels"),
            ("@lbl", "references"),
            ("#show heading.where(level: n): upper", "dynamic selector"),
            (
                "#show heading.where(level: 2, other: true): upper",
                "multiple filters",
            ),
            (
                "$cancel(x, background: #true) + 1$",
                "unsupported math option",
            ),
        ] {
            let (n, d) = parse(src);
            assert!(n.is_empty(), "{src}: {n:?}");
            assert!(!d.is_empty(), "{src}");
            assert_eq!(d[0].severity, Severity::NotImplemented, "{src} ({what})");
        }
    }

    #[test]
    fn malformed_rules_and_chains_are_diagnosed() {
        for src in [
            "#set text(size: 9pt) if",
            "#set text(size: 9pt) if a and",
            "#set text(size: 9pt) if (a or)",
            "#show heading.where(level: 2, other:): upper",
            "#show heading.where(level: 0): upper",
            "#show heading.where(level: 256): upper",
            "#import \"x.typ\": a as",
            "#import \"x.typ\" as",
            "#import \"x.typ\": (a, b",
        ] {
            let (n, d) = parse(src);
            assert!(n.is_empty() && !d.is_empty(), "{src}: {n:?} {d:?}");
        }
        for src in [
            "#f(x => )",
            "#f((x, 3) => x)",
            "#f((..x, ..y) => x)",
            "#let (a, ..x, ..y) = (1, 2)",
            "#if a and or b [yes]",
            "#{a and}",
            "#{a ==}",
            "#let f() = { return 1 + }",
            "#let f() = { return if true }",
        ] {
            assert!(!parse(src).1.is_empty(), "{src}");
        }
        let lists: String = (0..100)
            .map(|i| format!("{}- x\n", " ".repeat(i)))
            .collect();
        for deep in [
            lists,
            format!("#f(){}", ".g()".repeat(2000)),
            format!("#let f = {}x", "x => ".repeat(2000)),
            format!("#if {}x [yes]", "x or ".repeat(2000)),
            format!("#let f() = {}1", "return ".repeat(2000)),
        ] {
            assert!(parse(&deep)
                .1
                .iter()
                .any(|d| d.message.contains("too deeply")));
        }
    }

    #[test]
    fn no_panics_on_malformed() {
        for src in [
            "",
            "#",
            "# ",
            "##",
            "#(",
            "#f(",
            "#f(x",
            "#f(x]",
            "#f(a: }",
            "#{;}",
            "#{let x = [a]",
            "#show: x =>",
            "#let f(x: , ..) = {}",
            "#let",
            "#let 1",
            "#let x",
            "#let x =",
            "#set",
            "#set x",
            "\"",
            "`",
            "```",
            "*",
            "_",
            "$",
            "<",
            "@",
            "\\",
            "/",
            "//",
            "/*",
            "[",
            "]",
            "-",
            "+",
            "=",
            "=======",
            "#f[#f[#f[x]",
            "((((",
            "*a _b `c",
            "#12.5.3",
            "#1xx",
            "a\\\r\nb",
            "- a\n- \n- c",
            "#strong[",
            "\u{1f600} *é_ \u{4e2d}\u{6587}",
        ] {
            let _ = parse(src);
        }
        // deep nesting stays bounded
        for (prefix, open, close) in [("", "#f[", "]"), ("#", "f(", ")"), ("#", "{", "}")] {
            let deep = format!("{prefix}{}a{}", open.repeat(2000), close.repeat(2000));
            assert!(parse(&deep)
                .1
                .iter()
                .any(|d| d.message.contains("too deeply")));
        }
    }
}
