//! Dynamic expressions (`m_dynamicParams`, `m_dynamicTextureParams`): the bytecode `materialsystem2`'s interpreter
//! (`sub_18009CB50`) runs, decoded into ops and encoded back byte for byte, with a readable text form.
//!
//! A blob is a run of ops, each an opcode byte and its operands (little-endian). Jump targets are byte offsets
//! from the blob's start. The interpreter stops at op `00` or at the end of the blob.

use std::fmt::{self, Write as _};

mod eval;

pub use eval::{
    evaluate, matrix_color_tint3, param_of, Context, Empty, EvalError, Evaluated, Inputs, ParamValue, Slot, Want, CALLS, MAX_DEPTH, MAX_STEPS, REGISTERS, STACK,
};

/// An expression the bytecode does not hold.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ExprError {
    #[error("offset {at}: opcode {op:#04x} is not one the interpreter knows")]
    UnknownOp { at: usize, op: u8 },
    #[error("offset {at}: the operands of opcode {op:#04x} run past the end")]
    Truncated { at: usize, op: u8 },
    #[error("the expression is {len} bytes, more than the engine keeps (65,535)")]
    TooLong { len: usize },
}

/// One function of the interpreter's table (`0x1800FB170`): name, argument count, whether the compiler may fold it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Function {
    pub name: &'static str,
    pub args: u8,
    pub foldable: bool,
}

const fn f(name: &'static str, args: u8) -> Function {
    Function { name, args, foldable: true }
}

/// The 60 functions, by number.
pub const FUNCTIONS: [Function; 60] = [
    f("sin", 1),
    f("cos", 1),
    f("tan", 1),
    f("frac", 1),
    f("floor", 1),
    f("ceil", 1),
    f("saturate", 1),
    f("clamp", 3),
    f("lerp", 3),
    f("dot4", 2),
    f("dot3", 2),
    f("dot2", 2),
    f("log", 1),
    f("log2", 1),
    f("log10", 1),
    f("exp", 1),
    f("exp2", 1),
    f("sqrt", 1),
    f("rsqrt", 1),
    f("sign", 1),
    f("abs", 1),
    f("pow", 2),
    f("step", 2),
    f("smoothstep", 3),
    f("float4", 4),
    f("float3", 3),
    f("float2", 2),
    Function { name: "time", args: 0, foldable: false },
    f("min", 2),
    f("max", 2),
    f("SrgbLinearToGamma", 1),
    f("SrgbGammaToLinear", 1),
    Function { name: "random", args: 2, foldable: false },
    f("normalize", 1),
    f("length", 1),
    f("sqr", 1),
    f("rotation2d", 1),
    f("rotate2d", 2),
    f("sincos", 1),
    f("TextureSize", 1),
    f("TextureAverageColor", 1),
    f("MatrixIdentity", 0),
    f("MatrixScale", 1),
    f("MatrixTranslate", 1),
    f("MatrixAxisAngle", 1),
    f("MatrixAxisToAxis", 2),
    f("MatrixMultiply", 2),
    f("MatrixColorCorrect", 1),
    f("MatrixColorCorrect2", 2),
    f("MatrixColorTint", 1),
    f("normalize_safe", 1),
    f("Remap01ScaleOffset", 1),
    f("radians", 1),
    f("degrees", 1),
    f("MatrixColorTint2", 2),
    f("MatrixColorTint3", 3),
    f("RemapVal", 5),
    f("RemapValClamped", 5),
    f("MakeOrthonormalRight", 1),
    f("MakeOrthonormalForward", 1),
];

impl Function {
    /// Stack slots it pops and pushes: a matrix is four slots, and `MatrixMultiply` pops two.
    pub fn slots(index: u16) -> Option<(usize, usize)> {
        let func = FUNCTIONS.get(usize::from(index))?;
        let args = usize::from(func.args);
        Some(match index {
            46 => (8, 4),
            41..=49 | 54 | 55 => (args, 4),
            _ => (args, 1),
        })
    }

    pub fn by_name(name: &str) -> Option<u16> {
        FUNCTIONS.iter().position(|f| f.name.eq_ignore_ascii_case(name)).and_then(|i| u16::try_from(i).ok())
    }
}

/// One op. Floats keep their bits, NaN payloads included.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Op {
    /// `00`: stop.
    End,
    /// `01`.
    Nop,
    /// `02`: go to a byte offset.
    Jump(u16),
    /// `03`: call the code at an offset; `05` returns.
    Call(u16),
    /// `04`: pop; go to `then` if lane 0 is not 0.0, else to `other`.
    Branch {
        then: u16,
        other: u16,
    },
    /// `05`.
    Return,
    /// `06`: call [`FUNCTIONS`]`[n]`.
    Func(u16),
    /// `07`: push the float in all four lanes.
    Float(f32),
    /// `08`: pop into register n (16 registers).
    Store(u8),
    /// `09`: push register n.
    Load(u8),
    /// `0A`–`0C`: per lane, 1.0 or 0.0.
    Or,
    And,
    Not,
    /// `0D`–`12`.
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    /// `13`–`18`.
    Add,
    Sub,
    Mul,
    Div,
    /// `(a / b - floor(a / b)) * b`.
    Mod,
    Neg,
    /// `19`: a render attribute by [`attribute_hash`]; missing fails the evaluation.
    Attribute(u32),
    /// `1A`, `1B`, `1C`: a byte from one of three context arrays.
    ContextByte(u8, u8),
    /// `1D`: another material param by name hash.
    Variable(u32),
    /// `1E`: lane i takes lane `(mask >> 2i) & 3`.
    Swizzle(u8),
    /// `1F`: 1.0 if the attribute is set, else 0.0.
    Exists(u32),
    /// `20`: a param by index.
    VariableIndex(u32),
    /// `21`: push four floats.
    Float4([f32; 4]),
    /// `22`: a u32 from a context array, as a float.
    ContextU32(u8),
}

impl Op {
    /// Its length in bytes.
    pub fn size(&self) -> usize {
        match self {
            Op::End | Op::Nop | Op::Return | Op::Or | Op::And | Op::Not => 1,
            Op::Eq | Op::Ne | Op::Gt | Op::Ge | Op::Lt | Op::Le => 1,
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Neg => 1,
            Op::Store(_) | Op::Load(_) | Op::ContextByte(..) | Op::Swizzle(_) | Op::ContextU32(_) => 2,
            Op::Jump(_) | Op::Call(_) | Op::Func(_) => 3,
            Op::Branch { .. } | Op::Float(_) | Op::Attribute(_) | Op::Variable(_) | Op::Exists(_) | Op::VariableIndex(_) => 5,
            Op::Float4(_) => 17,
        }
    }

    pub fn opcode(&self) -> u8 {
        match self {
            Op::End => 0x00,
            Op::Nop => 0x01,
            Op::Jump(_) => 0x02,
            Op::Call(_) => 0x03,
            Op::Branch { .. } => 0x04,
            Op::Return => 0x05,
            Op::Func(_) => 0x06,
            Op::Float(_) => 0x07,
            Op::Store(_) => 0x08,
            Op::Load(_) => 0x09,
            Op::Or => 0x0A,
            Op::And => 0x0B,
            Op::Not => 0x0C,
            Op::Eq => 0x0D,
            Op::Ne => 0x0E,
            Op::Gt => 0x0F,
            Op::Ge => 0x10,
            Op::Lt => 0x11,
            Op::Le => 0x12,
            Op::Add => 0x13,
            Op::Sub => 0x14,
            Op::Mul => 0x15,
            Op::Div => 0x16,
            Op::Mod => 0x17,
            Op::Neg => 0x18,
            Op::Attribute(_) => 0x19,
            Op::ContextByte(which, _) => 0x1A + (*which).min(2),
            Op::Variable(_) => 0x1D,
            Op::Swizzle(_) => 0x1E,
            Op::Exists(_) => 0x1F,
            Op::VariableIndex(_) => 0x20,
            Op::Float4(_) => 0x21,
            Op::ContextU32(_) => 0x22,
        }
    }

    /// Reads the op at `at`.
    pub fn read(bytes: &[u8], at: usize) -> Result<Op, ExprError> {
        let op = *bytes.get(at).ok_or(ExprError::Truncated { at, op: 0 })?;
        let short = ExprError::Truncated { at, op };
        let b = |i: usize| bytes.get(at + i).copied().ok_or(short.clone());
        let u16_at = |i: usize| Ok::<_, ExprError>(u16::from_le_bytes([b(i)?, b(i + 1)?]));
        let u32_at = |i: usize| Ok::<_, ExprError>(u32::from_le_bytes([b(i)?, b(i + 1)?, b(i + 2)?, b(i + 3)?]));
        Ok(match op {
            0x00 => Op::End,
            0x01 => Op::Nop,
            0x02 => Op::Jump(u16_at(1)?),
            0x03 => Op::Call(u16_at(1)?),
            0x04 => Op::Branch { then: u16_at(1)?, other: u16_at(3)? },
            0x05 => Op::Return,
            0x06 => Op::Func(u16_at(1)?),
            0x07 => Op::Float(f32::from_bits(u32_at(1)?)),
            0x08 => Op::Store(b(1)?),
            0x09 => Op::Load(b(1)?),
            0x0A => Op::Or,
            0x0B => Op::And,
            0x0C => Op::Not,
            0x0D => Op::Eq,
            0x0E => Op::Ne,
            0x0F => Op::Gt,
            0x10 => Op::Ge,
            0x11 => Op::Lt,
            0x12 => Op::Le,
            0x13 => Op::Add,
            0x14 => Op::Sub,
            0x15 => Op::Mul,
            0x16 => Op::Div,
            0x17 => Op::Mod,
            0x18 => Op::Neg,
            0x19 => Op::Attribute(u32_at(1)?),
            0x1A..=0x1C => Op::ContextByte(op - 0x1A, b(1)?),
            0x1D => Op::Variable(u32_at(1)?),
            0x1E => Op::Swizzle(b(1)?),
            0x1F => Op::Exists(u32_at(1)?),
            0x20 => Op::VariableIndex(u32_at(1)?),
            0x21 => Op::Float4([f32::from_bits(u32_at(1)?), f32::from_bits(u32_at(5)?), f32::from_bits(u32_at(9)?), f32::from_bits(u32_at(13)?)]),
            0x22 => Op::ContextU32(b(1)?),
            _ => return Err(ExprError::UnknownOp { at, op }),
        })
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        out.push(self.opcode());
        match *self {
            Op::Jump(t) | Op::Call(t) | Op::Func(t) => out.extend(t.to_le_bytes()),
            Op::Branch { then, other } => {
                out.extend(then.to_le_bytes());
                out.extend(other.to_le_bytes());
            }
            Op::Float(x) => out.extend(x.to_bits().to_le_bytes()),
            Op::Store(n) | Op::Load(n) | Op::Swizzle(n) | Op::ContextU32(n) | Op::ContextByte(_, n) => out.push(n),
            Op::Attribute(h) | Op::Variable(h) | Op::Exists(h) | Op::VariableIndex(h) => out.extend(h.to_le_bytes()),
            Op::Float4(v) => {
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            _ => {}
        }
    }

    /// Whether it moves the instruction pointer other than to the next op.
    pub fn is_control(&self) -> bool {
        matches!(self, Op::Jump(_) | Op::Call(_) | Op::Branch { .. } | Op::Return)
    }
}

/// A decoded expression: its ops in order with their offsets.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Expr {
    ops: Vec<(usize, Op)>,
}

/// MurmurHash2 (32-bit), as the engine hashes names (`sub_1800080B0`).
pub fn murmur2(data: &[u8], seed: u32) -> u32 {
    const M: u32 = 0x5BD1_E995;
    let mut h = seed ^ (data.len() as u32);
    let (chunks, tail) = data.as_chunks::<4>();
    for c in chunks {
        let mut k = u32::from_le_bytes(*c);
        k = k.wrapping_mul(M);
        k ^= k >> 24;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M) ^ k;
    }
    if !tail.is_empty() {
        for (i, &b) in tail.iter().enumerate() {
            h ^= u32::from(b) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^ (h >> 15)
}

/// The engine's seed for attribute and param names.
pub const NAME_SEED: u32 = 0x3141_5926;

/// The hash an expression stores for a render attribute or param name: MurmurHash2 of the lowercased name.
pub fn attribute_hash(name: &str) -> u32 {
    murmur2(name.to_ascii_lowercase().as_bytes(), NAME_SEED)
}

impl Expr {
    /// Decodes every op of the blob, front to back.
    pub fn decode(bytes: &[u8]) -> Result<Expr, ExprError> {
        if bytes.len() > crate::MAX_EXPRESSION {
            return Err(ExprError::TooLong { len: bytes.len() });
        }
        let mut ops = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let op = Op::read(bytes, at)?;
            ops.push((at, op));
            at += op.size();
        }
        Ok(Expr { ops })
    }

    /// An expression from ops; offsets follow from their lengths.
    pub fn from_ops(ops: impl IntoIterator<Item = Op>) -> Expr {
        let mut at = 0;
        Expr {
            ops: ops
                .into_iter()
                .map(|op| {
                    let here = at;
                    at += op.size();
                    (here, op)
                })
                .collect(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.byte_len());
        for (_, op) in &self.ops {
            op.write(&mut out);
        }
        out
    }

    pub fn byte_len(&self) -> usize {
        self.ops.iter().map(|(_, op)| op.size()).sum()
    }

    /// `(offset, op)` in order.
    pub fn ops(&self) -> &[(usize, Op)] {
        &self.ops
    }

    /// The attribute hashes it reads (`19` and `1F`), each once, in first-use order.
    pub fn attributes(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for (_, op) in &self.ops {
            if let Op::Attribute(h) | Op::Exists(h) = op {
                if !out.contains(h) {
                    out.push(*h);
                }
            }
        }
        out
    }

    /// Whether it uses jumps, calls, branches or registers.
    pub fn is_straight(&self) -> bool {
        !self.ops.iter().any(|(_, op)| op.is_control() || matches!(op, Op::Store(_) | Op::Load(_)))
    }

    /// One op per line: offset, mnemonic, operands; attribute hashes named from `names` where one matches.
    pub fn listing(&self, names: &[&str]) -> String {
        let mut s = String::new();
        for (at, op) in &self.ops {
            let _ = writeln!(s, "{at:04} {}", mnemonic(op, names));
        }
        s
    }

    /// The expression as infix text, e.g. `3 + 2 * sin(10 * time())`, attribute hashes named from `names`
    /// (`$SELFILLUM`); `None` for code with jumps, calls or branches. Registers show as `r0 = …;` statements.
    /// This is the crate's notation; the compiler's source text is not stored.
    pub fn to_text(&self, names: &[&str]) -> Option<String> {
        let mut stack: Vec<(String, u8)> = Vec::new();
        let mut lines: Vec<String> = Vec::new();
        let pop = |stack: &mut Vec<(String, u8)>| stack.pop();
        for (_, op) in &self.ops {
            match *op {
                Op::End => break,
                Op::Nop => {}
                Op::Float(x) => stack.push((num(x), 9)),
                Op::Float4(v) => stack.push((format!("{{{}, {}, {}, {}}}", num(v[0]), num(v[1]), num(v[2]), num(v[3])), 9)),
                Op::Attribute(h) => stack.push((attr_name(h, names), 9)),
                Op::Exists(h) => stack.push((format!("exists({})", attr_name(h, names)), 9)),
                Op::Variable(h) => stack.push((format!("param({})", attr_name(h, names)), 9)),
                Op::VariableIndex(i) => stack.push((format!("param[{i}]"), 9)),
                Op::ContextByte(w, i) => stack.push((format!("combo{w}[{i}]"), 9)),
                Op::ContextU32(i) => stack.push((format!("context[{i}]"), 9)),
                Op::Store(r) => {
                    let (e, _) = pop(&mut stack)?;
                    lines.push(format!("r{r} = {e};"));
                }
                Op::Load(r) => stack.push((format!("r{r}"), 9)),
                Op::Neg | Op::Not => {
                    let (e, p) = pop(&mut stack)?;
                    let sign = if matches!(op, Op::Neg) { "-" } else { "!" };
                    stack.push((format!("{sign}{}", paren(&e, p, 8)), 8));
                }
                Op::Swizzle(m) => {
                    let (e, p) = pop(&mut stack)?;
                    let lanes: String = (0..4).map(|i| ['x', 'y', 'z', 'w'][usize::from((m >> (2 * i)) & 3)]).collect();
                    stack.push((format!("{}.{lanes}", paren(&e, p, 9)), 9));
                }
                Op::Func(n) => {
                    let (args, pushes) = Function::slots(n)?;
                    if pushes != 1 || args > stack.len() {
                        return None;
                    }
                    let at = stack.len() - args;
                    let parts: Vec<String> = stack.drain(at..).map(|(e, _)| e).collect();
                    stack.push((format!("{}({})", FUNCTIONS.get(usize::from(n))?.name, parts.join(", ")), 9));
                }
                Op::Jump(_) | Op::Call(_) | Op::Branch { .. } | Op::Return => return None,
                bin => {
                    let (sym, prec) = binary(bin)?;
                    let (b, pb) = pop(&mut stack)?;
                    let (a, pa) = pop(&mut stack)?;
                    // Left-associative: the right side needs parentheses at equal precedence.
                    stack.push((format!("{} {sym} {}", paren(&a, pa, prec), paren(&b, pb, prec + 1)), prec));
                }
            }
        }
        let result: Vec<String> = stack.into_iter().map(|(e, _)| e).collect();
        lines.push(result.join(", "));
        Some(lines.join(" "))
    }
}

impl fmt::Display for Expr {
    /// Infix text where the code is straight, else the op listing.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.to_text(&[]) {
            Some(t) => f.write_str(&t),
            None => f.write_str(self.listing(&[]).trim_end()),
        }
    }
}

fn binary(op: Op) -> Option<(&'static str, u8)> {
    Some(match op {
        Op::Or => ("||", 1),
        Op::And => ("&&", 2),
        Op::Eq => ("==", 3),
        Op::Ne => ("!=", 3),
        Op::Gt => (">", 4),
        Op::Ge => (">=", 4),
        Op::Lt => ("<", 4),
        Op::Le => ("<=", 4),
        Op::Add => ("+", 5),
        Op::Sub => ("-", 5),
        Op::Mul => ("*", 6),
        Op::Div => ("/", 6),
        Op::Mod => ("%", 6),
        _ => return None,
    })
}

fn paren(e: &str, have: u8, need: u8) -> String {
    if have < need {
        format!("({e})")
    } else {
        e.to_owned()
    }
}

fn num(x: f32) -> String {
    if x.is_finite() {
        format!("{x}")
    } else {
        format!("f32({:#010x})", x.to_bits())
    }
}

fn attr_name(h: u32, names: &[&str]) -> String {
    match names.iter().find(|n| attribute_hash(n) == h) {
        Some(n) => (*n).to_owned(),
        None => format!("#{h:08x}"),
    }
}

fn mnemonic(op: &Op, names: &[&str]) -> String {
    match *op {
        Op::End => "END".into(),
        Op::Nop => "NOP".into(),
        Op::Jump(t) => format!("JMP {t}"),
        Op::Call(t) => format!("CALL {t}"),
        Op::Branch { then, other } => format!("BR {then} {other}"),
        Op::Return => "RET".into(),
        Op::Func(n) => match FUNCTIONS.get(usize::from(n)) {
            Some(func) => format!("FUNC {}", func.name),
            None => format!("FUNC #{n}"),
        },
        Op::Float(x) => format!("F32 {}", num(x)),
        Op::Store(r) => format!("STORE r{r}"),
        Op::Load(r) => format!("LOAD r{r}"),
        Op::Attribute(h) => format!("ATTR {}", attr_name(h, names)),
        Op::ContextByte(w, i) => format!("COMBO{w} {i}"),
        Op::Variable(h) => format!("PARAM {}", attr_name(h, names)),
        Op::Swizzle(m) => format!("SWZ {m:#04x}"),
        Op::Exists(h) => format!("EXISTS {}", attr_name(h, names)),
        Op::VariableIndex(i) => format!("PARAMIX {i}"),
        Op::Float4(v) => format!("F32X4 {} {} {} {}", num(v[0]), num(v[1]), num(v[2]), num(v[3])),
        Op::ContextU32(i) => format!("CTX {i}"),
        other => match binary(other) {
            Some((sym, _)) => sym.to_owned(),
            None => match other {
                Op::Not => "NOT".into(),
                Op::Neg => "NEG".into(),
                _ => format!("{other:?}"),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32op(x: f32) -> Vec<u8> {
        let mut v = vec![0x07];
        v.extend(x.to_le_bytes());
        v
    }

    #[test]
    fn hashes_match_the_game() {
        // The blob bytes of game expressions that read these attributes.
        let le = |b: [u8; 4]| u32::from_le_bytes(b);
        assert_eq!(attribute_hash("$selfillum"), le([0x16, 0x42, 0xd3, 0xba]));
        assert_eq!(attribute_hash("$SELFILLUM"), le([0x16, 0x42, 0xd3, 0xba]));
        assert_eq!(attribute_hash("uitexture"), le([0x2f, 0x98, 0x4b, 0xd2]));
        assert_eq!(attribute_hash("$illumcolor"), le([0x7d, 0xf7, 0xe1, 0x07]));
    }

    #[test]
    fn decodes_and_encodes_every_op() {
        let mut b = Vec::new();
        b.extend(f32op(2.0));
        b.extend([0x19, 0x16, 0x42, 0xd3, 0xba]);
        b.extend([0x15, 0x06, 0x1b, 0x00, 0x02, 0x0b, 0x00, 0x03, 0x00, 0x00, 0x04, 0x01, 0x00, 0x02, 0x00, 0x05, 0x01]);
        b.extend([0x08, 0x03, 0x09, 0x03, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11, 0x12, 0x13, 0x14, 0x16, 0x17, 0x18]);
        b.extend([0x1a, 1, 0x1b, 2, 0x1c, 3, 0x1d, 1, 2, 3, 4, 0x1e, 0xe4, 0x1f, 5, 6, 7, 8, 0x20, 9, 0, 0, 0, 0x22, 4]);
        b.push(0x21);
        for x in [1.0f32, -0.0, f32::from_bits(0x7fc0_1234), 0.5] {
            b.extend(x.to_le_bytes());
        }
        b.push(0);
        let e = Expr::decode(&b).unwrap();
        assert_eq!(e.encode(), b);
        assert_eq!(e.byte_len(), b.len());
        assert_eq!(e.ops()[0], (0, Op::Float(2.0)));
        assert_eq!(e.ops()[1], (5, Op::Attribute(attribute_hash("$selfillum"))));
        assert_eq!(e.attributes(), [attribute_hash("$selfillum"), 0x0807_0605]);
        assert_eq!(Expr::from_ops(e.ops().iter().map(|(_, op)| *op)).encode(), b);
    }

    #[test]
    fn refuses_unknown_and_short() {
        assert_eq!(Expr::decode(&[0x23]), Err(ExprError::UnknownOp { at: 0, op: 0x23 }));
        assert_eq!(Expr::decode(&[0x07, 1, 2]), Err(ExprError::Truncated { at: 0, op: 0x07 }));
        assert_eq!(Expr::decode(&[0x01, 0x21, 0, 0]), Err(ExprError::Truncated { at: 1, op: 0x21 }));
        assert!(matches!(Expr::decode(&vec![1u8; 70_000]), Err(ExprError::TooLong { .. })));
        assert_eq!(Expr::decode(&[]).unwrap().encode(), Vec::<u8>::new());
    }

    #[test]
    fn text_reads_like_the_source() {
        // 3 + 2 sin(10 t), as zipline_cylinder_glow stores it.
        let mut b = Vec::new();
        b.extend(f32op(2.0));
        b.extend(f32op(10.0));
        b.extend([0x06, 27, 0, 0x15, 0x06, 0, 0, 0x15]);
        b.extend(f32op(3.0));
        b.extend([0x13, 0x00]);
        let e = Expr::decode(&b).unwrap();
        assert_eq!(e.to_text(&[]).unwrap(), "2 * sin(10 * time()) + 3");
        assert_eq!(e.to_string(), "2 * sin(10 * time()) + 3");
        let e = Expr::from_ops([
            Op::Float(1.0),
            Op::Float(2.0),
            Op::Float(3.0),
            Op::Add,
            Op::Sub,
            Op::Attribute(attribute_hash("$OFFSET")),
            Op::Neg,
            Op::Mul,
            Op::End,
        ]);
        assert_eq!(e.to_text(&["$OFFSET"]).unwrap(), "(1 - (2 + 3)) * -$OFFSET");
        let e = Expr::from_ops([Op::Float(1.0), Op::Store(0), Op::Load(0), Op::Swizzle(0b00_01_10_11), Op::End]);
        assert_eq!(e.to_text(&[]).unwrap(), "r0 = 1; r0.wzyx");
        let e = Expr::from_ops([Op::Float(1.0), Op::Branch { then: 10, other: 11 }, Op::End]);
        assert_eq!(e.to_text(&[]), None);
        assert!(e.to_string().starts_with("0000 F32 1\n0005 BR 10 11"));
    }

    #[test]
    fn function_table() {
        assert_eq!(FUNCTIONS.len(), 60);
        assert_eq!(Function::by_name("time"), Some(27));
        assert_eq!(Function::by_name("RemapValClamped"), Some(57));
        assert_eq!(Function::slots(46), Some((8, 4)));
        assert_eq!(Function::slots(41), Some((0, 4)));
        assert_eq!(Function::slots(26), Some((2, 1)));
        assert_eq!(Function::slots(60), None);
        assert!(!FUNCTIONS[32].foldable && !FUNCTIONS[27].foldable && FUNCTIONS[0].foldable);
    }
}
