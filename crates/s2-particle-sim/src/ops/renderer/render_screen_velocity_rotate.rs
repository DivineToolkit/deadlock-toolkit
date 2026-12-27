// Turns particles the way they move on the screen; it draws nothing itself.
use s2_particle_sim::draw::{DrawCx, Nothing};
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Particles;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RenderScreenVelocityRotate",
    list: List::Renderers,
    engine: &[0x2E6CE0, 0x376F20, 0x42630],
    // By the order in which the engine prepares, draws and runs the renderers.
    notes: &[Note::Unproven("sprites show the angle in the frame after the one it is made in")],
    build,
};

struct Turn {
    /// Radians.
    forward: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // Nothing reads it.
    b.ignore(&["m_flRotateRateDegrees"]);
    Ok(Built::renderer(Turn { forward: b.float_or("m_flForwardDegrees", -90.0)? * 0.017_453_292 }))
}

/// The angles of the frame that was shown last.
type Turned = Option<Vec<Option<f32>>>;

impl Renderer for Turn {
    type Batch = Nothing;
    type State = Turned;

    fn access(&self) -> Access {
        let turned = Attribute::ROTATION.set();
        Access { reads: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | turned, writes: turned, ..Access::default() }
    }

    fn settings(&self) -> Nothing {
        Nothing
    }

    fn remember(&self, turned: &mut Turned, cx: &mut DrawCx<'_>) {
        let view = cx.view();
        let [_, left, up] = math::to_axes(view.rotation);
        // From the world to the view, without a projection.
        let rows = [math::scale(left, -1.0), up].map(|axis| (axis, -dot(axis, view.eye)));
        // The engine goes by its list for drawing, which here holds every particle, also those behind the camera (`22230`, `23160`).
        let p = cx.particles();
        let place = |a, i| rows.map(|(axis, shift)| dot(axis, p.vector(a, i)) + shift);
        *turned = Some(
            (0..p.len())
                .map(|i| {
                    let ([x, y], [was_x, was_y]) = (place(Attribute::POSITION, i), place(Attribute::PREVIOUS_POSITION, i));
                    x.is_finite().then(|| (y - was_y).atan2(x - was_x) + self.forward)
                })
                .collect(),
        );
    }

    fn change(&self, turned: &mut Turned, particles: &mut Particles) {
        let Some(angles) = turned.take().filter(|t| t.len() == particles.len()) else { return };
        for (i, angle) in angles.into_iter().enumerate() {
            if let Some(angle) = angle {
                particles.set_float(Attribute::ROTATION, i, angle);
            }
        }
    }

    fn draw(&self, _: &Turned, _: &mut DrawCx<'_>, _: &mut Nothing) {}
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[1] * b[1] + a[0] * b[0] + a[2] * b[2]
}
