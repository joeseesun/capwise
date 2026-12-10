use super::Pose;

pub(crate) type Vec2 = [f32; 2];

#[derive(Clone, Copy, Debug)]
pub(crate) struct MeshVertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BodyFk {
    pub body_roll: f32,
    pub neck_pivot: Vec2,
    pub head_pivot: Vec2,
    pub head_roll: f32,
    pub head_scale: Vec2,
    pub breath: f32,
}

impl BodyFk {
    pub fn evaluate(
        pose: Pose,
        neck_rest: Vec2,
        head_rest: Vec2,
        elapsed: f32,
        body_sway: Vec2,
    ) -> Self {
        let yaw = sanitize(pose.yaw, -1., 1.);
        let pitch = sanitize(pose.pitch, -1., 1.);
        let roll = sanitize(pose.roll, -0.5, 0.5);
        let voice = sanitize(pose.voice_energy, 0., 1.);
        let breath = (elapsed * 1.85).sin() * 0.0055 + voice * (elapsed * 6.5).sin().abs() * 0.003;

        let body_roll = roll * 0.14 + yaw * 0.035 + body_sway[0] * 0.08;
        let body_offset = [
            yaw * 0.012 + body_sway[0] * 0.014,
            pitch * 0.007 + breath + body_sway[1] * 0.008,
        ];

        let neck_pivot = [neck_rest[0] + body_offset[0], neck_rest[1] + body_offset[1]];
        let rel_head = [head_rest[0] - neck_rest[0], head_rest[1] - neck_rest[1]];
        let rotated_head = rotate(rel_head, body_roll);
        let head_pivot = [
            neck_pivot[0] + rotated_head[0] + yaw * 0.011,
            neck_pivot[1] + rotated_head[1] + pitch * 0.010,
        ];
        let head_roll = roll * 0.42 + body_roll * 0.5;
        let head_scale = [1. - 0.045 * yaw.abs(), 1. - 0.032 * pitch.abs()];

        Self {
            body_roll,
            neck_pivot,
            head_pivot,
            head_roll,
            head_scale,
            breath,
        }
    }

    pub fn transform_head_point(
        &self,
        point: Vec2,
        head_rest: Vec2,
        parallax: Vec2,
        pose: Pose,
    ) -> Vec2 {
        let yaw = sanitize(pose.yaw, -1., 1.);
        let pitch = sanitize(pose.pitch, -1., 1.);
        let dx = (point[0] - head_rest[0]) * self.head_scale[0];
        let dy = (point[1] - head_rest[1]) * self.head_scale[1];
        let shifted = [
            dx + yaw * parallax[0] * 0.042,
            dy + pitch * parallax[1] * 0.030,
        ];
        let rotated = rotate(shifted, self.head_roll);
        [
            self.head_pivot[0] + rotated[0],
            self.head_pivot[1] + rotated[1],
        ]
    }

    pub fn transform_body_point(&self, point: Vec2, neck_rest: Vec2) -> Vec2 {
        let rel = [point[0] - neck_rest[0], point[1] - neck_rest[1]];
        let rotated = rotate(rel, self.body_roll);
        [
            self.neck_pivot[0] + rotated[0],
            self.neck_pivot[1] + rotated[1],
        ]
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BezierSurface {
    pub cp: [Vec2; 16],
}

impl BezierSurface {
    pub fn from_rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        let mut cp = [[0.; 2]; 16];
        for r in 0..4 {
            let v = r as f32 / 3.;
            let y = y0 + (y1 - y0) * v;
            for c in 0..4 {
                let u = c as f32 / 3.;
                let x = x0 + (x1 - x0) * u;
                cp[r * 4 + c] = [x, y];
            }
        }
        Self { cp }
    }

    pub fn eval(&self, u: f32, v: f32) -> Vec2 {
        let bu = bernstein3(u);
        let bv = bernstein3(v);
        let mut x = 0.;
        let mut y = 0.;
        for (r, &wv) in bv.iter().enumerate() {
            let row = r * 4;
            for (c, &wu) in bu.iter().enumerate() {
                let w = wu * wv;
                let p = self.cp[row + c];
                x += p[0] * w;
                y += p[1] * w;
            }
        }
        [x, y]
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        for p in &mut self.cp {
            p[0] += dx;
            p[1] += dy;
        }
    }

    pub fn scale_about(&mut self, pivot: Vec2, sx: f32, sy: f32) {
        for p in &mut self.cp {
            p[0] = pivot[0] + (p[0] - pivot[0]) * sx;
            p[1] = pivot[1] + (p[1] - pivot[1]) * sy;
        }
    }

    pub fn apply_head_perspective(&mut self, head_rest: Vec2, yaw: f32, pitch: f32, strength: f32) {
        let yaw = sanitize(yaw, -1., 1.) * strength;
        let pitch = sanitize(pitch, -1., 1.) * strength;
        for r in 0..4 {
            let v = r as f32 / 3.;
            let v_centered = v * 2. - 1.;
            for c in 0..4 {
                let u = c as f32 / 3.;
                let u_centered = u * 2. - 1.;
                let p = &mut self.cp[r * 4 + c];
                let rx = p[0] - head_rest[0];
                let ry = p[1] - head_rest[1];
                let depth_x = 1. + yaw * u_centered * 0.14;
                let depth_y = 1. + pitch * v_centered * 0.08;
                let arch_y = (1. - u_centered * u_centered) * pitch * 0.012;
                let cheek_shift = (1. - v_centered * v_centered) * yaw * 0.016;
                p[0] = head_rest[0] + rx * depth_x + cheek_shift;
                p[1] = head_rest[1] + ry * depth_y + arch_y;
            }
        }
    }

    pub fn apply_pendulum_sway(
        &mut self,
        sway_mid: Vec2,
        sway_tip: Vec2,
        anchor_top: bool,
        gain: f32,
    ) {
        let weights: [(f32, f32); 4] = if anchor_top {
            [(0., 0.), (0.35, 0.05), (0.75, 0.40), (0.35, 1.0)]
        } else {
            [(0.35, 1.0), (0.75, 0.40), (0.35, 0.05), (0., 0.)]
        };
        for (r, &(wm, wt)) in weights.iter().enumerate() {
            let dx = (sway_mid[0] * wm + sway_tip[0] * wt) * gain;
            let dy = (sway_mid[1] * wm + sway_tip[1] * wt) * gain;
            for c in 0..4 {
                let edge_flare = ((c as f32 / 3.) - 0.5).abs() * 0.18 + 0.91;
                let p = &mut self.cp[r * 4 + c];
                p[0] += dx * edge_flare;
                p[1] += dy;
            }
        }
    }

    pub fn apply_brow_curve(&mut self, lift: f32, angle: f32, is_left: bool) {
        let sign = if is_left { 1. } else { -1. };
        let arch = lift * 0.008;
        for r in 0..4 {
            for c in 0..4 {
                let u = c as f32 / 3.;
                let centered = (u - 0.5) * 2.;
                let mid_curve = 1. - centered * centered;
                let dy = -lift * 0.014 - mid_curve * arch + centered * sign * angle * 0.010;
                self.cp[r * 4 + c][1] += dy;
            }
        }
    }

    pub fn apply_eyelid_curve(&mut self, openness: f32, smile: f32, center_y: f32) {
        let openness = sanitize(openness, 0., 1.);
        let smile = sanitize(smile, 0., 1.);
        let lid_scale = 0.08 + openness * 0.92;
        let happy_lift = smile * 0.006;
        for r in 0..4 {
            let v = r as f32 / 3.;
            for c in 0..4 {
                let u = c as f32 / 3.;
                let mid = 1. - (u * 2. - 1.).powi(2);
                let p = &mut self.cp[r * 4 + c];
                let dy = p[1] - center_y;
                let arch = if v < 0.5 {
                    -(1. - openness) * mid * 0.004
                } else {
                    -happy_lift * mid
                };
                p[1] = center_y + dy * lid_scale + arch;
            }
        }
    }

    pub fn apply_mouth_deform(
        &mut self,
        center: Vec2,
        open: f32,
        width: f32,
        smile: f32,
        funnel: f32,
    ) {
        let open = sanitize(open, 0., 1.);
        let width = sanitize(width, -1., 1.);
        let smile = sanitize(smile, 0., 1.);
        let funnel = sanitize(funnel, 0., 1.);
        let sx = (1. + width * 0.22 + smile * 0.14 - funnel * 0.26).clamp(0.55, 1.45);
        let sy = (0.18 + open * 1.15 + funnel * 0.12).clamp(0.16, 1.55);
        for r in 0..4 {
            for c in 0..4 {
                let u = c as f32 / 3.;
                let edge = (u * 2. - 1.).abs();
                let corner_lift = -smile * edge * edge * 0.011;
                let p = &mut self.cp[r * 4 + c];
                let dx = (p[0] - center[0]) * sx;
                let dy = (p[1] - center[1]) * sy + corner_lift;
                p[0] = center[0] + dx;
                p[1] = center[1] + dy;
            }
        }
    }

    pub fn apply_head_fk(&mut self, fk: &BodyFk, head_rest: Vec2, parallax: Vec2, pose: Pose) {
        for p in &mut self.cp {
            *p = fk.transform_head_point(*p, head_rest, parallax, pose);
        }
    }

    pub fn apply_body_fk(&mut self, fk: &BodyFk, neck_rest: Vec2) {
        for p in &mut self.cp {
            *p = fk.transform_body_point(*p, neck_rest);
        }
    }

    pub fn tessellate(&self, cols: u16, rows: u16) -> (Vec<MeshVertex>, Vec<u16>) {
        let cols = cols.clamp(1, 32);
        let rows = rows.clamp(1, 32);
        let stride = cols + 1;
        let mut vertices = Vec::with_capacity(usize::from(stride) * usize::from(rows + 1));
        for r in 0..=rows {
            let v = f32::from(r) / f32::from(rows);
            for c in 0..=cols {
                let u = f32::from(c) / f32::from(cols);
                vertices.push(MeshVertex {
                    position: self.eval(u, v),
                    uv: [u, v],
                });
            }
        }
        let mut indices = Vec::with_capacity(usize::from(cols) * usize::from(rows) * 6);
        for r in 0..rows {
            for c in 0..cols {
                let tl = r * stride + c;
                let tr = tl + 1;
                let bl = (r + 1) * stride + c;
                let br = bl + 1;
                indices.extend_from_slice(&[tl, bl, tr, tr, bl, br]);
            }
        }
        (vertices, indices)
    }
}

fn bernstein3(t: f32) -> [f32; 4] {
    let s = 1. - t;
    let s2 = s * s;
    let t2 = t * t;
    [s2 * s, 3. * s2 * t, 3. * s * t2, t2 * t]
}

fn rotate([x, y]: Vec2, radians: f32) -> Vec2 {
    let (sin, cos) = radians.sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

fn sanitize(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_bezier_surface_preserves_grid_points() {
        let surface = BezierSurface::from_rect(0.2, 0.1, 0.8, 0.9);
        for &(u, v) in &[(0., 0.), (1., 0.), (0., 1.), (1., 1.), (0.37, 0.64)] {
            let p = surface.eval(u, v);
            assert!((p[0] - (0.2 + 0.6 * u)).abs() < 1e-5);
            assert!((p[1] - (0.1 + 0.8 * v)).abs() < 1e-5);
        }
    }

    #[test]
    fn head_perspective_is_symmetric_under_opposite_yaw() {
        let mut left = BezierSurface::from_rect(0.3, 0.2, 0.7, 0.6);
        let mut right = BezierSurface::from_rect(0.3, 0.2, 0.7, 0.6);
        left.apply_head_perspective([0.5, 0.4], -0.8, 0.2, 1.0);
        right.apply_head_perspective([0.5, 0.4], 0.8, 0.2, 1.0);
        let pl = left.eval(0.25, 0.5);
        let pr = right.eval(0.75, 0.5);
        assert!(((pl[0] - 0.5) + (pr[0] - 0.5)).abs() < 1e-5);
        assert!((pl[1] - pr[1]).abs() < 1e-5);
    }

    #[test]
    fn body_fk_keeps_head_connected_to_neck_and_rejects_nan() {
        let pose = Pose {
            yaw: f32::NAN,
            pitch: 10.,
            roll: -10.,
            ..Pose::default()
        };
        let fk = BodyFk::evaluate(pose, [0.5, 0.6], [0.5, 0.45], 1.2, [0., 0.]);
        assert!(fk.head_pivot[0].is_finite() && fk.head_pivot[1].is_finite());
        let dist = (fk.head_pivot[0] - fk.neck_pivot[0]).hypot(fk.head_pivot[1] - fk.neck_pivot[1]);
        assert!(
            (dist - 0.15).abs() < 0.03,
            "head-neck distance drifted: {dist}"
        );
    }

    #[test]
    fn tessellate_emits_expected_vertex_and_index_counts() {
        let surface = BezierSurface::from_rect(0., 0., 1., 1.);
        let (verts, indices) = surface.tessellate(8, 6);
        assert_eq!(verts.len(), 9 * 7);
        assert_eq!(indices.len(), 8 * 6 * 6);
    }
}
