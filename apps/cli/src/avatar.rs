use std::path::{Path, PathBuf};

use cap_recording::avatar::{
    AvatarKind, ImportAvatarOptions, ai_avatar_prompt, discover_custom_packs,
    import_avatar_with_options,
};
use clap::{Args, Subcommand};
use serde::Serialize;

use crate::{FormatArgs, OutputFormat, finish_json, resolve_format, write_json};

#[derive(Args)]
pub struct AvatarArgs {
    #[command(subcommand)]
    command: AvatarCommands,
}

#[derive(Subcommand)]
enum AvatarCommands {
    /// Print the Cap Rig v1 2.5D avatar specification and local install paths
    Spec(FormatArgs),
    /// List built-in and installed custom avatars
    List(FormatArgs),
    /// Build, validate, and install a 2.5D avatar from images or a rig pack directory
    Import(AvatarImportArgs),
    /// Activate a built-in or installed custom avatar by id
    Use(AvatarUseArgs),
    /// Remove an installed custom avatar pack by id
    Remove(AvatarRemoveArgs),
    /// Print the AI Agent development & CLI installation prompt
    Prompt(AvatarPromptArgs),
}

#[derive(Args)]
struct AvatarImportArgs {
    /// Source portrait image, 2x1 expression sheet, rig.json, or pack directory
    source: PathBuf,
    /// Optional matching expression image (closed eyes + open speaking mouth)
    #[arg(long)]
    expr: Option<PathBuf>,
    /// Display name (English / default)
    #[arg(long)]
    name: Option<String>,
    /// Optional Chinese display name
    #[arg(long)]
    name_zh: Option<String>,
    /// Optional stable slug id for the installed pack directory
    #[arg(long)]
    id: Option<String>,
    /// Immediately activate this avatar in Capwise Desktop settings
    #[arg(long)]
    activate: bool,
    #[command(flatten)]
    format: FormatArgs,
}

#[derive(Args)]
struct AvatarUseArgs {
    /// Custom avatar pack id or built-in avatar id (e.g. studio-live, silver-presenter, camera)
    target: String,
    #[command(flatten)]
    format: FormatArgs,
}

#[derive(Args)]
struct AvatarRemoveArgs {
    /// Installed custom avatar pack id to remove
    id: String,
    #[command(flatten)]
    format: FormatArgs,
}

#[derive(Args)]
struct AvatarPromptArgs {
    /// Prompt language: zh or en
    #[arg(long, default_value = "zh")]
    lang: String,
    #[command(flatten)]
    format: FormatArgs,
}

impl AvatarArgs {
    pub fn run(self, json: bool) -> Result<(), String> {
        match self.command {
            AvatarCommands::Spec(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, run_spec(format))
            }
            AvatarCommands::List(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, run_list(format))
            }
            AvatarCommands::Import(args) => {
                let format = resolve_format(json, args.format.format);
                finish_json(format, run_import(args, format))
            }
            AvatarCommands::Use(args) => {
                let format = resolve_format(json, args.format.format);
                finish_json(format, run_use(&args.target, format))
            }
            AvatarCommands::Remove(args) => {
                let format = resolve_format(json, args.format.format);
                finish_json(format, run_remove(&args.id, format))
            }
            AvatarCommands::Prompt(args) => {
                let format = resolve_format(json, args.format.format);
                finish_json(format, run_prompt(&args.lang, format))
            }
        }
    }
}

fn app_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("CAP_GPUI_APP_DATA_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library/Application Support/so.cap.desktop")
    }
    #[cfg(not(target_os = "macos"))]
    {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("so.cap.desktop")
    }
}

fn avatars_dir() -> PathBuf {
    app_data_dir().join("avatars")
}

fn state_path() -> PathBuf {
    app_data_dir().join("gpui-state.json")
}

#[derive(Serialize)]
struct AvatarSpecOutput {
    schema_version: u32,
    canvas: [u32; 2],
    avatars_dir: String,
    state_path: String,
    import_modes: Vec<&'static str>,
    recommended_command: &'static str,
    required_parts_for_portrait_rig: Vec<&'static str>,
}

fn run_spec(format: OutputFormat) -> Result<(), String> {
    let out = AvatarSpecOutput {
        schema_version: 1,
        canvas: [896, 896],
        avatars_dir: avatars_dir().display().to_string(),
        state_path: state_path().display().to_string(),
        import_modes: vec![
            "two-image pair: cap avatar import master.png --expr expr.png --activate",
            "2x1 horizontal expression sheet (aspect >= 1.55): cap avatar import sheet.png --activate",
            "single front portrait image: cap avatar import portrait.png --activate",
            "custom Cap Rig v1 pack directory containing rig.json + parts/: cap avatar import ./pack-dir --activate",
        ],
        recommended_command: "cap avatar import master.png --expr expr.png --name \"My Avatar\" --name-zh \"我的形象\" --activate --json",
        required_parts_for_portrait_rig: vec![
            "parts/face_base.png (or .webp)",
            "parts/blush.png",
            "parts/eye_l_closed.png",
            "parts/eye_r_closed.png",
            "parts/mouth_lip_open.png",
        ],
    };
    match format {
        OutputFormat::Json => write_json(&out),
        OutputFormat::Text => {
            println!(
                "Cap Rig v{} (canvas {}x{})",
                out.schema_version, out.canvas[0], out.canvas[1]
            );
            println!("avatars dir: {}", out.avatars_dir);
            println!("state file:  {}", out.state_path);
            println!("recommended: {}", out.recommended_command);
            println!("modes:");
            for mode in out.import_modes {
                println!("  - {mode}");
            }
            Ok(())
        }
    }
}

#[derive(Serialize)]
struct AvatarEntry {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name_zh: Option<String>,
    source: &'static str,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    dir: Option<String>,
}

#[derive(Serialize)]
struct AvatarListOutput {
    avatars_dir: String,
    active_kind: String,
    active_pack: Option<String>,
    avatars: Vec<AvatarEntry>,
}

fn builtin_catalog() -> &'static [(&'static str, AvatarKind, &'static str, &'static str)] {
    &[
        ("camera", AvatarKind::Camera, "Camera", "真人摄像头"),
        (
            "silver-presenter",
            AvatarKind::SilverPresenter,
            "Silver-haired Presenter",
            "银发皮衣",
        ),
        (
            "studio-live",
            AvatarKind::StudioLive,
            "Mina (2.5D)",
            "星语 2.5D",
        ),
        (
            "cyber-neko",
            AvatarKind::CyberNeko,
            "Cyber Neko (2.5D)",
            "潮玩猫耳 2.5D",
        ),
        (
            "sakura-live",
            AvatarKind::SakuraLive,
            "Sakura (2.5D)",
            "绯樱 2.5D",
        ),
        (
            "kaito-live",
            AvatarKind::KaitoLive,
            "Kaito (2.5D)",
            "极客凯 2.5D",
        ),
        (
            "haru-live",
            AvatarKind::HaruLive,
            "Haru (2.5D)",
            "晴川 2.5D",
        ),
        ("ren-live", AvatarKind::RenLive, "Ren (2.5D)", "银锋 2.5D"),
        (
            "retro-robot",
            AvatarKind::RetroRobot,
            "Retro Robot",
            "复古机器人",
        ),
        ("raven", AvatarKind::Raven, "Raven", "黑鸦"),
        ("cat", AvatarKind::Cat, "Cat", "小猫"),
    ]
}

fn read_active_avatar() -> (AvatarKind, Option<PathBuf>) {
    let Ok(bytes) = std::fs::read(state_path()) else {
        return (AvatarKind::Camera, None);
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return (AvatarKind::Camera, None);
    };
    let kind = value
        .get("camera_avatar")
        .and_then(|v| serde_json::from_value::<AvatarKind>(v.clone()).ok())
        .unwrap_or(AvatarKind::Camera);
    let pack = value
        .get("camera_avatar_pack")
        .and_then(|v| v.as_str())
        .map(PathBuf::from);
    (kind, pack)
}

fn write_active_avatar(kind: AvatarKind, pack_dir: Option<&Path>) -> Result<(), String> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Failed to create {}: {error}", parent.display()))?;
    }
    let mut root = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));

    let kind_val =
        serde_json::to_value(kind).map_err(|error| format!("Serialize avatar kind: {error}"))?;
    let pack_val = pack_dir
        .map(|dir| serde_json::Value::String(dir.display().to_string()))
        .unwrap_or(serde_json::Value::Null);

    if let Some(obj) = root.as_object_mut() {
        obj.insert("camera_avatar".to_string(), kind_val);
        obj.insert("camera_avatar_pack".to_string(), pack_val);
    }

    let bytes = serde_json::to_vec_pretty(&root)
        .map_err(|error| format!("Serialize gpui-state.json: {error}"))?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, bytes).map_err(|error| format!("Write {}: {error}", temp.display()))?;
    crate::atomic::replace(&temp, &path)
        .map_err(|error| format!("Commit {}: {error}", path.display()))
}

fn run_list(format: OutputFormat) -> Result<(), String> {
    let dir = avatars_dir();
    let (active_kind, active_pack) = read_active_avatar();
    let mut avatars = Vec::new();
    for &(id, kind, name, name_zh) in builtin_catalog() {
        avatars.push(AvatarEntry {
            id: id.to_string(),
            name: name.to_string(),
            name_zh: Some(name_zh.to_string()),
            source: "builtin",
            active: active_kind == kind,
            dir: None,
        });
    }
    for pack in discover_custom_packs(&dir) {
        let active = active_kind == AvatarKind::CustomRig
            && active_pack.as_deref() == Some(pack.dir.as_path());
        avatars.push(AvatarEntry {
            id: pack.id,
            name: pack.name,
            name_zh: pack.name_zh,
            source: "custom",
            active,
            dir: Some(pack.dir.display().to_string()),
        });
    }

    let out = AvatarListOutput {
        avatars_dir: dir.display().to_string(),
        active_kind: serde_json::to_value(active_kind)
            .ok()
            .and_then(|v| v.as_str().map(ToOwned::to_owned))
            .unwrap_or_else(|| "camera".to_string()),
        active_pack: active_pack.map(|p| p.display().to_string()),
        avatars,
    };

    match format {
        OutputFormat::Json => write_json(&out),
        OutputFormat::Text => {
            println!("Avatars directory: {}", out.avatars_dir);
            for item in &out.avatars {
                let mark = if item.active { "*" } else { " " };
                let zh = item
                    .name_zh
                    .as_deref()
                    .map(|z| format!(" / {z}"))
                    .unwrap_or_default();
                println!("{mark} {:<18} [{}] {}{zh}", item.id, item.source, item.name);
            }
            Ok(())
        }
    }
}

#[derive(Serialize)]
struct AvatarImportOutput {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name_zh: Option<String>,
    dir: String,
    activated: bool,
}

fn run_import(args: AvatarImportArgs, format: OutputFormat) -> Result<(), String> {
    let dir = avatars_dir();
    let options = ImportAvatarOptions {
        expr_image: args.expr.as_deref(),
        name: args.name.as_deref(),
        name_zh: args.name_zh.as_deref(),
        id: args.id.as_deref(),
    };
    let summary = import_avatar_with_options(&args.source, &dir, options)
        .map_err(|error| format!("{error:#}"))?;
    if args.activate {
        write_active_avatar(AvatarKind::CustomRig, Some(&summary.dir))?;
    }
    let out = AvatarImportOutput {
        id: summary.id,
        name: summary.name,
        name_zh: summary.name_zh,
        dir: summary.dir.display().to_string(),
        activated: args.activate,
    };
    match format {
        OutputFormat::Json => write_json(&out),
        OutputFormat::Text => {
            println!("Installed avatar '{}' -> {}", out.id, out.dir);
            if out.activated {
                println!("Activated in Capwise Desktop settings.");
            }
            Ok(())
        }
    }
}

#[derive(Serialize)]
struct AvatarUseOutput {
    id: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    dir: Option<String>,
}

fn run_use(target: &str, format: OutputFormat) -> Result<(), String> {
    let normalized = target.trim().to_ascii_lowercase();
    if let Some(&(id, kind, _, _)) = builtin_catalog()
        .iter()
        .find(|&&(id, _, _, _)| id == normalized || id.replace('-', "") == normalized)
    {
        write_active_avatar(kind, None)?;
        let out = AvatarUseOutput {
            id: id.to_string(),
            kind: serde_json::to_value(kind)
                .ok()
                .and_then(|v| v.as_str().map(ToOwned::to_owned))
                .unwrap_or_else(|| id.to_string()),
            dir: None,
        };
        return match format {
            OutputFormat::Json => write_json(&out),
            OutputFormat::Text => {
                println!("Active avatar set to '{}'", out.id);
                Ok(())
            }
        };
    }

    let custom = discover_custom_packs(&avatars_dir())
        .into_iter()
        .find(|pack| pack.id.eq_ignore_ascii_case(target.trim()));
    let Some(pack) = custom else {
        return Err(format!(
            "Unknown avatar '{target}'. Run `cap avatar list` to see available ids."
        ));
    };
    write_active_avatar(AvatarKind::CustomRig, Some(&pack.dir))?;
    let out = AvatarUseOutput {
        id: pack.id,
        kind: "customRig".to_string(),
        dir: Some(pack.dir.display().to_string()),
    };
    match format {
        OutputFormat::Json => write_json(&out),
        OutputFormat::Text => {
            println!(
                "Active avatar set to custom pack '{}' ({})",
                out.id,
                out.dir.as_deref().unwrap_or("")
            );
            Ok(())
        }
    }
}

#[derive(Serialize)]
struct AvatarRemoveOutput {
    id: String,
    removed_dir: String,
}

fn run_remove(id: &str, format: OutputFormat) -> Result<(), String> {
    let custom = discover_custom_packs(&avatars_dir())
        .into_iter()
        .find(|pack| pack.id.eq_ignore_ascii_case(id.trim()));
    let Some(pack) = custom else {
        return Err(format!("Custom avatar '{id}' not found."));
    };
    let (active_kind, active_pack) = read_active_avatar();
    std::fs::remove_dir_all(&pack.dir)
        .map_err(|error| format!("Removing {}: {error}", pack.dir.display()))?;
    if active_kind == AvatarKind::CustomRig && active_pack.as_deref() == Some(pack.dir.as_path()) {
        let _ = write_active_avatar(AvatarKind::StudioLive, None);
    }
    let out = AvatarRemoveOutput {
        id: pack.id,
        removed_dir: pack.dir.display().to_string(),
    };
    match format {
        OutputFormat::Json => write_json(&out),
        OutputFormat::Text => {
            println!("Removed custom avatar '{}' ({})", out.id, out.removed_dir);
            Ok(())
        }
    }
}

#[derive(Serialize)]
struct AvatarPromptOutput {
    lang: &'static str,
    prompt: &'static str,
}

fn run_prompt(lang: &str, format: OutputFormat) -> Result<(), String> {
    let is_zh = lang.trim().to_ascii_lowercase().starts_with("zh");
    let prompt = ai_avatar_prompt(is_zh);
    match format {
        OutputFormat::Json => write_json(&AvatarPromptOutput {
            lang: if is_zh { "zh" } else { "en" },
            prompt,
        }),
        OutputFormat::Text => {
            println!("{prompt}");
            Ok(())
        }
    }
}
