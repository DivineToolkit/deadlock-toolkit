//! Tokens into pairs and blocks, as the engine reads them. Whitespace and comments go to the next key, or to the
//! block's end.

use crate::doc::{Block, Cond, Options, Pair, Token, Value, MAX_DEPTH_LIMIT};
use crate::error::{Error, Result};
use crate::lex::{line_at, token_at, Kind, Tok};

/// The top level of a file.
pub(crate) fn top(src: &[u8], options: Options) -> Result<Block> {
    Parser { src, pos: 0, options, spent: 0, max_heap: options.max_heap_bytes, max_depth: options.max_depth.min(MAX_DEPTH_LIMIT) }.block(0, None)
}

// Allocator bookkeeping and slack per owned byte string.
const ALLOC: u64 = 32;

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
    options: Options,
    /// Estimated heap built so far, and the most it may reach.
    spent: u64,
    max_heap: u64,
    max_depth: usize,
}

impl Parser<'_> {
    /// Whitespace and comments from here to the next other token.
    fn trivia(&mut self) -> Result<Vec<u8>> {
        let start = self.pos;
        while let Some(t) = self.peek()? {
            if !matches!(t.kind, Kind::Space | Kind::Comment) {
                break;
            }
            self.pos = t.end;
        }
        self.charge(self.pos - start)?;
        Ok(self.src[start..self.pos].to_vec())
    }

    /// Counts `len` bytes held in a new string; fails once the budget is gone.
    fn charge(&mut self, len: usize) -> Result<()> {
        let cost = if len == 0 { 0 } else { len as u64 + ALLOC };
        self.spend(cost)
    }

    fn spend(&mut self, cost: u64) -> Result<()> {
        self.spent = self.spent.saturating_add(cost);
        if self.spent > self.max_heap {
            return Err(Error::OverBudget { max: self.max_heap });
        }
        Ok(())
    }

    fn peek(&self) -> Result<Option<Tok>> {
        token_at(self.src, self.pos, self.options.escapes)
    }

    fn take(&mut self, t: Tok) -> Result<Vec<u8>> {
        self.charge(t.end - t.start)?;
        self.pos = t.end;
        Ok(self.src[t.start..t.end].to_vec())
    }

    fn token(&mut self, t: Tok) -> Result<Token> {
        Ok(Token { raw: self.take(t)?, escapes: self.options.escapes })
    }

    fn line(&self, at: usize) -> usize {
        line_at(self.src, at)
    }

    fn finish(&self, pairs: Vec<Pair>, end: Vec<u8>, top: bool) -> Block {
        Block { pairs, end, top, escapes: self.options.escapes }
    }

    /// Pairs up to the `}` of a block whose `{` is at byte `open`, or to the end of the text when `open` is `None`.
    fn block(&mut self, depth: usize, open: Option<usize>) -> Result<Block> {
        let mut pairs = Vec::new();
        loop {
            let lead = self.trivia()?;
            let Some(t) = self.peek()? else {
                return match open {
                    Some(at) => Err(Error::Unclosed { line: self.line(at), what: "a block" }),
                    None => Ok(self.finish(pairs, lead, true)),
                };
            };
            let found = match t.kind {
                Kind::Close if open.is_some() => {
                    self.pos = t.end;
                    return Ok(self.finish(pairs, lead, false));
                }
                Kind::Close => return Err(Error::StrayClose { line: self.line(t.start) }),
                Kind::Quoted | Kind::Bare => {
                    let key = self.token(t)?;
                    let pair = self.pair(lead, key, t.start, depth)?;
                    pairs.push(pair);
                    continue;
                }
                Kind::Open => "`{`",
                Kind::Equals => "`=`",
                Kind::Cond => "a condition",
                Kind::Space => "whitespace",
                Kind::Comment => "a comment",
            };
            return Err(Error::ExpectedKey { line: self.line(t.start), found });
        }
    }

    /// The rest of a pair after its key: `[cond]`, `=`, then the value, then `[cond]` after a text value.
    fn pair(&mut self, lead: Vec<u8>, key: Token, key_at: usize, depth: usize) -> Result<Pair> {
        let mut gap = self.trivia()?;
        let mut pre = None;
        if let Some(c) = self.peek()?.filter(|t| t.kind == Kind::Cond) {
            pre = Some(Cond { gap, raw: self.take(c)? });
            gap = self.trivia()?;
        }
        // `key = value` reads like `key value`; the `=` stays in the gap.
        if let Some(eq) = self.peek()?.filter(|t| t.kind == Kind::Equals) {
            gap.extend(self.take(eq)?);
            gap.extend(self.trivia()?);
        }
        // Lines are counted only for errors, so parsing stays linear.
        let missing = |p: &Self| Error::MissingValue { line: p.line(key_at) };
        let Some(t) = self.peek()? else { return Err(missing(self)) };
        let value = match t.kind {
            Kind::Quoted | Kind::Bare => Value::Text(self.token(t)?),
            Kind::Open => {
                if depth >= self.max_depth {
                    return Err(Error::TooDeep { line: self.line(t.start), max: self.max_depth });
                }
                self.pos = t.end;
                Value::Block(self.block(depth + 1, Some(t.start))?)
            }
            _ => return Err(missing(self)),
        };
        let mut post = None;
        if matches!(value, Value::Text(_)) {
            // A condition may follow a text value; anything else belongs to the next pair.
            let before = self.pos;
            let cgap = self.trivia()?;
            match self.peek()? {
                Some(c) if c.kind == Kind::Cond => post = Some(Cond { gap: cgap, raw: self.take(c)? }),
                _ => self.pos = before,
            }
        }
        self.spend(2 * size_of::<Pair>() as u64)?;
        Ok(Pair { lead, key, pre, gap, value, post })
    }
}
