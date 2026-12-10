use super::{
    AvatarFrame, AvatarKind, VoiceState,
    animator::{Animator, DrawRequest},
    face::{FaceContours, FaceObservation},
};
use crate::NativeCameraFrame;
use anyhow::{Context, anyhow};
use cidre::{arc, cf, cm, cv, ns, vn, vt};
use objc::{msg_send, sel, sel_impl};
use std::path::PathBuf;

unsafe extern "C" {
    fn CVPixelBufferGetBaseAddress(buffer: &cv::PixelBuf) -> *mut u8;
    fn CVPixelBufferGetBytesPerRow(buffer: &cv::PixelBuf) -> usize;
}

pub(crate) struct RenderJob {
    pub frame: NativeCameraFrame,
    pub kind: AvatarKind,
    pub split: bool,
    pub transparent: bool,
    pub voice: VoiceState,
    pub custom_pack: Option<PathBuf>,
    pub ffmpeg: bool,
}

pub(crate) struct AvatarWorker {
    input: flume::Sender<RenderJob>,
    output: flume::Receiver<anyhow::Result<AvatarFrame>>,
}

impl AvatarWorker {
    pub fn new() -> anyhow::Result<Self> {
        let (input, jobs) = flume::bounded::<RenderJob>(1);
        let (results, output) = flume::bounded(1);
        std::thread::Builder::new()
            .name("cartoon-camera".into())
            .spawn(move || {
                let mut renderer = Renderer::new();
                while let Ok(job) = jobs.recv() {
                    let result = objc::rc::autoreleasepool(|| match &mut renderer {
                        Ok(renderer) => renderer.render(job),
                        Err(error) => Err(anyhow!("{error:#}")),
                    });
                    if results.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { input, output })
    }

    pub async fn render(&self, job: RenderJob) -> anyhow::Result<AvatarFrame> {
        self.input.send_async(job).await?;
        self.output.recv_async().await?
    }
}

struct Request(*mut objc::runtime::Object);
impl Drop for Request {
    fn drop(&mut self) {
        unsafe {
            let _: () = msg_send![self.0, release];
        }
    }
}

impl Request {
    fn new(name: &str) -> anyhow::Result<Self> {
        let class = objc::runtime::Class::get(name).context("Face tracking is unavailable")?;
        let raw: *mut objc::runtime::Object = unsafe { msg_send![class, new] };
        anyhow::ensure!(!raw.is_null(), "Cannot initialize face tracking");
        Ok(Self(raw))
    }

    fn as_request(&self) -> &vn::Request {
        unsafe { &*self.0.cast::<vn::Request>() }
    }
}

struct Renderer {
    animator: Animator,
    handler: arc::R<vn::SequenceRequestHandler>,
    transfer: arc::R<vt::PixelTransferSession>,
}

impl Renderer {
    fn new() -> anyhow::Result<Self> {
        let mut transfer = vt::PixelTransferSession::new().map_err(|e| anyhow!("{e:?}"))?;
        transfer.set_realtime(true).map_err(|e| anyhow!("{e:?}"))?;
        Ok(Self {
            animator: Animator::new(),
            handler: vn::SequenceRequestHandler::new(),
            transfer,
        })
    }

    fn track(&mut self, pixel: &cv::PixelBuf) -> anyhow::Result<Option<FaceObservation>> {
        // A landmarks request on its own reports yaw and roll as 0 and no
        // pitch; running face rectangles in the same pass supplies the angles.
        let rectangles = Request::new("VNDetectFaceRectanglesRequest")?;
        let landmarks = Request::new("VNDetectFaceLandmarksRequest")?;
        let requests = ns::Array::<vn::Request>::from_slice(&[
            rectangles.as_request(),
            landmarks.as_request(),
        ]);
        self.handler
            .perform_on_cv_pixel_buf(&requests, pixel)
            .map_err(|e| anyhow!("Face tracking failed: {e:?}"))?;
        let results: *const ns::Array<vn::FaceObservation> =
            unsafe { msg_send![landmarks.0, results] };
        let Some(results) = (unsafe { results.as_ref() }) else {
            return Ok(None);
        };
        let Some(face) = results.iter().max_by(|a, b| {
            let a = a.bounding_box().size;
            let b = b.bounding_box().size;
            (a.width * a.height).total_cmp(&(b.width * b.height))
        }) else {
            return Ok(None);
        };
        let Some(regions) = face.landmarks() else {
            return Ok(None);
        };
        let bounds = face.bounding_box().size;
        let aspect =
            bounds.width * pixel.width() as f64 / (bounds.height * pixel.height() as f64).max(1.);
        let contour = |region: Option<arc::R<vn::FaceLandmarkRegion2d>>| {
            region.map_or_else(Vec::new, |region| {
                region
                    .normalized_points()
                    .iter()
                    .map(|point| [point.x * aspect, point.y])
                    .collect()
            })
        };
        let left_eye = contour(regions.left_eye());
        let right_eye = contour(regions.right_eye());
        let left_pupil = contour(regions.left_pupil());
        let right_pupil = contour(regions.right_pupil());
        let left_eyebrow = contour(regions.left_eyebrow());
        let right_eyebrow = contour(regions.right_eyebrow());
        let outer_lips = contour(regions.outer_lips());
        let inner_lips = contour(regions.inner_lips());
        Ok(Some(FaceObservation {
            yaw: face.yaw().map(|v| v.as_f64() as f32),
            pitch: face.pitch().map(|v| v.as_f64() as f32),
            roll: face.roll().map(|v| v.as_f64() as f32),
            ..FaceContours {
                left_eye: &left_eye,
                right_eye: &right_eye,
                left_pupil: &left_pupil,
                right_pupil: &right_pupil,
                left_eyebrow: &left_eyebrow,
                right_eyebrow: &right_eyebrow,
                outer_lips: &outer_lips,
                inner_lips: &inner_lips,
            }
            .measure()
        }))
    }

    fn render(&mut self, job: RenderJob) -> anyhow::Result<AvatarFrame> {
        let input = job
            .frame
            .sample_buf
            .image_buf()
            .context("Camera frame has no image")?;
        if self.animator.advance(job.frame.sample_buf.pts().as_secs()) {
            let observation = self.track(input);
            self.animator.observe(observation);
        }
        let width = input.width();
        let height = input.height();
        let canvas = self.animator.draw(DrawRequest {
            kind: job.kind,
            split: job.split,
            transparent: job.transparent,
            voice: job.voice,
            custom_pack: job.custom_pack.as_deref(),
            width,
            height,
        })?;
        let canvas_width = canvas.width() as usize;
        let canvas_height = canvas.height() as usize;
        let mut bgra = pixel_buffer(canvas_width, canvas_height, cv::PixelFormat::_32_BGRA)?;
        unsafe {
            bgra.lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT)
                .result()
                .map_err(|e| anyhow!("{e:?}"))?;
        }
        let stride = unsafe { CVPixelBufferGetBytesPerRow(&bgra) };
        let address = unsafe { CVPixelBufferGetBaseAddress(&bgra) };
        if address.is_null() {
            unsafe {
                bgra.unlock_lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT);
            }
            anyhow::bail!("Avatar buffer is not addressable");
        }
        let pixels = unsafe { std::slice::from_raw_parts_mut(address, stride * canvas_height) };
        for (row, rgba) in pixels
            .chunks_mut(stride)
            .zip(canvas.data().chunks_exact(canvas_width * 4))
        {
            for (to, from) in row.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
                to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
            }
        }
        unsafe {
            bgra.unlock_lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT);
        }
        let output = pixel_buffer(width, height, input.pixel_format())?;
        self.transfer
            .transfer(&bgra, &output)
            .map_err(|e| anyhow!("Avatar conversion failed: {e:?}"))?;
        let desc = cm::FormatDesc::with_image_buf(&output).map_err(|e| anyhow!("{e:?}"))?;
        let timing = job
            .frame
            .sample_buf
            .timing_info(0)
            .map_err(|e| anyhow!("{e:?}"))?;
        let sample_buf =
            cm::SampleBuf::with_image_buf(&output, true, None, std::ptr::null(), &desc, &timing)
                .map_err(|e| anyhow!("{e:?}"))?;
        let ffmpeg = job
            .ffmpeg
            .then(|| cap_camera_ffmpeg::sample_buf_as_ffmpeg(&sample_buf).ok())
            .flatten();
        Ok(AvatarFrame {
            native: NativeCameraFrame {
                sample_buf,
                timestamp: job.frame.timestamp,
            },
            ffmpeg,
        })
    }
}

fn pixel_buffer(
    width: usize,
    height: usize,
    format: cv::PixelFormat,
) -> anyhow::Result<arc::R<cv::PixelBuf>> {
    let props = cf::Dictionary::new();
    let keys: [&cf::Type; 2] = [
        cv::pixel_buffer::keys::io_surf_props().as_ref(),
        cv::pixel_buffer::keys::metal_compatibility().as_ref(),
    ];
    let values: [&cf::Type; 2] = [props.as_ref(), cf::Boolean::value_true().as_ref()];
    let attrs =
        cf::Dictionary::with_keys_values(&keys, &values).context("Avatar buffer attributes")?;
    cv::PixelBuf::new(width, height, format, Some(&attrs))
        .map_err(|e| anyhow!("Avatar pixel buffer: {e:?}"))
}

#[derive(Clone, Debug)]
pub(crate) struct StaticFaceLandmarks {
    pub left_eye: Vec<[f32; 2]>,
    pub right_eye: Vec<[f32; 2]>,
    pub outer_lips: Vec<[f32; 2]>,
    pub face_contour: Vec<[f32; 2]>,
}

pub(crate) fn detect_static_face_landmarks(img: &image::RgbaImage) -> Option<StaticFaceLandmarks> {
    objc::rc::autoreleasepool(|| {
        let width = img.width() as usize;
        let height = img.height() as usize;
        if width == 0 || height == 0 {
            return None;
        }
        let mut bgra = pixel_buffer(width, height, cv::PixelFormat::_32_BGRA).ok()?;
        unsafe {
            bgra.lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT)
                .result()
                .ok()?;
        }
        let stride = unsafe { CVPixelBufferGetBytesPerRow(&bgra) };
        let address = unsafe { CVPixelBufferGetBaseAddress(&bgra) };
        if address.is_null() {
            unsafe {
                bgra.unlock_lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT);
            }
            return None;
        }
        let pixels = unsafe { std::slice::from_raw_parts_mut(address, stride * height) };
        for (y, row) in pixels.chunks_mut(stride).take(height).enumerate() {
            for x in 0..width {
                let p = img.get_pixel(x as u32, y as u32).0;
                let alpha = f32::from(p[3]) / 255.;
                let blend = |c: u8| ((f32::from(c) * alpha) + 255. * (1. - alpha)).round() as u8;
                let dst = &mut row[x * 4..x * 4 + 4];
                dst[0] = blend(p[2]);
                dst[1] = blend(p[1]);
                dst[2] = blend(p[0]);
                dst[3] = 255;
            }
        }
        unsafe {
            bgra.unlock_lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT);
        }

        let handler = vn::SequenceRequestHandler::new();
        let landmarks = Request::new("VNDetectFaceLandmarksRequest").ok()?;
        let requests = ns::Array::<vn::Request>::from_slice(&[landmarks.as_request()]);
        handler.perform_on_cv_pixel_buf(&requests, &bgra).ok()?;
        let results: *const ns::Array<vn::FaceObservation> =
            unsafe { msg_send![landmarks.0, results] };
        let results = unsafe { results.as_ref() }?;
        let face = results.iter().max_by(|a, b| {
            let a = a.bounding_box().size;
            let b = b.bounding_box().size;
            (a.width * a.height).total_cmp(&(b.width * b.height))
        })?;
        let regions = face.landmarks()?;
        let bbox = face.bounding_box();
        let w = width as f64;
        let h = height as f64;
        let to_px = |region: Option<arc::R<vn::FaceLandmarkRegion2d>>| -> Vec<[f32; 2]> {
            region.map_or_else(Vec::new, |region| {
                region
                    .normalized_points()
                    .iter()
                    .map(|pt| {
                        let gx = bbox.origin.x + pt.x * bbox.size.width;
                        let gy = bbox.origin.y + pt.y * bbox.size.height;
                        [(gx * w) as f32, ((1. - gy) * h) as f32]
                    })
                    .collect()
            })
        };
        let left_eye = to_px(regions.left_eye());
        let right_eye = to_px(regions.right_eye());
        let outer_lips = to_px(regions.outer_lips());
        if left_eye.is_empty() || right_eye.is_empty() || outer_lips.is_empty() {
            return None;
        }
        Some(StaticFaceLandmarks {
            left_eye,
            right_eye,
            outer_lips,
            face_contour: to_px(regions.face_contour()),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn bgra_buffer(image: &image::RgbImage) -> arc::R<cv::PixelBuf> {
        let (width, height) = (image.width() as usize, image.height() as usize);
        let mut buffer = pixel_buffer(width, height, cv::PixelFormat::_32_BGRA).unwrap();
        unsafe {
            buffer
                .lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT)
                .result()
                .unwrap();
            let stride = CVPixelBufferGetBytesPerRow(&buffer);
            let data = std::slice::from_raw_parts_mut(
                CVPixelBufferGetBaseAddress(&buffer),
                stride * height,
            );
            for (row, pixels) in data
                .chunks_mut(stride)
                .zip(image.as_raw().chunks_exact(width * 3))
            {
                for (to, from) in row.chunks_exact_mut(4).zip(pixels.chunks_exact(3)) {
                    to.copy_from_slice(&[from[2], from[1], from[0], 255]);
                }
            }
            buffer
                .unlock_lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT)
                .result()
                .unwrap();
        }
        buffer
    }

    #[test]
    fn vision_reports_head_angles_and_expressions_for_a_tilted_face() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/desktop-gpui/assets/personas/hanfu/blazer-smile.webp"
        );
        let upright = image::open(path).unwrap().to_rgb8();
        let (sin, cos) = 0.35_f32.sin_cos();
        let (cx, cy) = (upright.width() as f32 / 2., upright.height() as f32 / 2.);
        let tilted = image::RgbImage::from_fn(upright.width(), upright.height(), |x, y| {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let (sx, sy) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
            if sx >= 0. && sy >= 0. && sx < upright.width() as f32 && sy < upright.height() as f32 {
                *upright.get_pixel(sx as u32, sy as u32)
            } else {
                image::Rgb([255, 255, 255])
            }
        });
        let mut renderer = Renderer::new().unwrap();
        let level = renderer.track(&bgra_buffer(&upright)).unwrap().unwrap();
        let turned = renderer.track(&bgra_buffer(&tilted)).unwrap().unwrap();
        assert!(level.pitch.is_some());
        assert!(level.roll.unwrap().abs() < 0.3, "{level:?}");
        assert!(
            (turned.roll.unwrap() - level.roll.unwrap()).abs() > 0.2,
            "{level:?} {turned:?}"
        );
        assert!(
            level.brows[0].is_some() && level.brows[1].is_some(),
            "{level:?}"
        );
        assert!(level.smile.is_some(), "{level:?}");
    }

    #[tokio::test]
    async fn camera_pixels_are_replaced_before_delivery_and_keep_timing() {
        let mut input = pixel_buffer(640, 360, cv::PixelFormat::_32_BGRA).unwrap();
        unsafe {
            input
                .lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT)
                .result()
                .unwrap();
            let stride = CVPixelBufferGetBytesPerRow(&input);
            let data =
                std::slice::from_raw_parts_mut(CVPixelBufferGetBaseAddress(&input), stride * 360);
            for pixel in data.chunks_exact_mut(4) {
                pixel.copy_from_slice(&[255, 0, 255, 255]);
            }
            input
                .unlock_lock_base_addr(cv::pixel_buffer::LockFlags::DEFAULT)
                .result()
                .unwrap();
        }
        let timing = cm::SampleTimingInfo {
            duration: cm::Time::new(1, 30),
            pts: cm::Time::new(10, 30),
            dts: cm::Time::invalid(),
        };
        let desc = cm::FormatDesc::with_image_buf(&input).unwrap();
        let sample =
            cm::SampleBuf::with_image_buf(&input, true, None, std::ptr::null(), &desc, &timing)
                .unwrap();
        let frame = NativeCameraFrame {
            sample_buf: sample,
            timestamp: cap_timestamp::Timestamp::Instant(Instant::now()),
        };
        let worker = AvatarWorker::new().unwrap();
        for kind in AvatarKind::ALL.into_iter().skip(1) {
            let result = worker
                .render(RenderJob {
                    frame: frame.clone(),
                    kind,
                    split: kind.uses_illustration(),
                    transparent: false,
                    voice: VoiceState::default(),
                    custom_pack: None,
                    ffmpeg: true,
                })
                .await
                .unwrap();
            let native = &result.native.sample_buf;
            assert_eq!(native.pts(), frame.sample_buf.pts());
            assert_eq!(native.image_buf().unwrap().width(), 640);
            assert_eq!(native.image_buf().unwrap().height(), 360);
            let ffmpeg = result.ffmpeg.unwrap();
            assert!(
                !ffmpeg
                    .data(0)
                    .chunks_exact(4)
                    .any(|pixel| pixel == [255, 0, 255, 255])
            );
        }
    }
}
