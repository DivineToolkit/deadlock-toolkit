//! The interpreter (`materialsystem2` `sub_18009CB50`), lane for lane in f32, with bounds the engine leaves out.

use super::{attribute_hash, Op, FUNCTIONS};
use crate::{Kind, Material, Value};

/// The engine's stack: 32 slots of four floats.
pub const STACK: usize = 32;
/// Registers for ops `08` and `09`.
pub const REGISTERS: usize = 16;
/// Nested calls (op `03`) the engine has room for.
pub const CALLS: usize = 32;
/// Ops run in one evaluation, nested param expressions included; the engine has no limit and would hang.
pub const MAX_STEPS: usize = 1 << 16;
/// Expressions reading params that have expressions, nested; the engine recurses without limit.
pub const MAX_DEPTH: usize = 8;

// A texture handle's lanes: the engine writes 0xFFC00000 to all four.
const HANDLE_LANES: [f32; 4] = [f32::from_bits(0xFFC0_0000); 4];

/// A stack value: four lanes, or a texture handle (by texture path).
#[derive(Debug, Clone, PartialEq)]
pub enum Slot {
    Value([f32; 4]),
    Texture(String),
}

impl Slot {
    fn lanes(&self) -> [f32; 4] {
        match self {
            Slot::Value(v) => *v,
            Slot::Texture(_) => HANDLE_LANES,
        }
    }
}

/// A material param as an expression sees it (`1D`, `20`): its constant and, if it has one, its expression.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamValue<'a> {
    pub constant: Slot,
    pub expression: Option<&'a [u8]>,
}

/// What an expression may read. Every method has the engine's answer for a value that is not there.
pub trait Context {
    /// A render attribute (`19`, `1F`) by [`attribute_hash`]: vector and int attributes as lanes, texture
    /// attributes as handles.
    fn attribute(&self, _hash: u32) -> Option<Slot> {
        None
    }
    /// A material param by name hash (`1D`).
    fn param(&self, _hash: u32) -> Option<ParamValue<'_>> {
        None
    }
    /// A material param by index (`20`).
    fn param_index(&self, _index: u32) -> Option<ParamValue<'_>> {
        None
    }
    /// A byte of context array 0, 1 or 2 (`1A`–`1C`).
    fn context_byte(&self, _array: u8, _index: u8) -> Option<u8> {
        None
    }
    /// A u32 of the fourth context array (`22`).
    fn context_u32(&self, _index: u8) -> Option<u32> {
        None
    }
    /// `time()`: the engine's frame time in seconds.
    fn time(&self) -> f32 {
        0.0
    }
    /// `random(lo, hi)`.
    fn random(&self, lo: f32, _hi: f32) -> f32 {
        lo
    }
    /// `TextureSize` of a texture handle: width, height, depth and the fourth header value.
    fn texture_size(&self, _texture: &str) -> Option<[f32; 4]> {
        None
    }
    /// `TextureAverageColor` of a texture handle (the texture's reflectivity).
    fn texture_average_color(&self, _texture: &str) -> Option<[f32; 3]> {
        None
    }
}

/// No attributes, no params, time 0.
#[derive(Debug, Clone, Copy, Default)]
pub struct Empty;

impl Context for Empty {}

/// Why an evaluation gave no value. [`EvalError::engine_fails`] tells the cases where the engine fails cleanly
/// and draws the param's constant from those where it would misbehave and the crate stops instead.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum EvalError {
    #[error("offset {at}: attribute #{hash:08x} is not set")]
    MissingAttribute { at: usize, hash: u32 },
    #[error("offset {at}: no param #{key:08x}")]
    MissingParam { at: usize, key: u32 },
    #[error("offset {at}: the context array is not there")]
    NoContext { at: usize },
    #[error("offset {at}: opcode {op:#04x} on a texture handle")]
    OnTexture { at: usize, op: u8 },
    #[error("offset {at}: unknown opcode {op:#04x}")]
    UnknownOp { at: usize, op: u8 },
    #[error("the expression ends with {0} values on the stack, not 1")]
    Count(usize),
    #[error("the expression ends on a {got} where a {want} is wanted")]
    Kind { want: &'static str, got: &'static str },
    #[error("offset {at}: the stack runs empty")]
    Underflow { at: usize },
    #[error("offset {at}: more than {STACK} values on the stack")]
    Overflow { at: usize },
    #[error("offset {at}: register {reg} (the engine has {REGISTERS})")]
    Register { at: usize, reg: u8 },
    #[error("offset {at}: register {reg} is read before any store (the engine would read a stale value)")]
    UnsetRegister { at: usize, reg: u8 },
    #[error("offset {at}: calls nested deeper than {CALLS}")]
    CallDepth { at: usize },
    #[error("offset {at}: return without a call")]
    Return { at: usize },
    #[error("offset {at}: function {n} (the table has 60)")]
    Function { at: usize, n: u16 },
    #[error("offset {at}: the operands run past the end")]
    Truncated { at: usize },
    #[error("more than {MAX_STEPS} ops run in one evaluation: the expression does not end")]
    Steps,
    #[error("params read each other deeper than {MAX_DEPTH}")]
    Depth,
    #[error("function {0} is not mirrored by the evaluator")]
    Unsupported(&'static str),
}

impl EvalError {
    /// The engine itself stops here and uses the param's constant; otherwise it would read or write out of
    /// bounds, loop forever, or the crate does not mirror the function.
    pub fn engine_fails(&self) -> bool {
        matches!(
            self,
            EvalError::MissingAttribute { .. }
                | EvalError::MissingParam { .. }
                | EvalError::NoContext { .. }
                | EvalError::OnTexture { .. }
                | EvalError::UnknownOp { .. }
                | EvalError::Count(_)
                | EvalError::Kind { .. }
        )
    }
}

/// What the param expects: a value (`m_dynamicParams`) or a texture (`m_dynamicTextureParams`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Value,
    Texture,
}

/// A value and whether it is constant: no attribute, context or param expression read and only foldable
/// functions called (the interpreter's own flag).
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluated {
    pub value: Slot,
    pub constant: bool,
}

/// Runs the bytecode as the engine does for a param: from offset 0 until op `00` or the end, then one value of the
/// wanted kind must be left. This is the engine's path for a value (`sub_18009CAB0`: one value wanted, the count
/// tested) and for a texture (`sub_18009E470`), and the one nested `1D`/`20` reads take. Two other callers differ:
/// `sub_18009CB20` skips the count test and takes the bottom slot, and `sub_18009CAF0` wants four values (a
/// matrix); `sub_18009E470` passes its caller's choice of the count test. Those paths are not mirrored.
///
/// All nested param expressions share one budget of [`MAX_STEPS`] ops and nest at most [`MAX_DEPTH`] deep.
pub fn evaluate(code: &[u8], ctx: &dyn Context, want: Want) -> Result<Evaluated, EvalError> {
    let mut steps = 0usize;
    run(code, ctx, want, 0, &mut steps)
}

fn kind_name(s: &Slot) -> &'static str {
    match s {
        Slot::Value(_) => "value",
        Slot::Texture(_) => "texture",
    }
}

struct Vm<'c> {
    stack: Vec<Slot>,
    // `None` until stored: the engine does not clear its registers.
    regs: [Option<[f32; 4]>; REGISTERS],
    calls: Vec<usize>,
    constant: bool,
    ctx: &'c dyn Context,
}

fn run(code: &[u8], ctx: &dyn Context, want: Want, depth: usize, steps: &mut usize) -> Result<Evaluated, EvalError> {
    if depth > MAX_DEPTH {
        return Err(EvalError::Depth);
    }
    let mut vm = Vm { stack: Vec::with_capacity(STACK), regs: [None; REGISTERS], calls: Vec::new(), constant: true, ctx };
    let mut ip = 0usize;
    while ip < code.len() {
        *steps += 1;
        if *steps > MAX_STEPS {
            return Err(EvalError::Steps);
        }
        let op = match Op::read(code, ip) {
            Ok(op) => op,
            Err(super::ExprError::UnknownOp { at, op }) => return Err(EvalError::UnknownOp { at, op }),
            Err(_) => return Err(EvalError::Truncated { at: ip }),
        };
        let at = ip;
        ip += op.size();
        match op {
            Op::End => break,
            Op::Nop => {}
            Op::Jump(t) => ip = usize::from(t),
            Op::Call(t) => {
                if vm.calls.len() >= CALLS {
                    return Err(EvalError::CallDepth { at });
                }
                vm.calls.push(ip);
                ip = usize::from(t);
            }
            Op::Branch { then, other } => {
                let x = vm.pop(at)?.lanes()[0];
                ip = usize::from(if x != 0.0 { then } else { other });
            }
            Op::Return => ip = vm.calls.pop().ok_or(EvalError::Return { at })?,
            Op::Func(n) => vm.function(at, n)?,
            Op::Float(x) => vm.push(at, Slot::Value([x; 4]))?,
            Op::Float4(v) => vm.push(at, Slot::Value(v))?,
            Op::Store(r) => {
                let v = vm.pop(at)?.lanes();
                *vm.regs.get_mut(usize::from(r)).ok_or(EvalError::Register { at, reg: r })? = Some(v);
            }
            Op::Load(r) => {
                let v = vm.regs.get(usize::from(r)).ok_or(EvalError::Register { at, reg: r })?.ok_or(EvalError::UnsetRegister { at, reg: r })?;
                vm.push(at, Slot::Value(v))?;
            }
            Op::Not | Op::Neg | Op::Swizzle(_) => {
                let v = vm.top_value(at, op.opcode())?;
                let out = match op {
                    Op::Not => v.map(|x| if x == 0.0 { 1.0 } else { 0.0 }),
                    Op::Neg => v.map(|x| f32::from_bits(x.to_bits() ^ 0x8000_0000)),
                    Op::Swizzle(m) => [0, 1, 2, 3].map(|i| v[usize::from((m >> (2 * i)) & 3)]),
                    _ => v,
                };
                vm.replace_top(Slot::Value(out));
            }
            Op::Mod => {
                // The engine checks no handle flag here; a handle stays a handle.
                let b = vm.pop(at)?.lanes();
                let a = vm.stack.last_mut().ok_or(EvalError::Underflow { at })?;
                let lanes = a.lanes();
                let out: [f32; 4] = [0, 1, 2, 3].map(|i| {
                    let q = lanes[i] / b[i];
                    (q - q.floor()) * b[i]
                });
                if let Slot::Value(v) = a {
                    *v = out;
                }
            }
            Op::Attribute(h) => {
                vm.constant = false;
                let v = ctx.attribute(h).ok_or(EvalError::MissingAttribute { at, hash: h })?;
                vm.push(at, v)?;
            }
            Op::Exists(h) => {
                vm.constant = false;
                let v = if ctx.attribute(h).is_some() { 1.0 } else { 0.0 };
                vm.push(at, Slot::Value([v; 4]))?;
            }
            Op::ContextByte(array, i) => {
                if array == 2 {
                    vm.constant = false;
                }
                let b = ctx.context_byte(array, i).ok_or(EvalError::NoContext { at })?;
                vm.push(at, Slot::Value([f32::from(b); 4]))?;
            }
            Op::ContextU32(i) => {
                let u = ctx.context_u32(i).ok_or(EvalError::NoContext { at })?;
                vm.push(at, Slot::Value([u as i32 as f32; 4]))?;
            }
            Op::Variable(_) | Op::VariableIndex(_) => {
                let (p, key) = match op {
                    Op::Variable(h) => (ctx.param(h), h),
                    Op::VariableIndex(i) => (ctx.param_index(i), i),
                    _ => (None, 0),
                };
                let p = p.ok_or(EvalError::MissingParam { at, key })?;
                let v = match p.expression {
                    Some(code) => {
                        vm.constant = false;
                        let want = if matches!(p.constant, Slot::Texture(_)) { Want::Texture } else { Want::Value };
                        match run(code, ctx, want, depth + 1, steps) {
                            Ok(e) => e.value,
                            Err(e) if e.engine_fails() => p.constant,
                            Err(e) => return Err(e),
                        }
                    }
                    None => p.constant,
                };
                vm.push(at, v)?;
            }
            bin => vm.binary(at, bin)?,
        }
    }
    if vm.stack.len() != 1 {
        return Err(EvalError::Count(vm.stack.len()));
    }
    let value = vm.stack.pop().ok_or(EvalError::Count(0))?;
    match (want, &value) {
        (Want::Value, Slot::Value(_)) | (Want::Texture, Slot::Texture(_)) => Ok(Evaluated { value, constant: vm.constant }),
        (Want::Value, got) => Err(EvalError::Kind { want: "value", got: kind_name(got) }),
        (Want::Texture, got) => Err(EvalError::Kind { want: "texture", got: kind_name(got) }),
    }
}

// `minss a, b` / `maxss a, b`: the second operand when either is NaN or both are zero.
fn minss(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

fn maxss(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

// `maxss x, 0` then `minss x, 1`: NaN and -0 give +0.
fn clamp01(x: f32) -> f32 {
    minss(maxss(x, 0.0), 1.0)
}

// The sRGB pair's clamp: `0 > x ? 0 : minss(1, x)`, so NaN stays NaN.
fn srgb_clamp(x: f32) -> f32 {
    if 0.0 > x {
        0.0
    } else {
        minss(1.0, x)
    }
}

fn gamma(x: f32) -> f32 {
    let v = srgb_clamp(x);
    if 0.003_130_8 >= v {
        v * 12.92
    } else {
        v.powf(0.416_666_66) * 1.055 - 0.055
    }
}

fn linear(x: f32) -> f32 {
    let v = srgb_clamp(x);
    if 0.040_45 >= v {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// What `MatrixColorTint3(tint, amount, mode)` gives (`sub_18009C650`): rows that take `(r, g, b, 1)`. Mode 0
/// multiplies by the tint and mode 2 by twice it, `amount` unused. Mode 1 (`sub_180081F70`, here to within
/// rounding) moves the colour's luminance to the tint's chroma, the more of its own the larger `amount` is. Any
/// other mode gives the identity.
pub fn matrix_color_tint3(tint: [f32; 3], amount: f32, mode: i32) -> [[f32; 4]; 4] {
    let diagonal = |d: [f32; 3]| [[d[0], 0.0, 0.0, 0.0], [0.0, d[1], 0.0, 0.0], [0.0, 0.0, d[2], 0.0], [0.0, 0.0, 0.0, 1.0]];
    match mode {
        0 => diagonal(tint),
        2 => diagonal(tint.map(|t| t * 2.0)),
        1 => {
            let luma = [0.2125f32, 0.7154, 0.0721];
            let long: f32 = luma.iter().map(|w| w * w).sum();
            let share = luma.map(|w| w * w / long);
            let [r, g, b] = tint;
            let (hi, lo) = (maxss(maxss(r, g), b), minss(minss(r, g), b));
            let chroma = if hi == 0.0 { 0.0 } else { (hi - lo) / hi };
            let light = amount * (chroma * chroma);
            let grey: f32 = (0..3).map(|k| tint[k] * share[k]).sum();
            let mut m = diagonal([1.0 - chroma; 3]);
            for (k, row) in m.iter_mut().take(3).enumerate() {
                for j in 0..3 {
                    row[j] += (chroma - light) * share[j];
                }
                row[3] = chroma * (tint[k] - grey) + light * grey;
            }
            m
        }
        _ => diagonal([1.0; 3]),
    }
}

// `sub_1800814C0`: xyz scaled to length 1, w kept; returns the length.
fn normalize(v: &mut [f32; 4]) -> f32 {
    let sq = (v[1] * v[1] + v[2] * v[2]) + v[0] * v[0];
    let len = sq.sqrt();
    if len < 1e-17 || len > 1e17 {
        if len == 0.0 {
            v[..3].fill(0.0);
        } else {
            // The engine's double path (`sub_180083530`): the reciprocal of the length times each lane.
            let [x, y, z] = [v[0], v[1], v[2]].map(f64::from);
            let inv = 1.0 / ((y * y + x * x) + z * z).sqrt();
            for c in &mut v[..3] {
                *c = (f64::from(*c) * inv) as f32;
            }
        }
    } else {
        let inv = 1.0 / len;
        for x in &mut v[..3] {
            *x *= inv;
        }
    }
    len
}

impl Vm<'_> {
    fn push(&mut self, at: usize, s: Slot) -> Result<(), EvalError> {
        if self.stack.len() >= STACK {
            return Err(EvalError::Overflow { at });
        }
        self.stack.push(s);
        Ok(())
    }

    fn pop(&mut self, at: usize) -> Result<Slot, EvalError> {
        self.stack.pop().ok_or(EvalError::Underflow { at })
    }

    fn top_value(&self, at: usize, op: u8) -> Result<[f32; 4], EvalError> {
        match self.stack.last() {
            Some(Slot::Value(v)) => Ok(*v),
            Some(Slot::Texture(_)) => Err(EvalError::OnTexture { at, op }),
            None => Err(EvalError::Underflow { at }),
        }
    }

    fn replace_top(&mut self, s: Slot) {
        if let Some(t) = self.stack.last_mut() {
            *t = s;
        }
    }

    fn binary(&mut self, at: usize, op: Op) -> Result<(), EvalError> {
        let n = self.stack.len();
        if n < 2 {
            return Err(EvalError::Underflow { at });
        }
        let (Some(Slot::Value(a)), Some(Slot::Value(b))) = (self.stack.get(n - 2), self.stack.get(n - 1)) else {
            return Err(EvalError::OnTexture { at, op: op.opcode() });
        };
        let (a, b) = (*a, *b);
        let t = |c: bool| if c { 1.0 } else { 0.0 };
        let out: [f32; 4] = [0, 1, 2, 3].map(|i| {
            let (x, y) = (a[i], b[i]);
            match op {
                Op::Or => t(!(x == 0.0 && y == 0.0)),
                Op::And => t(!(x == 0.0 || y == 0.0)),
                Op::Eq => t(x == y),
                Op::Ne => t(x != y),
                // `comiss` with `jbe`/`jb` to the 0.0 branch: NaN gives 0.0 for every ordering.
                Op::Gt => t(x > y),
                Op::Ge => t(x >= y),
                Op::Lt => t(x < y),
                Op::Le => t(x <= y),
                Op::Add => x + y,
                Op::Sub => x - y,
                Op::Mul => x * y,
                Op::Div => x / y,
                _ => x,
            }
        });
        self.stack.truncate(n - 1);
        self.replace_top(Slot::Value(out));
        Ok(())
    }

    // Handles count as 0. For a mode it does not know the engine pops only the mode and pushes the identity.
    fn color_tint3(&mut self, at: usize) -> Result<(), EvalError> {
        let value = |s: Slot| match s {
            Slot::Value(v) => v,
            Slot::Texture(_) => [0.0; 4],
        };
        let mode = value(self.pop(at)?)[0];
        // `cvttss2si`: toward zero.
        let mode = if mode > -1.0 && mode < 3.0 { mode as i32 } else { -1 };
        let (mut tint, mut amount) = ([0.0; 4], 0.0);
        if mode >= 0 {
            amount = value(self.pop(at)?)[0];
            tint = value(self.pop(at)?);
        }
        for row in matrix_color_tint3([tint[0], tint[1], tint[2]], amount, mode) {
            self.push(at, Slot::Value(row))?;
        }
        Ok(())
    }

    fn function(&mut self, at: usize, n: u16) -> Result<(), EvalError> {
        let func = FUNCTIONS.get(usize::from(n)).ok_or(EvalError::Function { at, n })?;
        let (pops, pushes) = super::Function::slots(n).ok_or(EvalError::Function { at, n })?;
        let len = self.stack.len();
        if len < pops {
            return Err(EvalError::Underflow { at });
        }
        if n == 55 {
            return self.color_tint3(at);
        }
        if len - pops + pushes > STACK {
            return Err(EvalError::Overflow { at });
        }
        self.constant &= func.foldable;
        let args: Vec<Slot> = self.stack.split_off(len - pops);
        let l: Vec<[f32; 4]> = args.iter().map(Slot::lanes).collect();
        let a = |i: usize| l.get(i).copied().unwrap_or([0.0; 4]);
        let lane = |f: &dyn Fn(f32) -> f32| a(0).map(f);
        let pair = |f: &dyn Fn(f32, f32) -> f32| [0, 1, 2, 3].map(|i| f(a(0)[i], a(1)[i]));
        let out: Vec<[f32; 4]> = match n {
            0 => vec![lane(&f32::sin)],
            1 => vec![lane(&f32::cos)],
            2 => vec![lane(&f32::tan)],
            3 => vec![lane(&|x| x - x.floor())],
            4 => vec![lane(&f32::floor)],
            5 => vec![lane(&f32::ceil)],
            6 => vec![lane(&clamp01)],
            7 => vec![[0, 1, 2, 3].map(|i| {
                let (x, lo, hi) = (a(0)[i], a(1)[i], a(2)[i]);
                if lo > x {
                    lo
                } else {
                    minss(hi, x)
                }
            })],
            8 => vec![[0, 1, 2, 3].map(|i| a(2)[i] * a(1)[i] + (1.0 - a(2)[i]) * a(0)[i])],
            9 => {
                let (x, y) = (a(0), a(1));
                vec![[((x[1] * y[1] + x[0] * y[0]) + x[2] * y[2]) + x[3] * y[3]; 4]]
            }
            10 => {
                let (x, y) = (a(0), a(1));
                vec![[(x[2] * y[2] + x[1] * y[1]) + x[0] * y[0]; 4]]
            }
            11 => {
                let (x, y) = (a(0), a(1));
                vec![[x[1] * y[1] + x[0] * y[0]; 4]]
            }
            12 => vec![lane(&f32::ln)],
            13 => vec![lane(&f32::log2)],
            14 => vec![lane(&f32::log10)],
            15 => vec![lane(&f32::exp)],
            16 => vec![lane(&f32::exp2)],
            17 => vec![lane(&f32::sqrt)],
            18 => vec![lane(&|x| 1.0 / x.sqrt())],
            19 => vec![lane(&|x| {
                if x == 0.0 {
                    0.0
                } else if 0.0 > x {
                    -1.0
                } else {
                    1.0
                }
            })],
            20 => vec![lane(&f32::abs)],
            21 => vec![pair(&f32::powf)],
            22 => vec![pair(&|x, y| if x >= y { 1.0 } else { 0.0 })],
            23 => vec![[0, 1, 2, 3].map(|i| {
                let (lo, hi, x) = (a(0)[i], a(1)[i], a(2)[i]);
                let t = clamp01((x - lo) / (hi - lo));
                (3.0 - (t + t)) * (t * t)
            })],
            24 => vec![[a(0)[0], a(1)[0], a(2)[0], a(3)[0]]],
            25 => vec![[a(0)[0], a(1)[0], a(2)[0], 0.0]],
            26 => vec![[a(0)[0], a(1)[0], 0.0, 0.0]],
            27 => vec![[self.ctx.time(); 4]],
            28 => vec![pair(&minss)],
            29 => vec![pair(&maxss)],
            30 | 31 => {
                let f = if n == 30 { gamma } else { linear };
                let v = a(0);
                vec![[f(v[0]), f(v[1]), f(v[2]), v[3]]]
            }
            32 => vec![[self.ctx.random(a(0)[0], a(1)[0]); 4]],
            33 => {
                let mut v = a(0);
                normalize(&mut v);
                vec![v]
            }
            34 => {
                let v = a(0);
                let len = ((v[2] * v[2] + v[1] * v[1]) + v[0] * v[0]).sqrt();
                vec![[len, len, len, v[3]]]
            }
            35 => vec![lane(&|x| x * x)],
            36 => {
                let (s, c) = a(0)[0].sin_cos();
                vec![[c, -s, s, c]]
            }
            37 => {
                let (v, (s, c)) = (a(0), a(1)[0].sin_cos());
                vec![[v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2], v[3]]]
            }
            38 => {
                let (s, c) = a(0)[0].sin_cos();
                vec![[s, c, -s, -c]]
            }
            39 | 40 => {
                let v = match args.first() {
                    Some(Slot::Texture(t)) if n == 39 => self.ctx.texture_size(t).unwrap_or([0.0; 4]),
                    Some(Slot::Texture(t)) => self.ctx.texture_average_color(t).map(|c| [c[0], c[1], c[2], 1.0]).unwrap_or([0.0; 4]),
                    _ => [0.0; 4],
                };
                vec![v]
            }
            41 => vec![[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]],
            50 => {
                let mut v = a(0);
                if normalize(&mut v) == 0.0 {
                    v[0] = 0.0;
                    v[1] = 0.0;
                    v[2] = 1.0;
                }
                vec![v]
            }
            51 => {
                let (lo, hi) = (a(0)[0], a(0)[1]);
                if lo != hi {
                    let d = hi - lo;
                    vec![[1.0 / d, -lo / d, 0.0, 0.0]]
                } else {
                    vec![[0.0, 1.0, 0.0, 0.0]]
                }
            }
            52 => vec![lane(&|x| x * f32::from_bits(0x3C8E_FA35))],
            53 => vec![lane(&|x| x * f32::from_bits(0x4265_2EE0))],
            56 | 57 => vec![[0, 1, 2, 3].map(|i| {
                let (v, a0, b0, c, d) = (a(0)[i], a(1)[i], a(2)[i], a(3)[i], a(4)[i]);
                if a0 == b0 {
                    if v - b0 >= 0.0 {
                        d
                    } else {
                        c
                    }
                } else if n == 56 {
                    (v - a0) * (d - c) / (b0 - a0) + c
                } else {
                    clamp01((v - a0) / (b0 - a0)) * (d - c) + c
                }
            })],
            _ => return Err(EvalError::Unsupported(func.name)),
        };
        self.stack.extend(out.into_iter().map(Slot::Value));
        Ok(())
    }
}

/// A context over a material's own params (`1D`, by [`attribute_hash`] of the param name) and the given render
/// attributes and time.
#[derive(Debug, Clone, Default)]
pub struct Inputs<'m> {
    pub attributes: Vec<(u32, Slot)>,
    pub time: f32,
    pub material: Option<&'m Material<'m>>,
}

impl<'m> Inputs<'m> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_material(material: &'m Material<'m>) -> Self {
        Inputs { material: Some(material), ..Self::default() }
    }

    /// Sets a render attribute by name, e.g. `$SELFILLUM`.
    pub fn attribute(mut self, name: &str, value: Slot) -> Self {
        let h = attribute_hash(name);
        self.attributes.retain(|(k, _)| *k != h);
        self.attributes.push((h, value));
        self
    }

    pub fn time(mut self, t: f32) -> Self {
        self.time = t;
        self
    }
}

impl Context for Inputs<'_> {
    fn attribute(&self, hash: u32) -> Option<Slot> {
        self.attributes.iter().find(|(k, _)| *k == hash).map(|(_, v)| v.clone())
    }

    fn param(&self, hash: u32) -> Option<ParamValue<'_>> {
        param_of(self.material?, hash)
    }

    fn time(&self) -> f32 {
        self.time
    }
}

/// A param as the engine's record holds it: the first constant of that name (ints and floats in all lanes),
/// with the first expression of exactly that name attached.
pub fn param_of<'a>(m: &'a Material<'_>, hash: u32) -> Option<ParamValue<'a>> {
    let named = |kinds: &[Kind]| kinds.iter().find_map(|&k| m.params(k).find(|p| attribute_hash(p.name) == hash).map(|p| (p.name, p.value)));
    let (name, constant) = match named(&[Kind::Int, Kind::Float, Kind::Vector, Kind::Texture]) {
        Some((n, Value::Int(i))) => (n, Slot::Value([i as f32; 4])),
        Some((n, Value::Float(f))) => (n, Slot::Value([f; 4])),
        Some((n, Value::Vector(v))) => (n, Slot::Value(v)),
        Some((n, Value::Texture(t))) => (n, Slot::Texture(t.to_owned())),
        _ => {
            // An expression without a constant gets a record of its own.
            let (n, _) = named(&[Kind::Dynamic, Kind::DynamicTexture])?;
            let texture = m.params(Kind::DynamicTexture).any(|p| p.name == n);
            (n, if texture { Slot::Texture(String::new()) } else { Slot::Value([0.0; 4]) })
        }
    };
    let expression = [Kind::Dynamic, Kind::DynamicTexture].iter().find_map(|&k| {
        m.params(k).find(|p| p.name == name).and_then(|p| match p.value {
            Value::Expression(b) => Some(b),
            _ => None,
        })
    });
    Some(ParamValue { constant, expression })
}

#[cfg(test)]
mod tests {
    use super::super::{attribute_hash, Expr, Op};
    use super::*;

    fn run_ops(ops: &[Op]) -> Result<Evaluated, EvalError> {
        evaluate(&Expr::from_ops(ops.iter().copied()).encode(), &Empty, Want::Value)
    }

    fn value(ops: &[Op]) -> [f32; 4] {
        match run_ops(ops).map(|e| e.value) {
            Ok(Slot::Value(v)) => v,
            other => panic!("{other:?}"),
        }
    }

    fn func(name: &str) -> Op {
        Op::Func(super::super::Function::by_name(name).unwrap())
    }

    #[test]
    fn arithmetic_and_comparisons_per_lane() {
        use Op::*;
        assert_eq!(value(&[Float(3.0), Float(2.0), Sub]), [1.0; 4]);
        assert_eq!(value(&[Float(3.0), Float(2.0), Div]), [1.5; 4]);
        assert_eq!(value(&[Float(1.0), Float(0.0), Div]), [f32::INFINITY; 4]);
        assert!(value(&[Float(0.0), Float(0.0), Div])[0].is_nan());
        assert_eq!(value(&[Float(-7.0), Float(4.0), Mod]), [1.0; 4]);
        // In f32, as the engine: (q - floor(q)) * b.
        assert_eq!(value(&[Float(-7.0), Float(3.0), Mod]), [2.000_000_2; 4]);
        assert_eq!(value(&[Float(2.0), Neg]), [-2.0; 4]);
        assert_eq!(value(&[Float4([1.0, 2.0, 3.0, 4.0]), Float(2.5), Gt]), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(value(&[Float4([1.0, 2.0, 3.0, 4.0]), Float(2.0), Le]), [1.0, 1.0, 0.0, 0.0]);
        assert_eq!(value(&[Float4([1.0, 2.0, 3.0, 4.0]), Float(2.0), Lt]), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(value(&[Float4([1.0, 2.0, 3.0, 4.0]), Float(2.0), Ge]), [0.0, 1.0, 1.0, 1.0]);
        // NaN: `comiss` + `jbe`/`jb` take the 0.0 branch on unordered, so every ordering is 0.0.
        let nan = f32::NAN;
        for op in [Gt, Ge, Lt, Le] {
            assert_eq!(value(&[Float(nan), Float(1.0), op]), [0.0; 4], "{op:?}");
            assert_eq!(value(&[Float(1.0), Float(nan), op]), [0.0; 4], "{op:?}");
        }
        assert_eq!(value(&[Float(nan), Float(nan), Eq]), [0.0; 4]);
        assert_eq!(value(&[Float(nan), Float(nan), Ne]), [1.0; 4]);
        // or/and/not test `== 0` with `ucomiss` + `jp`: NaN is not zero.
        assert_eq!(value(&[Float(nan), Float(0.0), Or]), [1.0; 4]);
        assert_eq!(value(&[Float(nan), Float(1.0), And]), [1.0; 4]);
        assert_eq!(value(&[Float(nan), Not]), [0.0; 4]);
        // Signed zeros compare equal; infinities order.
        assert_eq!(value(&[Float(-0.0), Float(0.0), Eq]), [1.0; 4]);
        assert_eq!(value(&[Float(f32::INFINITY), Float(f32::MAX), Gt]), [1.0; 4]);
        assert_eq!(value(&[Float(-1.0), Float(0.0), Div]), [f32::NEG_INFINITY; 4]);
        assert_eq!(value(&[Float(1.0), Float(-0.0), Div]), [f32::NEG_INFINITY; 4]);
        assert!(value(&[Float(1.0), Float(0.0), Mod])[0].is_nan());
        assert_eq!(value(&[Float(0.0), Neg])[0].to_bits(), 0x8000_0000);
        assert_eq!(value(&[Float4([0.0, 1.0, 0.0, 2.0]), Float4([0.0, 0.0, 3.0, 4.0]), Or]), [0.0, 1.0, 1.0, 1.0]);
        assert_eq!(value(&[Float4([0.0, 1.0, 0.0, 2.0]), Float4([0.0, 0.0, 3.0, 4.0]), And]), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(value(&[Float4([0.0, 1.0, 0.0, 2.0]), Not]), [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(value(&[Float4([1.0, 2.0, 3.0, 4.0]), Swizzle(0b00_00_11_01)]), [2.0, 4.0, 1.0, 1.0]);
    }

    #[test]
    fn color_tint3_makes_the_engines_matrices() {
        let near = |a: &[f32], b: &[f32]| assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-6), "{a:?}, not {b:?}");
        // Vectors from `materialsystem2.dll`'s own function.
        for (tint, amount, rows) in [
            (
                [0.2, 0.6, 0.9],
                0.85,
                [
                    [0.243395, 0.2399701, 0.002437417, 0.005145207],
                    [0.02117274, 0.4621923, 0.002437416, 0.3162564],
                    [0.02117275, 0.2399701, 0.2246597, 0.5495898],
                ],
            ),
            (
                [-0.2, 0.6, 1.9],
                2.0,
                [
                    [-0.2127373, -1.218103, -0.01237248, 0.5118221],
                    [-0.1074742, -1.323366, -0.01237248, 1.396033],
                    [-0.1074742, -1.218103, -0.1176356, 2.832875],
                ],
            ),
            (
                [-0.5, -0.6, -0.9],
                0.85,
                [
                    [1.69204, -1.223612, -0.01242843, -0.3993325],
                    [-0.1079602, 0.5763887, -0.01242843, -0.3193325],
                    [-0.1079599, -1.223612, 1.787572, -0.07933247],
                ],
            ),
            ([0.5, 0.5, 0.5], 0.85, [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]),
        ] {
            let m = matrix_color_tint3(tint, amount, 1);
            near(m.as_flattened(), [rows[0], rows[1], rows[2], [0.0, 0.0, 0.0, 1.0]].as_flattened());
        }
        // The same function's work on colours, as the engine's shaders take the matrix.
        for (tint, mode, color, want) in [
            ([0.2, 0.6, 0.9], 1, [0.5, 0.25, 0.125], [0.18714, 0.4427, 0.64825]),
            ([0.8, 0.1, 0.05], 1, [1.0; 3], [0.97327, 0.31702, 0.27014]),
            ([0.1, 0.05, 0.02], 1, [0.0, 1.0, 0.3], [0.30002, 0.46002, 0.29602]),
            ([0.5; 3], 1, [0.3, 0.2, 0.1], [0.3, 0.2, 0.1]),
            ([0.2, 0.6, 0.9], 0, [0.5; 3], [0.1, 0.3, 0.45]),
            ([0.2, 0.6, 0.9], 2, [0.5; 3], [0.2, 0.6, 0.9]),
        ] {
            let m = matrix_color_tint3(tint, 0.85, mode);
            let got: [f32; 3] = std::array::from_fn(|k| m[k][0] * color[0] + m[k][1] * color[1] + m[k][2] * color[2] + m[k][3]);
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 2e-5), "{got:?}, not {want:?}");
        }
    }

    #[test]
    fn color_tint3_takes_tint_amount_and_mode_off_the_stack() {
        use Op::*;
        let tint = Float4([0.2, 0.6, 0.9, 0.3]);
        let rows = |mode: f32| {
            let ops = [tint, Float(0.85), Float(mode), func("MatrixColorTint3"), Store(3), Store(2), Store(1), Store(0)];
            [0, 1, 2, 3].map(|r| value(&[&ops[..], &[Load(r)]].concat()))
        };
        assert_eq!(rows(1.9), matrix_color_tint3([0.2, 0.6, 0.9], 0.85, 1));
        assert_eq!(rows(-0.5), matrix_color_tint3([0.2, 0.6, 0.9], 0.85, 0));
        // An unknown mode leaves the tint and the amount under the identity.
        for mode in [3.0, -1.0, f32::NAN] {
            assert!(matches!(run_ops(&[tint, Float(0.85), Float(mode), func("MatrixColorTint3")]), Err(EvalError::Count(6))), "{mode}");
        }
    }

    #[test]
    fn color_tint3_counts_a_texture_handle_as_zero() {
        use Op::*;
        let h = attribute_hash("t");
        let ctx = Inputs::new().attribute("t", Slot::Texture("a.vtex".into()));
        let tint = Float4([0.2, 0.6, 0.9, 0.3]);
        let rows = |args: [Op; 3]| {
            let [a, b, c] = args;
            let ops = [a, b, c, func("MatrixColorTint3"), Store(3), Store(2), Store(1), Store(0)];
            [0, 1, 2, 3].map(|r| match evaluate(&Expr::from_ops([&ops[..], &[Load(r)]].concat()).encode(), &ctx, Want::Value).unwrap().value {
                Slot::Value(v) => v,
                other => panic!("{other:?}"),
            })
        };
        // As the mode it is 0, as the tint black.
        assert_eq!(rows([tint, Float(0.85), Attribute(h)]), matrix_color_tint3([0.2, 0.6, 0.9], 0.85, 0));
        assert_eq!(rows([Attribute(h), Float(0.85), Float(0.0)]), matrix_color_tint3([0.0; 3], 0.85, 0));
        // As the amount it is 0.
        assert_eq!(rows([tint, Attribute(h), Float(1.0)]), matrix_color_tint3([0.2, 0.6, 0.9], 0.0, 1));
    }

    #[test]
    fn functions_follow_the_engine() {
        use Op::*;
        assert_eq!(value(&[Float(2.0), Float(10.0), func("time"), Mul, func("sin"), Mul, Float(3.0), Add, End]), [3.0; 4]);
        assert_eq!(value(&[Float(5.0), Float(0.0), Float(1.0), func("clamp")]), [1.0; 4]);
        assert_eq!(value(&[Float(-5.0), Float(0.0), Float(1.0), func("clamp")]), [0.0; 4]);
        assert_eq!(value(&[Float(2.0), Float(4.0), Float(0.25), func("lerp")]), [2.5; 4]);
        assert_eq!(value(&[Float(0.0), Float(2.0), Float(1.0), func("smoothstep")]), [0.5; 4]);
        assert_eq!(value(&[Float(1.0), Float(2.0), func("float2")]), [1.0, 2.0, 0.0, 0.0]);
        assert_eq!(value(&[Float(1.0), Float(2.0), Float(3.0), func("float3")]), [1.0, 2.0, 3.0, 0.0]);
        assert_eq!(value(&[Float(1.0), Float(2.0), Float(3.0), Float(4.0), func("float4")]), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(value(&[Float(2.0), Float(3.0), func("step")]), [0.0; 4]);
        assert_eq!(value(&[Float(3.0), Float(3.0), func("step")]), [1.0; 4]);
        assert!(value(&[Float(-4.0), func("sqrt")])[0].is_nan());
        assert_eq!(value(&[Float(0.0), func("sign")]), [0.0; 4]);
        assert_eq!(value(&[Float(-1.5), func("frac")]), [0.5; 4]);
        // RemapVal(v, inLo, inHi, outLo, outHi).
        assert_eq!(value(&[Float(5.0), Float(0.0), Float(10.0), Float(0.0), Float(100.0), func("RemapVal")]), [50.0; 4]);
        assert_eq!(value(&[Float(20.0), Float(0.0), Float(10.0), Float(0.0), Float(100.0), func("RemapValClamped")]), [100.0; 4]);
        assert_eq!(value(&[Float(-1.0), Float(5.0), Float(5.0), Float(7.0), Float(9.0), func("RemapVal")]), [7.0; 4]);
        assert_eq!(value(&[Float4([3.0, 0.0, 4.0, 9.0]), func("length")]), [5.0, 5.0, 5.0, 9.0]);
        assert_eq!(value(&[Float4([3.0, 0.0, 4.0, 9.0]), func("normalize")]), [0.6, 0.0, 0.8, 9.0]);
        assert_eq!(value(&[Float4([0.0, 0.0, 0.0, 9.0]), func("normalize_safe")]), [0.0, 0.0, 1.0, 9.0]);
        assert_eq!(value(&[Float4([2.0, 6.0, 0.0, 0.0]), func("Remap01ScaleOffset")]), [0.25, -0.5, 0.0, 0.0]);
        // 1.055 - 0.055 in f32.
        assert_eq!(value(&[Float4([1.0, 0.0, 0.5, 0.5]), func("SrgbLinearToGamma")]), [0.999_999_94, 0.0, 0.735_356_9, 0.5]);
        assert_eq!(value(&[Float(180.0), func("radians")])[0], 180.0 * f32::from_bits(0x3C8E_FA35));
        assert_eq!(value(&[Float4([1.0, 2.0, 3.0, 4.0]), Float4([5.0, 6.0, 7.0, 8.0]), func("dot4")]), [70.0; 4]);
        assert_eq!(value(&[Float4([1.0, 2.0, 3.0, 4.0]), Float4([5.0, 6.0, 7.0, 8.0]), func("dot2")]), [17.0; 4]);
        assert!(matches!(run_ops(&[Float(1.0), func("MatrixScale")]), Err(EvalError::Unsupported("MatrixScale"))));
        assert_eq!(run_ops(&[func("MatrixIdentity")]), Err(EvalError::Count(4)));
    }

    // Lane 0 of a one-function call on the given arguments.
    fn call(name: &str, args: &[f32]) -> f32 {
        let mut ops: Vec<Op> = args.iter().map(|&x| Op::Float(x)).collect();
        ops.push(func(name));
        value(&ops)[0]
    }

    fn same(a: f32, b: f32) -> bool {
        a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
    }

    #[test]
    fn nan_infinity_and_signed_zero_follow_the_instructions() {
        let (nan, inf) = (f32::NAN, f32::INFINITY);
        let cases: &[(&str, &[f32], f32)] = &[
            // `comiss lo, x; ja → lo`, else `minss hi, x` (the second operand on NaN).
            ("clamp", &[nan, 0.0, 1.0], nan),
            ("clamp", &[0.5, nan, 1.0], 0.5),
            ("clamp", &[2.0, nan, 1.0], 1.0),
            ("clamp", &[0.5, 0.0, nan], 0.5),
            ("clamp", &[-0.0, 0.0, 1.0], -0.0),
            ("clamp", &[inf, 0.0, 1.0], 1.0),
            // `comiss a0, a1; jb → 0`.
            ("step", &[nan, 1.0], 0.0),
            ("step", &[1.0, nan], 0.0),
            ("step", &[-0.0, 0.0], 1.0),
            // `x == 0 → +0`, `comiss 0, x; jbe → 1`, else -1.
            ("sign", &[nan], 1.0),
            ("sign", &[-0.0], 0.0),
            ("sign", &[-inf], -1.0),
            // `minss a0, a1` / `maxss a0, a1`: the second argument on NaN or equal zeros.
            ("min", &[1.0, nan], nan),
            ("min", &[nan, 1.0], 1.0),
            ("min", &[-0.0, 0.0], 0.0),
            ("min", &[0.0, -0.0], -0.0),
            ("max", &[1.0, nan], nan),
            ("max", &[nan, 1.0], 1.0),
            ("max", &[-0.0, 0.0], 0.0),
            // `maxss x, 0` then `minss x, 1`: NaN and -0 give +0.
            ("saturate", &[nan], 0.0),
            ("saturate", &[-0.0], 0.0),
            ("saturate", &[inf], 1.0),
            ("smoothstep", &[0.0, 1.0, nan], 0.0),
            ("smoothstep", &[1.0, 1.0, 1.0], 0.0),
            // RemapVal with equal input bounds: `comiss v - b, 0; jae → d`, else c.
            ("RemapVal", &[nan, 5.0, 5.0, 7.0, 9.0], 7.0),
            ("RemapVal", &[5.0, 5.0, 5.0, 7.0, 9.0], 9.0),
            ("RemapValClamped", &[nan, 5.0, 5.0, 7.0, 9.0], 7.0),
            ("RemapValClamped", &[nan, 0.0, 1.0, 7.0, 9.0], 7.0),
            ("RemapVal", &[nan, 0.0, 1.0, 7.0, 9.0], nan),
            // sqrt: `sqrtss` for x >= 0 and NaN; -0 stays -0.
            ("sqrt", &[-0.0], -0.0),
            ("sqrt", &[inf], inf),
            ("rsqrt", &[0.0], inf),
            ("rsqrt", &[-0.0], -inf),
            ("abs", &[-0.0], 0.0),
            ("frac", &[inf], nan),
            ("frac", &[-0.0], 0.0),
            ("sqr", &[nan], nan),
            ("lerp", &[1.0, inf, 0.0], nan),
            // The sRGB pair: `comiss 0, x; ja → 0`, else `minss 1, x`; NaN goes through the power.
            ("SrgbGammaToLinear", &[nan], nan),
            ("SrgbGammaToLinear", &[-0.0], -0.0),
            ("SrgbGammaToLinear", &[inf], 1.0),
            ("SrgbLinearToGamma", &[nan], nan),
            ("SrgbLinearToGamma", &[-inf], 0.0),
            ("radians", &[inf], inf),
        ];
        for (name, args, want) in cases {
            let got = call(name, args);
            assert!(same(got, *want), "{name}{args:?}: {got} ({:#x}), want {want}", got.to_bits());
        }
        // Remap01ScaleOffset: equal bounds give (0, 1); NaN takes the division.
        assert_eq!(value(&[Op::Float4([3.0, 3.0, 0.0, 0.0]), func("Remap01ScaleOffset")]), [0.0, 1.0, 0.0, 0.0]);
        assert!(value(&[Op::Float4([nan, 3.0, 0.0, 0.0]), func("Remap01ScaleOffset")])[0].is_nan());
        // normalize: NaN length scales by NaN; infinite or huge lengths take the double path (reciprocal times x).
        assert!(value(&[Op::Float4([nan, 0.0, 0.0, 2.0]), func("normalize")])[..3].iter().all(|x| x.is_nan()));
        assert!(same(value(&[Op::Float4([inf, 0.0, 1.0, 2.0]), func("normalize")])[0], nan));
        assert_eq!(value(&[Op::Float4([inf, 0.0, 1.0, 2.0]), func("normalize")])[1..], [0.0, 0.0, 2.0]);
        // 3e30 and 4e30 are not exact in f32, so x is a little under 0.6.
        assert_eq!(value(&[Op::Float4([3e30, 0.0, 4e30, 2.0]), func("normalize")]), [0.599_999_96, 0.0, 0.8, 2.0]);
        // A length that underflows to 0 in f32 zeroes xyz; normalize_safe then gives (0, 0, 1).
        assert_eq!(value(&[Op::Float4([1e-30, 0.0, 0.0, 2.0]), func("normalize")]), [0.0, 0.0, 0.0, 2.0]);
        assert_eq!(value(&[Op::Float4([1e-30, 0.0, 0.0, 2.0]), func("normalize_safe")]), [0.0, 0.0, 1.0, 2.0]);
        assert!(value(&[Op::Float4([nan, 0.0, 0.0, 2.0]), func("normalize_safe")])[0].is_nan());
        assert_eq!(value(&[Op::Float4([inf, 0.0, 0.0, 2.0]), func("length")]), [inf, inf, inf, 2.0]);
    }

    #[test]
    fn a_register_read_before_any_store_is_refused() {
        use Op::*;
        // The engine clears no register: the value would be whatever its stack held.
        assert_eq!(run_ops(&[Load(3)]), Err(EvalError::UnsetRegister { at: 0, reg: 3 }));
        assert_eq!(value(&[Float(2.0), Store(3), Load(3)]), [2.0; 4]);
        assert!(!EvalError::UnsetRegister { at: 0, reg: 3 }.engine_fails());
    }

    #[test]
    fn control_flow_registers_and_jumps() {
        use Op::*;
        // if (1) 5 else 7, with the branch targets as offsets.
        let code = Expr::from_ops([Float(1.0), Branch { then: 10, other: 18 }, Float(5.0), Jump(23), Float(7.0), End]);
        assert_eq!(code.ops()[2].0, 10);
        assert_eq!(code.ops()[4].0, 18);
        assert_eq!(evaluate(&code.encode(), &Empty, Want::Value).unwrap().value, Slot::Value([5.0; 4]));
        let mut b = code.encode();
        b[1..5].copy_from_slice(&0.0f32.to_le_bytes());
        assert_eq!(evaluate(&b, &Empty, Want::Value).unwrap().value, Slot::Value([7.0; 4]));
        // A jump past the end ends the run as the engine does.
        assert_eq!(value(&[Float(4.0), Jump(9999), Float(5.0)]), [4.0; 4]);
        assert_eq!(value(&[Float(4.0), Store(15), Load(15), Load(15), Add]), [8.0; 4]);
        assert_eq!(run_ops(&[Float(4.0), Store(16)]), Err(EvalError::Register { at: 5, reg: 16 }));
        // A call into a subroutine after the END and back: 2 + 1.
        let code = Expr::from_ops([Call(10), Float(1.0), Add, End, Float(2.0), Return]);
        assert_eq!(code.ops()[4].0, 10);
        assert_eq!(evaluate(&code.encode(), &Empty, Want::Value).unwrap().value, Slot::Value([3.0; 4]));
    }

    #[test]
    fn hostile_code_ends_with_an_error() {
        use Op::*;
        assert_eq!(evaluate(&Expr::from_ops([Jump(0)]).encode(), &Empty, Want::Value), Err(EvalError::Steps));
        assert_eq!(evaluate(&Expr::from_ops([Call(0)]).encode(), &Empty, Want::Value), Err(EvalError::CallDepth { at: 0 }));
        assert_eq!(run_ops(&[Return]), Err(EvalError::Return { at: 0 }));
        assert_eq!(run_ops(&[Add]), Err(EvalError::Underflow { at: 0 }));
        assert_eq!(run_ops(&[func("sin")]), Err(EvalError::Underflow { at: 0 }));
        assert_eq!(run_ops(&[Func(60)]), Err(EvalError::Function { at: 0, n: 60 }));
        assert_eq!(evaluate(&[0x07, 1], &Empty, Want::Value), Err(EvalError::Truncated { at: 0 }));
        assert_eq!(evaluate(&[0x30], &Empty, Want::Value), Err(EvalError::UnknownOp { at: 0, op: 0x30 }));
        let many: Vec<Op> = (0..33).map(|_| Float(1.0)).collect();
        assert_eq!(run_ops(&many), Err(EvalError::Overflow { at: 160 }));
        assert_eq!(run_ops(&[]), Err(EvalError::Count(0)));
        assert_eq!(run_ops(&[Float(1.0), Float(2.0)]), Err(EvalError::Count(2)));
        assert!(!EvalError::Steps.engine_fails() && EvalError::Count(2).engine_fails());
        // Short byte patterns run without a panic.
        for a in 0..=255u8 {
            for b in [0u8, 1, 2, 7, 255] {
                let _ = evaluate(&[a, b, 0, 0, 0], &Empty, Want::Value);
                let _ = evaluate(&[0x07, 0, 0, 128, 63, a, b], &Empty, Want::Texture);
            }
        }
    }

    #[test]
    fn attributes_textures_and_params() {
        use Op::*;
        let h = attribute_hash("$SELFILLUM");
        let code = Expr::from_ops([Attribute(h), Float(2.0), Mul, End]).encode();
        assert_eq!(evaluate(&code, &Empty, Want::Value), Err(EvalError::MissingAttribute { at: 0, hash: h }));
        let ctx = Inputs::new().attribute("$selfillum", Slot::Value([0.5; 4]));
        assert_eq!(evaluate(&code, &ctx, Want::Value), Ok(Evaluated { value: Slot::Value([1.0; 4]), constant: false }));
        assert_eq!(evaluate(&Expr::from_ops([Exists(h)]).encode(), &ctx, Want::Value).unwrap().value, Slot::Value([1.0; 4]));
        // A texture attribute is a handle: arithmetic on it fails, as a value it is the wrong kind.
        let ctx = Inputs::new().attribute("uitexture", Slot::Texture("a.vtex".into()));
        let t = attribute_hash("uitexture");
        assert_eq!(evaluate(&Expr::from_ops([Attribute(t)]).encode(), &ctx, Want::Texture).unwrap().value, Slot::Texture("a.vtex".into()));
        assert!(matches!(evaluate(&Expr::from_ops([Attribute(t)]).encode(), &ctx, Want::Value), Err(EvalError::Kind { .. })));
        assert!(matches!(evaluate(&Expr::from_ops([Attribute(t), Float(1.0), Add]).encode(), &ctx, Want::Texture), Err(EvalError::OnTexture { .. })));
        // The interpreter's constant flag.
        assert!(run_ops(&[Float(1.0), func("sin")]).unwrap().constant);
        assert!(!run_ops(&[func("time")]).unwrap().constant);
        assert!(!run_ops(&[Float(0.0), Float(1.0), func("random")]).unwrap().constant);
    }

    #[test]
    fn params_read_their_own_expressions_with_a_depth_limit() {
        struct Loop;
        impl Context for Loop {
            fn param(&self, _hash: u32) -> Option<ParamValue<'_>> {
                Some(ParamValue { constant: Slot::Value([9.0; 4]), expression: Some(&[0x1D, 0, 0, 0, 0, 0]) })
            }
        }
        assert_eq!(evaluate(&[0x1D, 0, 0, 0, 0, 0], &Loop, Want::Value), Err(EvalError::Depth));
        struct Fails;
        impl Context for Fails {
            fn param(&self, _hash: u32) -> Option<ParamValue<'_>> {
                Some(ParamValue { constant: Slot::Value([9.0; 4]), expression: Some(&[0x19, 1, 2, 3, 4, 0]) })
            }
        }
        // A failing param expression gives way to its constant.
        assert_eq!(evaluate(&[0x1D, 0, 0, 0, 0, 0], &Fails, Want::Value).unwrap(), Evaluated { value: Slot::Value([9.0; 4]), constant: false });
    }

    // Param `k` loops `n` times reading param `k + 1` (by hash `k + 1`); the last is a constant.
    struct Chain {
        codes: Vec<Vec<u8>>,
    }

    impl Chain {
        fn new(levels: u32, n: f32) -> Self {
            use Op::*;
            let codes = (0..levels)
                .map(|k| {
                    // r0 = n; loop: r1 = param(k + 1); r0 -= 1; if r0 goto loop; r1.
                    let ops = [
                        Float(n),
                        Store(0),
                        Variable(k + 1),
                        Store(1),
                        Load(0),
                        Float(1.0),
                        Sub,
                        Store(0),
                        Load(0),
                        Branch { then: 7, other: 31 },
                        Load(1),
                        End,
                    ];
                    let e = Expr::from_ops(ops);
                    assert_eq!((e.ops()[2].0, e.ops()[10].0), (7, 31));
                    e.encode()
                })
                .collect();
            Chain { codes }
        }
    }

    impl Context for Chain {
        fn param(&self, hash: u32) -> Option<ParamValue<'_>> {
            let code = usize::try_from(hash).ok().and_then(|i| self.codes.get(i)).map(Vec::as_slice);
            Some(ParamValue { constant: Slot::Value([1.0; 4]), expression: code })
        }
    }

    // Runs the chain on a thread so a lost shared budget fails instead of hanging.
    fn bounded(chain: Chain) -> (Result<Evaluated, EvalError>, std::time::Duration) {
        use std::{
            sync::mpsc,
            time::{Duration, Instant},
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let start = Instant::now();
            let out = evaluate(&chain.codes[0], &chain, Want::Value);
            let _ = tx.send((out, start.elapsed()));
        });
        rx.recv_timeout(Duration::from_secs(5)).expect("evaluation did not stop: the step budget is not shared")
    }

    #[test]
    fn one_step_budget_covers_every_nested_param() {
        use std::time::Duration;
        // Within the depth limit: 4 levels of 2,000 turns would be 1.6e13 ops with a budget per run.
        let (out, took) = bounded(Chain::new(4, 2000.0));
        assert_eq!(out, Err(EvalError::Steps));
        assert!(took < Duration::from_secs(2), "{took:?}");
        // The review's shape: nine levels deep stops on the depth limit.
        let (out, took) = bounded(Chain::new(9, 2000.0));
        assert!(matches!(out, Err(EvalError::Steps | EvalError::Depth)));
        assert!(took < Duration::from_secs(2), "{took:?}");
        // A small chain still runs to its value.
        let chain = Chain::new(3, 3.0);
        assert_eq!(evaluate(&chain.codes[0], &chain, Want::Value).unwrap().value, Slot::Value([1.0; 4]));
    }
}
