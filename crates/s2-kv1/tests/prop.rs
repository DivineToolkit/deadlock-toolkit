//! Random files and random edits, from a fixed seed: every edit must reparse to the tree the edit meant, and change
//! only the bytes it names.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_kv1::{Block, Document, EditError, Encoding, New, Options, Value};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn percent(&mut self, p: u64) -> bool {
        self.next() % 100 < p
    }
}

/// What a block holds: key, condition and value of each pair.
type Tree = Vec<(String, Option<String>, Node)>;

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Text(String),
    Block(Tree),
}

struct Style {
    newline: &'static str,
    indent: &'static str,
    escapes: bool,
}

fn text(r: &mut Rng, escapes: bool) -> String {
    let alphabet: &[&str] = if escapes {
        &["a", "b", " ", "\"", "\\", "\n", "\t", "\r", "{", "}", "[", "]", "=", "/", "é", "\u{1f600}", "?", "'"]
    } else {
        &["a", "b", " ", "\\", "\n", "\t", "{", "}", "[", "]", "=", "/", "é"]
    };
    let len = r.below(5);
    (0..len).map(|_| alphabet[r.below(alphabet.len())]).collect()
}

fn quote(t: &str, escapes: bool) -> String {
    if !escapes {
        return format!("\"{t}\"");
    }
    let mut out = String::from("\"");
    for c in t.chars() {
        match c {
            '\\' => out += "\\\\",
            '"' => out += "\\\"",
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            '\r' => out += "\\r",
            c => out.push(c),
        }
    }
    out + "\""
}

fn token(r: &mut Rng, t: &str, style: &Style) -> String {
    let bare = !t.is_empty() && !t.starts_with("//") && t.bytes().all(|b| b.is_ascii_alphanumeric());
    if bare && r.percent(30) {
        t.to_owned()
    } else {
        quote(t, style.escapes)
    }
}

fn generate(r: &mut Rng, depth: usize, style: &Style) -> Tree {
    let n = r.below(if depth == 0 { 3 } else { 5 });
    (0..n)
        .map(|_| {
            let key = text(r, style.escapes);
            let cond = r.percent(10).then(|| "[$WIN32]".to_owned());
            let value = if depth < 3 && r.percent(35) { Node::Block(generate(r, depth + 1, style)) } else { Node::Text(text(r, style.escapes)) };
            (key, cond, value)
        })
        .collect()
}

/// Where a pair sits in the generated text: the whole pair, its value token, and for a block its head and closing brace.
#[derive(Debug, Clone, Default)]
struct Lay {
    start: usize,
    value: (usize, usize),
    head_end: usize,
    close: usize,
    end: usize,
    block: bool,
    kids: Vec<Lay>,
}

/// A trailing comment, sometimes continued onto more lines by a backslash.
fn comment(r: &mut Rng, style: &Style, indent: &str) -> String {
    match r.below(4) {
        0 => " // continued\\\n".to_owned() + &format!("{indent}more y 2"),
        1 => " // empty\\\n".to_owned(),
        2 => format!(" // twice\\\n{indent}and {{ }}\\\n{indent}then\"k\" \"v\""),
        _ => format!(" // trailing{}", if style.escapes { " {" } else { "" }),
    }
}

fn render(r: &mut Rng, pairs: &Tree, depth: usize, style: &Style, one_line: bool, out: &mut String) -> Vec<Lay> {
    let one_line = one_line || (depth > 0 && r.percent(15));
    let indent = style.indent.repeat(depth);
    let mut lays = Vec::new();
    for (key, cond, value) in pairs {
        if one_line {
            out.push(' ');
        } else {
            if r.percent(10) {
                let note = if r.percent(30) { format!("// note\\\n{indent}more") } else { "// note".to_owned() };
                out.push_str(&format!("{}{indent}{note}", style.newline));
            }
            out.push_str(style.newline);
            out.push_str(&indent);
        }
        let mut lay = Lay { start: out.len(), ..Lay::default() };
        out.push_str(&token(r, key, style));
        let cond_text = cond.as_ref().map(|c| format!(" {c}"));
        match value {
            Node::Text(t) => {
                out.push_str(if r.percent(50) { "\t" } else { " " });
                lay.value.0 = out.len();
                out.push_str(&token(r, t, style));
                lay.value.1 = out.len();
                out.extend(cond_text);
            }
            Node::Block(b) => {
                lay.block = true;
                out.extend(cond_text);
                if one_line {
                    out.push_str(" {");
                } else {
                    out.push_str(&format!("{}{indent}{{", style.newline));
                }
                lay.head_end = out.len();
                lay.kids = render(r, b, depth + 1, style, one_line, out);
                if one_line {
                    out.push(' ');
                } else {
                    out.push_str(&format!("{}{indent}", style.newline));
                }
                lay.close = out.len();
                out.push('}');
            }
        }
        if !one_line && r.percent(25) {
            out.push_str(&comment(r, style, &indent));
        }
        lay.end = out.len();
        lays.push(lay);
    }
    if one_line && !pairs.is_empty() {
        out.push(' ');
    }
    lays
}

fn extract(b: &Block) -> Tree {
    b.iter()
        .map(|p| {
            let value = match p.value() {
                Value::Text(t) => Node::Text(t.text().into_owned()),
                Value::Block(b) => Node::Block(extract(b)),
            };
            (p.key().into_owned(), p.condition().map(|c| c.into_owned()), value)
        })
        .collect()
}

fn tree_at<'a>(mut tree: &'a mut Tree, path: &[usize]) -> &'a mut Tree {
    for &i in path {
        tree = match &mut tree[i].2 {
            Node::Block(b) => b,
            Node::Text(_) => unreachable!("the path names blocks"),
        };
    }
    tree
}

fn block_at<'a>(doc: &'a mut Document, path: &[usize]) -> &'a mut Block {
    let mut block = doc.root_mut();
    for &i in path {
        block = block.pairs_mut()[i].block_mut().unwrap();
    }
    block
}

fn random_block(r: &mut Rng, tree: &Tree) -> Vec<usize> {
    let mut path = Vec::new();
    let mut cur = tree;
    loop {
        let blocks: Vec<usize> = (0..cur.len()).filter(|&i| matches!(cur[i].2, Node::Block(_))).collect();
        if blocks.is_empty() || r.percent(40) {
            return path;
        }
        let i = blocks[r.below(blocks.len())];
        path.push(i);
        let Node::Block(b) = &cur[i].2 else { unreachable!("filtered to blocks") };
        cur = b;
    }
}

fn edit_text(r: &mut Rng) -> String {
    let t = text(r, true);
    match r.below(12) {
        0 => format!("{t}\0"),
        1 => format!("\0{t}"),
        _ => t,
    }
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Set(usize),
    Insert,
    Remove(usize),
    Refused,
    Skipped,
}

/// One random edit of the block at `path`, applied to the document and to the expected tree.
fn step(r: &mut Rng, doc: &mut Document, tree: &mut Tree, path: &[usize], escapes: bool) -> (String, Kind) {
    let pairs = tree_at(tree, path);
    let block = block_at(doc, path);
    let op = r.below(5);
    match op {
        0 | 1 if !pairs.is_empty() => {
            let (i, t) = (r.below(pairs.len()), edit_text(r));
            let done = if op == 0 { block.pairs_mut()[i].set_text(&t) } else { block.pairs_mut()[i].set_raw(&t) };
            let what = format!("set {op} {i} {t:?} -> {done:?}");
            if matches!(pairs[i].2, Node::Block(_)) {
                assert!(done.is_err(), "{what}");
                (what, Kind::Refused)
            } else if t.contains('\0') {
                assert!(matches!(done, Err(EditError::Nul(_))), "{what}");
                (what, Kind::Refused)
            } else if done.is_ok() {
                let now = block.pairs()[i].text().unwrap().into_owned();
                assert!(op == 1 || now == t, "{what}");
                pairs[i].2 = Node::Text(now);
                (what, Kind::Set(i))
            } else {
                assert!(!escapes || op == 1, "{what}");
                (what, Kind::Refused)
            }
        }
        2 | 3 => {
            let i = if op == 3 { pairs.len() } else { r.below(pairs.len() + 1) };
            let (key, value) = (edit_text(r), edit_text(r));
            let as_block = r.percent(30);
            let new = if as_block { New::Block } else { New::Text(&value) };
            let done = block.insert(i, &key, new).map(|_| ());
            let what = format!("insert {i}/{} {key:?} {value:?} block {as_block} -> {done:?}", pairs.len());
            if key.contains('\0') || (!as_block && value.contains('\0')) {
                // Without escapes a quote in the key is refused first.
                assert!(matches!(done, Err(EditError::Nul(_))) || (!escapes && matches!(done, Err(EditError::Unquotable(_)))), "{what}");
                (what, Kind::Refused)
            } else if done.is_ok() {
                pairs.insert(i, (key, None, if as_block { Node::Block(Vec::new()) } else { Node::Text(value) }));
                (what, Kind::Insert)
            } else {
                assert!(!escapes && what.contains("\\\""), "{what}");
                (what, Kind::Refused)
            }
        }
        _ if !pairs.is_empty() => {
            let i = r.below(pairs.len());
            block.remove(i).unwrap();
            pairs.remove(i);
            (format!("remove {i}"), Kind::Remove(i))
        }
        _ => (String::new(), Kind::Skipped),
    }
}

/// The text of the file, without its byte order mark, whatever the encoding.
fn view(doc: &Document) -> Vec<u8> {
    let bytes = doc.to_bytes();
    match doc.encoding() {
        Encoding::Utf8Bom => bytes[3..].to_vec(),
        Encoding::Utf16Le => {
            let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
            String::from_utf16(&units).unwrap().into_bytes()
        }
        _ => bytes,
    }
}

/// Lengths of the common start and the common end of two texts.
fn common(before: &[u8], after: &[u8]) -> (usize, usize) {
    let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let end = before.iter().rev().zip(after.iter().rev()).take_while(|(a, b)| a == b).count();
    (start, end)
}

fn lays_at<'a>(mut lays: &'a mut Vec<Lay>, path: &[usize]) -> &'a mut Vec<Lay> {
    for &i in path {
        lays = &mut lays[i].kids;
    }
    lays
}

/// Byte ranges that keep their pairs' own text and trailing comments: no edit may land inside one.
fn kept(lays: &[Lay], out: &mut Vec<(usize, usize)>) {
    for l in lays {
        if l.block {
            out.push((l.start, l.head_end));
            kept(&l.kids, out);
            out.push((l.close, l.end));
        } else {
            out.push((l.start, l.end));
        }
    }
}

/// Everything before the edited span and after it is as it was, and every other pair keeps its own text and comment.
fn check_bytes(what: &str, kind: Kind, before: &[u8], after: &[u8], mut lays: Vec<Lay>, path: &[usize]) {
    let (start, end) = common(before, after);
    let say = |msg: &str| format!("{what}: {msg}\n{:?}\n{:?}", String::from_utf8_lossy(before), String::from_utf8_lossy(after));
    match kind {
        Kind::Refused => assert_eq!(before, after, "{}", say("a refused edit changed the text")),
        Kind::Set(i) => {
            let value = lays_at(&mut lays, path)[i].value;
            let end = end.min(before.len().min(after.len()) - start);
            if before != after {
                assert!(start >= value.0 && before.len() - end <= value.1, "{}", say("more than the value token changed"));
            }
        }
        Kind::Insert => {
            assert!(after.len() > before.len(), "{}", say("nothing was added"));
            let (lo, hi) = (before.len().saturating_sub(end), start.min(before.len()));
            assert!(lo <= hi, "{}", say("not one added run"));
            let mut keep = Vec::new();
            kept(&lays, &mut keep);
            assert!((lo..=hi).any(|q| keep.iter().all(|&(s, e)| !(s < q && q < e))), "{}", say("the run landed inside a pair or its comment"));
        }
        Kind::Remove(i) => {
            assert!(after.len() < before.len(), "{}", say("nothing was removed"));
            let gone = lays_at(&mut lays, path).remove(i);
            let (lo, hi) = (after.len().saturating_sub(end), start.min(after.len()));
            assert!(lo <= hi, "{}", say("not one removed run"));
            let d = before.len() - after.len();
            let mut keep = Vec::new();
            kept(&lays, &mut keep);
            let fits = |q: usize| q <= gone.start && q + d >= gone.end && keep.iter().all(|&(s, e)| q + d <= s || q >= e);
            assert!((lo..=hi).any(fits), "{}", say("the run is not the pair with its comment, or it took another pair's text"));
        }
        Kind::Skipped => {}
    }
}

#[test]
fn random_edits_reparse_to_the_tree_they_meant() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    for round in 0..1500 {
        let style = Style { newline: if r.percent(50) { "\n" } else { "\r\n" }, indent: if r.percent(50) { "\t" } else { "    " }, escapes: r.percent(80) };
        let options = Options::default().with_escapes(style.escapes);
        let tree = generate(&mut r, 0, &style);
        let mut src = String::new();
        let lays = render(&mut r, &tree, 0, &style, false, &mut src);
        if r.percent(50) {
            src.push_str(style.newline);
        }
        let bytes: Vec<u8> = match r.below(3) {
            0 => src.clone().into_bytes(),
            1 => [b"\xEF\xBB\xBF".as_slice(), src.as_bytes()].concat(),
            _ => [b"\xFF\xFE".to_vec(), src.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat(),
        };
        let fresh = Document::parse_with(&bytes, options).unwrap();
        assert_eq!(extract(fresh.root()), tree, "round {round}: {src:?}");
        assert_eq!(fresh.to_bytes(), bytes);
        assert_eq!(view(&fresh), src.as_bytes());
        // Single edits on the freshly read file, with every byte accounted for.
        for _ in 0..3 {
            let (mut doc, mut tree) = (Document::parse_with(&bytes, options).unwrap(), tree.clone());
            let path = random_block(&mut r, &tree);
            let (what, kind) = step(&mut r, &mut doc, &mut tree, &path, style.escapes);
            let after = view(&doc);
            check_bytes(&format!("round {round}: {what}"), kind, src.as_bytes(), &after, lays.clone(), &path);
            let again = Document::parse_with(&doc.to_bytes(), options).unwrap_or_else(|e| panic!("round {round}: {e} after {what}\n{src:?}\n{after:?}"));
            assert_eq!(extract(again.root()), tree, "round {round}: {what}\n{src:?}\n{after:?}");
        }
        // Edits one after another.
        let (mut doc, mut tree) = (fresh, tree);
        for _ in 0..4 {
            let before = doc.to_bytes();
            let path = random_block(&mut r, &tree);
            let (what, kind) = step(&mut r, &mut doc, &mut tree, &path, style.escapes);
            if matches!(kind, Kind::Skipped) {
                continue;
            }
            let after = doc.to_bytes();
            let again = Document::parse_with(&after, options).unwrap_or_else(|e| panic!("round {round}: {e} after {what}\n{before:?}\n{after:?}"));
            assert_eq!(extract(again.root()), tree, "round {round}: {what}\n{before:?}\n{after:?}");
            assert_eq!(again.to_bytes(), after);
            if matches!(kind, Kind::Refused) {
                assert_eq!(before, after, "round {round}: {what}");
            }
        }
    }
}
