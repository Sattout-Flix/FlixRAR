//! A box that scrolls far, as the browser composites it: what it holds is kept
//! as a picture of its own, and what lies under it as another, both in the
//! bytes the screen takes. When it scrolls, the first slides, only the strip
//! that comes into view is painted, and it is laid over the second: nothing
//! else is painted. What it holds that looks different is painted into it.
//!
//! Only while that is the same as painting all: nothing that holds it is moved,
//! faded or filtered, nothing is painted over it, and the glass in it blurs
//! only what it holds. Else, or when what is under it changes, it goes.
use super::{merge, most_scroll, Scene};
use crate::paint::Painter;
use crate::style::Tree;
use skia_safe::{Canvas, Rect};

/// Below this many pixels a box is painted as it scrolls.
const LEAST: i32 = 40_000;
/// How far beyond its edges above and below what slides in is painted: no edge
/// of what is in it is cut where it is seen.
const OPEN: f32 = 12.0;

pub(super) struct Layer {
    /// The element that scrolls, by its key, and its place in the tree as last found.
    pub key: u64,
    node: usize,
    /// Where it shows on the window, in whole pixels: left, top, width, height.
    pub at: (i32, i32, i32, i32),
    /// How far it was scrolled when `content` was last brought up to date.
    scrolled: f32,
    /// What it holds, how much of what is under it shows through that, and what is under
    /// it, as the screen takes them. Each color shows through on its own: the edges of
    /// letters differ in them (ClearType).
    content: Vec<u8>,
    through: Vec<u8>,
    under: Vec<u8>,
    /// What it holds that looks different, to paint again: where it is on the
    /// window less how far it is scrolled.
    dirty: Vec<Rect>,
    /// All of it is to be painted again as the window paints it: it rests.
    settle: bool,
}

impl Layer {
    pub fn area(&self) -> Rect {
        Rect::from_xywh(self.at.0 as f32, self.at.1 as f32, self.at.2 as f32, self.at.3 as f32)
    }
}

/// Whether the element of this key holds node `n`.
fn holds(tree: &Tree, n: usize, key: u64) -> bool {
    let mut up = tree.nodes.get(n).and_then(|n| n.parent);
    while let Some(a) = up {
        if tree.nodes[a].key == key {
            return true;
        }
        up = tree.nodes[a].parent;
    }
    false
}

fn within(r: Rect, area: Rect) -> Option<Rect> {
    let r = Rect::from_ltrb(r.left.floor().max(area.left), r.top.floor().max(area.top), r.right.ceil().min(area.right), r.bottom.ceil().min(area.bottom));
    (r.width() > 0.0 && r.height() > 0.0).then_some(r)
}

impl Scene {
    /// `kept`: what is filtered and stays as it is, copied from its picture as the
    /// window copies it; not when the layer is painted as it is, which must be so.
    fn painter_for<'a>(&'a self, images: &'a dyn Fn(&str) -> Option<skia_safe::Image>, skip: Option<usize>, kept: bool) -> Painter<'a> {
        Painter { tree: &self.tree, boxes: &self.boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images, used: Default::default(), covers: Default::default(), keep: if kept { self.kept(true) } else { None }, edit: self.edit_mark(), skip }
    }

    /// The box of the element the layer is of, while the page has it.
    pub(super) fn layer_box(&mut self) -> Option<usize> {
        let l = self.layer.as_mut()?;
        if self.tree.nodes.get(l.node).is_none_or(|n| n.key != l.key) {
            l.node = self.tree.nodes.iter().position(|n| n.key == l.key)?;
        }
        self.boxes.of.get(&l.node).copied()
    }

    /// Whether a node is within the element the layer is of.
    pub(super) fn in_layer(&self, tree: &Tree, n: usize) -> bool {
        self.layer.as_ref().is_some_and(|l| holds(tree, n, l.key))
    }

    /// Where what a node paints looks different: into the layer when it is
    /// within it; else on the window, and the layer goes if it lies on it.
    pub(super) fn route(&mut self, inside: bool, rects: Vec<Rect>) {
        if let Some(l) = &mut self.layer {
            let area = l.area();
            if inside {
                let k = self.scrolled.get(&l.key).copied().unwrap_or(0.0);
                l.dirty.extend(rects.into_iter().filter_map(|r| within(r, area)).map(|r| r.with_offset((0.0, k))));
                return;
            }
            if rects.iter().any(|r| r.intersects(area)) {
                self.drop_layer();
            }
        }
        self.damage.extend(rects);
    }

    /// The layer goes; where the screen shows it is painted again if it is behind.
    pub(super) fn drop_layer(&mut self) {
        if let Some(l) = self.layer.take() {
            let now = self.scrolled.get(&l.key).copied().unwrap_or(0.0);
            if now != l.scrolled || !l.dirty.is_empty() {
                self.damage.push(l.area());
            }
        }
    }

    /// What slid comes to rest: all of it is painted again as the window paints
    /// it. True when it has a layer.
    pub fn settle_layer(&mut self) -> bool {
        self.layer.as_mut().map(|l| l.settle = true).is_some()
    }

    /// Where the window is to show the layer anew: all of it when it slid.
    pub fn layer_pending(&self) -> Vec<Rect> {
        let Some(l) = &self.layer else { return Vec::new() };
        let now = self.scrolled.get(&l.key).copied().unwrap_or(0.0);
        if now != l.scrolled || l.settle {
            return vec![l.area()];
        }
        l.dirty.iter().filter_map(|r| within(r.with_offset((0.0, -now)), l.area())).collect()
    }

    /// The screen made from the layer as it is, where it shows: when it was just made.
    pub fn compose_layer(&self, screen: &mut [u8], w: i32, h: i32) {
        if let Some(l) = &self.layer {
            compose(l, screen, w, h, &l.area());
        }
    }

    /// What the layer holds at a point of the window, and what is under it there (for tests).
    pub fn layer_pixel(&self, x: i32, y: i32) -> Option<([u8; 4], [u8; 4])> {
        let l = self.layer.as_ref()?;
        let at = (((y - l.at.1) * l.at.2 + (x - l.at.0)) * 4) as usize;
        Some((l.content.get(at..at + 4)?.try_into().ok()?, l.under.get(at..at + 4)?.try_into().ok()?))
    }

    /// Whether a layer is kept, and for which element (for tests).
    pub fn layer_of(&self) -> Option<(u64, (i32, i32, i32, i32))> {
        self.layer.as_ref().map(|l| (l.key, l.at))
    }

    /// Where a box that scrolls shows what it holds, when it may have a layer.
    fn layer_place(&self, i: usize) -> Option<(i32, i32, i32, i32)> {
        let item = &self.boxes.items[i];
        let node = &self.tree.nodes[item.node];
        if item.anonymous || item.text.is_some() || !node.style.overflow.1.scrolls() || most_scroll(item) <= 0.0 {
            return None;
        }
        let none = |_: &str| None;
        let painter = self.painter_for(&none, None, false);
        let clip = painter.content_clip(i);
        let r = clip.rect();
        let area = within(*r, Rect::from_wh(self.size.0, self.size.1))?;
        let (w, h) = (area.width() as i32, area.height() as i32);
        if w * h < LEAST {
            return None;
        }
        // Nothing that holds it is moved, faded or filtered; what cuts it holds all of it.
        let mut n = Some(item.node);
        while let Some(k) = n {
            let s = &self.tree.nodes[k].style;
            let Some(&j) = self.boxes.of.get(&k) else { return None };
            if s.opacity < 1.0 || !s.filters.is_empty() || !s.mask.is_empty() || !s.backdrop.is_empty() || painter.placement(&self.boxes.items[j], s).is_some() {
                return None;
            }
            if k != item.node && (s.overflow.0.clips() || s.overflow.1.clips()) && !painter.content_clip(j).contains(area) {
                return None;
            }
            n = self.tree.nodes[k].parent;
        }
        if painter.paints_over(i, area) || !painter.glass_alone(i) {
            return None;
        }
        Some((area.left as i32, area.top as i32, w, h))
    }

    /// A layer for the box that scrolls, if it may have one: what it holds and
    /// what is under it painted now, on the window's canvas. True when there is one.
    fn make_layer(&mut self, canvas: &Canvas, i: usize) -> bool {
        let key = self.tree.nodes[self.boxes.items[i].node].key;
        if self.layer.as_ref().is_some_and(|l| l.key == key) {
            return true;
        }
        if !self.layers {
            return false;
        }
        let Some(at) = self.layer_place(i) else { return false };
        self.drop_layer();
        let scrolled = self.scrolled.get(&key).copied().unwrap_or(0.0);
        let bytes = (at.2 * at.3 * 4) as usize;
        let mut l = Layer { key, node: self.boxes.items[i].node, at, scrolled, content: vec![0; bytes], through: vec![0; bytes], under: vec![0; bytes], dirty: Vec::new(), settle: false };
        let area = l.area();
        let exact = self.exact_in(&l, &[area]);
        self.paint_content_in(canvas, &mut l, i, &[area], true);
        self.paint_exact(canvas, &mut l, &exact, false);
        self.paint_under(canvas, &mut l, i);
        self.layer = Some(l);
        true
    }

    /// The glass in the layer that these parts touch: where it shows, and what is
    /// painted for it so that it blurs what it does on the window (all under it and
    /// around it as far as it blurs).
    fn exact_in(&self, l: &Layer, parts: &[Rect]) -> Vec<(Rect, Rect)> {
        let area = l.area();
        let window = Rect::from_wh(self.size.0, self.size.1);
        let mut exact = Vec::new();
        for (k, it) in self.boxes.items.iter().enumerate() {
            let st = &self.tree.nodes[it.node].style;
            if it.anonymous || st.backdrop.is_empty() || !holds(&self.tree, it.node, l.key) {
                continue;
            }
            let r = self.on_screen(k);
            // As far as it blurs, and as far again as the glass rounds out to the squares
            // it blurs in (paint.rs, quick_glass), so that all it reads is painted now.
            let reach: f32 = st.backdrop.iter().map(|f| if let crate::values::Filter::Blur(s) = f { 3.0 * s * self.scale } else { 0.0 }).sum::<f32>() + 22.0;
            let Some(read) = within(r, area) else { continue };
            if parts.iter().any(|p| p.intersects(read)) {
                exact.push((read, within(r.with_outset((reach, reach)), window).unwrap_or(read)));
            }
        }
        exact
    }

    /// The glass painted into the layer as the window shows it, on what is opaque in the box.
    fn paint_exact(&self, canvas: &Canvas, l: &mut Layer, exact: &[(Rect, Rect)], kept: bool) {
        if exact.is_empty() {
            return;
        }
        let images = |src: &str| self.image(src);
        let painter = self.painter_for(&images, None, kept);
        let ground = self.ground.get();
        for (read, cover) in exact {
            paint_bytes(canvas, read, *cover, &mut l.content, l.at, ground, |c| painter.paint(c));
            for row in rows(l.at, read) {
                l.through[row].fill(0);
            }
        }
    }

    /// The largest box that scrolls gets a layer, if it may: for when the window
    /// waits, or a box was scrolled that has none. Painted on the window's canvas:
    /// what it shows there is painted again where it changes, so it may.
    pub fn prepare_layer(&mut self, canvas: &Canvas) -> bool {
        self.want_layer = false;
        if self.layer.is_some() || !self.layers {
            return false;
        }
        let best = self.boxes.items.iter().enumerate()
            .filter(|(_, it)| !it.anonymous && self.tree.nodes[it.node].style.overflow.1.scrolls() && most_scroll(it) > 0.0)
            .max_by(|a, b| (a.1.rect.width() * a.1.rect.height()).total_cmp(&(b.1.rect.width() * b.1.rect.height())))
            .map(|(i, _)| i);
        best.is_some_and(|i| self.make_layer(canvas, i))
    }

    /// Whether a box was scrolled that may get a layer and has none.
    pub fn layer_wanted(&self) -> bool {
        self.want_layer
    }

    /// Paints what the box holds into the layer, within these parts of the window:
    /// as if its edges above and below were further, unless `cut`, so that what
    /// slides in has no edge cut where it will be seen; its edges are painted as
    /// they cut when it rests.
    /// Glass is not blurred here: where any part of it is, it is all painted
    /// again after (paint_exact). What is filtered and stays as it is is copied
    /// from its picture, unless the layer is painted as it is (`cut`).
    fn paint_content_in(&self, canvas: &Canvas, l: &mut Layer, i: usize, parts: &[Rect], cut: bool) {
        if parts.is_empty() {
            return;
        }
        let images = |src: &str| self.image(src);
        let painter = self.painter_for(&images, None, !cut);
        let area = l.area();
        let open = |r: &Rect| if cut { 0.0 } else { let c = r.with_outset((6.0, 6.0)); OPEN.max(area.top - c.top).max(c.bottom - area.bottom) };
        crate::paint::NO_GLASS.set(true);
        for r in parts {
            // On black it is itself; how much lighter it is on white shows through it.
            paint_bytes(canvas, r, r.with_outset((6.0, 6.0)), &mut l.content, l.at, skia_safe::Color::BLACK, |c| painter.paint_content(c, i, open(r)));
            paint_bytes(canvas, r, r.with_outset((6.0, 6.0)), &mut l.through, l.at, skia_safe::Color::WHITE, |c| painter.paint_content(c, i, open(r)));
            for row in rows(l.at, r) {
                l.through[row.clone()].iter_mut().zip(&l.content[row]).for_each(|(t, c)| *t = t.saturating_sub(*c));
            }
        }
        crate::paint::NO_GLASS.set(false);
    }

    /// Paints what is under the box, without what it holds, into the layer.
    fn paint_under(&self, canvas: &Canvas, l: &mut Layer, i: usize) {
        let images = |src: &str| self.image(src);
        let painter = self.painter_for(&images, Some(i), false);
        let ground = self.ground.get();
        let area = l.area();
        paint_bytes(canvas, &area, area.with_outset((6.0, 6.0)), &mut l.under, l.at, ground, |c| painter.paint(c));
    }

    /// The layer brought up to date, and the screen made from it where it changed:
    /// what slid, painted only where it came into view; what looks different in it.
    pub fn paint_layer(&mut self, canvas: &Canvas, screen: &mut [u8], w: i32, h: i32) {
        let Some(i) = self.layer_box() else { return };
        let Some(mut l) = self.layer.take() else { return };
        let area = l.area();
        let (aw, ah) = (l.at.2, l.at.3);
        let now = self.scrolled.get(&l.key).copied().unwrap_or(0.0);
        let mut parts = Vec::new();
        let slid = now != l.scrolled;
        if slid {
            let d = now - l.scrolled;
            let rows = d.abs() as i32;
            if d.fract() != 0.0 || rows >= ah {
                parts.push(area);
            } else {
                let row = (aw * 4) as usize;
                let (moved, by) = (((ah - rows) as usize) * row, rows as usize * row);
                if d > 0.0 {
                    l.content.copy_within(by..by + moved, 0);
                    l.through.copy_within(by..by + moved, 0);
                    parts.push(Rect::from_xywh(area.left, area.bottom - rows as f32, area.width(), rows as f32));
                } else {
                    l.content.copy_within(0..moved, by);
                    l.through.copy_within(0..moved, by);
                    parts.push(Rect::from_xywh(area.left, area.top, area.width(), rows as f32));
                }
            }
            l.scrolled = now;
        }
        parts.extend(l.dirty.drain(..).filter_map(|r| within(r.with_offset((0.0, -now)), area)));
        // At rest, all that is seen is painted again as the window paints it: Skia
        // shades some edges a little otherwise where they lie elsewhere, so what
        // slid there is near what is painted there, not the same.
        let settle = std::mem::take(&mut l.settle);
        if settle {
            parts = vec![area];
        }
        let parts: Vec<Rect> = merge(parts).into_iter().filter_map(|r| within(r, area)).collect();
        // Glass is painted as on the window: where any of it is painted again, all
        // of it; when what slid rests, all that is seen.
        let exact = self.exact_in(&l, &parts);
        if parts.is_empty() && exact.is_empty() {
            self.layer = Some(l);
            return;
        }
        let timing = std::env::var_os("FLIXUI_LAYERTIMES").is_some();
        let t = std::time::Instant::now();
        self.paint_content_in(canvas, &mut l, i, &parts, settle);
        self.paint_exact(canvas, &mut l, &exact, !settle);
        let painted = t.elapsed().as_secs_f64() * 1e3;
        let mut shown = if slid { vec![area] } else { parts.clone() };
        if !slid {
            shown.extend(exact.iter().map(|e| e.0));
        }
        for r in &shown {
            compose(&l, screen, w, h, r);
        }
        if timing {
            let px: f32 = parts.iter().chain(exact.iter().map(|e| &e.0)).map(|r| r.width() * r.height()).sum();
            eprintln!("    layer: {} parts, {} exact, {:.0} px painted {painted:.2} ms, composed {:.2} ms", parts.len(), exact.len(), px, t.elapsed().as_secs_f64() * 1e3 - painted);
        }
        self.layer = Some(l);
    }

}

/// Paints `cover`, a part of the window that holds `r`, on the window's canvas,
/// and takes the pixels of `r` into `out`, a picture of the place `at`. Whole
/// pixels both; what is around `r` is painted so that no edge of what is in it
/// is cut there, and what blurs what is behind it finds it. On the window's
/// canvas itself: Skia shades some edges a little otherwise on a canvas of
/// another size, as the window paints them.
fn paint_bytes(canvas: &Canvas, r: &Rect, cover: Rect, out: &mut [u8], at: (i32, i32, i32, i32), ground: skia_safe::Color, paint: impl Fn(&Canvas)) {
    let cover = Rect::from_ltrb(cover.left.floor().min(r.left), cover.top.floor().min(r.top), cover.right.ceil().max(r.right), cover.bottom.ceil().max(r.bottom));
    canvas.save();
    canvas.clip_rect(cover, skia_safe::ClipOp::Intersect, false);
    canvas.draw_color(ground, skia_safe::BlendMode::Src);
    paint(canvas);
    canvas.restore();
    let (left, top) = (r.left as i32, r.top as i32);
    let info = skia_safe::ImageInfo::new((r.width() as i32, r.height() as i32), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
    let from = (((top - at.1) * at.2 + (left - at.0)) * 4) as usize;
    let _ = canvas.read_pixels(&info, &mut out[from..], (at.2 * 4) as usize, (left, top));
}

/// Where the rows of `r`, a part of the window, are in the bytes of a picture of the place `at`.
fn rows(at: (i32, i32, i32, i32), r: &Rect) -> impl Iterator<Item = std::ops::Range<usize>> {
    let (left, right) = ((r.left as i32 - at.0).clamp(0, at.2), (r.right as i32 - at.0).clamp(0, at.2));
    let (top, bottom) = ((r.top as i32 - at.1).clamp(0, at.3), (r.bottom as i32 - at.1).clamp(0, at.3));
    (top..bottom).map(move |y| ((y * at.2 + left) * 4) as usize..((y * at.2 + right) * 4) as usize)
}

/// The screen within `r`: what the box holds laid over what is under it.
fn compose(l: &Layer, screen: &mut [u8], w: i32, h: i32, r: &Rect) {
    let Some(r) = within(*r, l.area()).and_then(|r| within(r, Rect::from_wh(w as f32, h as f32))) else { return };
    if screen.len() < (w * h * 4) as usize {
        return;
    }
    for (to, from) in rows((0, 0, w, h), &r).zip(rows(l.at, &r)) {
        let (content, through, under) = (&l.content[from.clone()], &l.through[from.clone()], &l.under[from]);
        for (((s, c), t), u) in screen[to].iter_mut().zip(content).zip(through).zip(under) {
            // Divided by 255, rounded, without a division.
            let x = *t as u32 * *u as u32 + 128;
            *s = (*c as u32 + ((x + (x >> 8)) >> 8)).min(255) as u8;
        }
    }
}
