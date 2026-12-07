//! The desktop's cameras, through `nokhwa`. Phones film with the system's own camera API
//! ([`platform`](super::platform)); `nokhwa` doesn't build there (its iOS backend fails to
//! compile) and has no Android backend.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use livekit::webrtc::native::yuv_helper;
use livekit::webrtc::prelude::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use nokhwa::utils::{CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType};

use super::{CAMERA, CAPTURES, Capture, PREVIEW_WIDTH, Sinks};
use crate::calls::{CallError, VideoId};

/// How long the camera's reads may keep failing before it counts as gone.
const CAMERA_GONE_AFTER: Duration = Duration::from_secs(1);

/// Starts filming with the camera named `device` (else the first) on a thread of its own,
/// feeding `source` and the preview `preview`.
pub(super) fn start(
    sinks: Sinks,
    preview: VideoId,
    device: Option<&str>,
    source: NativeVideoSource,
) -> Result<Capture, CallError> {
    let (width, height, fps) = CAMERA;
    // The camera by its name, else the first.
    let index = device
        .and_then(|name| cameras().into_iter().find(|(_, found)| found == name).map(|(index, _)| index))
        .unwrap_or(CameraIndex::Index(0));
    let stop = Arc::new(AtomicBool::new(false));
    let instance = CAPTURES.fetch_add(1, Ordering::Relaxed);
    // The camera opens on its own thread, which reports whether it could.
    let (opened, ready) = std::sync::mpsc::channel();
    let thread = {
        let (source, stop) = (source.clone(), Arc::clone(&stop));
        std::thread::Builder::new()
            .name("call-camera".into())
            .spawn(move || {
                let format = CameraFormat::new_from(width, height, FrameFormat::MJPEG, fps);
                let requested =
                    RequestedFormat::new::<nokhwa::pixel_format::RgbFormat>(RequestedFormatType::Closest(format));
                let mut camera = match nokhwa::Camera::new(index, requested)
                    .and_then(|mut camera| camera.open_stream().map(|()| camera))
                {
                    Ok(camera) => {
                        let _ = opened.send(Ok(()));
                        camera
                    }
                    Err(error) => {
                        let _ = opened.send(Err(error.to_string()));
                        return;
                    }
                };
                // A read can fail once (a busy system); failing for a second means the camera
                // went (unplugged, or taken by another app).
                let mut failing_since: Option<std::time::Instant> = None;
                while !stop.load(Ordering::Relaxed) {
                    let Ok(frame) = camera.frame() else {
                        let since = *failing_since.get_or_insert_with(std::time::Instant::now);
                        if since.elapsed() >= CAMERA_GONE_AFTER {
                            sinks.ended(instance, false);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    };
                    failing_since = None;
                    let size = frame.resolution();
                    let Some(i420) = to_i420(frame.source_frame_format(), frame.buffer(), size.width(), size.height())
                    else {
                        continue;
                    };
                    sinks.send(preview, &i420, Some(PREVIEW_WIDTH));
                    let frame = VideoFrame {
                        rotation: VideoRotation::VideoRotation0,
                        timestamp_us: 0,
                        frame_metadata: None,
                        buffer: i420,
                    };
                    source.capture_frame(&frame);
                }
                let _ = camera.stop_stream();
            })
            .map_err(|error| CallError::Media(error.to_string()))?
    };
    match ready.recv() {
        Ok(Ok(())) => Ok(Capture::running(source, preview, stop, thread, instance)),
        Ok(Err(error)) => Err(CallError::Media(error)),
        Err(_) => Err(CallError::Media("the camera stopped".into())),
    }
}

/// The cameras there are, once each by name, in the system's order. On Linux one webcam has
/// several nodes by the same name (the others carry metadata, not video): the first is the one
/// that films.
pub(super) fn cameras() -> Vec<(CameraIndex, String)> {
    let found = nokhwa::query(nokhwa::utils::ApiBackend::Auto).unwrap_or_default();
    once_by_name(found.into_iter().map(|camera| (camera.index().clone(), camera.human_name())).collect())
}

/// The first camera of each name, in index order.
fn once_by_name(mut cameras: Vec<(CameraIndex, String)>) -> Vec<(CameraIndex, String)> {
    cameras.sort_by_key(|(index, _)| index.as_index().unwrap_or(u32::MAX));
    let mut seen = std::collections::HashSet::new();
    cameras.retain(|(_, name)| seen.insert(name.clone()));
    cameras
}

/// A camera frame as I420, whatever format the camera delivers.
fn to_i420(format: FrameFormat, data: &[u8], width: u32, height: u32) -> Option<I420Buffer> {
    let mut i420 = I420Buffer::new(width, height);
    let (sy, su, sv) = i420.strides();
    let (w, h) = (width as i32, height as i32);
    match format {
        FrameFormat::MJPEG => {
            let options = zune_core::options::DecoderOptions::default()
                .jpeg_set_out_colorspace(zune_core::colorspace::ColorSpace::RGBA);
            let mut decoder =
                zune_jpeg::JpegDecoder::new_with_options(zune_core::bytestream::ZCursor::new(data), options);
            let rgba = decoder.decode().ok()?;
            let info = decoder.info()?;
            if (info.width as u32, info.height as u32) != (width, height) {
                return to_i420_rgba(&rgba, info.width as u32, info.height as u32);
            }
            let (y, u, v) = i420.data_mut();
            yuv_helper::abgr_to_i420(&rgba, width * 4, y, sy, u, su, v, sv, w, h);
        }
        FrameFormat::NV12 => {
            let luma = (width * height) as usize;
            let (y, u, v) = i420.data_mut();
            yuv_helper::nv12_to_i420(data.get(..luma)?, width, data.get(luma..)?, width, y, sy, u, su, v, sv, w, h);
        }
        FrameFormat::YUYV => yuyv_to_i420(data, width, height, &mut i420)?,
        FrameFormat::RAWRGB | FrameFormat::RAWBGR | FrameFormat::GRAY => {
            let rgba = expand_to_rgba(format, data, width, height)?;
            return to_i420_rgba(&rgba, width, height);
        }
    }
    Some(i420)
}

fn to_i420_rgba(rgba: &[u8], width: u32, height: u32) -> Option<I420Buffer> {
    if rgba.len() < (width * height * 4) as usize {
        return None;
    }
    let mut i420 = I420Buffer::new(width, height);
    let (sy, su, sv) = i420.strides();
    let (y, u, v) = i420.data_mut();
    yuv_helper::abgr_to_i420(rgba, width * 4, y, sy, u, su, v, sv, width as i32, height as i32);
    Some(i420)
}

/// RGB, BGR or grey pixels as RGBA.
fn expand_to_rgba(format: FrameFormat, data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let pixels = (width * height) as usize;
    let mut rgba = Vec::with_capacity(pixels * 4);
    match format {
        FrameFormat::GRAY => data.get(..pixels)?.iter().for_each(|g| rgba.extend_from_slice(&[*g, *g, *g, 255])),
        FrameFormat::RAWBGR => data
            .get(..pixels * 3)?
            .as_chunks::<3>()
            .0
            .iter()
            .for_each(|[b, g, r]| rgba.extend_from_slice(&[*r, *g, *b, 255])),
        _ => data
            .get(..pixels * 3)?
            .as_chunks::<3>()
            .0
            .iter()
            .for_each(|[r, g, b]| rgba.extend_from_slice(&[*r, *g, *b, 255])),
    }
    Some(rgba)
}

/// Packed YUYV (Y0 U Y1 V per two pixels) into planar I420, averaging chroma over row pairs.
fn yuyv_to_i420(data: &[u8], width: u32, height: u32, i420: &mut I420Buffer) -> Option<()> {
    let (w, h) = (width as usize, height as usize);
    if data.len() < w * h * 2 {
        return None;
    }
    let (sy, su, sv) = i420.strides();
    let (y, u, v) = i420.data_mut();
    for row in 0..h {
        for col in 0..w {
            y[row * sy as usize + col] = data[(row * w + col) * 2];
        }
    }
    for row in (0..h).step_by(2) {
        let below = (row + 1).min(h - 1);
        for pair in 0..w / 2 {
            let at = |r: usize, offset: usize| u16::from(data[(r * w + pair * 2) * 2 + offset]);
            let at_out = (row / 2) * su as usize + pair;
            u[at_out] = ((at(row, 1) + at(below, 1)) / 2) as u8;
            v[(row / 2) * sv as usize + pair] = ((at(row, 3) + at(below, 3)) / 2) as u8;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_webcams_metadata_node_should_not_list_as_a_second_camera() {
        let found = vec![
            (CameraIndex::Index(1), "Webcam".to_owned()),
            (CameraIndex::Index(0), "Webcam".to_owned()),
            (CameraIndex::Index(2), "Capture card".to_owned()),
        ];
        let listed = once_by_name(found);
        assert_eq!(
            listed,
            [(CameraIndex::Index(0), "Webcam".to_owned()), (CameraIndex::Index(2), "Capture card".to_owned())]
        );
    }

    #[test]
    fn grey_should_expand_to_opaque_rgba() {
        assert_eq!(expand_to_rgba(FrameFormat::GRAY, &[9], 1, 1), Some(vec![9, 9, 9, 255]));
    }

    #[test]
    fn bgr_should_swap_into_rgba() {
        assert_eq!(expand_to_rgba(FrameFormat::RAWBGR, &[1, 2, 3], 1, 1), Some(vec![3, 2, 1, 255]));
    }
}
