//! Typst 0.15.1's deterministic blind text. The two ASCII corpora are from
//! https://github.com/mgeisler/lipsum/tree/0.9.1/src (MIT, see lorem/LICENSE).

use std::cell::RefCell;
use std::sync::LazyLock;

pub(super) fn generate(n: usize) -> String {
    if n == 0 {
        return String::new();
    }

    // Calls start at the same point, even inside loops. Keep a bounded,
    // unpunctuated prefix so shorter requests can reuse longer ones too.
    thread_local! {
        static PREFIX: RefCell<Prefix> = RefCell::default();
    }
    let mut text = if n <= 16_384 {
        PREFIX.with_borrow_mut(|prefix| {
            while prefix.ends.len() < n {
                prefix.stream.append(&mut prefix.text);
                prefix.ends.push(prefix.text.len());
            }
            let end = prefix.ends[n - 1];
            let mut out = String::with_capacity(end + 1);
            out.push_str(&prefix.text[..end]);
            out
        })
    } else {
        let mut stream = Stream::default();
        let mut out = String::with_capacity(n * 7);
        for _ in 0..n {
            stream.append(&mut out);
        }
        out
    };
    if !text.ends_with(['.', '!', '?']) {
        text.truncate(
            text.trim_end_matches(|c: char| c.is_ascii_punctuation())
                .len(),
        );
        text.push('.');
    }
    text
}

#[derive(Default)]
struct Prefix {
    stream: Stream,
    text: String,
    ends: Vec<usize>,
}

#[derive(Default)]
struct Stream {
    state: usize,
    capitalize: bool,
    rng: Random,
}

impl Stream {
    fn append(&mut self, out: &mut String) {
        loop {
            let word = CHAIN[self.state].word();
            let mut i = CHAIN[self.state].first as usize;
            if CHAIN[i].count == 0 {
                // Keep the first word of the terminal pair, not the new pair.
                i = self.restart();
            }
            for _ in 0..self.rng.index(CHAIN[i].count as usize) {
                i = CHAIN[i].next as usize;
            }
            self.state = i + 1;

            if !out.is_empty() {
                out.push(' ');
            }
            if word == "--" {
                out.push('–');
                continue;
            }
            let start = out.len();
            out.push_str(word);
            if self.capitalize {
                out[start..start + 1].make_ascii_uppercase();
            }
            self.capitalize = word.ends_with(['.', '!', '?']);
            return;
        }
    }

    // lipsum picks a uniformly random rank in the lexicographically sorted
    // list of unique pairs. Restarts are rare, so select just that rank
    // within its initial-letter group rather than sorting the whole corpus.
    fn restart(&mut self) -> usize {
        static GROUPS: LazyLock<[Vec<usize>; 128]> = LazyLock::new(|| {
            let mut groups = std::array::from_fn(|_| Vec::new());
            for (i, entry) in CHAIN.iter().enumerate() {
                if entry.count > 0 {
                    groups[CORPUS.as_bytes()[entry.start as usize] as usize].push(i);
                }
            }
            groups
        });
        let mut rank = self.rng.index(GROUPS.iter().map(Vec::len).sum());
        for group in GROUPS.iter() {
            if rank < group.len() {
                let mut keys = group.clone();
                let (_, key, _) = keys
                    .select_nth_unstable_by_key(rank, |&i| (CHAIN[i].word(), CHAIN[i + 1].word()));
                return *key;
            }
            rank -= group.len();
        }
        unreachable!()
    }
}

const CORPUS: &str = concat!(
    include_str!("lorem/lorem-ipsum.txt"),
    include_str!("lorem/liber-primus.txt")
);
const INTRO_WORDS: usize = 69;
const WORDS: usize = INTRO_WORDS + 7200;

// Every occurrence of (a, b) contributes one possible transition to (b, c).
// Link equal pairs in corpus order at compile time: no runtime hashing,
// per-pair allocations or training cost for short documents.
#[derive(Clone, Copy)]
struct Entry {
    start: u16,
    end: u16,
    first: u16,
    next: u16,
    count: u16,
}

impl Entry {
    fn word(self) -> &'static str {
        &CORPUS[self.start as usize..self.end as usize]
    }

    const fn same_word(self, other: Self) -> bool {
        let bytes = CORPUS.as_bytes();
        let mut a = self.start;
        let mut b = other.start;
        while a < self.end && b < other.end && bytes[a as usize] == bytes[b as usize] {
            a += 1;
            b += 1;
        }
        a == self.end && b == other.end
    }
}

static CHAIN: [Entry; WORDS] = {
    let bytes = CORPUS.as_bytes();
    assert!(bytes.len() < u16::MAX as usize);
    let mut entries = [Entry {
        start: 0,
        end: 0,
        first: 0,
        next: 0,
        count: 0,
    }; WORDS];
    let mut tails = [usize::MAX; 16_384];
    let (mut i, mut pos) = (0, 0);
    let mut previous = 0u32;
    while i < WORDS {
        while bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        entries[i].first = i as u16;
        entries[i].start = pos as u16;
        let mut hash = 0u32;
        while !bytes[pos].is_ascii_whitespace() {
            hash = hash.wrapping_mul(31).wrapping_add(bytes[pos] as u32);
            pos += 1;
        }
        entries[i].end = pos as u16;
        // Train on the two texts independently; the last pair in each
        // has no successor, and no transition straddles their boundary.
        if i > 0 && i + 1 < WORDS && i + 1 != INTRO_WORDS && i != INTRO_WORDS {
            let pair = i - 1;
            let mut slot = (previous.wrapping_mul(31) ^ hash) as usize % tails.len();
            while tails[slot] != usize::MAX {
                let last = tails[slot];
                if entries[last].same_word(entries[pair]) && entries[last + 1].same_word(entries[i])
                {
                    entries[last].next = pair as u16;
                    entries[pair].first = entries[last].first;
                    break;
                }
                slot = (slot + 1) % tails.len();
            }
            tails[slot] = pair;
            entries[entries[pair].first as usize].count += 1;
        }
        previous = hash;
        i += 1;
    }
    entries
};

// lipsum 0.9.1 uses ChaCha20Rng::seed_from_u64(97). The eight key words
// below are rand_core 0.6.4's expansion of that fixed seed.
#[derive(Default)]
struct Random {
    block: [u32; 16],
    offset: usize,
}

impl Random {
    // rand 0.8's SliceRandom::choose uses 32-bit multiply-and-reject
    // sampling. Even a single successor consumes random words.
    fn index(&mut self, n: usize) -> usize {
        let n = n as u32;
        let limit = n << n.leading_zeros();
        loop {
            let i = self.offset % 16;
            if i == 0 {
                self.refill((self.offset / 16) as u32);
            }
            self.offset += 1;
            let product = self.block[i] as u64 * n as u64;
            if (product as u32) < limit {
                return (product >> 32) as usize;
            }
        }
    }

    fn refill(&mut self, counter: u32) {
        #[inline(always)]
        fn quarter(x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
            x[a] = x[a].wrapping_add(x[b]);
            x[d] = (x[d] ^ x[a]).rotate_left(16);
            x[c] = x[c].wrapping_add(x[d]);
            x[b] = (x[b] ^ x[c]).rotate_left(12);
            x[a] = x[a].wrapping_add(x[b]);
            x[d] = (x[d] ^ x[a]).rotate_left(8);
            x[c] = x[c].wrapping_add(x[d]);
            x[b] = (x[b] ^ x[c]).rotate_left(7);
        }

        #[rustfmt::skip]
        let initial = [
            0x61707865, 0x3320646e, 0x79622d32, 0x6b206574,
            0x020f70ba, 0x63e4dbaf, 0xce1c46c3, 0x918eb9d7,
            0x12e3437f, 0x11f63dac, 0x49c719ea, 0x74be5a67,
            counter, 0, 0, 0,
        ];
        let mut x = initial;
        for _ in 0..10 {
            quarter(&mut x, 0, 4, 8, 12);
            quarter(&mut x, 1, 5, 9, 13);
            quarter(&mut x, 2, 6, 10, 14);
            quarter(&mut x, 3, 7, 11, 15);
            quarter(&mut x, 0, 5, 10, 15);
            quarter(&mut x, 1, 6, 11, 12);
            quarter(&mut x, 2, 7, 8, 13);
            quarter(&mut x, 3, 4, 9, 14);
        }
        for i in 0..16 {
            self.block[i] = initial[i].wrapping_add(x[i]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::generate;

    #[test]
    fn typst_word_boundaries() {
        assert_eq!(generate(0), "");
        assert_eq!(generate(1), "Lorem.");
        assert_eq!(generate(5), "Lorem ipsum dolor sit amet.");
        assert_eq!(generate(6), "Lorem ipsum dolor sit amet, consectetur.");
        assert!(generate(22).ends_with("magnam aliquam quaerat voluptatem. Ut."));
        assert!(generate(133).ends_with("saluto: 'chaere."));
        assert!(generate(194).ends_with("consecutus? – Laudem."));
        assert!(generate(193).ends_with("consecutus?"));
        assert!(generate(958).ends_with("viam!"));
    }

    #[test]
    fn typst_long_sequence() {
        let text = generate(4000);
        assert_eq!(text.len(), 27_302);
        assert_eq!(text.matches('–').count(), 22);
        assert!(text.ends_with("si loqui posset. Conclusum est enim in vita."));
        assert!(generate(1422).ends_with("ante hoc tempus numquam est dici. Graece."));
        assert!(generate(16_385).ends_with("de materia disseruerunt, vim et causam efficiendi."));
    }
}
