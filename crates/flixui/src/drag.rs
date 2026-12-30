//! The small picture that goes with the pointer while files are dragged out of the window:
//! a sheet or a folder, and the name.
use skia_safe::textlayout::{FontCollection, ParagraphBuilder, ParagraphStyle, TextDirection, TextStyle};
use skia_safe::{Color, Color4f, FontMgr, Paint, PaintStyle, Path, RRect, Rect};
use windows_sys::Win32::Graphics::Gdi::{CreateDIBSection, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;

const SHEET: &str = "M14 3H6a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8zM14 3v5h5";
const FOLDER: &str = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";

/// The picture, its width and its height; whoever takes it deletes it.
pub fn picture(name: &str, folder: bool, dark: bool) -> Option<(HBITMAP, i32, i32)> {
    let dpi = unsafe { GetDpiForWindow(crate::host::window()) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    let (back, ink) = if dark { (Color::from_rgb(28, 31, 40), Color::WHITE) } else { (Color::WHITE, Color::from_rgb(24, 26, 32)) };
    let mut fonts = FontCollection::new();
    fonts.set_default_font_manager(FontMgr::new(), None);
    let mut look = ParagraphStyle::new();
    let rtl = name.chars().find(|c| c.is_alphabetic()).is_some_and(|c| ('\u{590}'..='\u{8ff}').contains(&c));
    look.set_text_direction(if rtl { TextDirection::RTL } else { TextDirection::LTR }).set_max_lines(1).set_ellipsis("…");
    let mut style = TextStyle::new();
    style.set_font_families(&["Segoe UI"]).set_font_size(13.0).set_color(ink);
    look.set_text_style(&style);
    let mut words = ParagraphBuilder::new(&look, fonts);
    words.push_style(&style).add_text(name);
    let mut words = words.build();
    words.layout(230.0);
    // Laid out again as wide as it is, so that it begins at the icon.
    let wide = words.max_intrinsic_width().min(230.0).ceil() + 1.0;
    words.layout(wide);

    let (w, h) = (((wide + 52.0) * scale).ceil() as i32, (38.0 * scale).ceil() as i32);
    let mut surface = crate::host::canvas_over(w, h)?;
    let canvas = surface.canvas();
    canvas.scale((scale, scale));
    let shape = RRect::new_rect_xy(Rect::from_wh(w as f32 / scale, h as f32 / scale).with_inset((1.0, 1.0)), 10.0, 10.0);
    let orange = Color::from_rgb(255, 122, 0);
    let mut paint = Paint::new(Color4f::from(back), None);
    paint.set_anti_alias(true);
    canvas.draw_rrect(shape, &paint);
    paint.set_style(PaintStyle::Stroke).set_stroke_width(1.5).set_color(orange);
    canvas.draw_rrect(shape, &paint);
    words.paint(canvas, (38.0, (38.0 - words.height()) / 2.0));
    canvas.translate((11.0, 9.0));
    canvas.scale((20.0 / 24.0, 20.0 / 24.0));
    if let Some(path) = Path::from_svg(if folder { FOLDER } else { SHEET }) {
        canvas.draw_path(&path, &paint);
    }

    let mut bytes = Vec::new();
    crate::host::screen_pixels(&mut surface, &mut bytes);
    // SAFETY: the picture made has room for w × h pixels of four bytes, which is what is copied.
    unsafe {
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut at = std::ptr::null_mut();
        let made = CreateDIBSection(std::ptr::null_mut(), &info, DIB_RGB_COLORS, &mut at, std::ptr::null_mut(), 0);
        if made.is_null() || at.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast(), bytes.len());
        Some((made, w, h))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_as_wide_as_the_name() {
        let width = |name: &str| {
            let (made, w, h) = super::picture(name, true, true).unwrap();
            unsafe { windows_sys::Win32::Graphics::Gdi::DeleteObject(made) };
            assert_eq!(h, 38);
            w
        };
        assert!(width("a") < width("Flix-Store") && width("Flix-Store") < 200);
        assert!(width("مجلد الصور") > width("a"));
        assert!(width(&"long ".repeat(60)) <= 283);
    }
}
