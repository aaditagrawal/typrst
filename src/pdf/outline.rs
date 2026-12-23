use super::{push_escaped, push_num, push_uint, reference};
use crate::ir::Page;

/// PDF text strings use PDFDocEncoding or UTF-16BE with a byte-order mark.
pub(super) fn text(out: &mut Vec<u8>, value: &str) {
    out.push(b'(');
    if value.is_ascii() {
        for b in value.bytes() {
            push_escaped(out, b);
        }
    } else {
        for unit in std::iter::once(0xfeff).chain(value.encode_utf16()) {
            for b in unit.to_be_bytes() {
                push_escaped(out, b);
            }
        }
    }
    out.push(b')');
}

#[derive(Default)]
struct Entry<'a> {
    level: u8,
    title: &'a str,
    page: usize,
    y: f64,
    parent: usize,
    first: usize,
    last: usize,
    prev: usize,
    next: usize,
    descendants: usize,
}

/// Entry zero is the outline root. A heading belongs to the nearest
/// preceding shallower heading, even when a document skips a level.
pub(super) fn write(
    pages: &[Page],
    out: &mut Vec<u8>,
    root: usize,
    begin: &mut impl FnMut(&mut Vec<u8>, usize),
) {
    let mut tree = Vec::with_capacity(1 + pages.iter().map(|p| p.bookmarks.len()).sum::<usize>());
    tree.push(Entry::default());
    let mut parent = 0;
    for (i, page) in pages.iter().enumerate() {
        for mark in &page.bookmarks {
            while parent != 0 && tree[parent].level >= mark.level {
                parent = tree[parent].parent;
            }
            // Even a hidden sibling ends the preceding branch. Its children
            // attach to the closest remaining visible ancestor.
            let Some(title) = &mark.title else { continue };
            let id = tree.len();
            let prev = tree[parent].last;
            if prev != 0 {
                tree[prev].next = id;
            } else {
                tree[parent].first = id;
            }
            tree[parent].last = id;
            tree.push(Entry {
                level: mark.level,
                title,
                page: 3 + 2 * i,
                y: page.height - mark.y,
                parent,
                prev,
                ..Entry::default()
            });
            parent = id;
        }
    }
    for i in (1..tree.len()).rev() {
        let parent = tree[i].parent;
        tree[parent].descendants += tree[i].descendants + 1;
    }
    for (i, node) in tree.iter().enumerate() {
        begin(out, root + i);
        if i == 0 {
            out.extend_from_slice(b"<< /Type /Outlines");
        } else {
            out.extend_from_slice(b"<< /Title ");
            text(out, node.title);
            out.extend_from_slice(b" /Parent ");
            reference(out, root + node.parent);
            out.extend_from_slice(b" /Dest [");
            reference(out, node.page);
            out.extend_from_slice(b" /FitH ");
            push_num(out, node.y);
            out.push(b']');
        }
        for (name, index) in [
            (" /Prev ", node.prev),
            (" /Next ", node.next),
            (" /First ", node.first),
            (" /Last ", node.last),
        ] {
            if index != 0 {
                out.extend_from_slice(name.as_bytes());
                reference(out, root + index);
            }
        }
        if node.descendants != 0 {
            out.extend_from_slice(b" /Count ");
            push_uint(out, node.descendants as u64);
        }
        out.extend_from_slice(b" >>\nendobj\n");
    }
}
