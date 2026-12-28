//! Pictures the program makes while it runs, shown by an `img` whose src is their name.
use skia_safe::{AlphaType, ColorType, Data, Image, ImageInfo, SamplingOptions};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

pub(crate) const MADE: &str = "made/";

struct Made(String, Image);
// SAFETY: the pixels are made once, before the picture is put here, and only read after.
unsafe impl Send for Made {}

static ALL: Mutex<Vec<Made>> = Mutex::new(Vec::new());

/// A file may say it is a picture of any size: no more pixels than these are made of it.
const MOST: u64 = 120_000_000;

pub(crate) fn get(src: &str) -> Option<Image> {
    ALL.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|m| m.0 == src).map(|m| m.1.clone())
}

/// Lets the picture of this kind go.
pub fn forget(kind: &str) {
    let start = format!("{MADE}{kind}/");
    ALL.lock().unwrap_or_else(|e| e.into_inner()).retain(|m| !m.0.starts_with(&start));
}

/// Makes a picture out of a file's bytes, no side longer than `most`, in the place of the one
/// of this kind before it. Its name, for src, and the size it has in the file.
pub fn make(kind: &str, bytes: &[u8], most: i32) -> Option<(String, (i32, i32))> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let image = Image::from_encoded(Data::new_copy(bytes)).or_else(|| webp(bytes))?;
    let (w, h) = (image.width(), image.height());
    if w as u64 * h as u64 > MOST {
        return None;
    }
    let k = (most as f32 / w.max(h) as f32).min(1.0);
    let size = (((w as f32 * k).round() as i32).max(1), ((h as f32 * k).round() as i32).max(1));
    let mut surface = skia_safe::surfaces::raster_n32_premul(size)?;
    let to = skia_safe::Rect::from_iwh(size.0, size.1);
    let how = SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::Linear);
    surface.canvas().draw_image_rect_with_sampling_options(&image, None, to, how, &skia_safe::Paint::default());
    let name = format!("{MADE}{kind}/{}", NEXT.fetch_add(1, Ordering::Relaxed));
    forget(kind);
    ALL.lock().unwrap_or_else(|e| e.into_inner()).push(Made(name.clone(), surface.image_snapshot()));
    Some((name, (w, h)))
}

fn webp(bytes: &[u8]) -> Option<Image> {
    let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (w, h) = d.dimensions();
    if w as u64 * h as u64 > MOST {
        return None;
    }
    let mut out = vec![0u8; d.output_buffer_size()?];
    d.read_image(&mut out).ok()?;
    if !d.has_alpha() {
        out = out.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    }
    let info = ImageInfo::new((w as i32, h as i32), ColorType::RGBA8888, AlphaType::Unpremul, None);
    skia_safe::images::raster_from_data(&info, Data::new_copy(&out), w as usize * 4)
}
