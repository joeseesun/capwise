#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FaceObservation {
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub roll: Option<f32>,
    pub eyes: [Option<f32>; 2],
    pub gaze: [Option<f32>; 2],
    pub brows: [Option<f32>; 2],
    pub brow_angle: Option<f32>,
    pub lip_gap: Option<f64>,
    pub mouth_width: Option<f64>,
    pub smile: Option<f32>,
    pub mouth_funnel: Option<f32>,
}

pub(crate) struct FaceContours<'a> {
    pub left_eye: &'a [[f64; 2]],
    pub right_eye: &'a [[f64; 2]],
    pub left_pupil: &'a [[f64; 2]],
    pub right_pupil: &'a [[f64; 2]],
    pub left_eyebrow: &'a [[f64; 2]],
    pub right_eyebrow: &'a [[f64; 2]],
    pub outer_lips: &'a [[f64; 2]],
    pub inner_lips: &'a [[f64; 2]],
}

impl FaceContours<'_> {
    pub fn measure(&self) -> FaceObservation {
        let center = |points: &[[f64; 2]]| {
            (!points.is_empty()).then(|| {
                let (x, y) = points
                    .iter()
                    .fold((0., 0.), |(x, y), point| (x + point[0], y + point[1]));
                [x / points.len() as f64, y / points.len() as f64]
            })
        };
        let left_eye_center = center(self.left_eye);
        let right_eye_center = center(self.right_eye);
        let axis = left_eye_center
            .zip(right_eye_center)
            .and_then(|(left, right)| {
                let dx = right[0] - left[0];
                let dy = right[1] - left[1];
                let length = dx.hypot(dy);
                (length > 0.05).then(|| ([dx / length, dy / length], length))
            });
        let (horizontal, eye_distance) = axis.unwrap_or(([1., 0.], 0.));
        let project = |point: &[f64; 2]| {
            [
                point[0] * horizontal[0] + point[1] * horizontal[1],
                point[1] * horizontal[0] - point[0] * horizontal[1],
            ]
        };
        let bounds = |points: &[[f64; 2]]| {
            if points.len() < 3 {
                return None;
            }
            let (mut left, mut right, mut bottom, mut top) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            let mut previous = project(points.last()?);
            let mut area = 0.;
            for point in points {
                let [x, y] = project(point);
                left = left.min(x);
                right = right.max(x);
                bottom = bottom.min(y);
                top = top.max(y);
                area += previous[0] * y - previous[1] * x;
                previous = [x, y];
            }
            Some((left, right, bottom, top, area.abs() * 0.5))
        };
        let shape =
            |points: &[[f64; 2]]| bounds(points).map(|(l, r, b, t, area)| (r - l, t - b, area));
        let eye_ratio = |points| {
            shape(points)
                .filter(|(width, _, _)| *width > 0.001)
                .map(|(width, height, _)| (height / width) as f32)
        };
        let eye_gaze = |eye: &[[f64; 2]], pupil: &[[f64; 2]]| -> Option<[f32; 2]> {
            let (l, r, b, t, _) = bounds(eye)?;
            let w = r - l;
            let h = t - b;
            if w <= 0.002 || h <= 0.001 {
                return None;
            }
            let p = project(&center(pupil)?);
            let gx = ((p[0] - (l + r) * 0.5) / (w * 0.34)).clamp(-1., 1.) as f32;
            let gy = -((p[1] - (b + t) * 0.5) / (h * 0.42)).clamp(-1., 1.) as f32;
            Some([gx, gy])
        };
        let gaze = match (
            eye_gaze(self.left_eye, self.left_pupil),
            eye_gaze(self.right_eye, self.right_pupil),
        ) {
            (Some(l), Some(r)) => [Some((l[0] + r[0]) * 0.5), Some((l[1] + r[1]) * 0.5)],
            (Some(g), None) | (None, Some(g)) => [Some(g[0]), Some(g[1])],
            (None, None) => [None, None],
        };
        let brow_height = |brow: &[[f64; 2]], eye_c: Option<[f64; 2]>| -> Option<f32> {
            if eye_distance <= 0.05 {
                return None;
            }
            let bc = project(&center(brow)?);
            let ec = project(&eye_c?);
            Some(((bc[1] - ec[1]) / eye_distance) as f32)
        };
        let brow_slope = |brow: &[[f64; 2]], sign: f64| -> Option<f32> {
            if brow.len() < 2 {
                return None;
            }
            let mut min_x = (f64::INFINITY, 0.);
            let mut max_x = (f64::NEG_INFINITY, 0.);
            for point in brow {
                let [x, y] = project(point);
                if x < min_x.0 {
                    min_x = (x, y);
                }
                if x > max_x.0 {
                    max_x = (x, y);
                }
            }
            let span = max_x.0 - min_x.0;
            (span > 0.005).then(|| (((max_x.1 - min_x.1) / span) * sign).clamp(-1., 1.) as f32)
        };
        let brow_angle = match (
            brow_slope(self.left_eyebrow, 1.),
            brow_slope(self.right_eyebrow, -1.),
        ) {
            (Some(l), Some(r)) => Some((l + r) * 0.5),
            (Some(v), None) | (None, Some(v)) => Some(v),
            (None, None) => None,
        };
        let outer_bounds = bounds(self.outer_lips);
        let outer_width = outer_bounds.map(|(l, r, _, _, _)| r - l);
        let lip_gap =
            outer_width
                .zip(shape(self.inner_lips))
                .map(|(outer, (width, height, area))| {
                    (0.6 * height + 0.4 * area / width.max(0.001)) / outer.max(0.001)
                });
        let mouth_width = outer_width
            .filter(|_| eye_distance > 0.05)
            .map(|width| width / eye_distance);
        let smile = outer_bounds.and_then(|(l, r, b, t, _)| {
            let width = r - l;
            if width <= 0.005 {
                return None;
            }
            let mut left_y = 0.;
            let mut right_y = 0.;
            let mut min_x = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            for point in self.outer_lips {
                let [x, y] = project(point);
                if x < min_x {
                    min_x = x;
                    left_y = y;
                }
                if x > max_x {
                    max_x = x;
                    right_y = y;
                }
            }
            let corner_y = (left_y + right_y) * 0.5;
            let mid_y = (b + t) * 0.5;
            Some(((corner_y - mid_y) / width) as f32)
        });
        let mouth_funnel = lip_gap.zip(mouth_width).map(|(gap, mw)| {
            let open = ((gap - 0.08) / 0.28).clamp(0., 1.);
            let narrow = ((0.82 - mw) / 0.28).clamp(0., 1.);
            (open * narrow) as f32
        });
        FaceObservation {
            yaw: None,
            pitch: None,
            roll: None,
            eyes: [eye_ratio(self.left_eye), eye_ratio(self.right_eye)],
            gaze,
            brows: [
                brow_height(self.left_eyebrow, left_eye_center),
                brow_height(self.right_eyebrow, right_eye_center),
            ],
            brow_angle,
            lip_gap,
            mouth_width,
            smile,
            mouth_funnel,
        }
    }
}

#[cfg(any(windows, test))]
pub(crate) mod mesh {
    use super::{FaceContours, FaceObservation};

    const LEFT_EYE: [usize; 16] = [
        263, 466, 388, 387, 386, 385, 384, 398, 362, 382, 381, 380, 374, 373, 390, 249,
    ];
    const RIGHT_EYE: [usize; 16] = [
        33, 246, 161, 160, 159, 158, 157, 173, 133, 155, 154, 153, 145, 144, 163, 7,
    ];
    const LEFT_PUPIL: [usize; 1] = [473];
    const RIGHT_PUPIL: [usize; 1] = [468];
    const LEFT_EYEBROW: [usize; 5] = [276, 283, 282, 295, 285];
    const RIGHT_EYEBROW: [usize; 5] = [46, 53, 52, 65, 55];
    const OUTER_LIPS: [usize; 20] = [
        61, 185, 40, 39, 37, 0, 267, 269, 270, 409, 291, 375, 321, 405, 314, 17, 84, 181, 91, 146,
    ];
    const INNER_LIPS: [usize; 20] = [
        78, 191, 80, 81, 82, 13, 312, 311, 310, 415, 308, 324, 318, 402, 317, 14, 87, 178, 88, 95,
    ];
    const RIGHT_EYE_OUTER: usize = 33;
    const LEFT_EYE_OUTER: usize = 263;
    const NOSE_TIP: usize = 1;
    const RIGHT_CHEEK: usize = 234;
    const LEFT_CHEEK: usize = 454;
    const FOREHEAD: usize = 10;
    const CHIN: usize = 152;

    pub(crate) fn observe(points: &[[f32; 3]]) -> Option<FaceObservation> {
        let point = |index: usize| points.get(index).copied();
        let right = point(RIGHT_EYE_OUTER)?;
        let left = point(LEFT_EYE_OUTER)?;
        let image_roll = f64::from(left[1] - right[1]).atan2(f64::from(left[0] - right[0]));
        let (sin, cos) = (-image_roll).sin_cos();
        let level = |[x, y, z]: [f32; 3]| {
            let (x, y) = (f64::from(x), f64::from(y));
            [x * cos - y * sin, x * sin + y * cos, f64::from(z)]
        };
        let [nose, right_cheek, left_cheek, forehead, chin] =
            [NOSE_TIP, RIGHT_CHEEK, LEFT_CHEEK, FOREHEAD, CHIN]
                .map(|index| point(index).map(level));
        let (nose, right_cheek, left_cheek, forehead, chin) =
            (nose?, right_cheek?, left_cheek?, forehead?, chin?);
        let face_width = (left_cheek[0] - right_cheek[0]).abs();
        let face_height = (chin[1] - forehead[1]).abs();
        if face_width < 1. || face_height < 1. {
            return None;
        }
        let yaw = (nose[0] - (right_cheek[0] + left_cheek[0]) / 2.) / face_width * 1.375;
        let pitch = (chin[2] - forehead[2]).atan2(chin[1] - forehead[1]) * 0.99 - 0.03;
        let contour = |indices: &[usize]| -> Option<Vec<[f64; 2]>> {
            indices
                .iter()
                .map(|index| {
                    point(*index)
                        .map(|[x, y, _]| [f64::from(x) / face_height, -f64::from(y) / face_height])
                })
                .collect()
        };
        let (left_eye, right_eye) = (contour(&LEFT_EYE)?, contour(&RIGHT_EYE)?);
        let left_pupil = contour(&LEFT_PUPIL).unwrap_or_default();
        let right_pupil = contour(&RIGHT_PUPIL).unwrap_or_default();
        let left_eyebrow = contour(&LEFT_EYEBROW).unwrap_or_default();
        let right_eyebrow = contour(&RIGHT_EYEBROW).unwrap_or_default();
        let (outer_lips, inner_lips) = (contour(&OUTER_LIPS)?, contour(&INNER_LIPS)?);
        let measured = FaceContours {
            left_eye: &left_eye,
            right_eye: &right_eye,
            left_pupil: &left_pupil,
            right_pupil: &right_pupil,
            left_eyebrow: &left_eyebrow,
            right_eyebrow: &right_eyebrow,
            outer_lips: &outer_lips,
            inner_lips: &inner_lips,
        }
        .measure();
        Some(FaceObservation {
            yaw: Some(yaw as f32),
            pitch: Some(pitch as f32),
            roll: Some((-0.86 * image_roll) as f32),
            eyes: measured
                .eyes
                .map(|ratio| ratio.map(|ratio| 0.72 * ratio + 0.06)),
            gaze: measured.gaze,
            brows: measured.brows,
            brow_angle: measured.brow_angle,
            lip_gap: measured.lip_gap.map(|gap| 1.155 * gap - 0.025),
            mouth_width: measured.mouth_width,
            smile: measured.smile,
            mouth_funnel: measured.mouth_funnel,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ellipse(center: [f64; 2], radius: [f64; 2], count: usize) -> Vec<[f64; 2]> {
        (0..count)
            .map(|index| {
                let angle = std::f64::consts::TAU * index as f64 / count as f64;
                [
                    center[0] + radius[0] * angle.cos(),
                    center[1] + radius[1] * angle.sin(),
                ]
            })
            .collect()
    }

    #[test]
    fn contours_measure_eye_mouth_gaze_brow_and_smile() {
        let left_eye = ellipse([-0.2, 0.6], [0.06, 0.018], 16);
        let right_eye = ellipse([0.2, 0.6], [0.06, 0.018], 16);
        let left_pupil = [[-0.18, 0.605]];
        let right_pupil = [[0.22, 0.605]];
        let left_eyebrow = [[-0.26, 0.68], [-0.20, 0.70], [-0.14, 0.69]];
        let right_eyebrow = [[0.14, 0.69], [0.20, 0.70], [0.26, 0.68]];
        let outer_lips = ellipse([0., 0.2], [0.17, 0.06], 20);
        let closed = ellipse([0., 0.2], [0.13, 0.], 20);
        let open = ellipse([0., 0.2], [0.13, 0.05], 20);
        let measure = |inner_lips: &[[f64; 2]]| {
            FaceContours {
                left_eye: &left_eye,
                right_eye: &right_eye,
                left_pupil: &left_pupil,
                right_pupil: &right_pupil,
                left_eyebrow: &left_eyebrow,
                right_eyebrow: &right_eyebrow,
                outer_lips: &outer_lips,
                inner_lips,
            }
            .measure()
        };
        let closed = measure(&closed);
        let open = measure(&open);
        assert!((closed.eyes[0].unwrap() - 0.3).abs() < 0.01);
        assert!((closed.mouth_width.unwrap() - 0.85).abs() < 0.01);
        assert!(closed.lip_gap.unwrap() < 0.01);
        assert!((open.lip_gap.unwrap() - 0.27).abs() < 0.01);
        assert!(closed.gaze[0].unwrap() > 0.3, "{:?}", closed.gaze);
        assert!(closed.brows[0].unwrap() > 0.15, "{:?}", closed.brows);
    }

    #[test]
    fn mesh_pose_signs_follow_vision() {
        let mut points = vec![[0_f32; 3]; 478];
        let place = |points: &mut Vec<[f32; 3]>, indices: &[usize], center: [f32; 2]| {
            for (offset, index) in indices.iter().enumerate() {
                let angle = std::f32::consts::TAU * offset as f32 / indices.len() as f32;
                points[*index] = [
                    center[0] + 8. * angle.cos(),
                    center[1] + 3. * angle.sin(),
                    0.,
                ];
            }
        };
        place(
            &mut points,
            &[33, 246, 161, 160, 159, 158, 157, 173],
            [80., 100.],
        );
        place(
            &mut points,
            &[263, 466, 388, 387, 386, 385, 384, 398],
            [120., 100.],
        );
        points[33] = [70., 100., 0.];
        points[263] = [130., 100., 0.];
        points[234] = [50., 120., 0.];
        points[454] = [150., 120., 0.];
        points[10] = [100., 60., 0.];
        points[152] = [100., 180., 0.];
        points[1] = [110., 130., 0.];
        let observation = mesh::observe(&points).unwrap();
        assert!(observation.yaw.unwrap() > 0.1);
        assert!(observation.roll.unwrap().abs() < 1e-6);

        let tilted: Vec<_> = points
            .iter()
            .map(|[x, y, z]| [*x, y + 0.2 * x, *z])
            .collect();
        assert!(mesh::observe(&tilted).unwrap().roll.unwrap() < -0.1);
    }
}
