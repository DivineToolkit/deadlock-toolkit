//! Random files and random edits, from a fixed seed: every edit must reparse to the tree the edit meant.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_kv1::{Block, Document, Encoding, New, Options, Value};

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

fn render(r: &mut Rng, pairs: &Tree, depth: usize, style: &Style, one_line: bool, out: &mut String) {
    let one_line = one_line || (depth > 0 && r.percent(15));
    let indent = style.indent.repeat(depth);
    for (key, cond, value) in pairs {
        if one_line {
            out.push(' ');
        } else {
            if r.percent(10) {
                out.push_str(&format!("{}{indent}// note", style.newline));
            }
            out.push_str(style.newline);
            out.push_str(&indent);
        }
        out.push_str(&token(r, key, style));
        let cond_text = cond.as_ref().map(|c| format!(" {c}"));
        match value {
            Node::Text(t) => {
                out.push_str(if r.percent(50) { "\t" } else { " " });
                out.push_str(&token(r, t, style));
                out.extend(cond_text);
            }
            Node::Block(b) => {
                out.extend(cond_text);
                if one_line {
                    out.push_str(" {");
                } else {
                    out.push_str(&format!("{}{indent}{{", style.newline));
                }
                render(r, b, depth + 1, style, one_line, out);
                if one_line {
                    out.push_str(" }");
                } else {
                    out.push_str(&format!("{}{indent}}}", style.newline));
                }
            }
        }
        if !one_line && r.percent(15) {
            out.push_str(" // trailing");
        }
    }
    if one_line && !pairs.is_empty() {
        out.push(' ');
    }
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

/// Bytes before and after that differ once the common start and end are taken off.
fn changed(before: &[u8], after: &[u8]) -> (usize, usize) {
    let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let room = before.len().min(after.len()) - start;
    let end = before.iter().rev().zip(after.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
    (before.len() - start - end, after.len() - start - end)
}

#[test]
fn random_edits_reparse_to_the_tree_they_meant() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    for round in 0..600 {
        let style = Style { newline: if r.percent(50) { "\n" } else { "\r\n" }, indent: if r.percent(50) { "\t" } else { "    " }, escapes: r.percent(80) };
        let options = Options::default().with_escapes(style.escapes);
        let mut tree = generate(&mut r, 0, &style);
        let mut src = String::new();
        render(&mut r, &tree, 0, &style, false, &mut src);
        if r.percent(50) {
            src.push_str(style.newline);
        }
        let bytes: Vec<u8> = match r.below(3) {
            0 => src.clone().into_bytes(),
            1 => [b"\xEF\xBB\xBF".as_slice(), src.as_bytes()].concat(),
            _ => [b"\xFF\xFE".to_vec(), src.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat(),
        };
        let mut doc = Document::parse_with(&bytes, options).unwrap();
        assert_eq!(extract(doc.root()), tree, "round {round}: {src:?}");
        assert_eq!(doc.to_bytes(), bytes);
        for _ in 0..4 {
            let before = doc.to_bytes();
            let path = random_block(&mut r, &tree);
            let pairs = tree_at(&mut tree, &path);
            let block = block_at(&mut doc, &path);
            let (op, mut grew, mut shrank) = (r.below(5), false, false);
            let what;
            match op {
                0 | 1 if !pairs.is_empty() => {
                    let (i, t) = (r.below(pairs.len()), text(&mut r, true));
                    let done = if op == 0 { block.pairs_mut()[i].set_text(&t) } else { block.pairs_mut()[i].set_raw(&t) };
                    what = format!("set {op} {i} {t:?} -> {done:?}");
                    if matches!(pairs[i].2, Node::Block(_)) {
                        assert!(done.is_err(), "{what}");
                    } else if done.is_ok() {
                        let now = block.pairs()[i].text().unwrap().into_owned();
                        assert!(op == 1 || now == t, "{what}");
                        pairs[i].2 = Node::Text(now);
                    } else {
                        assert!(!style.escapes || op == 1, "{what}");
                    }
                }
                2 | 3 => {
                    let i = if op == 3 { pairs.len() } else { r.below(pairs.len() + 1) };
                    let (key, value) = (text(&mut r, true), text(&mut r, true));
                    let as_block = r.percent(30);
                    let new = if as_block { New::Block } else { New::Text(&value) };
                    let done = block.insert(i, &key, new).map(|_| ());
                    what = format!("insert {i}/{} {key:?} {value:?} block {as_block} -> {done:?}", pairs.len());
                    if done.is_ok() {
                        pairs.insert(i, (key, None, if as_block { Node::Block(Vec::new()) } else { Node::Text(value) }));
                        grew = true;
                    } else {
                        assert!(!style.escapes && what.contains("\\\""), "{what}");
                    }
                }
                _ if !pairs.is_empty() => {
                    let i = r.below(pairs.len());
                    block.remove(i).unwrap();
                    pairs.remove(i);
                    what = format!("remove {i}");
                    shrank = true;
                }
                _ => continue,
            }
            let after = doc.to_bytes();
            let again = Document::parse_with(&after, options).unwrap_or_else(|e| panic!("round {round}: {e} after {what}\n{before:?}\n{after:?}"));
            assert_eq!(extract(again.root()), tree, "round {round}: {what}\n{before:?}\n{after:?}");
            assert_eq!(again.to_bytes(), after);
            if doc.encoding() != Encoding::Utf16Le {
                let (gone, added) = changed(&before, &after);
                assert!(!grew || gone == 0, "round {round}: {what} rewrote bytes\n{before:?}\n{after:?}");
                assert!(!shrank || added == 0, "round {round}: {what} added bytes\n{before:?}\n{after:?}");
            }
        }
    }
}
