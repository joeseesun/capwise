use super::{
    physics::{PhysicsChainSpec, PhysicsDriver},
    rig::{
        LoadedRig, PartRole, RigCanvas, RigFraming, RigManifest, RigPackSummary, RigPartSpec,
        RigPivots, SCHEMA_VERSION,
    },
};
use anyhow::{Context, ensure};
use image::{Rgba, RgbaImage, imageops::FilterType};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

const CANVAS: u32 = 896;

pub fn ai_avatar_prompt(is_zh: bool) -> &'static str {
    if is_zh {
        r#"请你作为我的 AI 虚拟形象开发助手，为我制作并直接安装一套可用于 Capwise 的 2.5D 虚拟主播头像。

## 1. 我想要的角色设定（请按此创作，可自行补充精致细节）
- 角色描述：[把这里替换成你想要的角色，例如：戴银框眼镜、黑发微卷的年轻程序员，穿米白色针织开衫与浅灰内搭，温和有亲和力]
- 画风要求：精致现代二次元 / 轻插画半身像，干净线条，高品质赛璐璐厚涂质感，柔和工作室补光，纯白无纹理背景（#FFFFFF），不要任何文字、边框或水印。

## 2. 生成高一致性素材（优先双图模式，其次 2×1 双联图）
请使用你当前环境可用的生图工具（如 gflow、Gemini / Imagen、GPT Image、Seedream / 即梦、Flux 等）：
- **方式 A（推荐，精度最高：生成 2 张图）**：
  1. `master.png`（默认态）：1:1 正面半身肖像，角色完全居中、正视镜头、头顶留白约 10%、清晰展示脖颈与双肩；双眼睁开有神，嘴唇闭合自然微笑；纯白背景 `#FFFFFF`。
  2. `expr.png`（表情态）：基于 `master.png` 做图生图（i2i / edit），严格锁定角色身份、头身位置、比例、构图、发型、衣服、光影和纯白背景 100% 一致；**只把面部改成开心弯眼闭眼 + 自然张嘴说话的活泼口型**。
- **方式 B（若只方便出 1 张图）**：生成一张 16:9 横版 `2×1` 双联表情图 `sheet.png`（左半边默认态、右半边闭眼张嘴态，纯白背景无中缝线）。

## 3. 调用 Capwise CLI 自动绑骨、校验并一键安装启用
素材生成后，请直接运行本机 Capwise CLI 完成自动抠图、五官定位、2.5D 绑骨打包与安装：

```bash
CAP_CLI=$(command -v cap || true)
for cand in \
  "/Applications/Capwise.app/Contents/MacOS/cap-cli" \
  "/Applications/Capwise Avatar Preview.app/Contents/MacOS/cap-cli"; do
  if [ -z "$CAP_CLI" ] && [ -x "$cand" ]; then
    CAP_CLI="$cand"
  fi
done

# 1) 查看 2.5D 头像协议与安装目录
"$CAP_CLI" avatar spec --json

# 2) 自动绑骨并安装启用（双图方式 A）
"$CAP_CLI" avatar import master.png --expr expr.png \
  --name "Custom Avatar" --name-zh "我的自定义形象" --activate --json

# 若采用方式 B（2x1 双联图或单张正面图），改用：
# "$CAP_CLI" avatar import sheet.png --name "Custom Avatar" --name-zh "我的自定义形象" --activate --json

# 3) 验收安装结果
"$CAP_CLI" avatar list --json
```

完成后请把生成的图片预览、已安装的头像名称和本地路径告诉我，我回到 Capwise「设置 → 虚拟形象」即可直接使用。"#
    } else {
        r#"Act as my AI avatar creator and build + install a ready-to-use 2.5D virtual avatar directly into Capwise using its local CLI.

## 1. Character Brief (replace the bracketed description)
- Persona: [Replace with your desired persona, e.g. friendly young developer with soft dark hair, thin silver glasses, cream knit cardigan over a light tee]
- Style: Refined modern anime / stylized bust illustration, clean lineart, high-craft cel-shaded finish, soft studio lighting, pure flat solid white #FFFFFF background, zero text, borders, or watermarks.

## 2. Generate Consistent Portrait Assets (2-image pair preferred, or 2x1 sheet)
Use any image-generation tool/MCP/CLI available in your environment (e.g. gflow, Gemini/Imagen, GPT Image, Flux, Seedream):
- **Option A (Recommended — highest accuracy, 2 images)**:
  1. `master.png` (neutral): 1:1 centered front-facing upper-body portrait with ~10% headroom, clear neck and shoulders, eyes wide open looking forward, gentle closed-mouth smile, pure `#FFFFFF` background.
  2. `expr.png` (expression): image-to-image edit from `master.png` locking identity, head position, scale, framing, hair, outfit, lighting, and white background 100% identical — change ONLY the face to happy curved closed eyes and a neat open speaking mouth.
- **Option B (Single 16:9 sheet)**: generate one 16:9 horizontal 2x1 expression sheet `sheet.png` (left: neutral open eyes, right: happy closed eyes + open speaking mouth, pure white background, no divider line).

## 3. Build, Validate, Install & Activate via Capwise CLI
Run the local Capwise CLI to remove background, detect landmarks, pack the 2.5D rig, and activate it:

```bash
CAP_CLI=$(command -v cap || true)
for cand in \
  "/Applications/Capwise.app/Contents/MacOS/cap-cli" \
  "/Applications/Capwise Avatar Preview.app/Contents/MacOS/cap-cli"; do
  if [ -z "$CAP_CLI" ] && [ -x "$cand" ]; then
    CAP_CLI="$cand"
  fi
done

# 1) Inspect Cap Rig v1 spec and target directory
"$CAP_CLI" avatar spec --json

# 2) Build, install, and activate (Option A: 2-image pair)
"$CAP_CLI" avatar import master.png --expr expr.png \
  --name "Custom Avatar" --activate --json

# Or for Option B (2x1 sheet or single front portrait):
# "$CAP_CLI" avatar import sheet.png --name "Custom Avatar" --activate --json

# 3) Verify installation
"$CAP_CLI" avatar list --json
```

When done, show me the installed avatar name and pack path so I can use it immediately in Capwise (Settings -> Avatars)."#
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct ImportAvatarOptions<'a> {
    pub expr_image: Option<&'a Path>,
    pub name: Option<&'a str>,
    pub name_zh: Option<&'a str>,
    pub id: Option<&'a str>,
}

pub fn import_avatar_from_path(
    source: &Path,
    avatars_root: &Path,
) -> anyhow::Result<RigPackSummary> {
    import_avatar_with_options(source, avatars_root, ImportAvatarOptions::default())
}

pub fn import_avatar_with_options(
    source: &Path,
    avatars_root: &Path,
    options: ImportAvatarOptions<'_>,
) -> anyhow::Result<RigPackSummary> {
    std::fs::create_dir_all(avatars_root)
        .with_context(|| format!("Creating avatars directory {}", avatars_root.display()))?;

    if source.is_dir() {
        return install_existing_pack_dir(source, avatars_root, options);
    }
    if source
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("rig.json"))
    {
        let parent = source
            .parent()
            .context("rig.json has no parent directory")?;
        return install_existing_pack_dir(parent, avatars_root, options);
    }

    import_portrait_image(source, avatars_root, options)
}

fn install_existing_pack_dir(
    source_dir: &Path,
    avatars_root: &Path,
    options: ImportAvatarOptions<'_>,
) -> anyhow::Result<RigPackSummary> {
    let loaded = LoadedRig::load_from_dir(source_dir)?;
    let slug_seed = options.id.unwrap_or(&loaded.manifest.id);
    let slug = unique_pack_slug(avatars_root, slug_seed);
    let dest_dir = avatars_root.join(&slug);
    let parts_dir = dest_dir.join("parts");
    std::fs::create_dir_all(&parts_dir)?;

    let mut manifest = loaded.manifest;
    manifest.id = slug.clone();
    if let Some(name) = options.name.map(str::trim).filter(|s| !s.is_empty()) {
        manifest.name = name.to_string();
    }
    if let Some(name_zh) = options.name_zh.map(str::trim).filter(|s| !s.is_empty()) {
        manifest.name_zh = Some(name_zh.to_string());
    }
    for spec in &manifest.parts {
        let src_file = source_dir.join(&spec.src);
        let dst_file = dest_dir.join(&spec.src);
        if let Some(parent) = dst_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&src_file, &dst_file).with_context(|| {
            format!(
                "Copying avatar asset {} to {}",
                src_file.display(),
                dst_file.display()
            )
        })?;
    }
    let manifest_text = serde_json::to_string_pretty(&manifest)?;
    std::fs::write(dest_dir.join("rig.json"), format!("{manifest_text}\n"))?;
    LoadedRig::load_from_dir(&dest_dir)?;

    Ok(RigPackSummary {
        id: manifest.id,
        name: manifest.name,
        name_zh: manifest.name_zh,
        dir: dest_dir,
    })
}

fn import_portrait_image(
    source: &Path,
    avatars_root: &Path,
    options: ImportAvatarOptions<'_>,
) -> anyhow::Result<RigPackSummary> {
    let raw = image::open(source)
        .with_context(|| format!("Opening avatar image {}", source.display()))?
        .to_rgba8();
    ensure!(
        raw.width() >= 128 && raw.height() >= 128,
        "Avatar image is too small ({}x{}); use at least 256px",
        raw.width(),
        raw.height()
    );

    let (master_raw, expr_raw) = if let Some(expr_path) = options.expr_image {
        let expr_img = image::open(expr_path)
            .with_context(|| format!("Opening expression image {}", expr_path.display()))?
            .to_rgba8();
        ensure!(
            expr_img.width() >= 128 && expr_img.height() >= 128,
            "Expression image is too small ({}x{})",
            expr_img.width(),
            expr_img.height()
        );
        (raw, Some(expr_img))
    } else {
        split_expression_sheet(&raw)
    };
    let master_canvas = place_on_square_canvas(&master_raw, CANVAS, 0.03);
    let master = remove_uniform_backdrop(&master_canvas);
    let backdrop = estimate_backdrop(&master);

    let expr_aligned = expr_raw.map(|panel| {
        let expr_canvas = place_on_square_canvas(&panel, CANVAS, 0.03);
        let expr_cut = remove_uniform_backdrop(&expr_canvas);
        align_expression(&master, &expr_cut)
    });

    let anchors = detect_anchors(&master, expr_aligned.as_ref());

    let (eye_l_closed, eye_r_closed, mouth_open) = if let Some(expr) = &expr_aligned {
        let el = anchors.eye_l;
        let er = anchors.eye_r;
        let mo = anchors.mouth;
        (
            extract_ellipse_patch(&master, expr, [el[0], el[1]], el[2] * 1.18, el[3] * 1.18),
            extract_ellipse_patch(&master, expr, [er[0], er[1]], er[2] * 1.18, er[3] * 1.18),
            extract_ellipse_patch(
                &master,
                expr,
                [mo[0], mo[1] + mo[3] * 0.08],
                mo[2] * 1.28,
                mo[3] * 1.28,
            ),
        )
    } else {
        (
            synthesize_closed_eyelid(&master, anchors.eye_l),
            synthesize_closed_eyelid(&master, anchors.eye_r),
            synthesize_open_mouth(&master, anchors.mouth),
        )
    };
    let blush = build_blush_layer(anchors.eye_l, anchors.eye_r, anchors.mouth);

    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Custom Avatar");
    let display_name = options
        .name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| prettify_name(stem));
    let name_zh = options
        .name_zh
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let slug_seed = options.id.unwrap_or(&display_name);
    let slug = unique_pack_slug(avatars_root, slug_seed);
    let dest_dir = avatars_root.join(&slug);
    let parts_dir = dest_dir.join("parts");
    std::fs::create_dir_all(&parts_dir)?;

    let layers: [(&str, PartRole, i32, &RgbaImage, [u16; 2]); 5] = [
        ("face_base", PartRole::FaceBase, 6, &master, [28, 32]),
        ("blush", PartRole::Blush, 8, &blush, [10, 8]),
        (
            "eye_l_closed",
            PartRole::EyeClosedL,
            16,
            &eye_l_closed,
            [12, 10],
        ),
        (
            "eye_r_closed",
            PartRole::EyeClosedR,
            17,
            &eye_r_closed,
            [12, 10],
        ),
        (
            "mouth_lip_open",
            PartRole::MouthLipOpen,
            32,
            &mouth_open,
            [12, 10],
        ),
    ];

    let mut parts = Vec::with_capacity(layers.len());
    for (id, role, z_index, layer, mesh) in layers {
        let (cropped, bounds) = tight_crop(layer, 4);
        let rel = format!("parts/{id}.png");
        cropped
            .save(dest_dir.join(&rel))
            .with_context(|| format!("Writing avatar part {rel}"))?;
        let pivot = [
            (bounds[0] as f32 + bounds[2] as f32 * 0.5) / CANVAS as f32,
            (bounds[1] as f32 + bounds[3] as f32 * 0.5) / CANVAS as f32,
        ];
        parts.push(RigPartSpec {
            id: id.to_string(),
            role,
            src: rel,
            z_index,
            bounds,
            pivot,
            mesh,
            parallax: [0., 0.],
            clip_by: None,
            physics_chain: None,
            opacity: 1.,
            over_bangs_alpha: 0.,
            anchor_top: true,
            head_attached: true,
        });
    }

    let c = CANVAS as f32;
    let bubble_x = (anchors.head[0] / c - 0.38).clamp(0., 0.24);
    let bubble_y = (anchors.head[1] / c - 0.46).clamp(0., 0.24);
    let manifest = RigManifest {
        schema_version: SCHEMA_VERSION,
        id: slug.clone(),
        name: display_name.clone(),
        name_zh: name_zh.clone(),
        canvas: RigCanvas {
            width: CANVAS,
            height: CANVAS,
        },
        pivots: RigPivots {
            neck: [anchors.neck[0] / c, anchors.neck[1] / c],
            head: [anchors.head[0] / c, anchors.head[1] / c],
            eye_l: [anchors.eye_l[0] / c, anchors.eye_l[1] / c],
            eye_r: [anchors.eye_r[0] / c, anchors.eye_r[1] / c],
            mouth: [anchors.mouth[0] / c, anchors.mouth[1] / c],
        },
        framing: RigFraming {
            bubble: [bubble_x, bubble_y, 0.76, 0.76],
            split: [0.04, 0.02, 0.92, 0.96],
        },
        backdrop,
        physics: vec![
            PhysicsChainSpec {
                id: "body".to_string(),
                segments: 1,
                stiffness: 18.,
                damping: 5.8,
                gain: 0.40,
                gravity: 0.12,
                driver: PhysicsDriver::Voice,
            },
            PhysicsChainSpec {
                id: "hair_side_l".to_string(),
                segments: 2,
                stiffness: 22.,
                damping: 4.8,
                gain: 1.10,
                gravity: 0.38,
                driver: PhysicsDriver::Head,
            },
            PhysicsChainSpec {
                id: "hair_side_r".to_string(),
                segments: 2,
                stiffness: 22.,
                damping: 4.8,
                gain: 1.10,
                gravity: 0.38,
                driver: PhysicsDriver::Head,
            },
        ],
        parts,
    };

    let manifest_text = serde_json::to_string_pretty(&manifest)?;
    std::fs::write(dest_dir.join("rig.json"), format!("{manifest_text}\n"))?;
    LoadedRig::load_from_dir(&dest_dir)?;

    Ok(RigPackSummary {
        id: manifest.id,
        name: display_name,
        name_zh,
        dir: dest_dir,
    })
}

fn split_expression_sheet(img: &RgbaImage) -> (RgbaImage, Option<RgbaImage>) {
    let w = img.width();
    let h = img.height();
    let aspect = w as f32 / h.max(1) as f32;
    if aspect >= 1.55 {
        let half = w / 2;
        let seam_trim = (half / 50).min(12);
        let panel_w = half.saturating_sub(seam_trim).max(64);
        let left = image::imageops::crop_imm(img, 0, 0, panel_w, h).to_image();
        let right = image::imageops::crop_imm(img, half + seam_trim, 0, panel_w, h).to_image();
        (left, Some(right))
    } else {
        (img.clone(), None)
    }
}

fn place_on_square_canvas(img: &RgbaImage, target: u32, top_pad_ratio: f32) -> RgbaImage {
    let w = img.width().max(1);
    let h = img.height().max(1);
    let pad_top = (target as f32 * top_pad_ratio).round() as u32;
    let avail_h = target.saturating_sub(pad_top).max(1);
    let scale = (target as f32 / w as f32).min(avail_h as f32 / h as f32);
    let nw = ((w as f32 * scale).round() as u32).clamp(1, target);
    let nh = ((h as f32 * scale).round() as u32).clamp(1, avail_h);
    let resized = image::imageops::resize(img, nw, nh, FilterType::Lanczos3);

    let bg = sample_border_bg(img);
    let mut canvas = RgbaImage::from_pixel(target, target, bg);
    let ox = (target - nw) / 2;
    let oy = target.saturating_sub(nh).min(pad_top + (avail_h - nh) / 2);
    image::imageops::overlay(&mut canvas, &resized, i64::from(ox), i64::from(oy));
    canvas
}

fn sample_border_bg(img: &RgbaImage) -> Rgba<u8> {
    let w = img.width();
    let h = img.height();
    let mut transparent = 0_usize;
    let mut samples = Vec::new();
    let step_x = (w / 24).max(1);
    let step_y = (h / 24).max(1);
    for x in (0..w).step_by(step_x as usize) {
        for y in [0, h - 1] {
            let p = *img.get_pixel(x, y);
            if p[3] < 200 {
                transparent += 1;
            }
            samples.push(p);
        }
    }
    for y in (0..h).step_by(step_y as usize) {
        for x in [0, w - 1] {
            let p = *img.get_pixel(x, y);
            if p[3] < 200 {
                transparent += 1;
            }
            samples.push(p);
        }
    }
    if transparent * 5 > samples.len() {
        return Rgba([0, 0, 0, 0]);
    }
    let mut rs: Vec<u8> = samples.iter().map(|p| p[0]).collect();
    let mut gs: Vec<u8> = samples.iter().map(|p| p[1]).collect();
    let mut bs: Vec<u8> = samples.iter().map(|p| p[2]).collect();
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = samples.len() / 2;
    Rgba([rs[mid], gs[mid], bs[mid], 255])
}

fn remove_uniform_backdrop(img: &RgbaImage) -> RgbaImage {
    let bg = sample_border_bg(img);
    if bg[3] < 128 {
        return img.clone();
    }
    let w = img.width() as usize;
    let h = img.height() as usize;
    let mut out = img.clone();
    let mut visited = vec![false; w * h];
    let mut queue = VecDeque::new();

    let color_dist = |p: Rgba<u8>| -> f32 {
        let dr = f32::from(p[0]) - f32::from(bg[0]);
        let dg = f32::from(p[1]) - f32::from(bg[1]);
        let db = f32::from(p[2]) - f32::from(bg[2]);
        (dr * dr + dg * dg + db * db).sqrt()
    };

    let seed_thresh = 46.0_f32;
    let push_if_bg =
        |x: usize, y: usize, visited: &mut [bool], queue: &mut VecDeque<(usize, usize)>| {
            let idx = y * w + x;
            if visited[idx] {
                return;
            }
            let d = color_dist(*img.get_pixel(x as u32, y as u32));
            if d <= seed_thresh {
                visited[idx] = true;
                queue.push_back((x, y));
            }
        };

    for x in 0..w {
        push_if_bg(x, 0, &mut visited, &mut queue);
        push_if_bg(x, h - 1, &mut visited, &mut queue);
    }
    for y in 0..h {
        push_if_bg(0, y, &mut visited, &mut queue);
        push_if_bg(w - 1, y, &mut visited, &mut queue);
    }

    while let Some((x, y)) = queue.pop_front() {
        out.get_pixel_mut(x as u32, y as u32)[3] = 0;
        if x > 0 {
            push_if_bg(x - 1, y, &mut visited, &mut queue);
        }
        if x + 1 < w {
            push_if_bg(x + 1, y, &mut visited, &mut queue);
        }
        if y > 0 {
            push_if_bg(x, y - 1, &mut visited, &mut queue);
        }
        if y + 1 < h {
            push_if_bg(x, y + 1, &mut visited, &mut queue);
        }
    }

    let bg_mask = visited;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let idx = y * w + x;
            if bg_mask[idx] {
                continue;
            }
            let touches_bg =
                bg_mask[idx - 1] || bg_mask[idx + 1] || bg_mask[idx - w] || bg_mask[idx + w];
            if touches_bg {
                let p = *out.get_pixel(x as u32, y as u32);
                let d = color_dist(p);
                let ramp = ((d - 22.) / 44.).clamp(0., 1.);
                let new_alpha = (f32::from(p[3]) * ramp).round() as u8;
                out.get_pixel_mut(x as u32, y as u32)[3] = new_alpha;
            }
        }
    }
    out
}

fn estimate_backdrop(cutout: &RgbaImage) -> [u8; 4] {
    let mut sum = [0_u64; 3];
    let mut count = 0_u64;
    for y in (0..cutout.height()).step_by(8) {
        for x in (0..cutout.width()).step_by(8) {
            let p = cutout.get_pixel(x, y).0;
            if p[3] > 200 {
                sum[0] += u64::from(p[0]);
                sum[1] += u64::from(p[1]);
                sum[2] += u64::from(p[2]);
                count += 1;
            }
        }
    }
    if count == 0 {
        return [242, 239, 234, 255];
    }
    let avg = [
        (sum[0] / count) as f32,
        (sum[1] / count) as f32,
        (sum[2] / count) as f32,
    ];
    [
        (244. * 0.88 + avg[0] * 0.12).round().clamp(228., 248.) as u8,
        (242. * 0.88 + avg[1] * 0.12).round().clamp(228., 248.) as u8,
        (240. * 0.88 + avg[2] * 0.12).round().clamp(228., 248.) as u8,
        255,
    ]
}

fn align_expression(master: &RgbaImage, expr: &RgbaImage) -> RgbaImage {
    let w = master.width() as i32;
    let h = master.height() as i32;

    let score_shift = |dx: i32, dy: i32| -> f32 {
        let mut total = 0_f32;
        let mut count = 0_u32;
        for y in (40..h - 40).step_by(8) {
            let sy = y - dy;
            if sy < 0 || sy >= h {
                continue;
            }
            for x in (40..w - 40).step_by(8) {
                if (x > w * 30 / 100 && x < w * 70 / 100) && (y > h * 30 / 100 && y < h * 62 / 100)
                {
                    continue;
                }
                let sx = x - dx;
                if sx < 0 || sx >= w {
                    continue;
                }
                let mp = master.get_pixel(x as u32, y as u32).0;
                let ep = expr.get_pixel(sx as u32, sy as u32).0;
                if mp[3] < 160 && ep[3] < 160 {
                    continue;
                }
                total += (f32::from(mp[0]) - f32::from(ep[0])).abs()
                    + (f32::from(mp[1]) - f32::from(ep[1])).abs()
                    + (f32::from(mp[2]) - f32::from(ep[2])).abs()
                    + (f32::from(mp[3]) - f32::from(ep[3])).abs();
                count += 1;
            }
        }
        if count == 0 {
            f32::MAX
        } else {
            total / count as f32
        }
    };

    let mut best = (0_i32, 0_i32, score_shift(0, 0));
    for dy in (-32..=32).step_by(4) {
        for dx in (-32..=32).step_by(4) {
            let s = score_shift(dx, dy);
            if s < best.2 {
                best = (dx, dy, s);
            }
        }
    }
    let (bx, by) = (best.0, best.1);
    for dy in (by - 4)..=(by + 4) {
        for dx in (bx - 4)..=(bx + 4) {
            let s = score_shift(dx, dy);
            if s < best.2 {
                best = (dx, dy, s);
            }
        }
    }

    let (dx, dy) = (best.0, best.1);
    if dx == 0 && dy == 0 {
        return expr.clone();
    }
    let mut shifted = RgbaImage::from_pixel(master.width(), master.height(), Rgba([0, 0, 0, 0]));
    for y in 0..h {
        let sy = y - dy;
        if sy < 0 || sy >= h {
            continue;
        }
        for x in 0..w {
            let sx = x - dx;
            if sx < 0 || sx >= w {
                continue;
            }
            *shifted.get_pixel_mut(x as u32, y as u32) = *expr.get_pixel(sx as u32, sy as u32);
        }
    }
    shifted
}

#[derive(Clone, Copy, Debug)]
struct PortraitAnchors {
    eye_l: [f32; 4],
    eye_r: [f32; 4],
    mouth: [f32; 4],
    head: [f32; 2],
    neck: [f32; 2],
}

fn detect_anchors(master: &RgbaImage, expr: Option<&RgbaImage>) -> PortraitAnchors {
    #[cfg(target_os = "macos")]
    if let Some(lm) = super::macos::detect_static_face_landmarks(master) {
        let mut el = box_from_pts(&lm.left_eye, 0.85, 1.35);
        let mut er = box_from_pts(&lm.right_eye, 0.85, 1.35);
        if el[0] > er[0] {
            std::mem::swap(&mut el, &mut er);
        }
        let mouth = box_from_pts(&lm.outer_lips, 0.84, 1.55);
        let chin_y = lm
            .face_contour
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max);
        let chin_y = if chin_y.is_finite() {
            chin_y
        } else {
            mouth[1] + 82.
        };
        let head_cx = (el[0] + er[0]) * 0.5;
        let head_cy = (el[1] + chin_y) * 0.5;
        return PortraitAnchors {
            eye_l: el,
            eye_r: er,
            mouth,
            head: [head_cx, head_cy],
            neck: [head_cx, chin_y + 38.],
        };
    }

    if let Some(expr) = expr {
        let eye_l = diff_hotspot(
            master,
            expr,
            (0.28, 0.49, 0.28, 0.54),
            [CANVAS as f32 * 0.41, CANVAS as f32 * 0.42, 56., 44.],
        );
        let eye_r = diff_hotspot(
            master,
            expr,
            (0.51, 0.72, 0.28, 0.54),
            [CANVAS as f32 * 0.59, CANVAS as f32 * 0.42, 56., 44.],
        );
        let eye_y = (eye_l[1] + eye_r[1]) * 0.5;
        let eye_l = [eye_l[0], eye_y, eye_l[2], eye_l[3]];
        let eye_r = [eye_r[0], eye_y, eye_r[2], eye_r[3]];
        let mouth_y0 = ((eye_y + 52.) / CANVAS as f32).min(0.50);
        let mouth = diff_hotspot(
            master,
            expr,
            (0.38, 0.62, mouth_y0, 0.66),
            [CANVAS as f32 * 0.50, eye_y + 92., 50., 36.],
        );
        let head_cx = (eye_l[0] + eye_r[0]) * 0.5;
        let chin_y = mouth[1] + (mouth[3] * 1.42).max(66.);
        return PortraitAnchors {
            eye_l,
            eye_r,
            mouth,
            head: [head_cx, (eye_y + chin_y) * 0.48],
            neck: [head_cx, chin_y + 38.],
        };
    }

    let (x0, y0, x1, y1) = foreground_bbox(master);
    let fw = (x1 - x0).max(200.);
    let fh = (y1 - y0).max(200.);
    let cx = (x0 + x1) * 0.5;
    let eye_y = y0 + fh * 0.40;
    let eye_dx = (fw * 0.14).clamp(58., 110.);
    let mouth_y = y0 + fh * 0.55;
    let chin_y = y0 + fh * 0.64;
    PortraitAnchors {
        eye_l: [cx - eye_dx, eye_y, 50., 38.],
        eye_r: [cx + eye_dx, eye_y, 50., 38.],
        mouth: [cx, mouth_y, 44., 30.],
        head: [cx, (eye_y + chin_y) * 0.5],
        neck: [cx, chin_y + 38.],
    }
}

#[cfg(target_os = "macos")]
fn box_from_pts(pts: &[[f32; 2]], pad_x: f32, pad_y: f32) -> [f32; 4] {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &[x, y] in pts {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let rw = ((max_x - min_x) * pad_x).max(24.);
    let rh = ((max_y - min_y) * pad_y).max(18.);
    [cx, cy, rw, rh]
}

fn diff_hotspot(
    master: &RgbaImage,
    expr: &RgbaImage,
    region: (f32, f32, f32, f32),
    fallback: [f32; 4],
) -> [f32; 4] {
    let w = master.width() as f32;
    let h = master.height() as f32;
    let ix0 = (w * region.0).round() as u32;
    let ix1 = (w * region.1).round() as u32;
    let iy0 = (h * region.2).round() as u32;
    let iy1 = (h * region.3).round() as u32;

    let mut max_diff = 0_f32;
    let mut diffs = Vec::new();
    for y in iy0..iy1 {
        for x in ix0..ix1 {
            let m = master.get_pixel(x, y).0;
            let e = expr.get_pixel(x, y).0;
            if m[3] <= 200 || e[3] <= 200 {
                continue;
            }
            let d = ((f32::from(m[0]) - f32::from(e[0])).abs()
                + (f32::from(m[1]) - f32::from(e[1])).abs()
                + (f32::from(m[2]) - f32::from(e[2])).abs())
                / 3.;
            if d > max_diff {
                max_diff = d;
            }
            diffs.push((x, y, d));
        }
    }
    let thresh = (max_diff * 0.25).max(14.);
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for (x, y, d) in diffs {
        if d >= thresh {
            xs.push(x as f32);
            ys.push(y as f32);
        }
    }
    if xs.len() < 25 {
        return fallback;
    }
    xs.sort_by(f32::total_cmp);
    ys.sort_by(f32::total_cmp);
    let cx = xs[xs.len() / 2];
    let cy = ys[ys.len() / 2];
    let x_lo = xs[xs.len() * 5 / 100];
    let x_hi = xs[xs.len() * 95 / 100];
    let y_lo = ys[ys.len() * 5 / 100];
    let y_hi = ys[ys.len() * 95 / 100];
    let rw = ((x_hi - x_lo) * 0.68).clamp(36., 72.);
    let rh = ((y_hi - y_lo) * 0.65).clamp(28., 58.);
    [cx, cy, rw, rh]
}

fn foreground_bbox(img: &RgbaImage) -> (f32, f32, f32, f32) {
    let mut x0 = img.width();
    let mut y0 = img.height();
    let mut x1 = 0_u32;
    let mut y1 = 0_u32;
    for y in 0..img.height() {
        for x in 0..img.width() {
            if img.get_pixel(x, y).0[3] > 32 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return (120., 40., (CANVAS - 120) as f32, CANVAS as f32);
    }
    (x0 as f32, y0 as f32, x1 as f32, y1 as f32)
}

fn extract_ellipse_patch(
    master: &RgbaImage,
    expr: &RgbaImage,
    center: [f32; 2],
    rx: f32,
    ry: f32,
) -> RgbaImage {
    let w = master.width();
    let h = master.height();
    let rx = rx.max(8.);
    let ry = ry.max(8.);
    let mut deltas: [Vec<f32>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let x_min = (center[0] - rx * 1.1).floor().max(0.) as u32;
    let x_max = (center[0] + rx * 1.1).ceil().min((w - 1) as f32) as u32;
    let y_min = (center[1] - ry * 1.1).floor().max(0.) as u32;
    let y_max = (center[1] + ry * 1.1).ceil().min((h - 1) as f32) as u32;

    for y in y_min..=y_max {
        for x in x_min..=x_max {
            let dist = ((x as f32 - center[0]) / rx).hypot((y as f32 - center[1]) / ry);
            if (0.72..=1.05).contains(&dist) {
                let m = master.get_pixel(x, y).0;
                let e = expr.get_pixel(x, y).0;
                if m[3] > 200 && e[3] > 200 {
                    for c in 0..3 {
                        deltas[c].push(f32::from(m[c]) - f32::from(e[c]));
                    }
                }
            }
        }
    }

    let mut shift = [0_f32; 3];
    if deltas[0].len() > 40 {
        for c in 0..3 {
            deltas[c].sort_by(f32::total_cmp);
            shift[c] = deltas[c][deltas[c].len() / 2].clamp(-22., 22.);
        }
    }

    let mut out = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    for y in y_min..=y_max {
        for x in x_min..=x_max {
            let dist = ((x as f32 - center[0]) / rx).hypot((y as f32 - center[1]) / ry);
            if dist >= 1. {
                continue;
            }
            let t = ((1. - dist) / 0.38).clamp(0., 1.);
            let alpha = t * t * (3. - 2. * t);
            let m = master.get_pixel(x, y).0;
            let e = expr.get_pixel(x, y).0;
            let base_a = f32::from(m[3].min(e[3]));
            let r = (f32::from(e[0]) + shift[0]).clamp(0., 255.).round() as u8;
            let g = (f32::from(e[1]) + shift[1]).clamp(0., 255.).round() as u8;
            let b = (f32::from(e[2]) + shift[2]).clamp(0., 255.).round() as u8;
            let a = (base_a * alpha).round().clamp(0., 255.) as u8;
            *out.get_pixel_mut(x, y) = Rgba([r, g, b, a]);
        }
    }
    out
}

fn sample_median_rgb(img: &RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) -> [f32; 3] {
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for y in y0.min(img.height())..y1.min(img.height()) {
        for x in x0.min(img.width())..x1.min(img.width()) {
            let p = img.get_pixel(x, y).0;
            if p[3] > 180 {
                rs.push(f32::from(p[0]));
                gs.push(f32::from(p[1]));
                bs.push(f32::from(p[2]));
            }
        }
    }
    if rs.is_empty() {
        return [244., 220., 208.];
    }
    rs.sort_by(f32::total_cmp);
    gs.sort_by(f32::total_cmp);
    bs.sort_by(f32::total_cmp);
    let mid = rs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}

fn synthesize_closed_eyelid(master: &RgbaImage, eye_box: [f32; 4]) -> RgbaImage {
    let [cx, cy, rw, rh] = eye_box;
    let rx = (rw * 1.15).max(30.);
    let ry = (rh * 1.12).max(22.);
    let up_y0 = (cy - ry * 1.35).max(0.) as u32;
    let up_y1 = (cy - ry * 0.72).max(1.) as u32;
    let lo_y0 = (cy + ry * 0.72).min((CANVAS - 2) as f32) as u32;
    let lo_y1 = (cy + ry * 1.35).min(CANVAS as f32) as u32;
    let sx0 = (cx - rx * 0.65).max(0.) as u32;
    let sx1 = (cx + rx * 0.65).min(CANVAS as f32) as u32;

    let upper_skin = sample_median_rgb(master, sx0, up_y0, sx1, up_y1);
    let lower_skin = sample_median_rgb(master, sx0, lo_y0, sx1, lo_y1);

    let mut out = RgbaImage::from_pixel(CANVAS, CANVAS, Rgba([0, 0, 0, 0]));
    let x_min = (cx - rx).floor().max(0.) as u32;
    let x_max = (cx + rx).ceil().min((CANVAS - 1) as f32) as u32;
    let y_min = (cy - ry).floor().max(0.) as u32;
    let y_max = (cy + ry).ceil().min((CANVAS - 1) as f32) as u32;

    let lash_half_w = rx * 0.68;
    let lash_thickness = (ry * 0.11).clamp(2.2, 4.4);
    for y in y_min..=y_max {
        for x in x_min..=x_max {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx / rx).hypot(dy / ry);
            if dist >= 1. {
                continue;
            }
            let t = ((1. - dist) / 0.40).clamp(0., 1.);
            let alpha = t * t * (3. - 2. * t);
            let v = ((dy + ry) / (2. * ry)).clamp(0., 1.);
            let crease = (-((dy + ry * 0.22) / (ry * 0.22)).powi(2)).exp() * 14.;
            let mut rgb = [
                upper_skin[0] * (1. - v) + lower_skin[0] * v - crease,
                upper_skin[1] * (1. - v) + lower_skin[1] * v - crease,
                upper_skin[2] * (1. - v) + lower_skin[2] * v - crease,
            ];

            let u = dx / lash_half_w;
            if u.abs() <= 1.05 {
                let curve_y = cy + ry * 0.14 - (1. - u * u).max(0.) * (ry * 0.26);
                let ld = (y as f32 - curve_y).abs();
                let taper = (1. - (u.abs() / 1.05).powi(4)).clamp(0., 1.);
                let lash_w = lash_thickness * (0.45 + 0.55 * taper);
                let lash_cov = (1. - (ld - lash_w * 0.5).max(0.) / 1.8).clamp(0., 1.) * taper;
                let lash_color = [52., 36., 38.];
                for c in 0..3 {
                    rgb[c] = rgb[c] * (1. - lash_cov) + lash_color[c] * lash_cov;
                }
            }

            let m_a = f32::from(master.get_pixel(x, y).0[3]);
            *out.get_pixel_mut(x, y) = Rgba([
                rgb[0].clamp(0., 255.).round() as u8,
                rgb[1].clamp(0., 255.).round() as u8,
                rgb[2].clamp(0., 255.).round() as u8,
                (m_a * alpha).clamp(0., 255.).round() as u8,
            ]);
        }
    }
    out
}

fn synthesize_open_mouth(master: &RgbaImage, mouth_box: [f32; 4]) -> RgbaImage {
    let [cx, cy, rw, rh] = mouth_box;
    let rx = (rw * 1.12).max(26.);
    let ry = (rh * 1.08).max(20.);
    let sx0 = (cx - rx * 0.8).max(0.) as u32;
    let sx1 = (cx + rx * 0.8).min(CANVAS as f32) as u32;
    let sy0 = (cy + ry * 0.6).min((CANVAS - 2) as f32) as u32;
    let sy1 = (cy + ry * 1.2).min(CANVAS as f32) as u32;
    let skin = sample_median_rgb(master, sx0, sy0, sx1, sy1);

    let mut out = RgbaImage::from_pixel(CANVAS, CANVAS, Rgba([0, 0, 0, 0]));
    let x_min = (cx - rx).floor().max(0.) as u32;
    let x_max = (cx + rx).ceil().min((CANVAS - 1) as f32) as u32;
    let y_min = (cy - ry).floor().max(0.) as u32;
    let y_max = (cy + ry).ceil().min((CANVAS - 1) as f32) as u32;

    let open_rx = rx * 0.56;
    let open_ry = ry * 0.54;
    for y in y_min..=y_max {
        for x in x_min..=x_max {
            let dx = x as f32 - cx;
            let dy = y as f32 - (cy + ry * 0.04);
            let patch_d = (dx / rx).hypot(dy / ry);
            if patch_d >= 1. {
                continue;
            }
            let pt = ((1. - patch_d) / 0.42).clamp(0., 1.);
            let alpha = pt * pt * (3. - 2. * pt);

            let nx = dx / open_rx;
            let ny = dy / open_ry;
            let top_arch = -0.18 * (1. - (nx * nx).min(1.));
            let cavity_d = if ny < top_arch {
                nx.hypot((ny - top_arch) * 1.45)
            } else {
                nx.hypot((ny - top_arch) * 0.92)
            };

            let mut rgb = skin;
            if cavity_d < 1.15 {
                let inside = ((1.02 - cavity_d) / 0.14).clamp(0., 1.);
                let rim = ((1.14 - (cavity_d - 0.98).abs() * 4.5).clamp(0., 1.)) * (1. - inside);
                let mut inner = [138., 58., 68.];
                if ny < top_arch + 0.24 {
                    inner = [250., 246., 244.];
                } else if ny > 0.22 {
                    let tongue = ((ny - 0.22) / 0.55).clamp(0., 1.);
                    inner = [138. + 86. * tongue, 58. + 70. * tongue, 68. + 66. * tongue];
                }
                let rim_col = [110., 56., 58.];
                for c in 0..3 {
                    rgb[c] = rgb[c] * (1. - rim * 0.75) + rim_col[c] * (rim * 0.75);
                    rgb[c] = rgb[c] * (1. - inside) + inner[c] * inside;
                }
            }

            let m_a = f32::from(master.get_pixel(x, y).0[3]);
            *out.get_pixel_mut(x, y) = Rgba([
                rgb[0].clamp(0., 255.).round() as u8,
                rgb[1].clamp(0., 255.).round() as u8,
                rgb[2].clamp(0., 255.).round() as u8,
                (m_a * alpha).clamp(0., 255.).round() as u8,
            ]);
        }
    }
    out
}

fn build_blush_layer(eye_l: [f32; 4], eye_r: [f32; 4], mouth: [f32; 4]) -> RgbaImage {
    let mut out = RgbaImage::from_pixel(CANVAS, CANVAS, Rgba([0, 0, 0, 0]));
    let cheek_y = (eye_l[1] + mouth[1]) * 0.52;
    let centers = [eye_l[0] - 14., eye_r[0] + 14.];
    for cx in centers {
        let x0 = (cx - 44.).max(0.) as u32;
        let x1 = (cx + 44.).min((CANVAS - 1) as f32) as u32;
        let y0 = (cheek_y - 24.).max(0.) as u32;
        let y1 = (cheek_y + 24.).min((CANVAS - 1) as f32) as u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = ((x as f32 - cx) / 42.).hypot((y as f32 - cheek_y) / 22.);
                if d < 1. {
                    let a = ((1. - d).powi(2) * 0.24 * 255.).round() as u8;
                    let cur = out.get_pixel_mut(x, y);
                    cur.0 = [242, 128, 138, cur.0[3].max(a)];
                }
            }
        }
    }
    out
}

fn tight_crop(img: &RgbaImage, pad: u32) -> (RgbaImage, [u32; 4]) {
    let w = img.width();
    let h = img.height();
    let mut x0 = w;
    let mut y0 = h;
    let mut x1 = 0_u32;
    let mut y1 = 0_u32;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[3] >= 3 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x1 < x0 || y1 < y0 {
        return (
            RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0])),
            [0, 0, 4, 4],
        );
    }
    let bx0 = x0.saturating_sub(pad);
    let by0 = y0.saturating_sub(pad);
    let bx1 = (x1 + 1 + pad).min(w);
    let by1 = (y1 + 1 + pad).min(h);
    let bw = (bx1 - bx0).max(4);
    let bh = (by1 - by0).max(4);
    let cropped = image::imageops::crop_imm(img, bx0, by0, bw, bh).to_image();
    (cropped, [bx0, by0, bw, bh])
}

fn prettify_name(stem: &str) -> String {
    let cleaned: String = stem
        .chars()
        .map(|c| if c == '_' || c == '-' { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Custom Avatar".to_string()
    } else {
        trimmed.chars().take(36).collect()
    }
}

fn unique_pack_slug(root: &Path, raw: &str) -> String {
    let mut base = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            base.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !base.is_empty() {
            base.push('-');
            prev_dash = true;
        }
    }
    let base = base.trim_matches('-');
    let base = if base.is_empty() { "avatar" } else { base };
    let mut candidate = base.to_string();
    let mut suffix = 2_u32;
    while PathBuf::from(root).join(&candidate).exists() {
        candidate = format!("{base}-{suffix}");
        suffix += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avatar::{
        Pose,
        gpu::{RigRenderFrame, WgpuRigRenderer},
    };

    fn synthetic_portrait(closed_eyes: bool, open_mouth: bool) -> RgbaImage {
        let mut img = RgbaImage::from_pixel(512, 512, Rgba([255, 255, 255, 255]));
        for y in 60..512 {
            for x in 130..382 {
                let dx = (x as f32 - 256.) / 115.;
                let dy = (y as f32 - 230.) / 135.;
                if dx * dx + dy * dy <= 1. {
                    *img.get_pixel_mut(x, y) = Rgba([244, 214, 198, 255]);
                } else if y > 350 {
                    *img.get_pixel_mut(x, y) = Rgba([68, 82, 112, 255]);
                }
            }
        }
        for ex in [205_u32, 307_u32] {
            for y in 195..225 {
                for x in (ex - 18)..(ex + 18) {
                    if closed_eyes {
                        if (212..216).contains(&y) {
                            *img.get_pixel_mut(x, y) = Rgba([40, 32, 34, 255]);
                        }
                    } else {
                        *img.get_pixel_mut(x, y) = Rgba([46, 86, 140, 255]);
                    }
                }
            }
        }
        for y in 275..305 {
            for x in 230..282 {
                if open_mouth {
                    *img.get_pixel_mut(x, y) = Rgba([160, 56, 68, 255]);
                } else if (286..290).contains(&y) {
                    *img.get_pixel_mut(x, y) = Rgba([120, 62, 64, 255]);
                }
            }
        }
        img
    }

    #[test]
    fn imports_single_image_and_2x1_sheet_and_renders_via_wgpu() {
        let temp = tempfile::tempdir().unwrap();
        let avatars_dir = temp.path().join("avatars");

        let single_path = temp.path().join("hero_portrait.png");
        synthetic_portrait(false, false).save(&single_path).unwrap();
        let single = import_avatar_from_path(&single_path, &avatars_dir).unwrap();
        assert_eq!(single.name, "hero portrait");
        assert!(single.dir.join("rig.json").exists());

        let mut sheet = RgbaImage::from_pixel(1024, 512, Rgba([255, 255, 255, 255]));
        image::imageops::overlay(&mut sheet, &synthetic_portrait(false, false), 0, 0);
        image::imageops::overlay(&mut sheet, &synthetic_portrait(true, true), 512, 0);
        let sheet_path = temp.path().join("neko_sheet.png");
        sheet.save(&sheet_path).unwrap();
        let imported_sheet = import_avatar_from_path(&sheet_path, &avatars_dir).unwrap();
        assert_eq!(imported_sheet.name, "neko sheet");

        let loaded = LoadedRig::load_from_dir(&imported_sheet.dir).unwrap();
        let mut renderer = WgpuRigRenderer::new().unwrap();
        renderer.load_rig("test-imported", &loaded);
        let pixmap = renderer
            .render(RigRenderFrame {
                pose: Pose {
                    yaw: 0.6,
                    pitch: 0.5,
                    mouth: 0.8,
                    left_eye: 0.1,
                    ..Pose::default()
                },
                elapsed: 0.5,
                dt: 1. / 30.,
                split: false,
                transparent: false,
                aspect_width: 384,
                aspect_height: 384,
            })
            .unwrap();
        assert_eq!((pixmap.width(), pixmap.height()), (768, 768));
    }

    #[test]
    fn prompt_templates_are_non_empty() {
        assert!(ai_avatar_prompt(true).contains("avatar import"));
        assert!(ai_avatar_prompt(false).contains("avatar import"));
    }
}
