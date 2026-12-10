use super::{
    AvatarKind,
    gpu::{RigRenderFrame, WgpuRigRenderer},
    rig::{LoadedRig, RigManifest},
};
use anyhow::{Context, bail};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};
use tiny_skia::Pixmap;

macro_rules! builtin_rig {
    ($fn_name:ident, $dir:literal, [$($part:literal),+ $(,)?]) => {
        fn $fn_name() -> &'static LoadedRig {
            static RIG: OnceLock<LoadedRig> = OnceLock::new();
            RIG.get_or_init(|| {
                let manifest: RigManifest =
                    serde_json::from_str(include_str!(concat!("art/", $dir, "/rig.json")))
                        .expect(concat!("valid bundled ", $dir, " rig.json"));
                LoadedRig::from_manifest(manifest, |src| {
                    let bytes: &'static [u8] = match src {
                        $(concat!("parts/", $part) => include_bytes!(concat!("art/", $dir, "/parts/", $part)),)+
                        other => bail!("Unknown bundled {} part {other}", $dir),
                    };
                    Ok(bytes.to_vec())
                })
                .expect(concat!("valid bundled ", $dir, " rig assets"))
            })
        }
    };
}

builtin_rig!(
    builtin_studio_live,
    "studio_live",
    [
        "torso.webp",
        "neck_shadow.webp",
        "face_base.webp",
        "blush.webp",
        "eye_l_closed.webp",
        "eye_r_closed.webp",
        "mouth_lip_open.webp",
        "hair_side_l.webp",
        "hair_side_r.webp",
    ]
);

builtin_rig!(
    builtin_cyber_neko,
    "cyber_neko",
    [
        "torso.webp",
        "neck_shadow.webp",
        "face_base.webp",
        "blush.webp",
        "eye_l_closed.webp",
        "eye_r_closed.webp",
        "mouth_lip_open.webp",
        "hair_side_l.webp",
        "hair_side_r.webp",
    ]
);

builtin_rig!(
    builtin_sakura_live,
    "sakura_live",
    [
        "torso.webp",
        "neck_shadow.webp",
        "face_base.webp",
        "blush.webp",
        "eye_l_closed.webp",
        "eye_r_closed.webp",
        "mouth_lip_open.webp",
        "hair_side_l.webp",
        "hair_side_r.webp",
    ]
);

builtin_rig!(
    builtin_kaito_live,
    "kaito_live",
    [
        "torso.webp",
        "neck_shadow.webp",
        "face_base.webp",
        "blush.webp",
        "eye_l_closed.webp",
        "eye_r_closed.webp",
        "mouth_lip_open.webp",
    ]
);

builtin_rig!(
    builtin_haru_live,
    "haru_live",
    [
        "torso.webp",
        "neck_shadow.webp",
        "face_base.webp",
        "blush.webp",
        "eye_l_closed.webp",
        "eye_r_closed.webp",
        "mouth_lip_open.webp",
    ]
);

builtin_rig!(
    builtin_ren_live,
    "ren_live",
    [
        "torso.webp",
        "neck_shadow.webp",
        "face_base.webp",
        "blush.webp",
        "eye_l_closed.webp",
        "eye_r_closed.webp",
        "mouth_lip_open.webp",
        "hair_side_l.webp",
        "hair_side_r.webp",
    ]
);

#[derive(Default)]
pub(crate) struct StudioRigEngine {
    renderer: Option<WgpuRigRenderer>,
    gpu_failed: bool,
    custom_cache: Option<(PathBuf, LoadedRig)>,
}

impl StudioRigEngine {
    pub fn render(
        &mut self,
        kind: AvatarKind,
        custom_pack: Option<&Path>,
        frame: RigRenderFrame,
    ) -> anyhow::Result<Pixmap> {
        if self.gpu_failed {
            bail!("wgpu 2.5D avatar renderer unavailable");
        }
        if self.renderer.is_none() {
            match WgpuRigRenderer::new() {
                Ok(renderer) => self.renderer = Some(renderer),
                Err(error) => {
                    self.gpu_failed = true;
                    tracing::warn!("2.5D avatar GPU renderer unavailable: {error:#}");
                    return Err(error);
                }
            }
        }
        let renderer = self
            .renderer
            .as_mut()
            .context("Avatar GPU renderer missing")?;

        match kind {
            AvatarKind::CustomRig => {
                if let Some(dir) = custom_pack {
                    let needs_reload = self
                        .custom_cache
                        .as_ref()
                        .is_none_or(|(cached, _)| cached != dir);
                    if needs_reload {
                        match LoadedRig::load_from_dir(dir) {
                            Ok(loaded) => self.custom_cache = Some((dir.to_path_buf(), loaded)),
                            Err(error) => {
                                tracing::warn!(
                                    "Custom avatar rig failed to load from {}: {error:#}; falling back to Studio Live",
                                    dir.display()
                                );
                                self.custom_cache = None;
                            }
                        }
                    }
                }
                if let Some((dir, loaded)) = &self.custom_cache {
                    let key = format!("custom:{}", dir.display());
                    renderer.load_rig(&key, loaded);
                } else {
                    renderer.load_rig("builtin:studio-live", builtin_studio_live());
                }
            }
            AvatarKind::CyberNeko => {
                renderer.load_rig("builtin:cyber-neko", builtin_cyber_neko());
            }
            AvatarKind::SakuraLive => {
                renderer.load_rig("builtin:sakura-live", builtin_sakura_live());
            }
            AvatarKind::KaitoLive => {
                renderer.load_rig("builtin:kaito-live", builtin_kaito_live());
            }
            AvatarKind::HaruLive => {
                renderer.load_rig("builtin:haru-live", builtin_haru_live());
            }
            AvatarKind::RenLive => {
                renderer.load_rig("builtin:ren-live", builtin_ren_live());
            }
            _ => {
                renderer.load_rig("builtin:studio-live", builtin_studio_live());
            }
        }

        renderer.render(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avatar::Pose;

    #[test]
    fn all_builtin_25d_rigs_render_distinct_poses_via_wgpu() {
        let mut engine = StudioRigEngine::default();
        let rigs = [
            ("mina", AvatarKind::StudioLive),
            ("neko", AvatarKind::CyberNeko),
            ("sakura", AvatarKind::SakuraLive),
            ("kaito", AvatarKind::KaitoLive),
            ("haru", AvatarKind::HaruLive),
            ("ren", AvatarKind::RenLive),
        ];
        let poses: [(&str, Pose, bool); 4] = [
            ("neutral", Pose::default(), false),
            (
                "turn_wink",
                Pose {
                    yaw: 0.7,
                    roll: 0.16,
                    left_eye: 0.0,
                    right_eye: 1.0,
                    smile: 0.75,
                    ..Pose::default()
                },
                false,
            ),
            (
                "speak",
                Pose {
                    mouth: 0.9,
                    smile: 0.5,
                    voice_energy: 0.85,
                    ..Pose::default()
                },
                false,
            ),
            (
                "split",
                Pose {
                    yaw: -0.35,
                    mouth: 0.55,
                    smile: 0.5,
                    ..Pose::default()
                },
                true,
            ),
        ];

        let out_dir = std::env::var("CAP_AVATAR_RIG_PREVIEW")
            .ok()
            .map(PathBuf::from);
        if let Some(dir) = &out_dir {
            std::fs::create_dir_all(dir).unwrap();
        }

        for (rig_name, kind) in rigs {
            let mut frames = Vec::new();
            for (idx, (pose_name, pose, split)) in poses.iter().enumerate() {
                let mut frame = None;
                for step in 0..6 {
                    frame = Some(
                        engine
                            .render(
                                kind,
                                None,
                                RigRenderFrame {
                                    pose: *pose,
                                    elapsed: (idx * 6 + step) as f32 / 30.,
                                    dt: 1. / 30.,
                                    split: *split,
                                    transparent: false,
                                    aspect_width: 768,
                                    aspect_height: 768,
                                },
                            )
                            .expect("wgpu render"),
                    );
                }
                let pixmap = frame.unwrap();
                assert_eq!((pixmap.width(), pixmap.height()), (768, 768));
                assert!(pixmap.pixels().iter().all(|px| px.alpha() == 255));
                if let Some(dir) = &out_dir {
                    pixmap
                        .save_png(dir.join(format!("{rig_name}_{pose_name}.png")))
                        .unwrap();
                }
                frames.push(pixmap);
            }
            assert_ne!(frames[0].data(), frames[1].data(), "{rig_name} wink");
            assert_ne!(frames[0].data(), frames[2].data(), "{rig_name} speak");
            assert_ne!(frames[0].data(), frames[3].data(), "{rig_name} split");
        }
    }

    #[test]
    #[ignore = "set CAP_AVATAR_SHOWCASE_DIR to render a 90-frame wgpu animation showcase"]
    fn render_showcase_frames() {
        let out_dir = PathBuf::from(std::env::var("CAP_AVATAR_SHOWCASE_DIR").unwrap());
        std::fs::create_dir_all(&out_dir).unwrap();
        let rigs = [
            ("mina", AvatarKind::StudioLive),
            ("neko", AvatarKind::CyberNeko),
            ("sakura", AvatarKind::SakuraLive),
            ("kaito", AvatarKind::KaitoLive),
            ("haru", AvatarKind::HaruLive),
            ("ren", AvatarKind::RenLive),
        ];
        let frames = 90_usize;
        let dt = 1. / 30.;
        for (name, kind) in rigs {
            let mut engine = StudioRigEngine::default();
            let dir = out_dir.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for i in 0..frames {
                let t = i as f32 / frames as f32;
                let phase = t * std::f32::consts::TAU;
                let yaw = phase.sin() * 0.72;
                let pitch = (phase * 2.).sin() * 0.28;
                let roll = (phase - 0.5).sin() * 0.16;
                let blink_cycle = (t * 2.).fract();
                let blink = if (0.42..0.52).contains(&blink_cycle) {
                    1. - (((blink_cycle - 0.42) / 0.05).min((0.52 - blink_cycle) / 0.05))
                } else {
                    1.
                };
                let wink_l = if (0.70..0.86).contains(&t) { 0. } else { blink };
                let speak_window = if (0.12..0.64).contains(&t) { 1. } else { 0. };
                let mouth = speak_window * ((t * 24.).sin().abs() * 0.85 + 0.12);
                let smile = (0.35 + (phase * 0.5).sin().abs() * 0.55).clamp(0., 1.);
                let pose = Pose {
                    yaw,
                    pitch,
                    roll,
                    left_eye: wink_l,
                    right_eye: blink,
                    mouth,
                    mouth_width: (t * 14.).sin() * 0.35,
                    smile,
                    voice_energy: mouth,
                    ..Pose::default()
                };
                let pixmap = engine
                    .render(
                        kind,
                        None,
                        RigRenderFrame {
                            pose,
                            elapsed: i as f32 * dt,
                            dt,
                            split: false,
                            transparent: false,
                            aspect_width: 384,
                            aspect_height: 384,
                        },
                    )
                    .unwrap();
                pixmap.save_png(dir.join(format!("f{i:03}.png"))).unwrap();
            }
        }
    }
}
