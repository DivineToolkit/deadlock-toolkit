//! Value checks for the properties traced in `panorama.dll` (partial).
//!
//! A property's parser is slot 6 of its `CStyleProperty*` class. When it returns false the engine logs `Invalid
//! value for property '%s': %s` and drops that one declaration; the rest of the stylesheet loads (`sub_1801671F0`).
//! What fails a whole stylesheet is at the token level ([`super::Sheet::scan`]) and a define replacement that
//! errors. Most parsers read only what they need from the start of the value and ignore the rest
//! (`100px junk` is a width); the checks here do the same, so they accept exactly what the engine accepts for the
//! value kinds below and answer [`Check::Unchecked`] for everything else.

/// What [`check_value`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Check {
    /// The engine's parser takes it.
    Valid,
    /// The engine's parser refuses it: the declaration is dropped with a warning.
    Invalid(&'static str),
    /// A property or value form the crate does not check.
    Unchecked,
}

/// The named colours `panorama.dll` knows (`off_1804D03A0`, 149, sorted; case ignored).
pub const COLOR_NAMES: [&str; 149] = [
    "aliceblue",
    "antiquewhite",
    "aqua",
    "aquamarine",
    "azure",
    "beige",
    "bisque",
    "black",
    "blanchedalmond",
    "blue",
    "blueviolet",
    "brown",
    "burlywood",
    "cadetblue",
    "chartreuse",
    "chocolate",
    "coral",
    "cornflowerblue",
    "cornsilk",
    "crimson",
    "cyan",
    "darkblue",
    "darkcyan",
    "darkgoldenrod",
    "darkgray",
    "darkgreen",
    "darkgrey",
    "darkkhaki",
    "darkmagenta",
    "darkolivegreen",
    "darkorange",
    "darkorchid",
    "darkred",
    "darksalmon",
    "darkseagreen",
    "darkslateblue",
    "darkslategray",
    "darkslategrey",
    "darkturquoise",
    "darkviolet",
    "deeppink",
    "deepskyblue",
    "dimgray",
    "dimgrey",
    "dodgerblue",
    "firebrick",
    "floralwhite",
    "forestgreen",
    "fuchsia",
    "gainsboro",
    "ghostwhite",
    "gold",
    "goldenrod",
    "gray",
    "green",
    "greenyellow",
    "grey",
    "honeydew",
    "hotpink",
    "indianred",
    "indigo",
    "ivory",
    "khaki",
    "lavender",
    "lavenderblush",
    "lawngreen",
    "lemonchiffon",
    "lightblue",
    "lightcoral",
    "lightcyan",
    "lightgoldenrodyellow",
    "lightgray",
    "lightgreen",
    "lightgrey",
    "lightpink",
    "lightsalmon",
    "lightseagreen",
    "lightskyblue",
    "lightslategray",
    "lightslategrey",
    "lightsteelblue",
    "lightyellow",
    "lime",
    "limegreen",
    "linen",
    "magenta",
    "maroon",
    "mediumaquamarine",
    "mediumblue",
    "mediumorchid",
    "mediumpurple",
    "mediumseagreen",
    "mediumslateblue",
    "mediumspringgreen",
    "mediumturquoise",
    "mediumvioletred",
    "midnightblue",
    "mintcream",
    "mistyrose",
    "moccasin",
    "navajowhite",
    "navy",
    "oldlace",
    "olive",
    "olivedrab",
    "orange",
    "orangered",
    "orchid",
    "palegoldenrod",
    "palegreen",
    "paleturquoise",
    "palevioletred",
    "papayawhip",
    "peachpuff",
    "peru",
    "pink",
    "plum",
    "powderblue",
    "purple",
    "rebeccapurple",
    "red",
    "rosybrown",
    "royalblue",
    "saddlebrown",
    "salmon",
    "sandybrown",
    "seagreen",
    "seashell",
    "sienna",
    "silver",
    "skyblue",
    "slateblue",
    "slategray",
    "slategrey",
    "snow",
    "springgreen",
    "steelblue",
    "tan",
    "teal",
    "thistle",
    "tomato",
    "transparent",
    "turquoise",
    "violet",
    "wheat",
    "white",
    "whitesmoke",
    "yellow",
    "yellowgreen",
];

fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b' ')
}

fn skip(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_ascii() && is_space(c as u8))
}

// Up to the first byte of `stops` (`V_strcspn`).
fn cspn<'a>(s: &'a str, stops: &[u8]) -> (&'a str, &'a str) {
    let n = s.bytes().position(|b| stops.contains(&b)).unwrap_or(s.len());
    s.split_at(n)
}

fn starts_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

// `-`, then digits with at most one `.` (`sub_18014CDB0`'s test; an empty rest passes).
fn numeric(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    s.bytes().all(|b| b.is_ascii_digit() || b == b'.') && s.bytes().filter(|&b| b == b'.').count() <= 1
}

/// A number token (`sub_18014CDB0`): up to ` ,);`, at most 31 bytes, not empty.
fn number(s: &str) -> Option<&str> {
    let (tok, rest) = cspn(skip(s), b" ,);");
    (!tok.is_empty() && tok.len() <= 31 && numeric(tok)).then_some(rest)
}

/// A length (`sub_18014D730`): `<n>%`, `<n>px` or `0`.
fn length(s: &str) -> Option<&str> {
    let (tok, rest) = cspn(skip(s), b" ,);");
    let ok = |n: &str| !n.is_empty() && n.len() <= 31 && numeric(n);
    let fits = tok.strip_suffix('%').is_some_and(ok) || tok.strip_suffix("px").is_some_and(ok) || tok == "0";
    fits.then_some(rest)
}

fn call<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let s = skip(s);
    if !starts_ci(s, name) {
        return None;
    }
    skip(&s[name.len()..]).strip_prefix('(')
}

/// A size (`sub_18014D330`): a length, `fill-parent-flow( <n> )`, `fit-children`, `height-percentage(..)`,
/// `width-percentage(..)`. `Some(kind)` names the form that matched.
fn size(s: &str) -> Option<&'static str> {
    if length(s).is_some() {
        return Some("length");
    }
    let t = skip(s);
    if starts_ci(t, "fill-parent-flow") {
        let rest = call(t, "fill-parent-flow")?;
        return skip(number(rest)?).starts_with(')').then_some("fill-parent-flow");
    }
    if starts_ci(t, "fit-children") {
        return Some("fit-children");
    }
    // The engine accepts these once the `(` is there, whatever follows.
    for name in ["height-percentage", "width-percentage"] {
        if starts_ci(t, name) {
            return call(t, name).map(|_| name);
        }
    }
    None
}

/// A colour (`sub_18014BAB0`): `none`, `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(r, g, b)`, `rgba(r, g, b, a)`
/// with `a` at most 1, or a name of [`COLOR_NAMES`]. `hsv-transform(..)` and `opacity-transform(..)` are not
/// checked (`None` inside).
fn color(s: &str) -> Result<Option<&str>, ()> {
    let s = skip(s);
    if starts_ci(s, "none") {
        let next = s.as_bytes().get(4).copied().unwrap_or(0);
        if next <= b',' || next >= b'{' || b"./:;<=>?@[]^_`".contains(&next) {
            return Ok(Some(&s[4..]));
        }
    }
    if let Some(hex) = s.strip_prefix('#') {
        let (tok, rest) = cspn(hex, b" ,;)");
        return if matches!(tok.len(), 3 | 4 | 6 | 8) && tok.bytes().all(|b| b.is_ascii_hexdigit()) { Ok(Some(rest)) } else { Err(()) };
    }
    if starts_ci(s, "rgb") {
        let alpha = s.as_bytes().get(3) == Some(&b'a');
        let mut rest = skip(&s[if alpha { 4 } else { 3 }..]).strip_prefix('(').ok_or(())?;
        for i in 0..if alpha { 4 } else { 3 } {
            if i > 0 {
                rest = skip(rest).strip_prefix(',').ok_or(())?;
            }
            let at = skip(rest);
            rest = number(at).ok_or(())?;
            if i == 3 && cspn(at, b" ,);").0.parse::<f32>().unwrap_or(0.0) > 1.0 {
                return Err(());
            }
        }
        return skip(rest).strip_prefix(')').map(Some).ok_or(());
    }
    if starts_ci(s, "hsv-transform") || starts_ci(s, "opacity-transform") {
        return Ok(None);
    }
    let (tok, rest) = cspn(s, b" ,)(;");
    if tok.len() < 64 && COLOR_NAMES.binary_search(&tok.to_ascii_lowercase().as_str()).is_ok() {
        Ok(Some(rest))
    } else {
        Err(())
    }
}

/// A fill brush list (`sub_180149270` / `sub_180149640`): brushes split by `,`, each a colour, `transparent` or a
/// `gradient(..)` (not checked).
fn brushes(s: &str) -> Check {
    let mut rest = s;
    loop {
        let t = skip(rest);
        if t.eq_ignore_ascii_case("transparent") {
            return Check::Valid;
        }
        if starts_ci(t, "gradient") {
            return Check::Unchecked;
        }
        match color(t) {
            Ok(Some(r)) => match skip(r).strip_prefix(',') {
                Some(next) => rest = next,
                None => return Check::Valid,
            },
            Ok(None) => return Check::Unchecked,
            Err(()) => return Check::Invalid("not a colour"),
        }
    }
}

fn keyword(value: &str, words: &[&str]) -> Check {
    if words.iter().any(|w| value.eq_ignore_ascii_case(w)) {
        Check::Valid
    } else {
        Check::Invalid("not one of the property's keywords")
    }
}

fn first_word(value: &str, words: &[&str]) -> Check {
    let (tok, _) = cspn(skip(value), b" ,)(;");
    if tok.len() < 128 && words.iter().any(|w| tok.eq_ignore_ascii_case(w)) {
        Check::Valid
    } else {
        Check::Invalid("not one of the property's keywords")
    }
}

fn valid_if(ok: bool, why: &'static str) -> Check {
    if ok {
        Check::Valid
    } else {
        Check::Invalid(why)
    }
}

/// The engine's buffer for a declaration value, and for an `@define` value.
pub const VALUE_CAP: usize = 4096;
pub const DEFINE_CAP: usize = 1024;

/// A define replacement that does not fit the engine's buffer: the engine drops the whole stylesheet (`An error
/// occurred while replacing defines`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the define replacement does not fit the engine's buffer")]
pub struct Overflow;

/// A define name byte: `[-0-9A-Za-z_]` (`0x43FFFFFF01FF9` from `-`).
pub fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// The words of `value` a define could replace, in order.
pub fn words(value: &str) -> impl Iterator<Item = &str> {
    let b = value.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < b.len() && !is_word(b[at]) {
            at += 1;
        }
        let start = at;
        while at < b.len() && is_word(b[at]) {
            at += 1;
        }
        (at > start).then(|| &value[start..at])
    })
}

/// One pass of define replacement over `value` with one style's defines, as `sub_180166F70` runs it: a word
/// starts at a word byte ([`is_word`]) that does not follow one (`#` does not stop it, so `#fff` can match `fff`),
/// the whole word must be a define's name (case counts), one `&` after it is dropped (`offBlack&aa` is the colour
/// with that alpha), and the inserted text is not read again. Before each replacement the current length plus the
/// define's value must stay under `cap` ([`VALUE_CAP`], [`DEFINE_CAP`]).
pub fn substitute<'a>(value: &str, cap: usize, define: impl Fn(&str) -> Option<&'a str>) -> Result<String, Overflow> {
    let mut out = value.to_owned();
    let mut at = 0;
    let mut after_word = false;
    while let Some(&c) = out.as_bytes().get(at) {
        let word = is_word(c);
        if word && !after_word {
            let b = out.as_bytes();
            let end = b[at..].iter().position(|&x| !is_word(x)).map_or(b.len(), |n| at + n);
            if let Some(v) = define(&out[at..end]) {
                if out.len() + v.len() > cap.saturating_sub(1) {
                    return Err(Overflow);
                }
                let cut = if b.get(end) == Some(&b'&') { end + 1 } else { end };
                out.replace_range(at..cut, v);
                at += v.len();
                after_word = true;
                continue;
            }
        }
        after_word = word;
        at += 1;
    }
    Ok(out)
}

/// Whether the engine's parser takes `value` (trimmed) for `property` (case ignored). Covered: `width`,
/// `height`, `min-`/`max-width`/`height`, `margin`, `padding` and their sides, `visibility`, `flow-children`,
/// `horizontal-align`, `vertical-align`, `text-align`, `opacity`, `brightness`, `saturation`, `z-index`, `color`,
/// `background-color`, `wash-color`, and the `url(..)` form of `background-image`. Anything else is
/// [`Check::Unchecked`]. `@define` names must be substituted first ([`substitute`]).
pub fn check_value(property: &str, value: &str) -> Check {
    let v = value.trim_matches(|c: char| c.is_ascii() && is_space(c as u8));
    let p = property.to_ascii_lowercase();
    match p.as_str() {
        "width" => match size(v) {
            Some("width-percentage") => Check::Invalid("width cannot be a width-percentage"),
            s => valid_if(s.is_some(), "not a size"),
        },
        "height" => match size(v) {
            Some("height-percentage") => Check::Invalid("height cannot be a height-percentage"),
            s => valid_if(s.is_some(), "not a size"),
        },
        "max-width" | "max-height" => match size(v) {
            Some("fit-children") => Check::Invalid("a maximum cannot be fit-children"),
            s => valid_if(s.is_some(), "not a size"),
        },
        "min-width" | "min-height" => valid_if(size(v).is_some(), "not a size"),
        "margin" | "padding" => valid_if(length(v).is_some(), "not a length"),
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            valid_if(length(v).is_some(), "not a length")
        }
        "visibility" => keyword(v, &["visible", "collapse"]),
        "flow-children" => keyword(v, &["none", "down", "right", "up", "left", "down-wrap", "down-wrap-left", "right-wrap", "up-wrap", "left-wrap"]),
        "horizontal-align" => first_word(v, &["left", "center", "middle", "right", "center_nopixelsnap"]),
        "vertical-align" => first_word(v, &["top", "center", "middle", "bottom", "center_nopixelsnap"]),
        // The engine looks for these words anywhere in the value.
        "text-align" => {
            let l = v.to_ascii_lowercase();
            valid_if(["left", "center", "right", "justify"].iter().any(|w| l.contains(w)), "names no alignment")
        }
        "opacity" | "brightness" | "saturation" | "z-index" => valid_if(number(v).is_some(), "not a number"),
        "color" | "background-color" => brushes(v),
        "wash-color" => {
            if v.eq_ignore_ascii_case("transparent") || v.eq_ignore_ascii_case("none") {
                return Check::Valid;
            }
            match color(v) {
                Ok(Some(_)) => Check::Valid,
                Ok(None) => Check::Unchecked,
                Err(()) => Check::Invalid("not a colour"),
            }
        }
        "background-image" if starts_ci(v, "url") => url(v),
        _ => Check::Unchecked,
    }
}

/// `url(..)` as `sub_18014C760` reads it: an optional `"` or `'` that must be closed (by either quote), else the
/// text up to a space or `)`.
pub(crate) fn url(v: &str) -> Check {
    let Some(inner) = call(v, "url") else { return Check::Invalid("not url(..)") };
    let inner = skip(inner);
    match inner.as_bytes().first() {
        Some(b'"' | b'\'') => valid_if(inner[1..].contains(['"', '\'']), "an unclosed quote"),
        _ => Check::Valid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_as_the_engine_reads_them() {
        for ok in ["#fff", "#00000020", "#0000", "rgb(73, 211, 115)", "rgba(0,0,0,0.5)", "white", "Transparent", "none", "red junk", "#abc,x"] {
            assert_eq!(check_value("wash-color", ok), Check::Valid, "{ok}");
        }
        for bad in ["#ff", "#ggg", "rgb(1, 2)", "rgba(0, 0, 0, 2)", "bleu", "rgb 1,2,3", "nonered", "RGBA(0,0,0,0.5)"] {
            assert!(matches!(check_value("wash-color", bad), Check::Invalid(_)), "{bad}");
        }
        assert_eq!(check_value("background-color", "#fff, red"), Check::Valid);
        assert_eq!(check_value("background-color", "gradient( linear, 0% 0%, 0% 100%, from( #fff ), to( #000 ) )"), Check::Unchecked);
        assert!(matches!(check_value("color", "#fff, bleu"), Check::Invalid(_)));
        assert!(COLOR_NAMES.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn defines_are_substituted_as_the_engine_does() {
        let d = |n: &str| match n {
            "offBlack" => Some("#101010"),
            "size" => Some("big"),
            "big" => Some("12px"),
            "fff" => Some("red"),
            "5" => Some("6px"),
            "a" => Some("a a"),
            "aa" => Some("zz"),
            "e" => Some(""),
            _ => None,
        };
        let s = |v| substitute(v, VALUE_CAP, d).unwrap();
        assert_eq!(s("offBlack&aa"), "#101010aa");
        assert_eq!(s("2px solid offBlack"), "2px solid #101010");
        // One pass: inserted text is not read again.
        assert_eq!(s("size"), "big");
        // `#` does not stop a word; digits and `-` are word bytes; case counts.
        assert_eq!(s("#fff"), "#red");
        assert_eq!(s("5 x5 5-a"), "6px x5 5-a");
        assert_eq!(s("x-offBlack OffBlack offBlack2"), "x-offBlack OffBlack offBlack2");
        assert_eq!(s("(offBlack),offBlack.5"), "(#101010),#101010.6px");
        // A word right after a replacement is not a word start; an empty value removes the word.
        assert_eq!(s("a&aa"), "a aaa");
        assert_eq!(s("e x"), " x");
        // A define that names itself does not grow.
        assert_eq!(s("a"), "a a");
        assert_eq!(check_value("wash-color", &s("offBlack&aa")), Check::Valid);
        // The buffer: the current length plus the value must stay under the cap.
        assert_eq!(substitute("size", 8, d), Ok("big".to_owned()));
        assert_eq!(substitute("size", 8, |_| Some("1234")), Err(Overflow));
        assert_eq!(substitute("ab", 8, |_| Some("1234")), Ok("1234".to_owned()));
    }

    #[test]
    fn sizes_and_keywords() {
        for ok in ["100%", "10px", "0", "-4.5px", "fit-children", "fill-parent-flow( 1 )", "height-percentage( 50% )", "10px junk"] {
            assert_eq!(check_value("width", ok), Check::Valid, "{ok}");
        }
        for bad in ["5", "px", "10 px", "auto", "fill-parent-flow(x)", "1.2.3px"] {
            assert!(matches!(check_value("width", bad), Check::Invalid(_)), "{bad}");
        }
        assert!(matches!(check_value("width", "width-percentage( 50% )"), Check::Invalid(_)));
        assert!(matches!(check_value("max-height", "fit-children"), Check::Invalid(_)));
        assert_eq!(check_value("margin", "4px 0px 2px 0px"), Check::Valid);
        assert_eq!(check_value("visibility", "Collapse"), Check::Valid);
        assert!(matches!(check_value("visibility", "hidden"), Check::Invalid(_)));
        assert_eq!(check_value("vertical-align", "middle"), Check::Valid);
        assert!(matches!(check_value("horizontal-align", "top"), Check::Invalid(_)));
        assert_eq!(check_value("text-align", "centered"), Check::Valid);
        assert!(matches!(check_value("opacity", "half"), Check::Invalid(_)));
        assert_eq!(check_value("z-index", "-2"), Check::Valid);
        assert_eq!(check_value("background-image", "url(\"s2r://a.vsvg\")"), Check::Valid);
        assert!(matches!(check_value("background-image", "url(\"s2r://a.vsvg)"), Check::Invalid(_)));
        assert_eq!(check_value("transform", "anything"), Check::Unchecked);
    }
}
