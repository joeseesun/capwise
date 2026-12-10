use super::{bezier::Vec2, physics::PhysicsChainSpec};
use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

pub(crate) const SCHEMA_VERSION: u32 = 1;
const MAX_PARTS: usize = 64;
const MAX_TEXTURE_DIM: u32 = 2048;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RigManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub name_zh: Option<String>,
    pub canvas: RigCanvas,
    pub pivots: RigPivots,
    #[serde(default)]
    pub framing: RigFraming,
    #[serde(default = "default_backdrop")]
    pub backdrop: [u8; 4],
    #[serde(default)]
    pub physics: Vec<PhysicsChainSpec>,
    pub parts: Vec<RigPartSpec>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RigCanvas {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RigPivots {
    pub neck: Vec2,
    pub head: Vec2,
    pub eye_l: Vec2,
    pub eye_r: Vec2,
    pub mouth: Vec2,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RigFraming {
    #[serde(default = "default_bubble_crop")]
    pub bubble: [f32; 4],
    #[serde(default = "default_split_crop")]
    pub split: [f32; 4],
}

impl Default for RigFraming {
    fn default() -> Self {
        Self {
            bubble: default_bubble_crop(),
            split: default_split_crop(),
        }
    }
}

fn default_bubble_crop() -> [f32; 4] {
    [0.14, 0.04, 0.72, 0.72]
}

fn default_split_crop() -> [f32; 4] {
    [0.04, 0.02, 0.92, 0.96]
}

fn default_backdrop() -> [u8; 4] {
    [242, 239, 234, 255]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PartRole {
    BackHair,
    Torso,
    NeckShadow,
    EarL,
    EarR,
    FaceBase,
    Nose,
    Blush,
    EyeScleraL,
    EyeScleraR,
    EyeIrisL,
    EyeIrisR,
    EyeHighlightMainL,
    EyeHighlightMainR,
    EyeHighlightSubL,
    EyeHighlightSubR,
    EyeLashesUpperL,
    EyeLashesUpperR,
    EyeLashesLowerL,
    EyeLashesLowerR,
    EyeClosedL,
    EyeClosedR,
    BrowL,
    BrowR,
    MouthCavity,
    MouthTongue,
    MouthTeeth,
    MouthLipOpen,
    MouthClosed,
    HairSideL,
    HairSideR,
    HairBangs,
    Ahoge,
    Accessory,
    Custom,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RigPartSpec {
    pub id: String,
    pub role: PartRole,
    pub src: String,
    pub z_index: i32,
    pub bounds: [u32; 4],
    pub pivot: Vec2,
    #[serde(default = "default_mesh")]
    pub mesh: [u16; 2],
    #[serde(default)]
    pub parallax: Vec2,
    #[serde(default)]
    pub clip_by: Option<String>,
    #[serde(default)]
    pub physics_chain: Option<String>,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub over_bangs_alpha: f32,
    #[serde(default = "default_true")]
    pub anchor_top: bool,
    #[serde(default = "default_true")]
    pub head_attached: bool,
}

fn default_mesh() -> [u16; 2] {
    [8, 8]
}

fn default_opacity() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug)]
pub(crate) struct LoadedPart {
    pub spec: RigPartSpec,
    pub width: u32,
    pub height: u32,
    pub premul_rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(crate) struct LoadedRig {
    pub manifest: RigManifest,
    pub parts: Vec<LoadedPart>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RigPackSummary {
    pub id: String,
    pub name: String,
    pub name_zh: Option<String>,
    pub dir: PathBuf,
}

impl RigManifest {
    pub fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            self.schema_version == SCHEMA_VERSION,
            "Unsupported avatar rig schema version {}",
            self.schema_version
        );
        ensure!(!self.id.trim().is_empty(), "Avatar rig id cannot be empty");
        ensure!(
            self.canvas.width > 0
                && self.canvas.height > 0
                && self.canvas.width <= MAX_TEXTURE_DIM
                && self.canvas.height <= MAX_TEXTURE_DIM,
            "Avatar canvas dimensions out of range"
        );
        ensure!(
            !self.parts.is_empty() && self.parts.len() <= MAX_PARTS,
            "Avatar rig part count must be between 1 and {MAX_PARTS}"
        );
        let mut ids = HashSet::with_capacity(self.parts.len());
        for part in &self.parts {
            ensure!(!part.id.trim().is_empty(), "Part id cannot be empty");
            ensure!(
                ids.insert(part.id.as_str()),
                "Duplicate part id {}",
                part.id
            );
            validate_relative_path(&part.src)?;
            ensure!(
                part.bounds[2] > 0 && part.bounds[3] > 0,
                "Part {} has zero bounds",
                part.id
            );
        }
        for part in &self.parts {
            if let Some(clip) = &part.clip_by {
                ensure!(
                    ids.contains(clip.as_str()),
                    "Part {} references unknown clip mask {}",
                    part.id,
                    clip
                );
            }
        }
        Ok(())
    }
}

impl LoadedRig {
    pub fn load_from_dir(dir: &Path) -> anyhow::Result<Self> {
        let manifest_path = dir.join("rig.json");
        let raw = std::fs::read_to_string(&manifest_path)
            .with_context(|| format!("Reading {}", manifest_path.display()))?;
        let manifest: RigManifest = serde_json::from_str(&raw)
            .with_context(|| format!("Parsing {}", manifest_path.display()))?;
        Self::from_manifest(manifest, |src| {
            let full = dir.join(src);
            std::fs::read(&full).with_context(|| format!("Reading part {}", full.display()))
        })
    }

    pub fn from_manifest<'a>(
        mut manifest: RigManifest,
        mut read_asset: impl FnMut(&str) -> anyhow::Result<Vec<u8>> + 'a,
    ) -> anyhow::Result<Self> {
        manifest.validate()?;
        manifest.parts.sort_by_key(|part| part.z_index);
        let mut parts = Vec::with_capacity(manifest.parts.len());
        for spec in manifest.parts.clone() {
            let bytes = read_asset(&spec.src)?;
            let decoded = image::load_from_memory(&bytes)
                .with_context(|| format!("Decoding part texture {}", spec.src))?
                .to_rgba8();
            let (width, height) = decoded.dimensions();
            ensure!(
                width > 0 && height > 0 && width <= MAX_TEXTURE_DIM && height <= MAX_TEXTURE_DIM,
                "Part texture {} dimensions {}x{} out of bounds",
                spec.src,
                width,
                height
            );
            let premul_rgba = premultiply_rgba(decoded.as_raw());
            parts.push(LoadedPart {
                spec,
                width,
                height,
                premul_rgba,
            });
        }
        Ok(Self { manifest, parts })
    }
}

pub fn discover_custom_packs(root: &Path) -> Vec<RigPackSummary> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut packs = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("rig.json");
        let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<RigManifest>(&raw) else {
            continue;
        };
        if manifest.validate().is_err() {
            continue;
        }
        packs.push(RigPackSummary {
            id: manifest.id,
            name: manifest.name,
            name_zh: manifest.name_zh,
            dir,
        });
    }
    packs.sort_by(|a, b| a.name.cmp(&b.name));
    packs
}

fn validate_relative_path(raw: &str) -> anyhow::Result<()> {
    if raw.is_empty() || raw.contains('\\') {
        bail!("Invalid asset path {raw:?}");
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        bail!("Absolute asset path is forbidden: {raw:?}");
    }
    for component in path.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Path traversal is forbidden: {raw:?}");
            }
        }
    }
    Ok(())
}

fn premultiply_rgba(straight: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(straight.len());
    for px in straight.chunks_exact(4) {
        let a = u16::from(px[3]);
        out.push(((u16::from(px[0]) * a + 127) / 255) as u8);
        out.push(((u16::from(px[1]) * a + 127) / 255) as u8);
        out.push(((u16::from(px[2]) * a + 127) / 255) as u8);
        out.push(px[3]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest(src: &str) -> RigManifest {
        RigManifest {
            schema_version: 1,
            id: "test-rig".into(),
            name: "Test Rig".into(),
            name_zh: Some("测试角色".into()),
            canvas: RigCanvas {
                width: 512,
                height: 512,
            },
            pivots: RigPivots {
                neck: [0.5, 0.6],
                head: [0.5, 0.45],
                eye_l: [0.42, 0.4],
                eye_r: [0.58, 0.4],
                mouth: [0.5, 0.52],
            },
            framing: RigFraming::default(),
            backdrop: [240, 240, 240, 255],
            physics: Vec::new(),
            parts: vec![RigPartSpec {
                id: "face".into(),
                role: PartRole::FaceBase,
                src: src.into(),
                z_index: 1,
                bounds: [100, 100, 300, 300],
                pivot: [0.5, 0.45],
                mesh: [4, 4],
                parallax: [0., 0.],
                clip_by: None,
                physics_chain: None,
                opacity: 1.,
                over_bangs_alpha: 0.,
                anchor_top: true,
                head_attached: true,
            }],
        }
    }

    #[test]
    fn rejects_path_traversal_and_unknown_clip_masks() {
        assert!(sample_manifest("../secret.png").validate().is_err());
        assert!(sample_manifest("/etc/passwd").validate().is_err());
        let mut bad_clip = sample_manifest("parts/face.png");
        bad_clip.parts[0].clip_by = Some("missing_mask".into());
        assert!(bad_clip.validate().is_err());
        assert!(sample_manifest("parts/face.png").validate().is_ok());
    }

    #[test]
    fn premultiply_scales_rgb_by_alpha() {
        let premul = premultiply_rgba(&[200, 100, 50, 128, 255, 255, 255, 0]);
        assert_eq!(premul[3], 128);
        assert!((i16::from(premul[0]) - 100).abs() <= 1);
        assert_eq!(&premul[4..8], &[0, 0, 0, 0]);
    }
}
