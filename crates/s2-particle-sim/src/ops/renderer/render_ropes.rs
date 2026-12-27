// Draws a band from each particle to the next one.
use s2_particle_sim::draw::{
    scaled, tinted, Animation, DrawCx, Look, Orientation, Scales, Sort, SpriteParams, StripBatch, StripPoint, StripRecord, StripSettings, StripTexture,
};
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Particles;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RenderRopes",
    list: List::Renderers,
    engine: &[0x2E1FA0, 0x33BB20, 0x33A700, 0x336850, 0x2E11C0, 0x2E3740, 0x2DFF20, 0x2E02F0],
    notes: &[],
    build,
};

/// Segments the engine draws at once.
const BATCH: usize = 441;

struct Ropes {
    look: Look,
    settings: StripSettings,
    size: [f32; 4],
    along: Along,
    reverse: bool,
    closed: bool,
    /// Where it differs between neighbours, the rope is cut.
    split: Option<Attribute>,
    /// Whether particles of one split value stand together.
    grouped: bool,
    normal: Option<Attribute>,
}

/// Where the texture is along the rope.
struct Along {
    world_size: FloatValue,
    scroll: FloatValue,
    offset: FloatValue,
    params_point: Option<usize>,
    /// What the distance of two points adds to the three.
    by_distance: Option<([usize; 2], [f32; 3])>,
    scalar: Option<(Attribute, f32)>,
}

// The defaults are those of the constructor, `2DFF20`.
fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let look = Look::new(b)?;
    b.ignore_unwatched()?;
    // Which particle's lifetime or frame a segment goes by is not read.
    b.expect("m_nAnimationType", look.settings().animation == Animation::FixedRate);
    b.expect_false("m_bDrawAsOpaque")?;
    // The normals change no record, only a flag that no program of the shader looks at (`2E3740`).
    b.ignore(&["m_bGenerateNormals"]);
    b.ignore(&["m_flRadiusTaper", "m_flSubPixelAAScale", "m_nSortMethod"]);
    let normal = b.attribute_or("m_nVectorFieldForOrientation", Attribute::NORMAL)?;
    let split = b.int_or("m_nSplitField", 47)?;
    let split = if split == 19 { None } else { Some(b.attribute_or("m_nSplitField", Attribute::ROPE_SEGMENT_ID)?) };
    let grouped = b.bool_or("m_bSortBySegmentID", false)?;
    let closed = b.bool_or("m_bClosedLoop", false)?;
    // A grouped rope closes only when nothing sets the field, which is not looked for.
    b.expect("m_bClosedLoop", !(grouped && closed));
    let steps = [b.int_or("m_nMinTesselation", 1)?, b.int_or("m_nMaxTesselation", 128)?].map(|n| n.clamp(1, 128));
    let settings = StripSettings {
        limits_size: b.bool_or("m_bEnableFadingAndClamping", false)?,
        clamp_v: b.bool_or("m_bClampV", false)?,
        steps,
        step_scale: b.float_or("m_flTessScale", 1.0)?,
        ..StripSettings::new(look.settings(), Sort::CreationTime, StripTexture::Along)
    };
    Ok(Built::renderer(Ropes {
        size: [
            b.float_or("m_flMinSize", 0.0)?,
            b.float_or("m_flMaxSize", 2000.0)?,
            b.float_or("m_flStartFadeSize", 1000.0)?,
            b.float_or("m_flEndFadeSize", 2000.0)?,
        ],
        along: along(b)?,
        reverse: b.bool_or("m_bReverseOrder", false)?,
        closed,
        split,
        grouped,
        normal: matches!(settings.orientation, Orientation::ParticleNormal | Orientation::ScreenAlignToNormal).then_some(normal),
        look,
        settings,
    }))
}

fn along(b: &mut Build<'_>) -> Result<Along, BuildError> {
    let points = [b.int_or("m_nScaleCP1", -1)?, b.int_or("m_nScaleCP2", -1)?].map(|p| usize::try_from(p).ok());
    let factors = [
        b.float_or("m_flScaleVSizeByControlPointDistance", 0.0)?,
        b.float_or("m_flScaleVScrollByControlPointDistance", 0.0)?,
        b.float_or("m_flScaleVOffsetByControlPointDistance", 0.0)?,
    ];
    let field = b.attribute_or("m_nScalarFieldForTextureCoordinate", Attribute::CREATION_TIME)?;
    let scale = b.float_or("m_flScalarAttributeTextureCoordScale", 1.0)?;
    Ok(Along {
        world_size: b.float_input_or("m_flTextureVWorldSize", 10.0)?,
        scroll: b.float_input_or("m_flTextureVScrollRate", 0.0)?,
        offset: b.float_input_or("m_flTextureVOffset", 0.0)?,
        params_point: usize::try_from(b.int_or("m_nTextureVParamsCP", -1)?).ok(),
        by_distance: match points {
            [Some(a), Some(z)] if factors.iter().any(|f| *f > 0.0) => Some(([a, z], factors)),
            _ => None,
        },
        scalar: b.bool_or("m_bUseScalarForTextureCoordinate", false)?.then_some((field, scale)),
    })
}

impl Along {
    /// World length of one repeat, scroll rate and offset (`2E1FA0`).
    fn values(&self, cx: &mut DrawCx<'_>) -> [f32; 3] {
        let (scroll, offset, size) = (self.scroll.collection(cx), self.offset.collection(cx), self.world_size.collection(cx));
        let mut v = [size, scroll, offset];
        if let Some(p) = self.params_point {
            v = cx.points().get(p).position;
        } else if let Some(([a, z], factors)) = self.by_distance {
            let far = distance(cx.points().get(a).position, cx.points().get(z).position);
            for (v, factor) in v.iter_mut().zip(factors) {
                if factor > 0.0 {
                    *v += factor * far;
                }
            }
        }
        [v[0].max(f32::EPSILON), v[1], v[2]]
    }
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    let [x, y, z] = math::sub(a, b);
    (z * z + y * y + x * x).sqrt()
}

/// What a frame leaves to the next one, so that the texture stays where it is when the first particle dies.
#[derive(Debug, Clone, Default, PartialEq)]
struct Lost {
    length: f32,
    last: f32,
    first_id: Option<i32>,
}

/// One segment that is drawn: its four particles and where the texture is at both ends.
struct Segment {
    at: [usize; 4],
    v: [f32; 2],
}

impl Ropes {
    /// The particles as a grouped rope takes them (`2E02F0`): the group of the first particle first.
    fn order(&self, p: &Particles) -> Option<Vec<usize>> {
        let split = self.split.filter(|_| self.grouped)?;
        let mut groups = Vec::new();
        let mut order = Vec::with_capacity(p.len());
        for i in 0..p.len() {
            let value = p.get(split, i);
            let group = groups.iter().position(|g| *g == value).unwrap_or(groups.len());
            if group == groups.len() {
                groups.push(value);
            }
            order.push((group, i));
        }
        order.sort_unstable();
        Some(order.into_iter().map(|(_, i)| i).collect())
    }

    /// Goes along the rope as `33BB20` does and gives the length of the last segment of the first batch.
    fn walk(&self, cx: &DrawCx<'_>, start: f32, mut each: impl FnMut(Segment)) -> f32 {
        let p = cx.particles();
        let last = p.len() - 1;
        let order = self.order(p);
        let place = |i: isize| match &order {
            Some(order) => order[i.clamp(0, last as isize) as usize],
            None if self.closed => i.rem_euclid(p.len() as isize) as usize,
            None => i.clamp(0, last as isize) as usize,
        };
        let group = |i: usize| self.split.map(|a| p.get(a, i));
        let cuts = (0..last as isize).filter(|i| group(place(*i)) != group(place(i + 1))).count();
        let mut u = start;
        let (mut i, mut hold, mut last_length) = (0, 0, 0.0);
        for n in 0..last + usize::from(self.closed) + 3 * cuts {
            if n % BATCH == 0 {
                hold = 0;
            }
            let mut at = [-1, 0, 1, 2].map(|k| place(i + k));
            let (mut hidden, mut cut) = (false, false);
            if cuts > 0 {
                let [a, b, c] = [at[1], at[2], at[3]].map(group);
                if hold > 0 {
                    at[0] = at[1];
                    hidden = a != b;
                } else {
                    cut = a != b;
                    if a != b && b != c && a != c {
                        (hidden, cut) = (true, false);
                    }
                }
                if a == b && b != c {
                    at[3] = at[2];
                }
            }
            if self.reverse {
                at = at.map(|k| last - k);
            }
            let ends = [at[1], at[2]];
            let length = distance(p.vector(Attribute::POSITION, ends[0]), p.vector(Attribute::POSITION, ends[1]));
            let next = length + u;
            let v = match self.along.scalar {
                Some((field, scale)) => {
                    let first = scale * p.float(field, ends[0]);
                    [first, if ends[1] == 0 { first } else { scale * p.float(field, ends[1]) }]
                }
                None => [u, if ends[1] == 0 && !self.closed { 0.0 } else { next }],
            };
            if n < BATCH {
                last_length = next - u;
            }
            u = next;
            if !(hidden || cut || hold > 1 || length == 0.0) {
                each(Segment { at, v });
            }
            if cut {
                hold = 3;
            } else {
                hold = i32::max(hold - 1, 0);
                i += isize::from(hold < 2);
            }
        }
        last_length
    }

    // The colour is cut to a byte, the scale of the alpha counts twice.
    fn color(&self, cx: &DrawCx<'_>, i: usize, s: &Scales) -> [u8; 4] {
        let p = cx.particles();
        let [r, g, b] = tinted(p.vector(Attribute::TINT, i).map(|v| truncate(v * 255.0) as u8), s.blend, s.color);
        let alpha = (s.alpha * 255.0 * p.float(s.alpha2, i) * p.float(Attribute::ALPHA, i)).clamp(0.0, 255.0);
        [r, g, b, scaled(truncate(alpha) as u8, s.alpha)]
    }
}

impl Renderer for Ropes {
    type Batch = StripBatch;
    type State = Lost;

    // `2DFE90`
    fn access(&self) -> Access {
        let mut reads = self.look.reads().with(Attribute::ID).with(Attribute::YAW).with(Attribute::PITCH);
        for a in [self.normal, self.split, self.along.scalar.map(|(field, _)| field)].into_iter().flatten() {
            reads |= a.set();
        }
        let writes = if self.split.is_some() { Attribute::ROPE_SEGMENT.set() } else { AttributeSet::EMPTY };
        Access { reads, writes, keep_order: true, ..Access::default() }
    }

    fn settings(&self) -> StripSettings {
        self.settings.clone()
    }

    // `2E0E30`
    fn follow(&self, _lost: &mut Lost, cx: &mut DrawCx<'_>, shown: bool, _most: usize) {
        if shown {
            cx.is_on_again();
        }
    }

    fn remember(&self, lost: &mut Lost, cx: &mut DrawCx<'_>) {
        if cx.particles().len() < 2 {
            return;
        }
        let [world_size, scroll, _] = self.along.values(cx);
        let id = cx.particles().int(Attribute::ID, 0);
        if lost.first_id != Some(id) {
            if lost.first_id.is_some() {
                lost.length = (lost.last + lost.length) % world_size;
            }
            lost.first_id = Some(id);
        }
        let s = self.look.scales(cx);
        if s.alpha != 0.0 && s.radius != 0.0 {
            let start = scroll * cx.time().current + lost.length;
            lost.last = self.walk(cx, start, |_| ());
        }
    }

    fn draw(&self, lost: &Lost, cx: &mut DrawCx<'_>, out: &mut StripBatch) {
        let [world_size, scroll, offset] = self.along.values(cx);
        out.v = [offset, 1.0 / world_size];
        let [min_size, max_size, start_fade_size, end_fade_size] = self.size;
        out.params = SpriteParams { min_size, max_size, start_fade_size, end_fade_size, center_offset: [0.0; 2], ..self.look.params(cx, &mut out.textures) };
        out.lit = self.look.is_lit(&out.params);
        let s = self.look.scales(cx);
        if cx.particles().len() < 2 || s.alpha == 0.0 || s.radius == 0.0 {
            return;
        }
        let (p, now) = (cx.particles(), cx.time().current);
        self.walk(cx, scroll * now + lost.length, |Segment { at, v }| {
            let [_, from, to, _] = at;
            out.records.push(StripRecord {
                extra1: p.float(Attribute::EXTRA_DATA1, from),
                age: now,
                extra2: p.float(Attribute::EXTRA_DATA2, from),
                v,
                colors: [from, to].map(|i| self.color(cx, i, &s)),
                points: at.map(|i| StripPoint { position: p.vector(Attribute::POSITION, i), radius: s.radius * p.float(Attribute::RADIUS, i) }),
                roll: p.float(Attribute::ROTATION, from),
                yaw: p.float(Attribute::YAW, from),
                pitch: p.float(Attribute::PITCH, from),
                normals: self.normal.map_or_else(Default::default, |a| [from, to].map(|i| p.vector(a, i))),
                ..StripRecord::default()
            });
        });
    }
}
