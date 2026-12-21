use cap_project::{
    CoverLayerKind, TextAlign, TextBackgroundStyle, TextSegment, TitleCardBackground,
};

use super::{ImageLayer, TextLayer, text::TextBackgroundResources};
use crate::{
    RenderVideoConstants, RenderingError,
    text::{PreparedText, parse_color},
    title_cards::{
        TitleCardLayout, balanced_title_lines, segment_title_card_layout, stacked_bounds,
    },
};

pub(crate) struct TitleCardLayer {
    text: TextLayer,
    image: ImageLayer,
    subject: ImageLayer,
    layer_images: ImageLayer,
    background: TextBackgroundResources,
    gradient_pipeline: super::background::GradientOrColorPipeline,
    gradient_bg: Option<wgpu::BindGroup>,
    silk: Option<Box<super::AnimatedGradientLayer>>,
    scrim_overlay: Option<wgpu::BindGroup>,
    prepared: Option<(TextSegment, (u32, u32), bool)>,
    text_box: Option<crate::TitleTextFrameBox>,
    accent: bool,
    layer_tracks: u32,
    visible: bool,
}

impl TitleCardLayer {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            text: TextLayer::new(device, queue),
            image: ImageLayer::new(device),
            subject: ImageLayer::new(device),
            layer_images: ImageLayer::new(device),
            background: TextBackgroundResources::new(device),
            gradient_pipeline: super::background::GradientOrColorPipeline::new(device),
            gradient_bg: None,
            silk: None,
            scrim_overlay: None,
            prepared: None,
            text_box: None,
            accent: false,
            layer_tracks: 0,
            visible: false,
        }
    }

    pub(crate) fn hide(&mut self) {
        self.visible = false;
    }

    pub(crate) fn render_surface(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(silk) = &mut self.silk {
            silk.render_surface(encoder);
        }
    }

    pub(crate) fn text_frame_box(&self) -> Option<crate::TitleTextFrameBox> {
        self.visible.then_some(self.text_box).flatten()
    }

    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    pub(crate) async fn prepare(
        &mut self,
        constants: &RenderVideoConstants,
        output: (u32, u32),
        segment: &TextSegment,
        index: usize,
        editing: bool,
    ) -> Result<(), RenderingError> {
        self.visible = false;
        let card = segment
            .title_card
            .as_ref()
            .ok_or_else(|| RenderingError::TitleCard("Missing card design".into()))?;
        card.validate()
            .map_err(|error| RenderingError::TitleCard(error.to_string()))?;
        if !card.hide_title && card.layers.is_empty() && segment.content.trim().is_empty() {
            return Err(RenderingError::TitleCard(
                "Enter a title before exporting the card".into(),
            ));
        }
        if !segment.font_size.is_finite() {
            return Err(RenderingError::TitleCard("Invalid title size".into()));
        }
        let layout = segment_title_card_layout(output, segment)
            .ok_or_else(|| RenderingError::TitleCard("Invalid output size".into()))?;

        if let TitleCardBackground::ProjectImage {
            path,
            fit,
            focus,
            dim,
            ..
        } = &card.background
        {
            self.image
                .prepare_title_card_picture(
                    constants,
                    path,
                    layout.image.unwrap(),
                    *fit,
                    *focus,
                    *dim,
                )
                .await?;
        } else {
            self.image.clear_title_card_picture();
        }

        // A finished cover already shows the person; drawing the cutout too
        // would put them on it twice.
        match (
            card.subject.as_ref().filter(|_| !card.hide_title),
            layout.subject,
        ) {
            (Some(subject), Some((region, side))) => {
                self.subject
                    .prepare_title_card_subject(
                        constants,
                        &subject.path,
                        region,
                        side,
                        subject.mirror,
                        subject.pose.map(|pose| (pose, output)),
                    )
                    .await?;
            }
            _ => self.subject.clear_title_card_picture(),
        }

        self.layer_images
            .prepare_cover_layers(constants, output, &card.layers)
            .await;

        if self
            .prepared
            .as_ref()
            .is_none_or(|(previous, size, was_editing)| {
                previous != segment || *size != output || *was_editing != editing
            })
        {
            let layered_title = card.has_title_layer();
            let mut texts = if card.hide_title || layered_title {
                Vec::new()
            } else {
                self.prepare_texts(segment, &layout)?
            };
            let layered = !card.layers.is_empty();
            if layered {
                for text in &mut texts {
                    text.track = 0;
                }
            }
            self.text_box = None;
            if let Some(title) = texts.get_mut(usize::from(!card.kicker.trim().is_empty())) {
                self.text_box = Some(crate::TitleTextFrameBox {
                    segment_index: index,
                    bounds: title.bounds,
                    font_size: title.font_size,
                    line_height: title.line_height,
                    align: title.align,
                });
                if editing {
                    title.opacity = 0.0;
                }
            }
            if layered {
                for (z, layer) in card.layers.iter().enumerate() {
                    if let Some(text) = self.cover_text(segment, layer, z as u32 + 1, output) {
                        texts.push(text);
                    }
                }
                self.text.prepare_exact_segmented(
                    &constants.device,
                    &constants.queue,
                    output,
                    &texts,
                );
            } else {
                self.text
                    .prepare_exact(&constants.device, &constants.queue, output, &texts);
            }
            self.layer_tracks = card.layers.len() as u32;
            let (color, gradient_bg, scrim_overlay) = match &card.background {
                TitleCardBackground::Solid { color } => {
                    self.silk = None;
                    (parse_color(color), None, None)
                }
                TitleCardBackground::Gradient {
                    from,
                    to,
                    angle,
                    noise,
                } => {
                    self.silk = None;
                    let start = parse_color(from);
                    let end = parse_color(to);
                    let uniforms = super::background::GradientOrColorUniforms {
                        start: [
                            start[0] * start[3],
                            start[1] * start[3],
                            start[2] * start[3],
                            start[3],
                        ],
                        end: [end[0] * end[3], end[1] * end[3], end[2] * end[3], end[3]],
                        angle: *angle,
                        noise_intensity: *noise,
                        noise_scale: 50.0,
                        ..Default::default()
                    };
                    let buffer = uniforms.to_buffer(&constants.device, output);
                    let group = self
                        .gradient_pipeline
                        .bind_group(&constants.device, &buffer);
                    (start, Some(group), None)
                }
                TitleCardBackground::Silk { config } => {
                    if let Some(silk) = &mut self.silk {
                        silk.prepare_static(
                            &constants.device,
                            &constants.queue,
                            config.clone(),
                            output,
                        );
                    } else {
                        self.silk = Some(Box::new(super::AnimatedGradientLayer::new_for_output(
                            &constants.device,
                            config.clone(),
                            output,
                        )));
                    }
                    (parse_color("#111110"), None, None)
                }
                TitleCardBackground::ProjectImage {
                    scrim, scrim_angle, ..
                } => {
                    self.silk = None;
                    let overlay = (*scrim > 0.001).then(|| {
                        let uniforms = super::background::GradientOrColorUniforms {
                            start: [0.0, 0.0, 0.0, 0.0],
                            end: [0.0, 0.0, 0.0, scrim.clamp(0.0, 1.0)],
                            angle: *scrim_angle,
                            noise_intensity: 0.0,
                            noise_scale: 0.0,
                            ..Default::default()
                        };
                        let buffer = uniforms.to_buffer(&constants.device, output);
                        self.gradient_pipeline
                            .bind_group(&constants.device, &buffer)
                    });
                    (parse_color("#111110"), None, overlay)
                }
            };
            self.gradient_bg = gradient_bg;
            self.scrim_overlay = scrim_overlay;
            let mut rectangles = vec![([0.0, 0.0, output.0 as f32, output.1 as f32], color)];
            let accent = layout.accent.filter(|_| !card.hide_title && !layered_title);
            self.accent = accent.is_some();
            if let Some(bounds) = accent {
                let mut color = parse_color(&segment.color);
                color[3] = if layout.secondary.is_some() {
                    0.22
                } else {
                    0.78
                };
                rectangles.push((bounds, color));
            }
            self.background.prepare_rectangles(
                &constants.device,
                &constants.queue,
                output,
                &rectangles,
            );
            self.prepared = Some((segment.clone(), output, editing));
        }
        if let Some(text_box) = &mut self.text_box {
            text_box.segment_index = index;
        }
        self.visible = true;
        Ok(())
    }

    fn prepare_texts(
        &mut self,
        segment: &TextSegment,
        layout: &TitleCardLayout,
    ) -> Result<Vec<PreparedText>, RenderingError> {
        let card = segment.title_card.as_ref().unwrap();
        let font_size = segment.font_size.clamp(24.0, 240.0) * layout.scale;
        let mut blocks = Vec::new();
        let height = layout.text[3] - layout.text[1];
        let kicker = !card.kicker.trim().is_empty();
        let subtitle = !card.subtitle.trim().is_empty();
        let stacked_subtitle = subtitle && layout.secondary.is_none();
        let gaps = usize::from(kicker) + usize::from(stacked_subtitle);
        let available = height - layout.gap * gaps as f32;
        let kicker_limit = if kicker { available * 0.14 } else { 0.0 };
        let subtitle_limit = if stacked_subtitle {
            available * 0.26
        } else {
            0.0
        };
        let custom_layout = card.custom_text_layout;
        if kicker {
            let mut text = card_text(
                segment,
                &card.kicker,
                font_size * 0.21,
                layout.text,
                layout.align,
            );
            text.font_weight = 600.0;
            text.letter_spacing = text.font_size * 0.06;
            text.color[3] = 0.72;
            text.line_height = 1.35;
            blocks.push(self.fit_text(
                text,
                kicker_limit,
                12.0 * layout.scale,
                "Short label",
                false,
                custom_layout,
            )?);
        }
        let content = if segment.uppercase {
            segment.content.to_uppercase()
        } else {
            segment.content.clone()
        };
        let mut title = card_text(segment, &content, font_size, layout.text, layout.align);
        title.font_weight = segment.font_weight;
        title.italic = segment.italic;
        title.line_height = if segment.line_height.is_finite() {
            segment.line_height.clamp(1.0, 1.4)
        } else {
            1.16
        };
        title.letter_spacing = segment.letter_spacing.clamp(-8.0, 24.0) * layout.scale;
        title.shadow = segment.shadow.clamp(0.0, 1.0);
        title.glow = segment.glow.clamp(0.0, 1.0);
        title.opacity = segment.opacity.clamp(0.0, 1.0);
        title.stroke = (segment.stroke_width > 0.0).then(|| {
            (
                segment.stroke_width.clamp(0.0, 12.0) * layout.scale,
                parse_color(&segment.stroke_color),
            )
        });
        blocks.push(self.fit_text(
            title,
            available - kicker_limit - subtitle_limit,
            if custom_layout {
                (8.0 * layout.scale).max(4.0)
            } else {
                24.0 * layout.scale
            },
            "Title",
            true,
            custom_layout,
        )?);
        if stacked_subtitle {
            let mut text = card_text(
                segment,
                &card.subtitle,
                font_size * 0.34,
                layout.text,
                layout.align,
            );
            text.color[3] = 0.84;
            text.line_height = 1.45;
            blocks.push(self.fit_text(
                text,
                subtitle_limit,
                14.0 * layout.scale,
                "Subtitle",
                false,
                custom_layout,
            )?);
        }
        let heights: Vec<f32> = blocks
            .iter()
            .map(|text| text.bounds[3] - text.bounds[1])
            .collect();
        let bounds = match stacked_bounds(layout.text, &heights, layout.gap) {
            Some(bounds) => bounds,
            None if custom_layout => {
                let mut top = layout.text[1];
                heights
                    .iter()
                    .map(|height| {
                        let rect = [layout.text[0], top, layout.text[2], top + *height];
                        top += *height + layout.gap;
                        rect
                    })
                    .collect()
            }
            None => {
                return Err(RenderingError::TitleCard(
                    "Shorten the title or subtitle to fit the card".into(),
                ));
            }
        };
        for (text, bounds) in blocks.iter_mut().zip(bounds) {
            text.bounds = bounds;
        }
        if let Some(bounds) = layout.secondary.filter(|_| subtitle) {
            let mut text = card_text(
                segment,
                &card.subtitle,
                font_size * 0.4,
                bounds,
                TextAlign::Left,
            );
            text.color[3] = 0.84;
            text.line_height = 1.45;
            let mut text = self.fit_text(
                text,
                bounds[3] - bounds[1],
                14.0 * layout.scale,
                "Subtitle",
                false,
                custom_layout,
            )?;
            let height = text.bounds[3] - text.bounds[1];
            text.bounds = stacked_bounds(bounds, &[height], 0.0)
                .map(|rects| rects[0])
                .unwrap_or([bounds[0], bounds[1], bounds[2], bounds[1] + height]);
            blocks.push(text);
        }
        Ok(blocks)
    }

    /// A text layer fills its box: the words are as large as the box is
    /// tall, smaller only when a line would not fit its width.
    fn cover_text(
        &mut self,
        segment: &TextSegment,
        layer: &cap_project::CoverLayer,
        track: u32,
        output: (u32, u32),
    ) -> Option<PreparedText> {
        if layer.hidden {
            return None;
        }
        let content = match &layer.kind {
            CoverLayerKind::Title { .. } => segment.content.as_str(),
            CoverLayerKind::Text { content, .. } => content.as_str(),
            CoverLayerKind::Image { .. } => return None,
        };
        let style = layer.kind.text_style()?;
        let (color, stroke, band) = (&style.color, &style.stroke, &style.band);
        let content = content.trim();
        if content.is_empty() {
            return None;
        }
        let pose = &layer.pose;
        let (width, height) = (
            (pose.size.x * f64::from(output.0)) as f32,
            (pose.size.y * f64::from(output.1)) as f32,
        );
        let (center_x, center_y) = (
            (pose.center.x * f64::from(output.0)) as f32,
            (pose.center.y * f64::from(output.1)) as f32,
        );
        if ![width, height, center_x, center_y]
            .iter()
            .all(|value| value.is_finite())
            || width <= 1.0
            || height <= 1.0
        {
            return None;
        }
        let bounds = [
            center_x - width * 0.5,
            center_y - height * 0.5,
            center_x + width * 0.5,
            center_y + height * 0.5,
        ];
        let lines = content.lines().count().max(1) as f32;
        let line_height = layer.line_height.unwrap_or(1.15).clamp(0.9, 2.0);
        let scale = output.1 as f32 / 1080.0;
        let initial_size = layer
            .font_size
            .map_or(height / (lines * line_height), |size| size * scale)
            .clamp(4.0, 2000.0)
            .round()
            .max(4.0);
        let mut text = PreparedText {
            track,
            content: content.to_owned(),
            bounds,
            color: parse_color(color),
            background_color: band.as_deref().map(|band| {
                let mut color = parse_color(band);
                color[3] *= layer.band_opacity.unwrap_or(1.0);
                color
            }),
            font_family: style.font.clone().unwrap_or_else(|| "Noto Sans SC".into()),
            font_size: initial_size,
            font_weight: layer.font_weight.unwrap_or(900.0).clamp(100.0, 900.0),
            italic: layer.italic,
            opacity: pose.opacity.clamp(0.0, 1.0),
            align: layer.align.unwrap_or(TextAlign::Center),
            letter_spacing: layer.letter_spacing.unwrap_or(0.0).clamp(-8.0, 32.0) * scale,
            line_height,
            shadow: layer.shadow.unwrap_or(0.0).clamp(0.0, 1.0),
            offset: [0.0; 2],
            scale: 1.0,
            stroke: None,
            glow: layer.glow.unwrap_or(0.0).clamp(0.0, 1.0),
            gradient_color: layer.gradient_color.as_deref().map(parse_color),
            background_style: layer.background_style.unwrap_or(TextBackgroundStyle::Box),
            wipe: 1.0,
            stagger_in: None,
            stagger_out: None,
        };
        let mut measured = self.text.measure_exact(&text);
        if measured.0 > width + 0.01 || measured.1 > height + 0.01 {
            let mut low = 4_u32;
            let mut high = (initial_size as u32).max(4);
            let mut best_size = 4.0_f32;
            let mut best_measured = {
                text.font_size = 4.0;
                self.text.measure_exact(&text)
            };
            while low <= high {
                let mid = low + (high - low) / 2;
                text.font_size = mid as f32;
                let probe = self.text.measure_exact(&text);
                if probe.0 <= width + 0.01 && probe.1 <= height + 0.01 {
                    best_size = mid as f32;
                    best_measured = probe;
                    low = mid + 1;
                } else if mid == 4 {
                    break;
                } else {
                    high = mid - 1;
                }
            }
            text.font_size = best_size;
            measured = best_measured;
        }
        let stroke_width = layer.stroke_width.map_or(text.font_size * 0.09, |width| {
            width * output.1 as f32 / 1080.0
        });
        text.stroke = stroke
            .as_deref()
            .filter(|_| stroke_width > 0.0)
            .map(|color| (stroke_width, parse_color(color)));
        let top = center_y - measured.1 * 0.5;
        text.bounds = [bounds[0], top, bounds[2], top + measured.1];
        Some(text)
    }

    fn fit_text(
        &mut self,
        mut text: PreparedText,
        max_height: f32,
        minimum: f32,
        label: &str,
        balance_lines: bool,
        allow_overflow: bool,
    ) -> Result<PreparedText, RenderingError> {
        let minimum = minimum.min(text.font_size).max(4.0);
        let original_content = text.content.clone();
        loop {
            let balanced = if balance_lines {
                let mut probe = text.clone();
                balanced_title_lines(
                    &original_content,
                    text.bounds[2] - text.bounds[0],
                    text.font_size * text.line_height,
                    |content| {
                        probe.content = content.to_owned();
                        self.text.measure_exact(&probe)
                    },
                )
            } else {
                Some(original_content.clone())
            };
            let acceptable = balanced.is_some();
            text.content = balanced.unwrap_or_else(|| original_content.clone());
            let (width, height) = self.text.measure_exact(&text);
            if acceptable
                && width <= text.bounds[2] - text.bounds[0] + 0.01
                && height <= max_height + 0.01
            {
                text.bounds[3] = text.bounds[1] + height;
                return Ok(text);
            }
            if text.font_size <= minimum + 0.001 {
                if allow_overflow {
                    text.bounds[3] = text.bounds[1] + height;
                    return Ok(text);
                }
                return Err(RenderingError::TitleCard(format!(
                    "{label} is too long for this card. Shorten it or choose another template."
                )));
            }
            text.font_size = (text.font_size * 0.9).max(minimum);
        }
    }

    pub(crate) fn render(&self, pass: &mut wgpu::RenderPass<'_>) {
        if !self.visible {
            return;
        }
        if let Some(silk) = &self.silk {
            silk.render(pass);
        } else if let Some(gradient) = &self.gradient_bg {
            pass.set_pipeline(&self.gradient_pipeline.render_pipeline);
            pass.set_bind_group(0, gradient, &[]);
            pass.draw(0..3, 0..1);
        } else {
            self.background.render(pass, 0);
        }
        self.image.render(pass);
        if let Some(scrim) = &self.scrim_overlay {
            pass.set_pipeline(&self.gradient_pipeline.render_pipeline);
            pass.set_bind_group(0, scrim, &[]);
            pass.draw(0..3, 0..1);
        }
        self.subject.render(pass);
        if self.accent {
            self.background.render(pass, 1);
        }
        if self.layer_tracks == 0 {
            self.text.render(pass);
            return;
        }
        self.text.render_track(pass, 0);
        for track in 1..=self.layer_tracks {
            self.layer_images.render_track(pass, track);
            self.text.render_track(pass, track);
        }
    }
}

fn card_text(
    segment: &TextSegment,
    content: &str,
    font_size: f32,
    bounds: [f32; 4],
    align: TextAlign,
) -> PreparedText {
    PreparedText {
        track: segment.track,
        content: content.trim().to_owned(),
        bounds,
        color: parse_color(&segment.color),
        background_color: None,
        font_family: segment.font_family.clone(),
        font_size,
        font_weight: 400.0,
        italic: false,
        opacity: 1.0,
        align,
        letter_spacing: 0.0,
        line_height: 1.2,
        shadow: 0.0,
        offset: [0.0; 2],
        scale: 1.0,
        stroke: None,
        glow: 0.0,
        gradient_color: None,
        background_style: TextBackgroundStyle::Box,
        wipe: 1.0,
        stagger_in: None,
        stagger_out: None,
    }
}
