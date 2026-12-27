use super::DrawCx;
use crate::math::{self, saturate, Vec3};
use crate::op::{Build, BuildError};

/// How much of a control point is seen, and what that makes of a renderer's alpha and size (`2CA9C0`).
pub struct Seen {
    point: usize,
    proxy: f32,
    input: [f32; 2],
    distance: [f32; 2],
    dot: [f32; 2],
    /// Whether the angle is that to the point's own axis, and whether from the camera's.
    axes: [bool; 2],
    alpha: [f32; 2],
    radius: [f32; 2],
}

fn share(v: f32, [min, max]: [f32; 2]) -> f32 {
    saturate((v - min) / (max - min))
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[2] * b[2] + a[1] * b[1] + a[0] * b[0]
}

impl Seen {
    /// `None` when the renderer watches no point.
    pub fn new(b: &mut Build<'_>) -> Result<Option<Seen>, BuildError> {
        if !b.is_watched()? {
            return Ok(None);
        }
        b.object("VisibilityInputs", |b| {
            let point = usize::try_from(b.int_or("m_nCPin", -1)?).ok();
            let bias = b.float_or("m_flCameraBias", 0.0)?;
            b.expect("m_flCameraBias", bias == 0.0);
            // What it does beyond this was not looked for; no effect of the game sets it.
            let view = b.float_or("m_flRadiusScaleFOVBase", 0.0)?;
            b.expect("m_flRadiusScaleFOVBase", view <= 0.0);
            // The first goes only into the question, the second is asked for too late to count, the third is not read here.
            b.ignore(&["m_flInputPixelVisFade", "m_flNoPixelVisibilityFallback", "m_bRightEye"]);
            let mut range = |min, max, or: [f32; 2]| Ok::<_, BuildError>([b.float_or(min, or[0])?, b.float_or(max, or[1])?]);
            let input = range("m_flInputMin", "m_flInputMax", [0.0, 1.0])?;
            let distance = range("m_flDistanceInputMin", "m_flDistanceInputMax", [0.0; 2])?;
            let dot = range("m_flDotInputMin", "m_flDotInputMax", [0.0; 2])?;
            let alpha = range("m_flAlphaScaleMin", "m_flAlphaScaleMax", [0.0, 1.0])?;
            let radius = range("m_flRadiusScaleMin", "m_flRadiusScaleMax", [1.0; 2])?;
            let proxy = b.float_or("m_flProxyRadius", 1.0)?;
            let axes = [b.bool_or("m_bDotCPAngles", true)?, b.bool_or("m_bDotCameraAngles", false)?];
            Ok(point.map(|p| Seen { point: p.min(63), proxy, input, distance, dot, axes, alpha, radius }))
        })
    }

    /// The factors of the alpha, before it is cut to 0 to 1, and of the radius.
    pub fn scales(&self, cx: &DrawCx<'_>) -> [f32; 2] {
        let point = cx.points().get(self.point);
        let (at, view) = (point.position, cx.view());
        let mut seen = 1.0;
        // The game puts the proxy's radius in this range, not the share that is seen.
        if self.input[0] != self.input[1] {
            seen = cx.visible_share(at, self.proxy).max(0.0) * share(self.proxy, self.input);
        }
        if self.dot[0] != self.dot[1] {
            let to = if self.axes[1] { math::to_axes(view.rotation)[0] } else { math::unit(math::sub(at, view.eye)) };
            let from = if self.axes[0] { point.forward } else { math::unit(math::sub(view.eye, at)) };
            seen *= share(dot(to, from), self.dot);
        }
        if self.distance[0] != self.distance[1] {
            let way = math::sub(at, view.eye);
            seen *= share(dot(way, way).sqrt(), self.distance);
        }
        [self.alpha, self.radius].map(|[min, max]| (max - min) * seen + min)
    }
}
