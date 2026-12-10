use super::{Pose, rig::RigPivots};

pub(crate) type Vec2 = [f32; 2];

#[derive(Clone, Copy, Debug)]
pub(crate) struct MeshVertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PortraitDeformer {
    yaw: f32,
    pitch: f32,
    body_roll: f32,
    extra_head_roll: f32,
    body_shift: Vec2,
    breath: f32,
    face_center: Vec2,
    face_radius: Vec2,
    jaw_half_w: f32,
    eye_y: f32,
    chin_y: f32,
    collar_y: f32,
    neck_hinge: Vec2,
    chest_pivot: Vec2,
    hair_l_sway: Vec2,
    hair_r_sway: Vec2,
}

impl PortraitDeformer {
    pub fn new(
        pivots: RigPivots,
        pose: Pose,
        elapsed: f32,
        body_sway: Vec2,
        hair_l: (Vec2, Vec2),
        hair_r: (Vec2, Vec2),
    ) -> Self {
        let yaw = sanitize(pose.yaw, -1., 1.);
        let pitch = sanitize(pose.pitch, -1., 1.);
        let roll = sanitize(pose.roll, -0.5, 0.5);
        let voice = sanitize(pose.voice_energy, 0., 1.);
        let breath = (elapsed * 1.85).sin() * 0.0045 + voice * (elapsed * 6.5).sin().abs() * 0.0025;

        let eye_mid = [
            (pivots.eye_l[0] + pivots.eye_r[0]) * 0.5,
            (pivots.eye_l[1] + pivots.eye_r[1]) * 0.5,
        ];
        let eye_span = (pivots.eye_r[0] - pivots.eye_l[0]).abs().max(0.08);
        let face_h = (pivots.mouth[1] - eye_mid[1]).max(0.08);
        let face_cx = eye_mid[0];
        let face_cy = eye_mid[1] + face_h * 0.42;

        let chin_y = (pivots.mouth[1] + face_h * 0.62)
            .min(pivots.neck[1] - 0.008)
            .clamp(pivots.mouth[1] + 0.03, 0.80);
        let collar_y = (chin_y + face_h * 0.90).clamp(chin_y + 0.06, 0.90);
        let neck_hinge = [face_cx, chin_y + (collar_y - chin_y) * 0.34];
        let chest_pivot = [face_cx, (collar_y + 0.16).min(0.98)];

        let body_roll = roll * 0.08 + yaw * 0.02 + body_sway[0] * 0.05;
        let head_roll = roll * 0.38 + body_roll * 0.45;
        let body_shift = [
            yaw * 0.006 + body_sway[0] * 0.010,
            breath + body_sway[1] * 0.005,
        ];

        Self {
            yaw,
            pitch,
            body_roll,
            extra_head_roll: head_roll - body_roll,
            body_shift,
            breath,
            face_center: [face_cx, face_cy],
            face_radius: [eye_span * 1.18, face_h * 1.48],
            jaw_half_w: eye_span * 0.96,
            eye_y: eye_mid[1],
            chin_y,
            collar_y,
            neck_hinge,
            chest_pivot,
            hair_l_sway: [
                hair_l.0[0] * 0.35 + hair_l.1[0] * 0.65,
                hair_l.0[1] * 0.35 + hair_l.1[1] * 0.65,
            ],
            hair_r_sway: [
                hair_r.0[0] * 0.35 + hair_r.1[0] * 0.65,
                hair_r.0[1] * 0.35 + hair_r.1[1] * 0.65,
            ],
        }
    }

    pub fn eval_point(&self, rest: Vec2) -> Vec2 {
        let mut p = self.apply_3d_face_relief(rest);

        let dx_abs = (rest[0] - self.face_center[0]).abs();
        let side_w = smoothstep(self.jaw_half_w * 0.88, self.jaw_half_w * 1.38, dx_abs);
        let tip_w = smoothstep(self.eye_y, self.collar_y + 0.06, rest[1])
            * smoothstep(0.98, self.collar_y + 0.02, rest[1]);
        let hair_w = side_w * tip_w;
        if hair_w > 0.001 {
            let sway = if rest[0] < self.face_center[0] {
                self.hair_l_sway
            } else {
                self.hair_r_sway
            };
            p[0] += sway[0] * 0.36 * hair_w;
            p[1] += sway[1] * 0.24 * hair_w;
        }

        let w_head = smoothstep(self.collar_y + 0.02, self.chin_y - 0.02, rest[1]);

        let rel_neck = [p[0] - self.neck_hinge[0], p[1] - self.neck_hinge[1]];
        let bent = rotate(rel_neck, self.extra_head_roll * w_head);
        p = [
            self.neck_hinge[0] + bent[0] + self.yaw * 0.005 * w_head,
            self.neck_hinge[1] + bent[1] + self.pitch * 0.003 * w_head,
        ];

        let rel_chest = [p[0] - self.chest_pivot[0], p[1] - self.chest_pivot[1]];
        let body_rot = rotate(rel_chest, self.body_roll);
        let breath_scale = 1. + self.breath * 1.2 * (1. - 0.45 * w_head);
        [
            self.chest_pivot[0] + body_rot[0] + self.body_shift[0],
            self.chest_pivot[1] + body_rot[1] * breath_scale + self.body_shift[1],
        ]
    }

    fn apply_3d_face_relief(&self, rest: Vec2) -> Vec2 {
        let head_mask = smoothstep(
            self.collar_y,
            self.chin_y - self.face_radius[1] * 0.03,
            rest[1],
        );
        if head_mask <= 0.0005 {
            return rest;
        }

        let dx = rest[0] - self.face_center[0];
        let dy = rest[1] - self.face_center[1];
        let rx = dx / self.face_radius[0];
        let ry = dy / self.face_radius[1];

        let center_bulge = (-1.25 * (rx * rx + (ry * 0.92) * (ry * 0.92))).exp();
        let crown_bulge = 0.26 * smoothstep(-0.25, -1.15, ry) * (-0.55 * rx * rx).exp();
        let side_recess = -0.28 * smoothstep(0.62, 1.32, rx.abs()) * (-0.75 * ry * ry).exp();
        let relief_depth = self.face_radius[0] * 0.64;
        let dz = (center_bulge + crown_bulge + side_recess) * head_mask * relief_depth;

        let (sin_y, cos_y) = (self.yaw * 0.42).sin_cos();
        let (sin_x, cos_x) = (self.pitch * 0.36).sin_cos();

        let x1 = dx * cos_y + dz * sin_y;
        let z1 = -dx * sin_y + dz * cos_y;
        let y2 = dy * cos_x + z1 * sin_x;
        let z2 = -dy * sin_x + z1 * cos_x;

        let persp = 1. / (1. - (z2 * 0.50).clamp(-0.22, 0.22));
        let proj = [
            self.face_center[0] + x1 * persp,
            self.face_center[1] + y2 * persp,
        ];
        [
            rest[0] + (proj[0] - rest[0]) * head_mask,
            rest[1] + (proj[1] - rest[1]) * head_mask,
        ]
    }

    pub fn tessellate_rect(
        &self,
        rect: [f32; 4],
        cols: u16,
        rows: u16,
        local: impl Fn(Vec2) -> Vec2,
    ) -> (Vec<MeshVertex>, Vec<u16>) {
        let cols = cols.clamp(1, 40);
        let rows = rows.clamp(1, 40);
        let stride = cols + 1;
        let [x0, y0, x1, y1] = rect;
        let mut vertices = Vec::with_capacity(usize::from(stride) * usize::from(rows + 1));
        for r in 0..=rows {
            let v = f32::from(r) / f32::from(rows);
            let y = y0 + (y1 - y0) * v;
            for c in 0..=cols {
                let u = f32::from(c) / f32::from(cols);
                let x = x0 + (x1 - x0) * u;
                let moved = local([x, y]);
                vertices.push(MeshVertex {
                    position: self.eval_point(moved),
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

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() < 1e-6 {
        return if x >= edge1 { 1. } else { 0. };
    }
    let t = ((x - edge0) / denom).clamp(0., 1.);
    t * t * (3. - 2. * t)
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

    fn sample_pivots() -> RigPivots {
        RigPivots {
            neck: [0.5, 0.66],
            head: [0.5, 0.49],
            eye_l: [0.41, 0.41],
            eye_r: [0.59, 0.41],
            mouth: [0.5, 0.54],
        }
    }

    #[test]
    fn portrait_deformer_nod_pitches_face_without_shrinking_neck() {
        let pivots = sample_pivots();
        let rest = PortraitDeformer::new(
            pivots,
            Pose::default(),
            0.,
            [0., 0.],
            ([0., 0.], [0., 0.]),
            ([0., 0.], [0., 0.]),
        );
        let nod = PortraitDeformer::new(
            pivots,
            Pose {
                pitch: 0.9,
                ..Pose::default()
            },
            0.,
            [0., 0.],
            ([0., 0.], [0., 0.]),
            ([0., 0.], [0., 0.]),
        );
        let nose_rest = rest.eval_point([0.5, 0.47]);
        let nose_nod = nod.eval_point([0.5, 0.47]);
        let ear_rest = rest.eval_point([0.27, 0.46]);
        let ear_nod = nod.eval_point([0.27, 0.46]);
        let collar_rest = rest.eval_point([0.5, 0.72]);
        let collar_nod = nod.eval_point([0.5, 0.72]);
        assert!(
            nose_nod[1] - nose_rest[1] > 0.02,
            "nose should pitch downward: {} -> {}",
            nose_rest[1],
            nose_nod[1]
        );
        assert!(
            ear_nod[1] < ear_rest[1] + 0.005,
            "recessed ear/headphone should lift or hold steady when nodding: {} -> {}",
            ear_rest[1],
            ear_nod[1]
        );
        assert!(
            (collar_nod[1] - collar_rest[1]).abs() < 0.004,
            "collar must stay grounded: {} -> {}",
            collar_rest[1],
            collar_nod[1]
        );
    }

    #[test]
    fn portrait_deformer_neck_stays_continuous_under_extreme_yaw_and_roll() {
        let pivots = sample_pivots();
        let deformer = PortraitDeformer::new(
            pivots,
            Pose {
                yaw: 0.9,
                roll: 0.4,
                pitch: 0.3,
                ..Pose::default()
            },
            0.5,
            [0., 0.],
            ([0., 0.], [0., 0.]),
            ([0., 0.], [0., 0.]),
        );
        let mut prev = deformer.eval_point([0.5, 0.56]);
        for step in 1..=16 {
            let y = 0.56 + 0.16 * (step as f32 / 16.);
            let cur = deformer.eval_point([0.5, y]);
            let jump = (cur[0] - prev[0]).hypot(cur[1] - prev[1]);
            assert!(
                jump < 0.025,
                "neck discontinuity at y={y:.3}: jump={jump:.4}"
            );
            prev = cur;
        }
    }

    #[test]
    fn portrait_deformer_is_symmetric_under_opposite_yaw() {
        let pivots = sample_pivots();
        let left = PortraitDeformer::new(
            pivots,
            Pose {
                yaw: -0.85,
                pitch: 0.2,
                ..Pose::default()
            },
            0.,
            [0., 0.],
            ([0., 0.], [0., 0.]),
            ([0., 0.], [0., 0.]),
        );
        let right = PortraitDeformer::new(
            pivots,
            Pose {
                yaw: 0.85,
                pitch: 0.2,
                ..Pose::default()
            },
            0.,
            [0., 0.],
            ([0., 0.], [0., 0.]),
            ([0., 0.], [0., 0.]),
        );
        let pl = left.eval_point([0.41, 0.44]);
        let pr = right.eval_point([0.59, 0.44]);
        assert!(((pl[0] - 0.5) + (pr[0] - 0.5)).abs() < 1e-4);
        assert!((pl[1] - pr[1]).abs() < 1e-4);
    }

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
