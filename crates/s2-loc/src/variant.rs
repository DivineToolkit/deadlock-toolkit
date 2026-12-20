//! The checks the localizer runs on a stored value: gender and plural variants written `#|m,2|#text`.

use crate::file::{Flags, Locfail};
use crate::lang::Lang;

/// One `#|...|#` header at `at`: where the text after it starts, its gender code and whether it has a count.
fn header(s: &[u8], at: usize) -> (usize, u8, bool) {
    let c = |i: usize| s.get(i).copied().unwrap_or(0);
    let (mut gender, mut plural) = (0, false);
    if c(at) != b'#' || c(at + 1) != b'|' {
        return (at, gender, plural);
    }
    let mut p = at + 2;
    if c(p) == b'#' {
        return (at + 3, gender, plural);
    }
    if c(p) == b'|' && c(p + 1) == b'#' {
        return (at + 4, gender, plural);
    }
    if c(p) != b'|' {
        loop {
            let mut item = Vec::new();
            loop {
                let b = c(p);
                if !(0x20..=0x7E).contains(&b) {
                    return (p, gender, plural);
                }
                if b == b',' {
                    p += 1;
                    break;
                }
                if b == b'|' {
                    break;
                }
                item.push(b);
                p += 1;
            }
            if item.first().is_some_and(u8::is_ascii_digit) {
                plural |= std::str::from_utf8(&item).ok().and_then(|t| t.parse::<u32>().ok()).is_some_and(|n| n <= 0x7FFF_FFFF);
            } else if let Some(g) = [&b"m"[..], b"f", b"n", b"c", b"mp", b"ma", b"mi"].iter().position(|g| *g == item.as_slice()) {
                gender = g as u8 + 1;
            }
            if c(p) == b'|' {
                break;
            }
        }
    }
    p += 1 + usize::from(c(p + 1) == b'#');
    (p, gender, plural)
}

fn find(s: &[u8], from: usize) -> Option<usize> {
    s.get(from..)?.windows(2).position(|w| w == b"#|").map(|i| from + i)
}

/// What the localizer logs as `LOCFAIL` for a value: the value is kept, but the file reports failure.
pub(crate) fn check(value: &[u8], flags: Flags, lang: Lang, out: &mut Vec<Locfail>) {
    if find(value, 0).is_none() {
        if flags.n && lang.has_genders() {
            out.push(Locfail::NoGender);
        }
        return;
    }
    let mut first = 0;
    let mut parts = 0;
    let (mut at, mut gender, mut plural) = header(value, 0);
    if at < value.len() {
        loop {
            parts += 1;
            if gender == 0 {
                if flags.n && lang.has_genders() {
                    out.push(Locfail::VariantNoGender);
                }
            } else {
                let class = lang.genders[usize::from(gender)];
                if class == 0 {
                    out.push(Locfail::BadGender);
                }
                if !flags.n {
                    out.push(Locfail::VariantsWithoutGender);
                } else if first == 0 {
                    first = class;
                } else if first != class {
                    out.push(Locfail::MixedGenders);
                }
            }
            if plural && !flags.l {
                out.push(Locfail::PluralWithoutL);
            }
            let Some(mut next) = find(value, at) else { break };
            if value.get(next + 2) == Some(&b'#') {
                next += 3;
            }
            (at, gender, plural) = header(value, next);
            if at >= value.len() {
                break;
            }
        }
    }
    if lang.english && parts > 1 {
        out.push(Locfail::Parts);
    }
    if (flags.n || flags.l) && flags.f {
        out.push(Locfail::FWithOthers);
    }
    if lang.english && !(flags.f || flags.n || flags.l) {
        out.push(Locfail::NoFlags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        assert_eq!(header(b"#|m|#X", 0), (5, 1, false));
        assert_eq!(header(b"#|mp,3|#X", 0), (8, 5, true));
        assert_eq!(header(b"#|ma|#X", 0), (6, 6, false));
        assert_eq!(header(b"#|fa|#X", 0), (6, 0, false));
        assert_eq!(header(b"#|#X", 0), (3, 0, false));
        assert_eq!(header(b"#||#X", 0), (4, 0, false));
        assert_eq!(header(b"X", 0), (0, 0, false));
        assert_eq!(header(b"#|m\x01", 0), (3, 0, false));
        assert_eq!(header(b"#|m|X", 0), (4, 1, false));
    }
}
