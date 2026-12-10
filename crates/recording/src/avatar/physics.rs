use super::{Pose, bezier::Vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const MAX_SUBSTEP: f32 = 1. / 120.;
const MAX_SWAY: f32 = 0.085;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PhysicsChainSpec {
    pub id: String,
    #[serde(default = "default_segments")]
    pub segments: u8,
    #[serde(default = "default_stiffness")]
    pub stiffness: f32,
    #[serde(default = "default_damping")]
    pub damping: f32,
    #[serde(default = "default_gain")]
    pub gain: f32,
    #[serde(default = "default_gravity")]
    pub gravity: f32,
    #[serde(default)]
    pub driver: PhysicsDriver,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PhysicsDriver {
    #[default]
    Head,
    Gaze,
    Voice,
}

fn default_segments() -> u8 {
    2
}

fn default_stiffness() -> f32 {
    24.
}

fn default_damping() -> f32 {
    5.5
}

fn default_gain() -> f32 {
    1.0
}

fn default_gravity() -> f32 {
    0.35
}

#[derive(Clone, Copy, Debug, Default)]
struct PendulumNode {
    pos: Vec2,
    vel: Vec2,
}

#[derive(Clone, Debug)]
struct PendulumChain {
    spec: PhysicsChainSpec,
    nodes: [PendulumNode; 2],
}

impl PendulumChain {
    fn new(spec: PhysicsChainSpec) -> Self {
        Self {
            spec,
            nodes: [PendulumNode::default(); 2],
        }
    }

    fn step(&mut self, impulse: Vec2, gravity_target: Vec2, dt: f32) {
        let stiffness = self.spec.stiffness.clamp(4., 160.);
        let damping = self.spec.damping.clamp(0.8, 30.);
        let gain = self.spec.gain.clamp(0., 3.0);

        let mut remaining = dt.clamp(0., 0.1);
        while remaining > 1e-5 {
            let h = remaining.min(MAX_SUBSTEP);
            remaining -= h;

            let target0 = [
                gravity_target[0] * self.spec.gravity,
                gravity_target[1] * self.spec.gravity,
            ];
            let acc0 = [
                (target0[0] - self.nodes[0].pos[0]) * stiffness - self.nodes[0].vel[0] * damping
                    + impulse[0] * gain,
                (target0[1] - self.nodes[0].pos[1]) * stiffness - self.nodes[0].vel[1] * damping
                    + impulse[1] * gain,
            ];
            self.nodes[0].vel[0] = clamp_finite(self.nodes[0].vel[0] + acc0[0] * h, 1.5);
            self.nodes[0].vel[1] = clamp_finite(self.nodes[0].vel[1] + acc0[1] * h, 1.5);
            self.nodes[0].pos[0] =
                clamp_finite(self.nodes[0].pos[0] + self.nodes[0].vel[0] * h, MAX_SWAY);
            self.nodes[0].pos[1] =
                clamp_finite(self.nodes[0].pos[1] + self.nodes[0].vel[1] * h, MAX_SWAY);

            if self.spec.segments >= 2 {
                let child_stiffness = stiffness * 0.68;
                let child_damping = damping * 0.78;
                let parent_pos = self.nodes[0].pos;
                let target1 = [
                    parent_pos[0] * 1.25 + target0[0] * 0.45,
                    parent_pos[1] * 1.20 + target0[1] * 0.45,
                ];
                let acc1 = [
                    (target1[0] - self.nodes[1].pos[0]) * child_stiffness
                        - self.nodes[1].vel[0] * child_damping
                        + impulse[0] * gain * 0.65,
                    (target1[1] - self.nodes[1].pos[1]) * child_stiffness
                        - self.nodes[1].vel[1] * child_damping
                        + impulse[1] * gain * 0.65,
                ];
                self.nodes[1].vel[0] = clamp_finite(self.nodes[1].vel[0] + acc1[0] * h, 1.8);
                self.nodes[1].vel[1] = clamp_finite(self.nodes[1].vel[1] + acc1[1] * h, 1.8);
                self.nodes[1].pos[0] = clamp_finite(
                    self.nodes[1].pos[0] + self.nodes[1].vel[0] * h,
                    MAX_SWAY * 1.35,
                );
                self.nodes[1].pos[1] = clamp_finite(
                    self.nodes[1].pos[1] + self.nodes[1].vel[1] * h,
                    MAX_SWAY * 1.35,
                );
            } else {
                self.nodes[1] = self.nodes[0];
            }
        }
    }

    fn sway(&self) -> (Vec2, Vec2) {
        (self.nodes[0].pos, self.nodes[1].pos)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PhysicsWorld {
    chains: HashMap<String, PendulumChain>,
    prev_pose: Option<Pose>,
}

impl PhysicsWorld {
    pub fn from_specs(specs: &[PhysicsChainSpec]) -> Self {
        let mut chains = HashMap::with_capacity(specs.len());
        for spec in specs {
            chains.insert(spec.id.clone(), PendulumChain::new(spec.clone()));
        }
        Self {
            chains,
            prev_pose: None,
        }
    }

    pub fn update(&mut self, pose: Pose, elapsed: f32, dt: f32) {
        let dt = if dt.is_finite() {
            dt.clamp(1. / 240., 0.1)
        } else {
            1. / 30.
        };
        let prev = self.prev_pose.replace(pose).unwrap_or(pose);
        let dyaw = sanitize_delta(pose.yaw - prev.yaw, dt);
        let dpitch = sanitize_delta(pose.pitch - prev.pitch, dt);
        let droll = sanitize_delta(pose.roll - prev.roll, dt);
        let dgaze_x = sanitize_delta(pose.gaze_x - prev.gaze_x, dt);
        let dgaze_y = sanitize_delta(pose.gaze_y - prev.gaze_y, dt);
        let voice = if pose.voice_energy.is_finite() {
            pose.voice_energy.clamp(0., 1.)
        } else {
            0.
        };

        let roll = if pose.roll.is_finite() {
            pose.roll.clamp(-0.5, 0.5)
        } else {
            0.
        };
        let ambient = [(elapsed * 1.3).sin() * 0.008, (elapsed * 1.9).cos() * 0.005];
        let head_impulse = [
            (-dyaw * 0.34 - droll * 0.28) + ambient[0],
            (-dpitch * 0.26 + voice * 0.05) + ambient[1],
        ];
        let head_gravity = [-roll.sin() * 0.075, (1. - roll.cos()) * 0.025];
        let gaze_impulse = [dgaze_x * 0.14 - dyaw * 0.05, dgaze_y * 0.12 - dpitch * 0.04];
        let voice_impulse = [
            (elapsed * 5.2).sin() * voice * 0.06 - dyaw * 0.05,
            voice * 0.09 - dpitch * 0.05,
        ];

        for chain in self.chains.values_mut() {
            let (impulse, gravity) = match chain.spec.driver {
                PhysicsDriver::Head => (head_impulse, head_gravity),
                PhysicsDriver::Gaze => (gaze_impulse, [0., 0.]),
                PhysicsDriver::Voice => (voice_impulse, [0., 0.]),
            };
            chain.step(impulse, gravity, dt);
        }
    }

    pub fn sample(&self, id: &str) -> (Vec2, Vec2) {
        self.chains
            .get(id)
            .map(PendulumChain::sway)
            .unwrap_or(([0., 0.], [0., 0.]))
    }
}

fn sanitize_delta(delta: f32, dt: f32) -> f32 {
    if delta.is_finite() {
        (delta / dt).clamp(-12., 12.)
    } else {
        0.
    }
}

fn clamp_finite(value: f32, limit: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-limit, limit)
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_specs() -> Vec<PhysicsChainSpec> {
        vec![
            PhysicsChainSpec {
                id: "hair_back".into(),
                segments: 2,
                stiffness: 24.,
                damping: 5.5,
                gain: 1.0,
                gravity: 0.4,
                driver: PhysicsDriver::Head,
            },
            PhysicsChainSpec {
                id: "eye_jelly".into(),
                segments: 1,
                stiffness: 42.,
                damping: 6.5,
                gain: 0.9,
                gravity: 0.0,
                driver: PhysicsDriver::Gaze,
            },
        ]
    }

    #[test]
    fn pendulum_responds_to_head_turn_and_settles_smoothly() {
        let mut world = PhysicsWorld::from_specs(&test_specs());
        let neutral = Pose::default();
        world.update(neutral, 0., 1. / 60.);
        let turned = Pose {
            yaw: 0.9,
            roll: 0.25,
            ..Pose::default()
        };
        let mut peak = 0_f32;
        for step in 1..=24 {
            let t = (step as f32 / 10.).min(1.);
            let current = Pose {
                yaw: turned.yaw * t,
                roll: turned.roll * t,
                ..Pose::default()
            };
            world.update(current, step as f32 / 60., 1. / 60.);
            let (_, tip) = world.sample("hair_back");
            peak = peak.max(tip[0].abs());
        }
        assert!(peak > 0.006, "expected visible hair sway, got {peak}");
        for step in 25..=240 {
            world.update(neutral, step as f32 / 60., 1. / 60.);
        }
        let (mid, tip) = world.sample("hair_back");
        assert!(
            mid[0].abs() < 0.008 && tip[0].abs() < 0.010,
            "did not settle: {mid:?} {tip:?}"
        );
    }

    #[test]
    fn pendulum_stays_bounded_across_framerates_and_nan() {
        for fps in [30., 60., 120.] {
            let mut world = PhysicsWorld::from_specs(&test_specs());
            let dt = 1. / fps;
            for i in 0..120 {
                let pose = Pose {
                    yaw: if i % 4 < 2 { 1. } else { -1. },
                    pitch: if i == 10 { f32::NAN } else { 0.5 },
                    gaze_x: if i % 3 == 0 { 1. } else { -1. },
                    ..Pose::default()
                };
                world.update(pose, i as f32 * dt, dt);
                let (mid, tip) = world.sample("hair_back");
                assert!(mid[0].is_finite() && mid[1].is_finite());
                assert!(tip[0].is_finite() && tip[1].is_finite());
                assert!(tip[0].abs() <= MAX_SWAY * 1.4);
            }
        }
    }
}
