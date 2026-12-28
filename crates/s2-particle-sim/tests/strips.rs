//! What a renderer of ropes or trails can count on.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::draw::{DrawCx, DrawList, RendererSettings, Sort, StripBatch, StripPoint, StripRecord, StripSettings};
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Options;

static ROPES: ClassDef = ClassDef { name: "C_OP_RenderRopes", list: List::Renderers, engine: &[], notes: &[], build };

struct Ropes;

fn build(_: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::renderer(Ropes))
}

impl Renderer for Ropes {
    type Batch = StripBatch;
    /// Frames, and the last one's particles.
    type State = (u32, usize);

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    fn settings(&self) -> StripSettings {
        let mut s = StripSettings::default();
        (s.sort, s.steps, s.step_scale) = (Sort::CreationTime, [1, 128], 1.0);
        s
    }

    fn remember(&self, state: &mut (u32, usize), cx: &mut DrawCx<'_>) {
        *state = (state.0 + 1, cx.particles().len());
    }

    fn draw(&self, state: &(u32, usize), cx: &mut DrawCx<'_>, out: &mut StripBatch) {
        out.v = [state.0 as f32, state.1 as f32];
        for i in 1..cx.particles().len() {
            let mut r = StripRecord::default();
            r.points = [i - 1, i - 1, i, i].map(|i| {
                let mut p = StripPoint::default();
                (p.position, p.radius) = (cx.vector(Attribute::POSITION, i), 1.0);
                p
            });
            r.sequence = 2.0;
            out.records.push(r);
        }
    }
}

#[test]
fn strips_and_sprites_share_a_list() {
    let sprites = || class("C_OP_RenderSprites", vec![]);
    let ropes = class("C_OP_RenderRopes", vec![]);
    let off = class("C_OP_RenderRopes", vec![("m_flOpStrength", num(0.0))]);
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(60.0))]);
    let e = effect(vec![("m_Emitters", arr(vec![stream])), ("m_Renderers", arr(vec![sprites(), ropes, sprites(), off]))]);
    let mut sim = play_class(&vec![("root", e)], &ROPES, Options::seeded(1));
    let settings: Vec<_> = sim.program().renderers().map(|(i, s)| (i, matches!(s, RendererSettings::Strip(_)))).collect();
    assert_eq!(settings, [(0, false), (1, true), (2, false), (3, true)]);

    let mut list = DrawList::default();
    (0..4).for_each(|_| _ = sim.step(FRAME));
    sim.draw(&mut list);
    let copy = sim.clone();
    // Drawing twice changes nothing, nor does the list's past.
    let first = list.clone();
    sim.draw(&mut list);
    assert_eq!(list, first);
    assert_eq!(list.sprites.iter().map(|b| b.renderer).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(list.strips.iter().map(|b| (b.renderer, b.records.len())).collect::<Vec<_>>(), [(1, sim.count() - 1)]);
    assert_eq!(list.strips[0].particles, sim.count());
    assert_eq!(list.strips[0].v, [4.0, sim.count() as f32]);
    let mut bytes = Vec::new();
    list.strips[0].write(&mut bytes);
    assert_eq!(bytes.len(), 148 * (sim.count() - 1));
    list.strips[0].map_sequences(&[4, 5, 6]);
    assert_eq!(list.strips[0].records[0].sequence, 6.0);

    // Its memory goes along with a copy and stays over a restart.
    copy.draw(&mut list);
    assert_eq!(list, first);
    sim.restart();
    sim.step(FRAME);
    sim.draw(&mut list);
    assert_eq!(list.strips[0].v[0], 5.0);
}

fn by_number(factor: f64) -> Node {
    obj(vec![("m_nType", s("PF_TYPE_PARTICLE_NUMBER")), ("m_nMapType", s("PF_MAP_TYPE_MULT")), ("m_flMultFactor", num(factor))])
}

fn vector(field: Attribute, value: Node) -> Node {
    class("C_INIT_InitVec", vec![("m_nOutputField", int(field.index() as i64)), ("m_InputValue", value)])
}

// `BFFF0`: started one at a time, a particle's number counts twice in a vector.
fn along_x() -> Node {
    obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")), ("m_FloatComponentX", by_number(5.0))])
}

/// Particles 10 apart along x, and the renderer's batch after so many frames.
fn rope(count: f64, frames: usize, more: Vec<Node>, fields: Vec<(&str, Node)>) -> StripBatch {
    let inits = [vec![vector(Attribute::POSITION, along_x())], more].concat();
    let e = effect(vec![
        ("m_Emitters", arr(vec![burst(count)])),
        ("m_Initializers", arr(inits)),
        ("m_Operators", arr(vec![decay()])),
        ("m_Renderers", arr(vec![class("C_OP_RenderRopes", fields)])),
    ]);
    last_strips(&e, frames)
}

fn last_strips(e: &ParticleFile, frames: usize) -> StripBatch {
    let mut sim = sim(e, 1);
    assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
    (0..frames).for_each(|_| _ = sim.step(FRAME));
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list.strips.remove(0)
}

fn long_life() -> Node {
    init(Attribute::LIFETIME, num(9.0))
}

/// The four places along x, and v.
fn segments(b: &StripBatch) -> Vec<([f32; 4], [f32; 2])> {
    b.records.iter().map(|r| (r.points.map(|p| p.position[0]), r.v)).collect()
}

// 33BB20
#[test]
fn a_rope_goes_from_particle_to_particle() {
    let of = |fields| rope(4.0, 1, vec![long_life()], fields);
    let open = of(vec![]);
    let expected = [([0.0, 0.0, 10.0, 20.0], [0.0, 10.0]), ([0.0, 10.0, 20.0, 30.0], [10.0, 20.0]), ([10.0, 20.0, 30.0, 30.0], [20.0, 30.0])];
    assert_eq!(segments(&open), expected);
    assert_eq!((open.v, open.particles, open.records[0].age), ([0.0, 0.1], 4, FRAME));

    let closed = of(vec![("m_bClosedLoop", yes())]);
    assert_eq!(segments(&closed)[2..], [([10.0, 20.0, 30.0, 0.0], [20.0, 30.0]), ([20.0, 30.0, 0.0, 10.0], [30.0, 60.0])]);
    // The last one of a reversed rope ends at 0.
    let reversed = of(vec![("m_bReverseOrder", yes())]);
    let expected = [([30.0, 30.0, 20.0, 10.0], [0.0, 10.0]), ([30.0, 20.0, 10.0, 0.0], [10.0, 20.0]), ([20.0, 10.0, 0.0, 0.0], [20.0, 0.0])];
    assert_eq!(segments(&reversed), expected);

    assert_eq!(rope(1.0, 1, vec![long_life()], vec![]).records.len(), 0);
    assert_eq!(of(vec![("m_flRadiusScale", num(0.0))]).records.len(), 0);
    let scrolled = of(vec![("m_flTextureVScrollRate", num(60.0)), ("m_flTextureVOffset", num(3.0)), ("m_flTextureVWorldSize", num(4.0))]);
    assert_eq!((scrolled.v, scrolled.records[0].v), ([3.0, 0.25], [60.0 * FRAME, 60.0 * FRAME + 10.0]));
    let scalar = of(vec![
        ("m_bUseScalarForTextureCoordinate", yes()),
        ("m_nScalarFieldForTextureCoordinate", int(3)),
        ("m_flScalarAttributeTextureCoordScale", num(2.0)),
    ]);
    assert_eq!(scalar.records[1].v, [10.0, 10.0]);
}

// 33BB20: particles 0 and 1 are one part, 2 and 3 the other; the texture goes on over the three hidden segments.
#[test]
fn a_rope_is_cut_where_its_segments_change() {
    let parts = init(Attribute::ROPE_SEGMENT_ID, by_number(0.5));
    let cut = rope(4.0, 1, vec![long_life(), parts], vec![]);
    assert_eq!(segments(&cut), [([0.0, 0.0, 10.0, 10.0], [0.0, 10.0]), ([20.0, 20.0, 30.0, 30.0], [40.0, 50.0])]);
}

/// Segments 0, 1, 0, 1.
fn second_of_two() -> Vec<(&'static str, Node)> {
    vec![
        ("m_nType", s("PF_TYPE_PARTICLE_NUMBER")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_nInputMode", s("PF_INPUT_MODE_LOOPED")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(2.0)),
        ("m_flOutput0", num(0.0)),
        ("m_flOutput1", num(2.0)),
    ]
}

// 2E02F0: the groups stand in the order of their first particles.
#[test]
fn a_rope_takes_the_particles_of_a_segment_together() {
    let parts = init(Attribute::ROPE_SEGMENT_ID, obj(second_of_two()));
    let of = |more: Vec<(&str, Node)>| segments(&rope(4.0, 1, vec![long_life(), parts.clone()], more));
    let grouped = || ("m_bSortBySegmentID", yes());
    assert_eq!(of(vec![]), []);
    assert_eq!(of(vec![grouped()]), [([0.0, 0.0, 20.0, 20.0], [0.0, 20.0]), ([10.0, 10.0, 30.0, 30.0], [50.0, 70.0])]);
    // Turned round it takes the counterpart of each particle.
    let back = [[30.0, 30.0, 10.0, 10.0], [20.0, 20.0, 0.0, 0.0]];
    assert_eq!(of(vec![grouped(), ("m_bReverseOrder", yes())]).iter().map(|(x, _)| *x).collect::<Vec<_>>(), back);
    // Nothing sets the field: one group.
    let plain = |more| segments(&rope(4.0, 1, vec![long_life()], more));
    assert_eq!(plain(vec![grouped()]), plain(vec![]));
    let closed = || ("m_bClosedLoop", yes());
    assert_eq!(plain(vec![grouped(), closed()]), plain(vec![closed()]));
    // With a list a closed rope stops at its ends (33BB20).
    assert_eq!(of(vec![grouped(), closed()]).len(), 2);
}

// 2E0E00, 2E0E30: the field all four share later puts them in no other order.
#[test]
fn a_rope_is_sorted_only_when_particles_come_or_go() {
    let parts = init(Attribute::SCRATCH_FLOAT, obj(second_of_two()));
    let later = {
        let at = ["m_flOpStartFadeInTime", "m_flOpEndFadeInTime"].map(|f| (f, num(0.05)));
        class("C_OP_SetFloat", [vec![("m_nOutputField", int(18)), ("m_InputValue", num(7.0))], at.to_vec()].concat())
    };
    let e = effect(vec![
        ("m_Emitters", arr(vec![burst(4.0)])),
        ("m_Initializers", arr(vec![long_life(), parts, vector(Attribute::POSITION, along_x())])),
        ("m_Operators", arr(vec![later])),
        ("m_Renderers", arr(vec![class("C_OP_RenderRopes", vec![("m_bSortBySegmentID", yes()), ("m_nSplitField", int(18))])])),
    ]);
    let ends: Vec<_> = segments(&last_strips(&e, 9)).iter().map(|(x, _)| [x[1], x[2]]).collect();
    assert_eq!(ends, [[0.0, 20.0], [20.0, 10.0], [10.0, 30.0]]);
}

// 2E02F0: the place in the group, how far along it is and the last place, for the step after.
#[test]
fn a_grouped_rope_numbers_its_particles() {
    let place = || vec![("m_nType", s("PF_TYPE_PARTICLE_ROPE_SEGMENT"))];
    let from_last = || [place(), vec![("m_bReverseOrder", yes())]].concat();
    let along = || vec![("m_nType", s("PF_TYPE_PARTICLE_ROPE_SEGMENT_NORMALIZED"))];
    let of = |input: Vec<(&str, Node)>, fields: Vec<(&str, Node)>| {
        let copy = class("C_OP_SetFloat", vec![("m_nOutputField", int(18)), ("m_InputValue", obj(input))]);
        let e = effect(vec![
            ("m_Emitters", arr(vec![burst(5.0)])),
            ("m_Initializers", arr(vec![long_life(), init(Attribute::ROPE_SEGMENT_ID, obj(second_of_two()))])),
            ("m_Operators", arr(vec![copy.clone()])),
            ("m_Renderers", arr(vec![class("C_OP_RenderRopes", fields)])),
        ]);
        let mut sim = sim(&e, 1);
        assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
        [(); 2].map(|()| {
            sim.step(FRAME);
            let p = sim.particles();
            (0..5).map(|i| (p.vector(Attribute::ROPE_SEGMENT, i), p.float(Attribute::SCRATCH_FLOAT, i))).collect::<Vec<_>>()
        })
    };
    let sorted = || vec![("m_bSortBySegmentID", yes())];
    let [first, second] = of(along(), sorted());
    assert_eq!(first.iter().map(|p| p.0).collect::<Vec<_>>(), [[0.0, 0.0, 2.0], [0.0, 0.0, 1.0], [1.0, 0.5, 2.0], [1.0; 3], [2.0, 1.0, 2.0]]);
    assert_eq!([first, second].map(|s| s.iter().map(|p| p.1).collect::<Vec<_>>()), [vec![0.0; 5], vec![0.0, 0.0, 0.5, 1.0, 1.0]]);
    assert_eq!(of(along(), vec![])[1], vec![([0.0; 3], 0.0); 5]);
    let second = |input| of(input, sorted())[1].iter().map(|p| p.1).collect::<Vec<_>>();
    assert_eq!([second(place()), second(from_last())], [[0.0, 0.0, 1.0, 1.0, 2.0], [2.0, 1.0, 1.0, 0.0, 0.0]]);
}

// 2E1FA0
#[test]
fn the_texture_of_a_rope_stays_when_its_first_particle_dies() {
    // Particle 0 dies in the second frame.
    let more = class(
        "C_INIT_InitFloat",
        vec![
            ("m_nOutputField", int(Attribute::LIFETIME.index() as i64)),
            ("m_InputValue", num(f64::from(FRAME) * 1.5)),
            ("m_nSetMethod", s("PARTICLE_SET_ADD_TO_CURRENT_VALUE")),
        ],
    );
    let v = |frames| {
        let b = rope(4.0, frames, vec![init(Attribute::LIFETIME, by_number(9.0)), more.clone()], vec![("m_flTextureVWorldSize", num(7.0))]);
        (b.particles, b.records[0].v)
    };
    assert_eq!([v(1), v(2), v(3)], [(4, [0.0, 10.0]), (3, [3.0, 13.0]), (3, [3.0, 13.0])]);
}

// 33BB20: segments are drawn 441 at a time. The length kept is that of the first batch's last segment, here 10, not that of
// the one which closes the rope, 4980.
#[test]
fn a_long_rope_loses_the_length_of_its_first_batch() {
    let more = class(
        "C_INIT_InitFloat",
        vec![
            ("m_nOutputField", int(Attribute::LIFETIME.index() as i64)),
            ("m_InputValue", num(f64::from(FRAME) * 1.5)),
            ("m_nSetMethod", s("PARTICLE_SET_ADD_TO_CURRENT_VALUE")),
        ],
    );
    let b = rope(500.0, 2, vec![init(Attribute::LIFETIME, by_number(9.0)), more], vec![("m_flTextureVWorldSize", num(7.0)), ("m_bClosedLoop", yes())]);
    assert_eq!((b.particles, b.records.len(), b.records[0].v), (499, 499, [3.0, 13.0]));
}

// 33BB20: a cut takes three more segments, which the end of a batch ends too.
#[test]
fn a_cut_ends_with_its_batch() {
    let parts = init(Attribute::ROPE_SEGMENT_ID, by_number(1.0 / 439.5));
    let b = rope(500.0, 1, vec![long_life(), parts, init(Attribute::EXTRA_DATA1, by_number(1.0))], vec![]);
    assert_eq!((b.records.len(), b.records.last().map(|r| r.extra1)), (497, Some(497.0)));
}

// 33BB20
#[test]
fn a_rope_cuts_its_colours_and_scales_alpha_twice() {
    let b = rope(2.0, 1, vec![long_life(), vector(Attribute::TINT, nums(&[0.5, 1.0, 0.25]))], vec![("m_flAlphaScale", num(0.5))]);
    assert_eq!(b.records[0].colors, [[127, 255, 63, 64]; 2]);
    assert_eq!(b.records[0].upright, [0, 0]);
}

fn trail(more: Vec<Node>, fields: Vec<(&str, Node)>) -> StripRecord {
    trails(more, fields).records[0]
}

fn trails(more: Vec<Node>, fields: Vec<(&str, Node)>) -> StripBatch {
    let inits = [vec![vector(Attribute::POSITION, nums(&[0.0, 0.0, 100.0])), init(Attribute::TRAIL_LENGTH, num(0.5))], more].concat();
    let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", arr(inits)), ("m_Renderers", arr(vec![class("C_OP_RenderTrails", fields)]))]);
    last_strips(&e, 1)
}

// 2DCE00
#[test]
fn a_trail_takes_a_negative_scale_for_1_and_0_for_nothing() {
    let radii = |scale: f64| {
        let b = trails(vec![], vec![("m_nPrevPntSource", int(17)), ("m_flRadiusScale", num(scale))]);
        b.records.iter().map(|r| r.points[1].radius).collect::<Vec<_>>()
    };
    assert_eq!([2.0, 1.0, -2.0].map(radii), [[10.0], [5.0], [5.0]]);
    assert_eq!(radii(0.0), []);
}

/// Heights and radii.
fn band(r: &StripRecord) -> [[f32; 4]; 2] {
    [r.points.map(|p| p.position[2].round()), r.points.map(|p| p.radius)]
}

// 34DDA0, 3339A0
#[test]
fn a_trail_ends_at_its_particle() {
    // An attribute nothing sets stays at the origin.
    let from_origin = |more: Vec<(&'static str, Node)>| trail(vec![], [vec![("m_nPrevPntSource", int(17))], more].concat());
    let plain = from_origin(vec![]);
    assert_eq!(band(&plain), [[0.0, 50.0, 100.0, 150.0], [5.0; 4]]);
    assert_eq!((plain.upright, plain.crop, plain.sequence1), ([255, 255], [0, 0], 0.0));
    assert_eq!(band(&from_origin(vec![("m_flForwardShift", num(1.0))]))[0], [50.0, 100.0, 150.0, 200.0]);
    assert_eq!(band(&from_origin(vec![("m_flMaxLength", num(20.0))]))[0], [60.0, 80.0, 100.0, 120.0]);
    assert_eq!(band(&from_origin(vec![("m_flConstrainRadiusToLengthRatio", num(0.05))]))[1], [2.5; 4]);
    // It is one frame old.
    assert_eq!(band(&from_origin(vec![("m_flLengthFadeInTime", num(f64::from(FRAME) * 2.0))]))[0], [50.0, 75.0, 100.0, 125.0]);
    let tapered = from_origin(vec![("m_flRadiusTaper", num(0.5)), ("m_flTailAlphaScale", num(0.5)), ("m_vecHeadColorScale", nums(&[1.0, 0.0, 1.0]))]);
    assert_eq!(band(&tapered)[1], [0.0, 2.5, 5.0, 7.5]);
    assert_eq!(tapered.colors, [[255, 255, 255, 128], [255, 0, 255, 255]]);

    // The way of one step counts by the second, up to the greatest length.
    let moved = |fields| trail(vec![vector(Attribute::PREVIOUS_POSITION, nums(&[0.0; 3]))], fields);
    assert_eq!(band(&moved(vec![]))[0][1], -1900.0);
    assert_eq!(band(&moved(vec![("m_bIgnoreDT", yes())]))[0][1], 50.0);
}

// 2CDDF0, 2CFA80
#[test]
fn the_shared_fields_reach_a_strip() {
    let entry = |kind: &str| obj(vec![("m_nTextureType", s(kind))]);
    let normals = || entry("SPRITECARD_TEXTURE_NORMALMAP");
    let shown = |force: Option<&str>, kind: &str| {
        let mut fields = vec![
            ("m_flCenterYOffset", num(1.0)),
            ("m_nHSVShiftControlPoint", int(62)),
            ("m_vecTexturesInput", arr(vec![entry("SPRITECARD_TEXTURE_DIFFUSE"), normals(), entry(kind)])),
        ];
        fields.extend(force.map(|v| ("m_nCropTextureOverride", s(v))));
        let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class("C_OP_RenderTrails", fields)]))]);
        let mut sim = sim(&e, 1);
        assert_eq!(reasons(&e), []);
        sim.set_point(62, ControlPoint::at([0.5, 0.25, -0.5]));
        sim.step(FRAME);
        let mut list = DrawList::default();
        sim.draw(&mut list);
        let Some((_, RendererSettings::Strip(settings))) = sim.program().renderers().next() else { panic!() };
        assert_eq!((settings.textures.len(), list.strips[0].textures.len()), (2, 2));
        (settings.crops, list.strips[0].params.hsv_shift, list.strips[0].params.center_offset)
    };
    let [table, bends] = ["SPRITECARD_TEXTURE_1D_COLOR_LOOKUP", "SPRITECARD_TEXTURE_UVDISTORTION"];
    assert_eq!(shown(None, table), (true, [0.5, 0.25, -0.5], [0.0; 2]));
    assert!(!shown(None, bends).0);
    assert!(shown(Some("PARTICLE_SEQUENCE_CROP_OVERRIDE_FORCE_ON"), bends).0);
    assert!(!shown(Some("PARTICLE_SEQUENCE_CROP_OVERRIDE_FORCE_OFF"), table).0);
}

// 2E3740
#[test]
fn a_rope_with_normals_of_its_own_is_the_same_rope() {
    let drawn = |fields| rope(3.0, 2, vec![long_life()], fields);
    let plain = drawn(vec![]);
    assert_eq!((drawn(vec![("m_bGenerateNormals", yes())]), plain.records.len()), (plain, 2));
}

// 3339A0
#[test]
fn a_trail_can_be_flipped_and_cropped() {
    let turned = trail(vec![init(Attribute::YAW, num(200.0))], vec![("m_bFlipUVBasedOnPitchYaw", yes())]);
    assert_eq!(turned.upright, [0, 255]);
    let field = Attribute::new(18).unwrap();
    assert_eq!(trail(vec![init(field, num(1.0))], vec![("m_nVertCropField", int(18))]).crop, [0, 127]);
}
