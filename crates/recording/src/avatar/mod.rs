use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};

#[cfg(any(target_os = "macos", windows, test))]
mod animator;
#[cfg(any(target_os = "macos", windows, test))]
mod bezier;
#[cfg(any(target_os = "macos", windows, test))]
mod cat;
#[cfg(any(target_os = "macos", windows, test))]
mod face;
#[cfg(any(target_os = "macos", windows, test))]
mod gpu;
#[cfg(any(target_os = "macos", windows, test))]
mod idle_body;
#[cfg(any(target_os = "macos", windows, test))]
mod illustrated;
pub mod importer;
#[cfg(any(target_os = "macos", windows, test))]
mod layers;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", windows, test))]
mod motion;
#[cfg(any(target_os = "macos", windows, test))]
mod paint;
#[cfg(any(target_os = "macos", windows, test))]
mod physics;
pub mod rig;
#[cfg(any(target_os = "macos", windows, test))]
mod studio_rig;
#[cfg(any(target_os = "macos", windows, test))]
mod tracking;
#[cfg(any(target_os = "macos", windows, test))]
mod views;
#[cfg(windows)]
mod win;

pub use importer::{
    ImportAvatarOptions, ai_avatar_prompt, import_avatar_from_path, import_avatar_with_options,
};
#[cfg(target_os = "macos")]
pub(crate) use macos::{AvatarWorker, RenderJob};
pub use rig::{RigPackSummary, discover_custom_packs};
#[cfg(windows)]
pub(crate) use win::{AvatarWorker, RenderJob};

pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

#[cfg(any(target_os = "macos", windows))]
pub(crate) struct AvatarFrame {
    pub native: crate::output_pipeline::NativeCameraFrame,
    pub ffmpeg: Option<ffmpeg::frame::Video>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum AvatarKind {
    #[default]
    Camera = 0,
    Cat = 1,
    Bear = 2,
    Fox = 3,
    Raven = 4,
    #[serde(
        alias = "curlyPresenter",
        alias = "blackSuitPresenter",
        alias = "blueJacketPresenter"
    )]
    RetroRobot = 5,
    SilverPresenter = 6,
    StudioLive = 7,
    CustomRig = 8,
    CyberNeko = 9,
    SakuraLive = 10,
    KaitoLive = 11,
    HaruLive = 12,
    RenLive = 13,
}

impl AvatarKind {
    pub const ALL: [Self; 14] = [
        Self::Camera,
        Self::Cat,
        Self::Bear,
        Self::Fox,
        Self::Raven,
        Self::RetroRobot,
        Self::SilverPresenter,
        Self::StudioLive,
        Self::CustomRig,
        Self::CyberNeko,
        Self::SakuraLive,
        Self::KaitoLive,
        Self::HaruLive,
        Self::RenLive,
    ];

    pub fn uses_illustration(self) -> bool {
        matches!(
            self,
            Self::Raven
                | Self::RetroRobot
                | Self::SilverPresenter
                | Self::StudioLive
                | Self::CustomRig
                | Self::CyberNeko
                | Self::SakuraLive
                | Self::KaitoLive
                | Self::HaruLive
                | Self::RenLive
        )
    }

    pub fn uses_live_rig(self) -> bool {
        matches!(
            self,
            Self::StudioLive
                | Self::CustomRig
                | Self::CyberNeko
                | Self::SakuraLive
                | Self::KaitoLive
                | Self::HaruLive
                | Self::RenLive
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceState {
    pub energy: f32,
    pub roundness: f32,
}

#[derive(Debug, Default)]
pub struct AvatarControl {
    state: AtomicU64,
    voice: AtomicU32,
    custom_pack: RwLock<Option<PathBuf>>,
}

impl AvatarControl {
    const KIND_MASK: u64 = 255;
    const SPLIT: u64 = 256;
    const TRANSPARENT: u64 = 512;
    const REVISION: u64 = 1024;

    pub fn snapshot(&self) -> u64 {
        self.state.load(Ordering::Acquire)
    }

    pub fn kind(&self) -> AvatarKind {
        Self::kind_at(self.snapshot())
    }

    pub fn kind_at(snapshot: u64) -> AvatarKind {
        AvatarKind::ALL
            .get((snapshot & Self::KIND_MASK) as usize)
            .copied()
            .unwrap_or_default()
    }

    pub fn set(&self, kind: AvatarKind) {
        let _ = self
            .state
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                Some((old & !Self::KIND_MASK).wrapping_add(Self::REVISION) | kind as u64)
            });
    }

    pub(crate) fn split_at(snapshot: u64) -> bool {
        snapshot & Self::SPLIT != 0
    }

    pub fn set_split(&self, split: bool) -> bool {
        self.state
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                (Self::split_at(old) != split)
                    .then(|| old.wrapping_add(Self::REVISION) ^ Self::SPLIT)
            })
            .is_ok()
    }

    pub(crate) fn transparent_at(snapshot: u64) -> bool {
        snapshot & Self::TRANSPARENT != 0
    }

    pub fn set_transparent(&self, transparent: bool) -> bool {
        self.state
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                (Self::transparent_at(old) != transparent)
                    .then(|| old.wrapping_add(Self::REVISION) ^ Self::TRANSPARENT)
            })
            .is_ok()
    }

    pub fn set_custom_pack(&self, path: Option<PathBuf>) {
        let mut slot = self.custom_pack.write();
        if *slot != path {
            *slot = path;
            self.state.fetch_add(Self::REVISION, Ordering::AcqRel);
        }
    }

    pub fn custom_pack(&self) -> Option<PathBuf> {
        self.custom_pack.read().clone()
    }

    pub fn set_voice_db(&self, peak_db: f32, recent_db: f32) {
        let energy = if peak_db.is_finite() {
            ((peak_db + 52.) / 38.).clamp(0., 1.)
        } else {
            0.
        };
        let sustain = if recent_db.is_finite() {
            ((recent_db + 54.) / 40.).clamp(0., 1.)
        } else {
            0.
        };
        let roundness = (sustain * 0.7 + (energy - sustain).max(0.) * 0.3).clamp(0., 1.);
        let packed = (u32::from((energy * 65535.).round() as u16) << 16)
            | u32::from((roundness * 65535.).round() as u16);
        self.voice.store(packed, Ordering::Release);
    }

    pub fn voice(&self) -> VoiceState {
        let packed = self.voice.load(Ordering::Acquire);
        VoiceState {
            energy: f32::from((packed >> 16) as u16) / 65535.,
            roundness: f32::from((packed & 0xffff) as u16) / 65535.,
        }
    }
}

#[cfg(any(target_os = "macos", windows, test))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pose {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub left_eye: f32,
    pub right_eye: f32,
    pub gaze_x: f32,
    pub gaze_y: f32,
    pub left_brow: f32,
    pub right_brow: f32,
    pub brow_angle: f32,
    pub mouth: f32,
    pub mouth_width: f32,
    pub smile: f32,
    pub mouth_funnel: f32,
    pub voice_energy: f32,
}

#[cfg(any(target_os = "macos", windows, test))]
impl Default for Pose {
    fn default() -> Self {
        Self {
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
            left_eye: 1.,
            right_eye: 1.,
            gaze_x: 0.,
            gaze_y: 0.,
            left_brow: 0.,
            right_brow: 0.,
            brow_angle: 0.,
            mouth: 0.,
            mouth_width: 0.,
            smile: 0.,
            mouth_funnel: 0.,
            voice_energy: 0.,
        }
    }
}

#[cfg(any(target_os = "macos", windows, test))]
impl Pose {
    pub fn approach(&mut self, next: Self, dt: f32) {
        fn blend(current: &mut f32, target: f32, hz: f32, dt: f32) {
            if target.is_finite() {
                let alpha = 1. - (-std::f32::consts::TAU * hz * dt).exp();
                *current += (target - *current) * alpha;
            }
        }

        blend(&mut self.yaw, next.yaw.clamp(-1., 1.), 9., dt);
        blend(&mut self.pitch, next.pitch.clamp(-1., 1.), 9., dt);
        blend(&mut self.roll, next.roll.clamp(-0.5, 0.5), 9., dt);
        blend(&mut self.left_eye, next.left_eye.clamp(0., 1.), 22., dt);
        blend(&mut self.right_eye, next.right_eye.clamp(0., 1.), 22., dt);
        blend(&mut self.gaze_x, next.gaze_x.clamp(-1., 1.), 16., dt);
        blend(&mut self.gaze_y, next.gaze_y.clamp(-1., 1.), 16., dt);
        blend(&mut self.left_brow, next.left_brow.clamp(-1., 1.), 14., dt);
        blend(
            &mut self.right_brow,
            next.right_brow.clamp(-1., 1.),
            14.,
            dt,
        );
        blend(
            &mut self.brow_angle,
            next.brow_angle.clamp(-1., 1.),
            12.,
            dt,
        );
        blend(&mut self.mouth, next.mouth.clamp(0., 1.), 22., dt);
        blend(
            &mut self.mouth_width,
            next.mouth_width.clamp(-1., 1.),
            15.,
            dt,
        );
        blend(&mut self.smile, next.smile.clamp(0., 1.), 12., dt);
        blend(
            &mut self.mouth_funnel,
            next.mouth_funnel.clamp(0., 1.),
            16.,
            dt,
        );
        blend(
            &mut self.voice_energy,
            next.voice_energy.clamp(0., 1.),
            18.,
            dt,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_back_invalidates_in_flight_frames() {
        let control = AvatarControl::default();
        control.set(AvatarKind::Cat);
        let first = control.snapshot();
        control.set(AvatarKind::Bear);
        control.set(AvatarKind::Cat);
        assert_eq!(control.kind(), AvatarKind::Cat);
        assert_ne!(first, control.snapshot());
    }

    #[test]
    fn voice_db_packs_and_clamps_cleanly() {
        let control = AvatarControl::default();
        control.set_voice_db(-96., -96.);
        assert_eq!(control.voice().energy, 0.);
        control.set_voice_db(-14., -20.);
        assert!(control.voice().energy > 0.95);
        control.set_voice_db(f32::NAN, f32::INFINITY);
        assert_eq!(control.voice().energy, 0.);
    }

    #[test]
    fn retired_avatars_restore_to_a_virtual_character() {
        for saved in [
            "\"curlyPresenter\"",
            "\"blackSuitPresenter\"",
            "\"blueJacketPresenter\"",
        ] {
            let avatar = serde_json::from_str::<AvatarKind>(saved).unwrap();
            assert_eq!(avatar, AvatarKind::RetroRobot);
            assert_eq!(serde_json::to_string(&avatar).unwrap(), "\"retroRobot\"");
        }
    }

    #[test]
    fn legacy_avatar_defaults_to_camera() {
        assert_eq!(AvatarKind::default(), AvatarKind::Camera);
        assert_eq!(serde_json::to_string(&AvatarKind::Fox).unwrap(), "\"fox\"");
        assert_eq!(
            serde_json::to_string(&AvatarKind::StudioLive).unwrap(),
            "\"studioLive\""
        );
    }

    #[test]
    fn tracking_cannot_poison_pose_with_nan() {
        let mut pose = Pose::default();
        pose.approach(
            Pose {
                yaw: f32::NAN,
                gaze_x: f32::NAN,
                mouth: 20.,
                smile: 5.,
                ..Pose::default()
            },
            1.,
        );
        assert_eq!(pose.yaw, 0.);
        assert_eq!(pose.gaze_x, 0.);
        assert_eq!(pose.mouth, 1.);
        assert_eq!(pose.smile, 1.);
    }
}
