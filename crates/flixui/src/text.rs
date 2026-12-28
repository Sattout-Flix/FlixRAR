//! Words as the browser sets them: the fonts of the sheet and of Windows, one
//! paragraph for each run of inline content, and the lines measured from the
//! first font of the list, as Chromium measures them.
use crate::style::{LineHeight, Style, TextAlign};
use crate::values::Color;
use skia_safe::textlayout::{
    FontCollection, Paragraph, ParagraphBuilder, ParagraphStyle, PlaceholderAlignment, PlaceholderStyle, StrutStyle, TextAlign as SkAlign, TextBaseline, TextDirection, TextShadow, TextStyle, TypefaceFontProvider,
};
use skia_safe::{font_style, FontMgr, FontStyle, Paint};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

pub struct Fonts {
    pub collection: FontCollection,
    /// Paragraphs already shaped, by what they hold, with the lines the browser would give them.
    cache: RefCell<HashMap<u64, (Paragraph, Lines, Laid)>>,
    /// What paragraphs that are cut with … are made of, to make them again shorter.
    whole: RefCell<HashMap<u64, Whole>>,
    /// The families that the page brings itself.
    own: Vec<String>,
}

/// How a paragraph was laid out last: at which width it was asked for, and whether
/// it stays on one line, past that width if it must, and goes from the right.
#[derive(Clone, Copy, Debug)]
struct Laid {
    asked: f32,
    one_line: bool,
    rtl: bool,
    /// Cut with … where it does not fit: never laid out wider than its box.
    cut: bool,
    /// Its words may be broken within (overflow-wrap: anywhere), as Skia breaks them.
    anywhere: bool,
    /// How wide it must be so that no word is broken: asked of Skia while nothing is broken,
    /// for after it broke a word it tells the width of the pieces. NAN until it is known.
    least: f32,
}

/// The style and the words, in their styles, of a line that is cut with … where it does not fit.
struct Whole {
    style: ParagraphStyle,
    words: Vec<(TextStyle, String)>,
}

impl Whole {
    /// All of it, for when it fits.
    fn all(&self, fonts: &FontCollection) -> Paragraph {
        let mut b = ParagraphBuilder::new(&self.style, fonts);
        for (style, words) in &self.words {
            b.push_style(style);
            b.add_text(words);
            b.pop();
        }
        b.build()
    }

    /// The first `n` letters and `…`; the last of them as it is written before the next.
    fn cut(&self, n: usize, fonts: &FontCollection) -> Paragraph {
        // What is cut begins where its box does, however it is aligned when it fits.
        let mut start = self.style.clone();
        start.set_text_align(SkAlign::Start);
        let mut b = ParagraphBuilder::new(&start, fonts);
        let mut left = n;
        for (i, (style, words)) in self.words.iter().enumerate() {
            let all = words.chars().count();
            let part: String = words.chars().take(left).collect();
            b.push_style(style);
            b.add_text(&part);
            if all > left || i + 1 == self.words.len() {
                let (last, next) = (part.chars().last(), words.chars().nth(left));
                let arabic = |c: Option<char>| c.is_some_and(|c| c.is_alphabetic() && ('\u{600}'..='\u{8ff}').contains(&c));
                b.add_text(if arabic(last) && arabic(next) { "\u{200d}…" } else { "…" });
                break;
            }
            b.pop();
            left -= all;
        }
        b.build()
    }

    /// The line as the browser cuts it for this width: as many letters as fit with … after them.
    fn fit(&self, width: f32, fonts: &FontCollection) -> Paragraph {
        let (mut fits, mut not) = (0, self.words.iter().map(|w| w.1.chars().count()).sum::<usize>());
        while not - fits > 1 {
            let n = (fits + not) / 2;
            let mut p = self.cut(n, fonts);
            p.layout(f32::INFINITY);
            if p.max_intrinsic_width() <= width { fits = n } else { not = n }
        }
        self.cut(fits, fonts)
    }
}

/// A line as Chromium sets it, from the first font of the box: its ascent and its
/// descent each rounded to a whole pixel, the leading above them floored, and the
/// height of the line in 64ths of a pixel, as its layout counts.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lines {
    /// From the top of a line to its baseline.
    pub baseline: f32,
    /// How tall each line is.
    pub height: f32,
    /// The height Skia is given for each line: the line's own, or for a normal line the browser's.
    pub strut: f32,
    /// Where Skia paints the baseline of a line: a whole pixel, from the line before
    /// its height is rounded, not the baseline its metrics tell.
    pub painted: f32,
    /// How much an inline box in it that rises above the line's ascent, or sinks
    /// below its descent, makes the line taller there.
    pub raise: f32,
    pub sink: f32,
}

/// A piece of the paragraph: words in a style, or room for an inline box.
pub enum Piece<'a> {
    /// With a paint of its own, as background-clip: text makes, and what tells that paint apart.
    Words(&'a str, &'a Style, Option<(Paint, u64)>),
    /// Width and height of the box with its margins, and how far down its baseline is.
    Room(f32, f32, f32),
}

impl Fonts {
    /// `faces` are the font files of the page with the family each belongs to.
    pub fn new(faces: &[(&str, &[u8])]) -> Fonts {
        let mgr = FontMgr::new();
        let mut provider = TypefaceFontProvider::new();
        let mut own = Vec::new();
        for (family, bytes) in faces {
            if let Some(face) = mgr.new_from_data(skia_safe::Data::new_copy(bytes), None) {
                provider.register_typeface(face, Some(*family));
                own.push(family.to_string());
            }
        }
        let mut collection = FontCollection::new();
        collection.set_asset_font_manager(Some(provider.into()));
        collection.set_default_font_manager(mgr, None);
        collection.enable_font_fallback();
        Fonts { collection, cache: RefCell::new(HashMap::new()), whole: RefCell::new(HashMap::new()), own }
    }

    fn families(&self, style: &Style) -> Vec<String> {
        style
            .font_family
            .iter()
            .map(|f| match f.as_str() {
                "sans-serif" | "system-ui" | "inherit" => "Segoe UI".to_string(),
                "serif" => "Times New Roman".to_string(),
                "monospace" => "Consolas".to_string(),
                _ => f.clone(),
            })
            .collect()
    }

    pub fn text_style(&self, style: &Style, paint: Option<&Paint>, scale: f32) -> TextStyle {
        let mut t = TextStyle::new();
        let families = self.families(style);
        t.set_font_families(&families);
        t.set_font_size(style.font_size * scale);
        let slant = if style.italic { font_style::Slant::Italic } else { font_style::Slant::Upright };
        // 900 as 899: the same face is found, but Skia makes a 700 one it falls back to bolder
        // still where 200 are missing, which the browser does not.
        t.set_font_style(FontStyle::new((style.font_weight as i32).min(899).into(), font_style::Width::NORMAL, slant));
        match paint {
            Some(p) => {
                t.set_foreground_paint(p);
            }
            None => {
                t.set_color(sk_color(style.color));
            }
        }
        // As Chromium draws words on Windows: glyphs asked for with ClearType's edges, at
        // quarter pixels; on a surface that cannot show colored edges they are gray, in
        // finer shades than plain gray antialiasing gives.
        t.set_font_edging(skia_safe::font::Edging::SubpixelAntiAlias);
        t.set_subpixel(true);
        if style.letter_spacing != 0.0 {
            t.set_letter_spacing(style.letter_spacing * scale);
        }
        if let Some(h) = self.height(style) {
            t.set_height_override(true);
            t.set_height(h);
            t.set_half_leading(true);
        }
        for s in style.text_shadow.iter() {
            t.add_shadow(TextShadow::new(sk_color(s.color), (s.x * scale, s.y * scale), (s.blur * scale / 2.0) as f64));
        }
        if style.tabular {
            t.add_font_feature("tnum", 1);
        }
        t
    }

    /// The height of a line in units of the font size, or the font's own.
    fn height(&self, style: &Style) -> Option<f32> {
        match style.line_height {
            LineHeight::Normal => None,
            LineHeight::Number(n) => Some(n),
            LineHeight::Px(p) => Some(p / style.font_size),
        }
    }

    /// The lines of a box whose first font is `family`.
    /// The largest ascent and descent, each rounded, of the fonts the words of a normal line
    /// are drawn in: the first of their families that has each letter, or the one the system
    /// falls back to. A normal line grows to hold them, as Chromium's does.
    fn fallback_extent(&self, pieces: &[Piece], scale: f32) -> (f32, f32) {
        let mut most = (0.0f32, 0.0f32);
        let mut seen: Vec<(u32, u32)> = Vec::new();
        for p in pieces {
            let Piece::Words(w, s, _) = p else {
                continue;
            };
            if !matches!(s.line_height, LineHeight::Normal) {
                continue;
            }
            let slant = if s.italic { font_style::Slant::Italic } else { font_style::Slant::Upright };
            let style = FontStyle::new((s.font_weight as i32).into(), font_style::Width::NORMAL, slant);
            let families = self.families(s);
            let faces = self.collection.clone().find_typefaces(&families, style);
            let size = s.font_size * scale;
            let mut last: Option<u32> = None;
            for c in w.chars().filter(|c| !c.is_whitespace() && !c.is_control()) {
                let u = c as i32;
                let face = faces.iter().find(|f| f.unichar_to_glyph(u) != 0).cloned().or_else(|| self.collection.clone().default_fallback_char_and_families(u, &families, style, "", None));
                let Some(face) = face else {
                    continue;
                };
                let id = face.unique_id();
                if last == Some(id) || seen.contains(&(id, size.to_bits())) {
                    continue;
                }
                last = Some(id);
                seen.push((id, size.to_bits()));
                let (_, m) = skia_safe::Font::from_typeface(face, size).metrics();
                most = (most.0.max((-m.ascent).round()), most.1.max(m.descent.round()));
            }
        }
        most
    }

    fn lines_of(&self, block: &Style, family: &str, scale: f32, extra: (f32, f32)) -> Lines {
        let size = block.font_size * scale;
        let slant = if block.italic { font_style::Slant::Italic } else { font_style::Slant::Upright };
        let face = self.collection.clone().find_typefaces(&[family], FontStyle::new((block.font_weight as i32).into(), font_style::Width::NORMAL, slant)).into_iter().next();
        let (exact_ascent, exact_descent, exact_gap) = match face {
            Some(face) => {
                let (_, m) = skia_safe::Font::from_typeface(face, size).metrics();
                (-m.ascent, m.descent, m.leading)
            }
            None => (size * 0.9, size * 0.25, 0.0),
        };
        let (mut ascent, mut descent, gap) = (exact_ascent.round(), exact_descent.round(), exact_gap.round());
        if matches!(block.line_height, LineHeight::Normal) {
            ascent = ascent.max(extra.0);
            descent = descent.max(extra.1);
        }

        // Lengths of the layout are in 64ths of a pixel, cut down, not rounded.
        let fixed = |v: f32| (v * 64.0).floor() / 64.0;
        let height = match block.line_height {
            LineHeight::Normal => ascent + descent + gap,
            // The size is kept in 64ths first, rounded; then times the number, cut down.
            LineHeight::Number(n) => ((size * 64.0).round() * n).floor() / 64.0,
            LineHeight::Px(p) => fixed(p * scale),
        };
        let half = (((height - ascent - descent) * 64.0) / 2.0).trunc() / 64.0;
        // The strut of the paragraph: its height, and the leading shared above and below.
        let strut = match block.line_height {
            LineHeight::Normal => height,
            LineHeight::Number(n) => n * size,
            LineHeight::Px(p) => p * scale,
        };
        let painted = (exact_ascent + (strut - exact_ascent - exact_descent) / 2.0).round();
        Lines { baseline: ascent + half.floor(), height, strut, painted, raise: 0.0, sink: 0.0 }
    }

    /// Shapes the paragraph of a box: `block` is the style of the box itself.
    pub fn paragraph(&self, block: &Style, pieces: &[Piece], one_line: bool, scale: f32) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (block.rtl, block.text_align as u8, one_line, block.ellipsis, block.break_words, block.font_size.to_bits(), block.font_family.as_ref(), scale.to_bits()).hash(&mut h);
        format!("{:?}", block.line_height).hash(&mut h);
        for p in pieces {
            match p {
                Piece::Words(w, s, paint) => {
                    w.hash(&mut h);
                    (s.font_size.to_bits(), s.font_weight, s.italic, s.font_family.as_ref(), s.letter_spacing.to_bits(), s.tabular).hash(&mut h);
                    format!("{:?}{:?}{:?}{}", s.color, s.line_height, s.text_shadow, paint.is_some()).hash(&mut h);
                    if let Some((_, id)) = paint {
                        id.hash(&mut h);
                    }
                }
                Piece::Room(w, ht, base) => (w.to_bits(), ht.to_bits(), base.to_bits()).hash(&mut h),
            }
        }
        let key = h.finish();
        if self.cache.borrow().contains_key(&key) {
            return key;
        }
        let mut ps = ParagraphStyle::new();
        // Widths and line heights as they are, not rounded up as Flutter wanted them.
        ps.set_apply_rounding_hack(false);
        ps.set_text_direction(if block.rtl { TextDirection::RTL } else { TextDirection::LTR });
        ps.set_text_align(match block.text_align {
            TextAlign::Start => SkAlign::Start,
            TextAlign::End => SkAlign::End,
            TextAlign::Left => SkAlign::Left,
            TextAlign::Right => SkAlign::Right,
            TextAlign::Center => SkAlign::Center,
        });
        // Cut here and not by Skia, which leaves nothing but … of Arabic words.
        let mut words = (one_line && block.ellipsis && !pieces.iter().any(|p| matches!(p, Piece::Room(..)))).then(Vec::new);
        if one_line && block.ellipsis {
            ps.set_max_lines(1);
            if words.is_none() {
                ps.set_ellipsis("…");
            }
        }
        // Lines take their height and their baseline from the first font, as in the browser.
        let mut strut = StrutStyle::new();
        let families = self.families(block);
        let first = families.iter().find(|f| self.own.contains(f)).cloned().unwrap_or_else(|| families.first().cloned().unwrap_or_default());
        strut.set_font_families(&[first.as_str()]);
        strut.set_font_size(block.font_size * scale);
        // Each line as tall as the browser makes it, whatever font the words fall back to;
        // a normal line too, from the first font, its ascent and descent rounded.
        let extra = if matches!(block.line_height, LineHeight::Normal) { self.fallback_extent(pieces, scale) } else { (0.0, 0.0) };
        let mut lines = self.lines_of(block, &first, scale, extra);
        for p in pieces {
            if let Piece::Room(_, ht, base) = p {
                lines.raise = lines.raise.max(base - lines.baseline);
                lines.sink = lines.sink.max((ht - base) - (lines.height - lines.baseline));
            }
        }
        strut.set_height_override(true);
        strut.set_height(lines.strut / (block.font_size * scale).max(0.01));
        strut.set_half_leading(true);
        strut.set_force_strut_height(true);
        strut.set_strut_enabled(true);
        ps.set_strut_style(strut);
        ps.set_text_style(&self.text_style(block, None, scale));
        let mut b = ParagraphBuilder::new(&ps, &self.collection);
        for p in pieces {
            match p {
                Piece::Words(w, s, paint) => {
                    let (style, w) = (self.text_style(s, paint.as_ref().map(|p| &p.0), scale), if s.nowrap { w.replace(' ', "\u{a0}") } else { w.to_string() });
                    b.push_style(&style);
                    b.add_text(&w);
                    b.pop();
                    if let Some(words) = &mut words {
                        words.push((style, w));
                    }
                }
                Piece::Room(w, ht, base) => {
                    b.add_placeholder(&PlaceholderStyle::new(*w, *ht, PlaceholderAlignment::Baseline, TextBaseline::Alphabetic, *base));
                }
            }
        }
        let paragraph = b.build();
        if let Some(words) = words {
            self.whole.borrow_mut().insert(key, Whole { style: ps, words });
        }
        self.cache.borrow_mut().insert(key, (paragraph, lines, Laid { asked: f32::NAN, one_line: one_line && !block.ellipsis, rtl: block.rtl, cut: one_line && block.ellipsis, anywhere: block.break_words, least: f32::NAN }));
        key
    }

    /// The paragraph laid out at this width, to read or to paint.
    pub fn with<R>(&self, key: u64, width: f32, f: impl FnOnce(&mut Paragraph) -> R) -> Option<R> {
        let mut cache = self.cache.borrow_mut();
        let (p, _, laid) = cache.get_mut(&key)?;
        if !((laid.asked - width).abs() <= 0.01) {
            if !laid.cut && !laid.one_line && !laid.anywhere && laid.least.is_nan() {
                p.layout(f32::INFINITY);
                laid.least = p.min_intrinsic_width();
            }
            if let Some(whole) = self.whole.borrow().get(&key) {
                *p = whole.all(&self.collection);
                p.layout(f32::INFINITY);
                if p.max_intrinsic_width() > width + 0.01 {
                    *p = whole.fit(width, &self.collection);
                }
            }
            p.layout(width);
            // What may not break overflows its box at the end, as one line: Skia would
            // still break it after a hyphen. A word wider than the box is not broken
            // either, as the browser breaks lines only between words (overflow-wrap:
            // normal): it overflows, where Skia would break it within.
            if width.is_finite() && !laid.cut && (laid.one_line || !laid.anywhere) {
                let least = if laid.one_line { p.max_intrinsic_width() } else { laid.least };
                if least > width + 0.01 {
                    // On a long line the sum Skia makes of its letters is off by more.
                    p.layout(least * 1.0001 + 0.01);
                }
            }
            laid.asked = width;
        }
        Some(f(p))
    }

    /// The lines the browser gives the paragraph.
    pub fn lines(&self, key: u64) -> Lines {
        self.cache.borrow().get(&key).map(|(_, l, _)| *l).unwrap_or_default()
    }

    /// How far left of its box a line that overflows it starts: from the right, it
    /// overflows on the left.
    pub fn shift(&self, key: u64, width: f32) -> f32 {
        self.with(key, width, |p| p.max_width()).filter(|_| self.cache.borrow().get(&key).is_some_and(|(_, _, l)| l.rtl && !l.cut)).map_or(0.0, |laid| (width - laid).min(0.0))
    }

    /// How much lower than Skia paints it the browser sets the baseline of a line.
    pub fn drop(&self, key: u64) -> f32 {
        let lines = self.lines(key);
        lines.baseline - lines.painted + lines.raise
    }

    /// How tall the browser makes the paragraph at this width: each line as tall as
    /// the box says, or taller by what an inline box in it adds.
    pub fn height_of(&self, key: u64, width: f32) -> f32 {
        let lines = self.lines(key);
        self.with(key, width, |p| {
            let all = p.get_line_metrics();
            if all.is_empty() {
                return p.height();
            }
            let least = all.iter().map(|m| m.height).fold(f64::INFINITY, f64::min);
            all.iter().map(|m| lines.height + (m.height - least).max(0.0) as f32).sum::<f32>() + lines.raise + lines.sink
        })
        .unwrap_or(0.0)
    }

    /// The narrowest and the widest the paragraph can be.
    pub fn widths(&self, key: u64) -> (f32, f32) {
        self.with(key, f32::INFINITY, |p| (p.min_intrinsic_width(), p.max_intrinsic_width())).unwrap_or_default()
    }

    /// Paragraphs that were not used for a while go: the cache stays small.
    pub fn keep_only(&self, used: &std::collections::HashSet<u64>) {
        self.cache.borrow_mut().retain(|k, _| used.contains(k));
        self.whole.borrow_mut().retain(|k, _| used.contains(k));
    }
}

pub fn sk_color(c: Color) -> skia_safe::Color {
    skia_safe::Color::from_argb((c.a * 255.0).round().clamp(0.0, 255.0) as u8, c.r.round().clamp(0.0, 255.0) as u8, c.g.round().clamp(0.0, 255.0) as u8, c.b.round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long line cut with … keeps the letters that fit, Arabic ones too, and goes back when it fits.
    #[test]
    fn a_line_is_cut_where_it_does_not_fit() {
        let fonts = Fonts::new(&[]);
        for (words, rtl) in [("جارٍ تنزيل ملف من مايكروسوفت يناسب نسخة ويندوز لديك", true), ("Logitech G Pro X Superlight 2", false)] {
            let style = Style { rtl, ellipsis: true, nowrap: true, ..Default::default() };
            let key = fonts.paragraph(&style, &[Piece::Words(words, &style, None)], true, 1.0);
            let whole = fonts.with(key, 4000.0, |p| p.max_intrinsic_width()).unwrap();
            let cut = fonts.with(key, 120.0, |p| p.longest_line()).unwrap();
            assert!(cut <= 120.01 && cut > 100.0, "{words}: {cut} of {whole}");
            assert_eq!(fonts.with(key, 4000.0, |p| p.max_intrinsic_width()).unwrap(), whole);
            assert!(fonts.with(key, 0.0, |p| p.get_line_metrics().len()).unwrap() <= 1);
        }
    }
}
