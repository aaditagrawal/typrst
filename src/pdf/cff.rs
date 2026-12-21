//! Name-keyed OpenType CFF1. PDF Type1C addresses glyphs by PostScript
//! name, not GID. Resolve the actual charset rather than assuming that
//! every face calls e.g. U+2192 `arrowright` (Latin Modern uses `uni2192`).
use crate::fontdb::{i16be, u16be, u32be};
use std::sync::LazyLock;

/// Read an INDEX, including its variable-width, one-based offset array.
fn index<'a>(data: &mut &'a [u8]) -> Option<Vec<&'a [u8]>> {
    let count = u16be(data, 0)? as usize;
    if count == 0 {
        *data = &data[2..];
        return Some(Vec::new());
    }
    let size = *data.get(2)? as usize;
    if !(1..=4).contains(&size) {
        return None;
    }
    let start = 3 + (count + 1) * size;
    let offsets = data.get(3..start)?.chunks_exact(size);
    let bytes = &data[start..];
    let mut entries = Vec::with_capacity(count);
    let mut prev = 0;
    for (i, raw) in offsets.enumerate() {
        let off = raw.iter().fold(0usize, |v, b| v * 256 + *b as usize);
        let end = off.checked_sub(1)?;
        if i != 0 {
            entries.push(bytes.get(prev..end)?);
        } else if end != 0 {
            return None;
        }
        prev = end;
    }
    *data = &bytes[prev..];
    Some(entries)
}

/// Walk DICT tokens, not raw bytes: the ROS escape sequence can also
/// occur inside an operand. We only need the single-integer operators.
fn top_dict(dict: &[u8]) -> Result<(usize, usize), &'static str> {
    const INVALID: &str = "invalid CFF1 Top DICT";
    let mut charset = 0;
    let mut charstrings = None;
    let mut operand = None;
    let mut i = 0;
    while i < dict.len() {
        let b = dict[i];
        i += 1;
        operand = match b {
            28 => {
                let n = i16be(dict, i).ok_or(INVALID)?;
                i += 2;
                usize::try_from(n).ok()
            }
            29 => {
                let n = u32be(dict, i).ok_or(INVALID)?;
                i += 4;
                usize::try_from(n as i32).ok()
            }
            30 => {
                loop {
                    let pair = *dict.get(i).ok_or(INVALID)?;
                    i += 1;
                    if pair & 15 == 15 || pair >> 4 == 15 {
                        break;
                    }
                }
                None
            }
            32..=246 => b.checked_sub(139).map(usize::from),
            247..=254 => {
                let low = *dict.get(i).ok_or(INVALID)? as usize;
                i += 1;
                (b <= 250).then_some((b as usize - 247) * 256 + low + 108)
            }
            0..=21 => {
                match b {
                    12 => {
                        let op = *dict.get(i).ok_or(INVALID)?;
                        i += 1;
                        match op {
                            30..=38 => return Err("CID-keyed CFF1 is unsupported"),
                            6 if operand != Some(2) => {
                                return Err("unsupported CFF CharstringType")
                            }
                            20 => return Err("synthetic CFF fonts are unsupported"),
                            _ => {}
                        }
                    }
                    15 => charset = operand.ok_or(INVALID)?,
                    17 => charstrings = Some(operand.ok_or(INVALID)?),
                    _ => {}
                }
                None
            }
            _ => return Err(INVALID),
        };
    }
    Ok((charset, charstrings.ok_or(INVALID)?))
}

pub(super) fn glyph_names<'a>(
    program: &'a [u8],
    ps_name: &str,
    count: usize,
) -> Result<Vec<&'a [u8]>, &'static str> {
    if !matches!(program, [1, 0, 4..=255, 1..=4, ..]) {
        return Err("expected a CFF1 font");
    }
    let mut data = program
        .get(program[2] as usize..)
        .ok_or("invalid CFF1 header")?;
    let names = index(&mut data).ok_or("invalid CFF1 Name INDEX")?;
    let top = index(&mut data).ok_or("invalid CFF1 Top DICT INDEX")?;
    let [dict] = top.as_slice() else {
        return Err("expected one CFF1 Top DICT");
    };
    let (charset, charstrings) = top_dict(dict)?;
    if names != [ps_name.as_bytes()] {
        return Err("invalid or mismatched CFF1 font name");
    }
    let strings = index(&mut data).ok_or("invalid CFF1 String INDEX")?;
    index(&mut data).ok_or("invalid CFF1 Global Subr INDEX")?;
    let outlines = program.get(charstrings..).and_then(|mut s| index(&mut s));
    if !outlines.is_some_and(|v| v.len() == count && v.iter().all(|s| !s.is_empty())) {
        return Err("invalid CFF1 CharStrings or glyph count");
    }

    const INVALID: &str = "invalid CFF1 charset";
    if charset == 0 && count <= 229 {
        // Predefined ISOAdobe charset: GID = SID.
        return Ok(STANDARD[..count].to_vec());
    }
    if charset <= 2 {
        return Err("unsupported predefined CFF1 charset");
    }
    let format = *program.get(charset).ok_or(INVALID)?;
    let mut i = charset + 1;
    let mut names = Vec::with_capacity(count);
    names.push(STANDARD[0]);
    while names.len() < count {
        let first = u16be(program, i).ok_or(INVALID)?;
        i += 2;
        let left = match format {
            0 => 0,
            1 => *program.get(i).ok_or(INVALID)? as u16,
            2 => u16be(program, i).ok_or(INVALID)?,
            _ => return Err(INVALID),
        };
        i += format as usize;
        if first == 0 || left as usize >= count - names.len() {
            return Err(INVALID);
        }
        for sid in first..=first.checked_add(left).ok_or(INVALID)? {
            let sid = sid as usize;
            let name = if sid < STANDARD.len() {
                STANDARD[sid]
            } else {
                *strings.get(sid - STANDARD.len()).ok_or(INVALID)?
            };
            names.push(name);
        }
    }
    Ok(names)
}

// Adobe Technical Note #5176, Appendix A: the first 391 SIDs are
// implicit. Only the remaining strings are stored in the String INDEX.
static STANDARD: LazyLock<Vec<&[u8]>> = LazyLock::new(|| {
    ".notdef space exclam quotedbl numbersign dollar percent ampersand quoteright parenleft
    parenright asterisk plus comma hyphen period slash zero one two three four five six seven
    eight nine colon semicolon less equal greater question at A B C D E F G H I J K L M N O P Q R
    S T U V W X Y Z bracketleft backslash bracketright asciicircum underscore quoteleft a b c d
    e f g h i j k l m n o p q r s t u v w x y z braceleft bar braceright asciitilde exclamdown
    cent sterling fraction yen florin section currency quotesingle quotedblleft guillemotleft
    guilsinglleft guilsinglright fi fl endash dagger daggerdbl periodcentered paragraph bullet
    quotesinglbase quotedblbase quotedblright guillemotright ellipsis perthousand questiondown
    grave acute circumflex tilde macron breve dotaccent dieresis ring cedilla hungarumlaut ogonek
    caron emdash AE ordfeminine Lslash Oslash OE ordmasculine ae dotlessi lslash oslash oe
    germandbls onesuperior logicalnot mu trademark Eth onehalf plusminus Thorn onequarter divide
    brokenbar degree thorn threequarters twosuperior registered minus eth multiply threesuperior
    copyright Aacute Acircumflex Adieresis Agrave Aring Atilde Ccedilla Eacute Ecircumflex
    Edieresis Egrave Iacute Icircumflex Idieresis Igrave Ntilde Oacute Ocircumflex Odieresis
    Ograve Otilde Scaron Uacute Ucircumflex Udieresis Ugrave Yacute Ydieresis Zcaron aacute
    acircumflex adieresis agrave aring atilde ccedilla eacute ecircumflex edieresis egrave
    iacute icircumflex idieresis igrave ntilde oacute ocircumflex odieresis ograve otilde scaron
    uacute ucircumflex udieresis ugrave yacute ydieresis zcaron exclamsmall Hungarumlautsmall
    dollaroldstyle dollarsuperior ampersandsmall Acutesmall parenleftsuperior parenrightsuperior
    twodotenleader onedotenleader zerooldstyle oneoldstyle twooldstyle threeoldstyle fouroldstyle
    fiveoldstyle sixoldstyle sevenoldstyle eightoldstyle nineoldstyle commasuperior
    threequartersemdash periodsuperior questionsmall asuperior bsuperior centsuperior dsuperior
    esuperior isuperior lsuperior msuperior nsuperior osuperior rsuperior ssuperior tsuperior ff
    ffi ffl parenleftinferior parenrightinferior Circumflexsmall hyphensuperior Gravesmall Asmall
    Bsmall Csmall Dsmall Esmall Fsmall Gsmall Hsmall Ismall Jsmall Ksmall Lsmall Msmall Nsmall
    Osmall Psmall Qsmall Rsmall Ssmall Tsmall Usmall Vsmall Wsmall Xsmall Ysmall Zsmall
    colonmonetary onefitted rupiah Tildesmall exclamdownsmall centoldstyle Lslashsmall Scaronsmall
    Zcaronsmall Dieresissmall Brevesmall Caronsmall Dotaccentsmall Macronsmall figuredash
    hypheninferior Ogoneksmall Ringsmall Cedillasmall questiondownsmall oneeighth threeeighths
    fiveeighths seveneighths onethird twothirds zerosuperior foursuperior fivesuperior sixsuperior
    sevensuperior eightsuperior ninesuperior zeroinferior oneinferior twoinferior threeinferior
    fourinferior fiveinferior sixinferior seveninferior eightinferior nineinferior centinferior
    dollarinferior periodinferior commainferior Agravesmall Aacutesmall Acircumflexsmall
    Atildesmall Adieresissmall Aringsmall AEsmall Ccedillasmall Egravesmall Eacutesmall
    Ecircumflexsmall Edieresissmall Igravesmall Iacutesmall Icircumflexsmall Idieresissmall
    Ethsmall Ntildesmall Ogravesmall Oacutesmall Ocircumflexsmall Otildesmall Odieresissmall
    OEsmall Oslashsmall Ugravesmall Uacutesmall Ucircumflexsmall Udieresissmall Yacutesmall
    Thornsmall Ydieresissmall 001.000 001.001 001.002 001.003 Black Bold Book Light Medium Regular
    Roman Semibold"
        .split_ascii_whitespace()
        .map(str::as_bytes)
        .collect()
});
