//! Paints the laid out boxes as the browser paints them: backgrounds with their
//! gradients, borders, shadows, filters, masks, words and icons, layer by layer.
use crate::layout::{Boxes, Item};
use crate::style::{Style, Tree};
use crate::text::{sk_color, Fonts, Piece};
use crate::values::{BoxKind, Color, Filter, Image, Layer, Length, RadialSize, Shadow, Stop, Transform};
use skia_safe::gradient::{interpolation::InPremul, shaders, Colors, Gradient, Interpolation};
use skia_safe::{canvas::SaveLayerRec, PathDirection, color_filters, image_filters, BlendMode, BlurStyle, Canvas, ClipOp, Color4f, ColorMatrix, Matrix, MaskFilter, Paint, PaintStyle, Path, PathMeasure, Point, RRect, Rect, Shader, TileMode, Vector};
use std::collections::HashMap;

thread_local! {
    /// How long each element took to paint, with what is in it, while it is measured.
    pub static PROFILE: std::cell::RefCell<Option<Vec<(f64, usize)>>> = const { std::cell::RefCell::new(None) };
    /// How many layers of the painter's own are open: glass in one blurs what that
    /// layer holds, which only Skia can read.
    static LAYERED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// Glass blurs nothing now: what it shows is painted again whole right after.
    pub(crate) static NO_GLASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct Painter<'a> {
    pub tree: &'a Tree,
    pub boxes: &'a Boxes,
    pub fonts: &'a Fonts,
    pub scale: f32,
    /// How far each box that scrolls has scrolled, by its element's key.
    pub scrolled: &'a HashMap<u64, f32>,
    pub images: &'a dyn Fn(&str) -> Option<skia_safe::Image>,
    /// Paragraphs that were painted, so that only these are kept.
    pub used: std::cell::RefCell<std::collections::HashSet<u64>>,
    /// What each box covers with all in it, once worked out.
    pub covers: std::cell::RefCell<HashMap<usize, Rect>>,
    /// What was painted before and is the same, kept as pictures.
    pub keep: Option<&'a crate::keep::Keep>,
    /// The field typed in: its chosen words and its caret.
    pub edit: Option<crate::scene::EditMark>,
    /// A box that scrolls whose content is not painted: what is under it, for
    /// its content kept as a picture of its own to slide over it.
    pub skip: Option<usize>,
}

fn premul() -> Interpolation {
    Interpolation { in_premul: InPremul::Yes, ..Default::default() }
}

fn c4(c: Color) -> Color4f {
    Color4f::new(c.r / 255.0, c.g / 255.0, c.b / 255.0, c.a)
}

impl Painter<'_> {
    pub fn paint(&self, canvas: &Canvas) {
        self.item(canvas, self.boxes.root);
    }

    fn style(&self, item: &Item) -> &Style {
        &self.tree.nodes[item.node].style
    }

    fn len(&self, l: Length, of: f32, em: f32) -> f32 {
        match l {
            Length::Percent(p) => of * p / 100.0,
            Length::Mixed(v, p) => v * self.scale + of * p / 100.0,
            Length::Em(e) => e * em * self.scale,
            Length::Px(v) => v * self.scale,
            Length::Auto | Length::MaxContent | Length::MinContent | Length::FitContent => 0.0,
        }
    }

    /// How far the largest curve of the corners reaches in, with a pixel for its edge.
    fn corner(&self, item: &Item, s: &Style) -> f32 {
        self.radii(s, item.rect).iter().map(|v| v.x.max(v.y)).fold(0.0, f32::max) + 1.0
    }

    /// The radii of the corners, made smaller together where they would meet.
    fn radii(&self, s: &Style, r: Rect) -> [Vector; 4] {
        let mut v = s.radius.map(|l| {
            let x = self.len(l, r.width(), s.font_size);
            let y = self.len(l, r.height(), s.font_size);
            Vector::new(x, y)
        });
        let mut f = 1.0f32;
        let sides = [(v[0].x + v[1].x, r.width()), (v[3].x + v[2].x, r.width()), (v[0].y + v[3].y, r.height()), (v[1].y + v[2].y, r.height())];
        for (sum, room) in sides {
            if sum > room && sum > 0.0 {
                f = f.min(room / sum);
            }
        }
        if f < 1.0 {
            for c in &mut v {
                *c = Vector::new(c.x * f, c.y * f);
            }
        }
        v
    }

    fn rrect(&self, r: Rect, radii: &[Vector; 4]) -> RRect {
        RRect::new_rect_radii(r, radii)
    }

    /// The box made smaller by these widths, with its corners as CSS makes them.
    /// A box inside an item's border box, `by` in from each side: each of its edges
    /// snapped to a whole pixel on its own, from where the layout put the item, as
    /// Chromium snaps the boxes it clips and paints to; the corners rounded as they were.
    fn inner_of(&self, item: &Item, radii: &[Vector; 4], by: [f32; 4]) -> RRect {
        let (e, r) = (item.exact, item.rect);
        let (dx, dy) = (r.left - e.left.round(), r.top - e.top.round());
        let inner = Rect::from_ltrb((e.left + by[3]).round() + dx, (e.top + by[0]).round() + dy, (e.right - by[1]).round() + dx, (e.bottom - by[2]).round() + dy);
        let shrink = |v: Vector, dx: f32, dy: f32| Vector::new((v.x - dx).max(0.0), (v.y - dy).max(0.0));
        let radii = [shrink(radii[0], by[3], by[0]), shrink(radii[1], by[1], by[0]), shrink(radii[2], by[1], by[2]), shrink(radii[3], by[3], by[2])];
        RRect::new_rect_radii(inner, &radii)
    }

    fn item(&self, canvas: &Canvas, i: usize) {
        // Not painted where nothing of it can be seen.
        if let Some(seen) = canvas.local_clip_bounds() {
            if !self.outer(i).intersects(seen) {
                return;
            }
        }
        let item = &self.boxes.items[i];
        let s = self.style(item);
        // Not seen at all, with all in it.
        if !item.anonymous && s.opacity <= 0.0 {
            return;
        }
        // What is filtered or masked is painted in a layer of its own, which costs:
        // while it stays as it is, it is copied.
        if let Some(keep) = self.keep {
            if !item.anonymous && (!s.filters.is_empty() || !s.mask.is_empty()) && !self.glass_within(i) {
                let bounds = self.outer(i).with_outset((2.0, 2.0));
                if keep.lay(canvas, self.tree, i, item.node, true, bounds, |c| self.item_here(c, i)) {
                    return;
                }
            }
        }
        self.item_here(canvas, i);
    }

    /// Whether glass is in it: glass blurs what is under it, which is not in a picture of its own.
    fn glass_within(&self, i: usize) -> bool {
        let item = &self.boxes.items[i];
        if !item.anonymous && !self.style(item).backdrop.is_empty() {
            return true;
        }
        let rooms = item.text.as_ref().map(|t| t.rooms.as_slice()).unwrap_or_default();
        item.kids.iter().chain(rooms).any(|&k| self.glass_within(k))
    }

    /// Whether what an element paints of itself costs enough to keep it: shadows
    /// that are blurred, gradients and pictures, icons.
    fn costly(&self, item: &Item, s: &Style) -> bool {
        s.shadows.iter().any(|sh| sh.blur > 0.0) || !s.background.is_empty() || self.tree.nodes[item.node].svg().is_some()
    }

    /// Where an element paints itself: its box and its shadows outside.
    fn own_bounds(&self, item: &Item, s: &Style) -> Rect {
        let mut r = item.rect;
        for sh in s.shadows.iter().filter(|sh| !sh.inset) {
            let out = (sh.blur * 1.5 + sh.spread.max(0.0)) * self.scale;
            r.join(Rect::from_ltrb(item.rect.left + sh.x * self.scale - out, item.rect.top + sh.y * self.scale - out, item.rect.right + sh.x * self.scale + out, item.rect.bottom + sh.y * self.scale + out));
        }
        r.with_outset((2.0, 2.0))
    }

    fn item_here(&self, canvas: &Canvas, i: usize) {
        let item = &self.boxes.items[i];
        let s = self.style(item);
        if !item.anonymous && s.mask_exclude && !s.mask.is_empty() && s.outline.is_none() && s.filters.is_empty() && s.backdrop.is_empty() && self.placement(item, s).is_none() {
            // Only the ring shows: painted a strip at a time, so that its layers
            // are as large as the ring and not the whole box.
            let seen = canvas.local_clip_bounds();
            for strip in strips(item, self.corner(item, s)) {
                if seen.is_some_and(|seen| !strip.intersects(seen)) {
                    continue;
                }
                canvas.save();
                canvas.clip_rect(strip, ClipOp::Intersect, false);
                self.item_timed(canvas, i);
                canvas.restore();
            }
            return;
        }
        self.item_timed(canvas, i);
    }

    fn item_timed(&self, canvas: &Canvas, i: usize) {
        if PROFILE.with(|p| p.borrow().is_some()) {
            let started = std::time::Instant::now();
            self.item_now(canvas, i);
            let took = started.elapsed().as_secs_f64() * 1e3;
            PROFILE.with(|p| p.borrow_mut().as_mut().map(|v| v.push((took, i))));
            return;
        }
        self.item_now(canvas, i);
    }

    fn item_now(&self, canvas: &Canvas, i: usize) {
        let item = &self.boxes.items[i];
        let s = self.style(item);
        if s.hidden && item.kids.is_empty() && item.text.is_none() {
            return;
        }
        let node = &self.tree.nodes[item.node];
        let r = item.rect;
        let mut layers = 0;
        canvas.save();
        // Transformed, or along a path: where it is painted.
        if let Some(m) = self.placement(item, s) {
            canvas.concat(&m);
        }
        let stacking = !item.anonymous && (s.opacity < 1.0 || !s.filters.is_empty() || !s.mask.is_empty() || !s.backdrop.is_empty());
        if stacking {
            // The glass behind first: it blurs what is already painted.
            if !s.backdrop.is_empty() {
                let radii = self.radii(s, r);
                canvas.save();
                canvas.clip_rrect(self.rrect(r, &radii), ClipOp::Intersect, true);
                if NO_GLASS.get() || quick_glass(canvas, r, &s.backdrop, self.scale) {
                } else if let Some(filter) = self.filter_chain(&s.backdrop, true) {
                    canvas.save_layer(&SaveLayerRec::default().backdrop(&filter).bounds(&r));
                    canvas.restore();
                }
                canvas.restore();
            }
            let mut paint = Paint::default();
            if s.opacity < 1.0 {
                paint.set_alpha_f(s.opacity);
            }
            if let Some(f) = self.filter_chain(&s.filters, false) {
                paint.set_image_filter(f);
            }
            // As large as what it holds and its shadows, not the whole window.
            let bounds = self.extent(i).with_outset(self.filter_outset(&s.filters));
            canvas.save_layer(&SaveLayerRec::default().paint(&paint).bounds(&bounds));
            layers += 1;
            LAYERED.set(LAYERED.get() + 1);
        }
        if !s.hidden && !item.anonymous && self.tree.nodes[item.node].el.tag == "select" {
            // Painted with the box: a choice's arrow, which the browser draws at its end.
            self.decorate_select(canvas, item, s);
        } else if !s.hidden && !item.anonymous {
            let kept = self.keep.is_some_and(|keep| self.costly(item, s) && keep.lay(canvas, self.tree, i, item.node, false, self.own_bounds(item, s), |c| self.decorate(c, item, s)));
            if !kept {
                self.decorate(canvas, item, s);
            }
        }
        // Words and inline boxes; in the field typed in, the words chosen and the caret.
        let mark = self.edit.filter(|m| m.node == item.node);
        if let (Some(m), Some(text)) = (mark, &item.text) {
            self.chosen(canvas, item, text, m, false);
        }
        if let Some(text) = &item.text {
            self.words(canvas, item, text);
            if let Some(m) = mark {
                self.chosen(canvas, item, text, m, true);
            }
            for &room in &text.rooms {
                self.item(canvas, room);
            }
        }
        if let Some(m) = mark.filter(|m| if m.empty { !item.anonymous } else { item.text.is_some() }) {
            self.caret(canvas, item, m);
        }
        // Children, in the order of their layers: those that are placed come last.
        let clip = !item.anonymous && (s.overflow.0.clips() || s.overflow.1.clips());
        if clip {
            let radii = self.radii(s, r);
            let inner = self.inner_of(item, &radii, item.border);
            canvas.save();
            canvas.clip_rrect(inner, ClipOp::Intersect, true);
        }
        let scroll = self.scrolled.get(&node.key).copied().unwrap_or(0.0);
        if scroll != 0.0 {
            canvas.save();
            canvas.translate((0.0, -scroll));
        }
        if self.skip != Some(i) {
            for k in self.order(i) {
                self.item(canvas, k);
            }
        }
        if scroll != 0.0 {
            canvas.restore();
        }
        if clip {
            canvas.restore();
        }
        if let Some(color) = s.bar.filter(|_| !item.anonymous) {
            self.bar(canvas, item, s, color, scroll);
        }
        // The mask cuts the whole layer.
        if stacking && !s.mask.is_empty() {
            self.mask(canvas, item, s);
        }
        for _ in 0..layers {
            canvas.restore();
            LAYERED.set(LAYERED.get() - 1);
        }
        // The ring of keyboard focus.
        if let (false, Some((w, color, offset))) = (item.anonymous, s.outline) {
            let mut p = Paint::default();
            p.set_anti_alias(true);
            p.set_style(PaintStyle::Stroke);
            // As Chromium keeps them: the width in whole pixels, at least one, as a border's;
            // the offset in whole pixels, cut down.
            let wide = if w * self.scale < 1.0 { 1.0 } else { (w * self.scale).floor() };
            let away = (offset * self.scale).trunc();
            p.set_stroke_width(wide);
            p.set_color(sk_color(color));
            let grow = away + wide / 2.0;
            let radii = self.radii(s, r);
            let rr = self.rrect(r, &radii).with_outset((grow, grow));
            canvas.draw_rrect(rr, &p);
        }
        canvas.restore();
    }

    /// The children of a box in the order they are painted: those in the flow
    /// first; then by z-index: below zero, zero and auto in their order, above.
    pub(crate) fn order(&self, i: usize) -> Vec<usize> {
        let item = &self.boxes.items[i];
        let s = self.style(item);
        let mut order: Vec<(i32, usize, usize)> = item
            .kids
            .iter()
            .enumerate()
            .map(|(n, &k)| {
                let ks = self.style(&self.boxes.items[k]);
                let layer = if self.boxes.items[k].anonymous { None } else { ks.layer(s.lays_out_items()) };
                (layer.map_or(-1, |z| if z < 0 { (i32::MIN / 2).saturating_add(z) } else { z.saturating_mul(2).saturating_add(i32::from(z > 0)) }), n, k)
            })
            .collect();
        order.sort();
        order.into_iter().map(|(_, _, k)| k).collect()
    }

    /// Only what a box that scrolls holds, as it paints it: cut to within its
    /// border and moved by how far it is scrolled. The canvas is the window's
    /// as nothing that holds it is moved, faded or filtered.
    /// `open`: how far up and down beyond its edges, when its corners are square,
    /// for a part painted to slide in: no edge of what it holds is cut where it
    /// will be seen.
    pub(crate) fn paint_content(&self, canvas: &Canvas, i: usize, open: f32) {
        let item = &self.boxes.items[i];
        let s = self.style(item);
        let radii = self.radii(s, item.rect);
        let mut inner = self.inner_of(item, &radii, item.border);
        if open > 0.0 && inner.is_rect() {
            inner = RRect::new_rect(inner.rect().with_outset((0.0, open)));
        }
        canvas.save();
        canvas.clip_rrect(inner, ClipOp::Intersect, true);
        canvas.translate((0.0, -self.scrolled.get(&self.tree.nodes[item.node].key).copied().unwrap_or(0.0)));
        for k in self.order(i) {
            self.item(canvas, k);
        }
        canvas.restore();
    }

    /// The box within which a box that scrolls shows what it holds.
    /// The thin bar of a box that scrolls: an arrow at each end, and between them where it is.
    fn bar(&self, canvas: &Canvas, item: &Item, s: &Style, color: Color, scroll: f32) {
        let Some((r, thumb)) = crate::scene::bar_of(item, s, self.scale, scroll) else { return };
        let k = self.scale;
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_color4f(c4(color), None);
        canvas.draw_rrect(RRect::new_rect_xy(thumb, thumb.width() / 2.0, thumb.width() / 2.0), &p);
        let x = r.center_x();
        for (tip, base) in [(r.top + 3.7 * k, r.top + 8.6 * k), (r.bottom - 3.7 * k, r.bottom - 8.6 * k)] {
            canvas.draw_path(&Path::polygon(&[Point::new(x, tip), Point::new(x + 2.9 * k, base), Point::new(x - 2.9 * k, base)], true, None, None), &p);
        }
    }

    pub(crate) fn content_clip(&self, i: usize) -> RRect {
        let item = &self.boxes.items[i];
        let s = self.style(item);
        let radii = self.radii(s, item.rect);
        self.inner_of(item, &radii, item.border)
    }

    /// Whether anything is painted over `area` after all that `target` holds:
    /// what lies on it, or the mask or ring of what holds it.
    pub(crate) fn paints_over(&self, target: usize, area: Rect) -> bool {
        fn walk(p: &Painter, i: usize, target: usize, area: Rect, after: &mut bool) -> bool {
            let item = &p.boxes.items[i];
            let s = p.style(item);
            if !item.anonymous && s.opacity <= 0.0 {
                return false;
            }
            if i == target {
                *after = true;
                return false;
            }
            if !p.outer(i).intersects(area) {
                return false;
            }
            if *after {
                return true;
            }
            for k in p.order(i) {
                if walk(p, k, target, area, after) {
                    return true;
                }
            }
            // Painted after what it holds.
            *after && !item.anonymous && (!s.mask.is_empty() || s.outline.is_some())
        }
        walk(self, self.boxes.root, target, area, &mut false)
    }

    /// Whether the glass in a box that scrolls blurs only what that box holds
    /// as it does when all is painted: it lies on something of it that is
    /// painted whole and opaque, or within a layer of it of its own.
    pub(crate) fn glass_alone(&self, target: usize) -> bool {
        fn walk(p: &Painter, i: usize, held: &mut Vec<usize>) -> bool {
            let item = &p.boxes.items[i];
            let s = p.style(item);
            if !item.anonymous && !s.backdrop.is_empty() {
                let fits = held.iter().any(|&a| {
                    let at = &p.boxes.items[a];
                    let s = p.style(at);
                    !s.filters.is_empty() || !s.mask.is_empty() || s.opacity < 1.0 || (s.background_color.a >= 1.0 && s.background_clip == BoxKind::Border && p.placement(at, s).is_none() && p.rrect(at.rect, &p.radii(s, at.rect)).contains(item.rect))
                });
                if !fits {
                    return false;
                }
            }
            held.push(i);
            let rooms = item.text.as_ref().map(|t| t.rooms.clone()).unwrap_or_default();
            let ok = item.kids.iter().chain(&rooms).all(|&k| walk(p, k, held));
            held.pop();
            ok
        }
        let item = &self.boxes.items[target];
        let rooms = item.text.as_ref().map(|t| t.rooms.clone()).unwrap_or_default();
        item.kids.iter().chain(&rooms).all(|&k| walk(self, k, &mut Vec::new()))
    }

    /// Shadows, the background and the border of a box.
    /// A <select>'s box, and its arrow as Chromium draws it at the end: measured on Edge,
    /// a right angle 9.1 px across, its corner 10.1 px in from the outer edge, its lines 2.3 px.
    fn decorate_select(&self, canvas: &Canvas, item: &Item, s: &Style) {
        self.decorate(canvas, item, s);
        // As Chromium places it: in whole pixels, in the middle of 15 px within the border; its
        // line is as thin at every scale.
        let (r, k) = (item.rect, self.scale);
        let (size, room) = (8.0 * k, 15.0 * k);
        let left = if s.rtl { r.left + item.border[3].floor() + (room - size) / 2.0 } else { r.right - item.border[1].floor() - (room + size) / 2.0 }.floor();
        let top = r.top + (r.height() / 2.0).floor() - (size / 4.0).floor();
        let path = Path::polygon(&[Point::new(left, top), Point::new(left + size / 2.0, top + size / 2.0), Point::new(left + size, top)], false, None, None);
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_style(PaintStyle::Stroke);
        p.set_stroke_width(1.75);
        p.set_stroke_join(skia_safe::PaintJoin::Bevel);
        p.set_color4f(c4(s.color), None);
        canvas.draw_path(&path, &p);
    }

    fn decorate(&self, canvas: &Canvas, item: &Item, s: &Style) {
        let r = item.rect;
        if r.is_empty() {
            return;
        }
        let radii = self.radii(s, r);
        let outer = self.rrect(r, &radii);
        // Shadows outside, the last of the list at the bottom; never under the box itself.
        for sh in s.shadows.iter().rev().filter(|sh| !sh.inset) {
            self.outer_shadow(canvas, &outer, sh);
        }
        // The background, under the border, from the bottom layer up.
        if s.background_clip != BoxKind::Text {
            let clip_to = |kind: BoxKind| match kind {
                BoxKind::Border | BoxKind::Text => outer,
                BoxKind::Padding => self.inner_of(item, &radii, item.border),
                BoxKind::Content => {
                    let by = [item.border[0] + item.padding[0], item.border[1] + item.padding[1], item.border[2] + item.padding[2], item.border[3] + item.padding[3]];
                    self.inner_of(item, &radii, by)
                }
            };
            if s.background_color.a > 0.0 {
                let mut p = Paint::default();
                p.set_anti_alias(true);
                p.set_color4f(c4(s.background_color), None);
                canvas.draw_rrect(clip_to(s.background_clip), &p);
            }
            // A picture is laid out over the padding box and repeats from there, as
            // background-origin and background-repeat are at first: under the border
            // of a gradient, its other end shows.
            let b = item.border;
            let tile = Rect::from_ltrb(r.left + b[3], r.top + b[0], r.right - b[1], r.bottom - b[2]);
            let bordered = b.iter().any(|&w| w > 0.0) && !tile.is_empty();
            for layer in s.background.iter().rev() {
                let shader = if bordered { self.tiled(&layer.image, tile, s) } else { self.shader(&layer.image, r, s) };
                if let Some(shader) = shader {
                    let mut p = Paint::default();
                    p.set_anti_alias(true);
                    p.set_dither(true);
                    p.set_shader(shader);
                    canvas.draw_rrect(clip_to(if s.background_clip == BoxKind::Border { layer.clip } else { s.background_clip }), &p);
                }
            }
        }
        // Shadows inside, over the background.
        for sh in s.shadows.iter().rev().filter(|sh| sh.inset) {
            self.inner_shadow(canvas, &outer, item, &radii, sh);
        }
        // The border: the space between the outer and the inner edge.
        if item.border.iter().any(|&b| b > 0.0) {
            let inner = self.inner_of(item, &radii, item.border);
            let same = s.border_color.iter().all(|c| *c == s.border_color[0]);
            if same {
                if s.border_color[0].a > 0.0 {
                    let mut p = Paint::default();
                    p.set_anti_alias(true);
                    p.set_color4f(c4(s.border_color[0]), None);
                    canvas.draw_drrect(outer, inner, &p);
                }
            } else {
                // Each side in its color, cut at the corners.
                let (o, i) = (r, inner.rect());
                let sides = [
                    [Point::new(o.left, o.top), Point::new(o.right, o.top), Point::new(i.right, i.top), Point::new(i.left, i.top)],
                    [Point::new(o.right, o.top), Point::new(o.right, o.bottom), Point::new(i.right, i.bottom), Point::new(i.right, i.top)],
                    [Point::new(o.right, o.bottom), Point::new(o.left, o.bottom), Point::new(i.left, i.bottom), Point::new(i.right, i.bottom)],
                    [Point::new(o.left, o.bottom), Point::new(o.left, o.top), Point::new(i.left, i.top), Point::new(i.left, i.bottom)],
                ];
                for (side, points) in sides.iter().enumerate() {
                    if item.border[side] <= 0.0 || s.border_color[side].a <= 0.0 {
                        continue;
                    }
                    canvas.save();
                    canvas.clip_path(&Path::polygon(points, true, None, None), ClipOp::Intersect, false);
                    let mut p = Paint::default();
                    p.set_anti_alias(true);
                    p.set_color4f(c4(s.border_color[side]), None);
                    canvas.draw_drrect(outer, inner, &p);
                    canvas.restore();
                }
            }
        }
        // An icon fills its box with its shapes.
        if let Some(svg) = self.tree.nodes[item.node].svg() {
            self.icon(canvas, item, s, svg);
        }
        if let Some(src) = self.tree.nodes[item.node].el.get("src").filter(|_| self.tree.nodes[item.node].el.tag == "img" || self.tree.nodes[item.node].el.tag == "canvas") {
            if let Some(image) = (self.images)(src) {
                let mut p = Paint::default();
                p.set_anti_alias(true);
                let inner = self.inner_of(item, &radii, [item.border[0] + item.padding[0], item.border[1] + item.padding[1], item.border[2] + item.padding[2], item.border[3] + item.padding[3]]);
                canvas.save();
                canvas.clip_rrect(outer, ClipOp::Intersect, true);
                // Covering its box: the middle of the picture, as much as has the box's shape.
                let mut dest = *inner.rect();
                if s.contain {
                    let (iw, ih) = (image.width() as f32, image.height() as f32);
                    let k = (dest.width() / iw).min(dest.height() / ih).min(self.scale.max(1.0));
                    let (cx, cy) = (dest.center_x(), dest.center_y());
                    dest = Rect::from_xywh((cx - iw * k / 2.0).round(), (cy - ih * k / 2.0).round(), iw * k, ih * k);
                }
                let from = if s.cover && dest.width() > 0.0 && dest.height() > 0.0 {
                    let (iw, ih) = (image.width() as f32, image.height() as f32);
                    let k = (dest.width() / iw).max(dest.height() / ih);
                    let (w, h) = (dest.width() / k, dest.height() / k);
                    Some(Rect::from_xywh((iw - w) / 2.0, (ih - h) / 2.0, w, h))
                } else {
                    None
                };
                // As Chromium draws a picture made smaller: from the smallest of its halved
                // copies that is still as large as the box, smoothed; so down to half its
                // size, straight from its own pixels, as sharp as there. A canvas, always so.
                let part = from.unwrap_or_else(|| Rect::from_wh(image.width() as f32, image.height() as f32));
                let smaller = (dest.width() / part.width().max(1.0)).min(dest.height() / part.height().max(1.0));
                let mipmaps = if self.tree.nodes[item.node].el.tag == "canvas" || smaller >= 0.5 { skia_safe::MipmapMode::None } else { skia_safe::MipmapMode::Nearest };
                // A canvas as the browser places it: all of it, over its box, its edges on whole pixels.
                let (from, dest) = if from.is_some() && self.tree.nodes[item.node].el.tag == "canvas" {
                    let (e, iw, ih) = (item.exact, image.width() as f32, image.height() as f32);
                    let k = (e.width() / iw).max(e.height() / ih);
                    let (x, y) = (e.left + (e.width() - iw * k) / 2.0, e.top + (e.height() - ih * k) / 2.0);
                    (None, Rect::from_ltrb(x.round(), y.round(), (x + iw * k).round(), (y + ih * k).round()))
                } else {
                    (from, dest)
                };
                canvas.draw_image_rect_with_sampling_options(&image, from.as_ref().map(|r| (r, skia_safe::canvas::SrcRectConstraint::Fast)), dest, skia_safe::SamplingOptions::new(skia_safe::FilterMode::Linear, mipmaps), &p);
                canvas.restore();
            }
        }
    }

    /// The top of a box of words, to paint them from. Those in a number field are put from where its
    /// box is painted, on a whole pixel, as what scrolls in the browser.
    fn words_top(&self, item: &Item) -> f32 {
        let node = &self.tree.nodes[item.node];
        let field = node.parent.filter(|_| node.el.get("pseudo") == Some("-internal-inner-editor")).filter(|&p| self.tree.nodes[p].el.get("type") == Some("number")).and_then(|p| self.boxes.of.get(&p));
        field.map_or(item.exact.top, |&f| item.exact.top - self.boxes.items[f].exact.top + self.boxes.items[f].rect.top)
    }

    fn outer_shadow(&self, canvas: &Canvas, outer: &RRect, sh: &Shadow) {
        if sh.color.a <= 0.0 {
            return;
        }
        let spread = sh.spread * self.scale;
        let shape = outer.with_outset((spread, spread)).with_offset((sh.x * self.scale, sh.y * self.scale));
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_color4f(c4(sh.color), None);
        if sh.blur > 0.0 {
            p.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sh.blur * self.scale / 2.0, false));
        }
        canvas.save();
        canvas.clip_rrect(*outer, ClipOp::Difference, true);
        canvas.draw_rrect(shape, &p);
        canvas.restore();
    }

    fn inner_shadow(&self, canvas: &Canvas, outer: &RRect, item: &Item, radii: &[Vector; 4], sh: &Shadow) {
        if sh.color.a <= 0.0 {
            return;
        }
        let padding = self.inner_of(item, radii, item.border);
        let spread = sh.spread * self.scale;
        let hole = padding.with_inset((spread, spread)).with_offset((sh.x * self.scale, sh.y * self.scale));
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_color4f(c4(sh.color), None);
        if sh.blur > 0.0 {
            p.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sh.blur * self.scale / 2.0, false));
        }
        canvas.save();
        canvas.clip_rrect(padding, ClipOp::Intersect, true);
        let big = outer.rect().with_outset((sh.blur * self.scale * 2.0 + 50.0, sh.blur * self.scale * 2.0 + 50.0));
        canvas.draw_drrect(RRect::new_rect(big), hole, &p);
        canvas.restore();
    }

    /// A gradient for a box, its lengths in pixels of the screen.
    fn shader(&self, image: &Image, r: Rect, s: &Style) -> Option<Shader> {
        self.shader_in(image, r, s, false)
    }

    /// A picture laid over `tile` and repeated around it. A linear gradient repeats
    /// along its line, which for one that goes straight down or across is the same.
    fn tiled(&self, image: &Image, tile: Rect, s: &Style) -> Option<Shader> {
        // Along a side, repeating the gradient is repeating the tile; at a slant it is not.
        if let Image::Linear { repeating: false, angle, .. } = image {
            if angle.rem_euclid(90.0) < 1e-3 {
                return self.shader_in(image, tile, s, true);
            }
        }
        let shader = self.shader(image, tile, s)?;
        // Recorded from its own corner: the picture repeats from where it begins, at 0, 0.
        let local = Rect::from_wh(tile.width(), tile.height());
        let mut recorder = skia_safe::PictureRecorder::new();
        let canvas = recorder.begin_recording(local, false);
        canvas.translate((-tile.left, -tile.top));
        let mut p = Paint::default();
        p.set_dither(true);
        p.set_shader(shader);
        canvas.draw_rect(tile, &p);
        let picture = recorder.finish_recording_as_picture(Some(&local))?;
        Some(picture.to_shader((TileMode::Repeat, TileMode::Repeat), skia_safe::FilterMode::Nearest, Some(&Matrix::translate((tile.left, tile.top))), Some(&local)))
    }

    /// A gradient for a box; `wrap` repeats one that would otherwise end at its last color.
    fn shader_in(&self, image: &Image, r: Rect, s: &Style, wrap: bool) -> Option<Shader> {
        let em = s.font_size;
        match image {
            Image::Linear { angle, stops, repeating } => {
                let a = angle.to_radians();
                let (w, h) = (r.width(), r.height());
                let length = (w * a.sin()).abs() + (h * a.cos()).abs();
                let (dx, dy) = (a.sin() * length / 2.0, -a.cos() * length / 2.0);
                let (cx, cy) = (r.center_x(), r.center_y());
                let (colors, places) = self.stops(stops, length, em, *repeating);
                let tile = if *repeating || wrap { TileMode::Repeat } else { TileMode::Clamp };
                shaders::linear_gradient(((cx - dx, cy - dy), (cx + dx, cy + dy)), &Gradient::new(Colors::new(&colors, Some(&places), tile, None), premul()), None)
            }
            Image::Radial { circle, size, at, stops, repeating } => {
                let (cx, cy) = (r.left + self.len(at.0, r.width(), em), r.top + self.len(at.1, r.height(), em));
                let (dl, dr, dt, db) = ((cx - r.left).abs(), (r.right - cx).abs(), (cy - r.top).abs(), (r.bottom - cy).abs());
                let (rx, ry) = match size {
                    RadialSize::Explicit(x, y) => (self.len(*x, r.width(), em), self.len(*y, r.height(), em)),
                    RadialSize::ClosestSide => (dl.min(dr), dt.min(db)),
                    RadialSize::FarthestSide => (dl.max(dr), dt.max(db)),
                    RadialSize::ClosestCorner | RadialSize::FarthestCorner => {
                        let (x, y) = if matches!(size, RadialSize::FarthestCorner) { (dl.max(dr), dt.max(db)) } else { (dl.min(dr), dt.min(db)) };
                        if *circle {
                            let d = (x * x + y * y).sqrt();
                            (d, d)
                        } else {
                            (x * std::f32::consts::SQRT_2, y * std::f32::consts::SQRT_2)
                        }
                    }
                };
                let (rx, ry) = if *circle && !matches!(size, RadialSize::Explicit(..)) { let m = rx.max(ry); (m, m) } else { (rx, ry) };
                if rx <= 0.0 || ry <= 0.0 {
                    return None;
                }
                let (colors, places) = self.stops(stops, rx, em, *repeating);
                let tile = if *repeating { TileMode::Repeat } else { TileMode::Clamp };
                let m = Matrix::scale_translate((1.0, ry / rx), (0.0, cy - cy * ry / rx));
                shaders::radial_gradient(((cx, cy), rx), &Gradient::new(Colors::new(&colors, Some(&places), tile, None), premul()), Some(&m))
            }
            Image::Conic { from, at, stops, repeating } => {
                let (cx, cy) = (r.left + self.len(at.0, r.width(), em), r.top + self.len(at.1, r.height(), em));
                let (colors, places) = self.stops(stops, 360.0, em, *repeating);
                // CSS starts at the top and goes clockwise; Skia starts on the right.
                let m = Matrix::rotate_deg_pivot(from - 90.0, (cx, cy));
                let tile = if *repeating { TileMode::Repeat } else { TileMode::Clamp };
                // One that repeats: its stops fill 0 to 1, which is only from the first to the last.
                let turn = |s: &Stop| s.at.map(|l| if let Length::Percent(p) = l { p * 3.6 } else { self.len(l, 360.0, em) });
                let ends = if *repeating { (turn(&stops[0]).unwrap_or(0.0), stops.last().and_then(turn).unwrap_or(360.0)) } else { (0.0, 360.0) };
                shaders::sweep_gradient((cx, cy), ends, &Gradient::new(Colors::new(&colors, Some(&places), tile, None), premul()), Some(&m))
            }
            Image::Url(src) => {
                let image = (self.images)(src)?;
                let m = Matrix::scale_translate((r.width() / image.width() as f32, r.height() / image.height() as f32), (r.left, r.top));
                image.to_shader((TileMode::Clamp, TileMode::Clamp), skia_safe::SamplingOptions::default(), Some(&m))
            }
        }
    }

    /// Colors and their places from 0 to 1, as CSS spreads them out.
    fn stops(&self, stops: &[Stop], length: f32, em: f32, repeating: bool) -> (Vec<Color4f>, Vec<f32>) {
        let n = stops.len();
        let mut at: Vec<Option<f32>> = stops
            .iter()
            .map(|s| {
                s.at.map(|l| match l {
                    Length::Percent(p) => p / 100.0,
                    other => self.len(other, length, em) / length.max(1e-6),
                })
            })
            .collect();
        if at[0].is_none() {
            at[0] = Some(0.0);
        }
        if at[n - 1].is_none() {
            at[n - 1] = Some(1.0);
        }
        // No stop before one that came earlier.
        let mut most = f32::MIN;
        for a in at.iter_mut().flatten() {
            most = most.max(*a);
            *a = most;
        }
        // Those without a place are spread evenly between their neighbors.
        let mut i = 0;
        while i < n {
            if at[i].is_none() {
                let start = i - 1;
                let mut end = i;
                while at[end].is_none() {
                    end += 1;
                }
                let (a, b) = (at[start].unwrap(), at[end].unwrap());
                for k in start + 1..end {
                    at[k] = Some(a + (b - a) * (k - start) as f32 / (end - start) as f32);
                }
                i = end;
            }
            i += 1;
        }
        let mut places: Vec<f32> = at.into_iter().map(|a| a.unwrap()).collect();
        let mut colors: Vec<Color4f> = stops.iter().map(|s| c4(s.color)).collect();
        if repeating {
            let (first, last) = (places[0], places[n - 1]);
            let span = (last - first).max(1e-6);
            places = places.iter().map(|p| (p - first) / span).collect();
        } else if places[0] > 0.0 || places[n - 1] < 1.0 || places.iter().any(|p| *p < 0.0 || *p > 1.0) {
            // Skia wants 0 to 1: the colors past the ends are fixed at the ends.
            let (lo, hi) = (places[0].min(0.0), places[n - 1].max(1.0));
            let span = hi - lo;
            let sample = |t: f32| -> Color4f {
                if t <= places[0] {
                    return colors[0];
                }
                if t >= places[n - 1] {
                    return colors[n - 1];
                }
                let k = places.windows(2).position(|w| t >= w[0] && t <= w[1]).unwrap_or(0);
                let f = if places[k + 1] > places[k] { (t - places[k]) / (places[k + 1] - places[k]) } else { 0.0 };
                let (a, b) = (colors[k], colors[k + 1]);
                let alpha = a.a + (b.a - a.a) * f;
                let mix = |x: f32, y: f32| if alpha > 0.0 { (x * a.a + (y * b.a - x * a.a) * f) / alpha } else { 0.0 };
                Color4f::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), alpha)
            };
            if lo < 0.0 || hi > 1.0 {
                // The visible part, from 0 to 1, re-sampled at its ends.
                let mut new_places = vec![0.0];
                let mut new_colors = vec![sample(0.0)];
                for (p, c) in places.iter().zip(colors.iter()) {
                    if *p > 0.0 && *p < 1.0 {
                        new_places.push(*p);
                        new_colors.push(*c);
                    }
                }
                new_places.push(1.0);
                new_colors.push(sample(1.0));
                let _ = span;
                return (new_colors, new_places);
            }
            if places[0] > 0.0 {
                places.insert(0, 0.0);
                colors.insert(0, colors[0]);
            }
            if *places.last().unwrap() < 1.0 {
                places.push(1.0);
                colors.push(*colors.last().unwrap());
            }
        }
        (colors, places)
    }

    /// How the element is moved where it is painted: its transforms about their
    /// origin, then its place along a path, as offset-path places the beam.
    pub(crate) fn placement(&self, item: &Item, s: &Style) -> Option<Matrix> {
        if item.anonymous || (s.transform.is_empty() && s.translate.is_none() && s.offset_path.is_none()) {
            return None;
        }
        let node = &self.tree.nodes[item.node];
        let r = item.rect;
        let mut all = Matrix::new_identity();
        if !s.transform.is_empty() {
            let ox = r.left + self.len(s.transform_origin.0, r.width(), s.font_size);
            let oy = r.top + self.len(s.transform_origin.1, r.height(), s.font_size);
            let mut m = Matrix::translate((ox, oy));
            for t in s.transform.iter() {
                match t {
                    Transform::Translate(x, y) => {
                        m.pre_translate((self.len(*x, r.width(), s.font_size), self.len(*y, r.height(), s.font_size)));
                    }
                    Transform::Scale(x, y) => {
                        m.pre_scale((*x, *y), None);
                    }
                    Transform::Rotate(d) => {
                        m.pre_rotate(*d, None);
                    }
                }
            }
            m.pre_translate((-ox, -oy));
            all = m;
        }
        if let Some((x, y)) = s.translate {
            // translate comes first, before transform; where its origin is does not matter.
            all = Matrix::concat(&Matrix::translate((self.len(x, r.width(), s.font_size), self.len(y, r.height(), s.font_size))), &all);
        }
        if let Some(round) = s.offset_path {
            if let Some(parent) = node.parent.and_then(|p| self.boxes.of.get(&p)).map(|&p| self.boxes.items[p].rect) {
                // From the top left, after its corner, clockwise: as the browser starts a rounded rect.
                let path = Path::rrect_with_start_index(RRect::new_rect_xy(parent, round * self.scale, round * self.scale), PathDirection::CW, 0);
                let mut measure = PathMeasure::new(&path, false, None);
                let total = measure.length();
                let at = match s.offset_distance {
                    Length::Percent(p) => total * p / 100.0,
                    other => self.len(other, total, s.font_size),
                };
                if let Some((p, tangent)) = measure.pos_tan(at.rem_euclid(total.max(1.0))) {
                    let (cx, cy) = (r.center_x(), r.center_y());
                    let angle = tangent.y.atan2(tangent.x).to_degrees();
                    let mut m = Matrix::translate((p.x - cx, p.y - cy));
                    m.pre_rotate(angle, Point::new(cx, cy));
                    all = Matrix::concat(&all, &m);
                }
            }
        }
        Some(all)
    }

    /// What an element and all in it cover, with their shadows.
    pub(crate) fn extent(&self, i: usize) -> Rect {
        if let Some(r) = self.covers.borrow().get(&i) {
            return *r;
        }
        let r = self.extent_now(i);
        self.covers.borrow_mut().insert(i, r);
        r
    }

    /// What it covers where it is painted: moved and filtered as it is.
    fn outer(&self, i: usize) -> Rect {
        let item = &self.boxes.items[i];
        let s = self.style(item);
        let mut r = self.extent(i).with_outset(self.filter_outset(&s.filters));
        if let Some(m) = self.placement(item, s) {
            r = m.map_rect(r).0;
        }
        r
    }

    fn extent_now(&self, i: usize) -> Rect {
        let item = &self.boxes.items[i];
        let s = self.style(item);
        let mut r = item.rect;
        for sh in s.shadows.iter().filter(|sh| !sh.inset && !item.anonymous) {
            let out = (sh.blur * 1.5 + sh.spread.max(0.0)) * self.scale;
            r.join(Rect::from_ltrb(item.rect.left + sh.x * self.scale - out, item.rect.top + sh.y * self.scale - out, item.rect.right + sh.x * self.scale + out, item.rect.bottom + sh.y * self.scale + out));
        }
        let clips = !item.anonymous && (s.overflow.0.clips() || s.overflow.1.clips());
        let rooms = item.text.as_ref().map(|t| t.rooms.clone()).unwrap_or_default();
        for &k in item.kids.iter().chain(rooms.iter()) {
            let mut inner = self.outer(k);
            if clips {
                if !inner.intersect(item.rect) {
                    continue;
                }
            }
            r.join(inner);
        }
        // Words with shadows reach a little beyond their box.
        if item.text.is_some() {
            r.outset((4.0 * self.scale, 4.0 * self.scale));
        }
        r
    }

    /// Where the page looks different when this element does: what it covers,
    /// seen through what holds it, as clips, rings, scrolling and transforms.
    pub(crate) fn damage_of(&self, i: usize) -> Vec<Rect> {
        let item = &self.boxes.items[i];
        let s = self.style(item);
        let mut rects = vec![self.outer(i)];
        // The ring of the keyboard is drawn around it, and is gone from the style by the time it
        // has to be wiped away: whatever can have one counts it in.
        let el = &self.tree.nodes[item.node].el;
        if !item.anonymous && (s.outline.is_some() || el.get("tabindex").is_some() || matches!(el.tag.as_str(), "button" | "select")) {
            let (w, _, away) = s.outline.unwrap_or((2.0, Color::default(), 2.0));
            let reach = ((w + away.max(0.0)) * self.scale).max(4.0 * self.scale);
            rects[0].outset((reach, reach));
        }
        if !item.anonymous && s.mask_exclude {
            rects = ring(item, &rects, self.corner(item, s));
        }
        let mut up = if item.anonymous { Some(item.node) } else { self.tree.nodes[item.node].parent };
        while let Some(a) = up {
            if let Some(&ai) = self.boxes.of.get(&a) {
                let holder = &self.boxes.items[ai];
                let hs = self.style(holder);
                let scroll = self.scrolled.get(&self.tree.nodes[a].key).copied().unwrap_or(0.0);
                if scroll != 0.0 {
                    rects = rects.iter().map(|r| r.with_offset((0.0, -scroll))).collect();
                }
                if hs.overflow.0.clips() || hs.overflow.1.clips() || !hs.mask.is_empty() {
                    rects = rects.iter().filter_map(|r| cut(r, &holder.rect)).collect();
                }
                if hs.mask_exclude {
                    rects = ring(holder, &rects, self.corner(holder, hs));
                }
                if let Some(m) = self.placement(holder, hs) {
                    rects = rects.iter().map(|r| m.map_rect(*r).0).collect();
                }
            }
            up = self.tree.nodes[a].parent;
        }
        // Edges drawn smooth reach into the next pixel.
        rects.into_iter().filter(|r| !r.is_empty()).map(|r| Rect::from_ltrb((r.left - 1.0).floor(), (r.top - 1.0).floor(), (r.right + 1.0).ceil(), (r.bottom + 1.0).ceil())).collect()
    }

    /// How far the filters paint beyond what they are given.
    fn filter_outset(&self, filters: &[Filter]) -> (f32, f32) {
        let (mut x, mut y) = (0.0f32, 0.0f32);
        for f in filters {
            match f {
                Filter::Blur(sigma) => {
                    x += sigma * 3.0 * self.scale;
                    y += sigma * 3.0 * self.scale;
                }
                Filter::DropShadow(sh) => {
                    // Three standard deviations, and the blur's length is one here.
                    x += (sh.x.abs() + sh.blur * 3.0) * self.scale;
                    y += (sh.y.abs() + sh.blur * 3.0) * self.scale;
                }
                _ => {}
            }
        }
        (x.ceil(), y.ceil())
    }

    fn filter_chain(&self, filters: &[Filter], backdrop: bool) -> Option<skia_safe::ImageFilter> {
        filter_chain_in(filters, backdrop, self.scale)
    }

    /// The shapes of an svg that the sheet styles, each as an element of its own: in the
    /// svg's units, which the canvas is set to.
    fn styled_shapes(&self, canvas: &Canvas, n: usize, view: [f32; 4]) {
        for &k in &self.tree.nodes[n].kids {
            let node = &self.tree.nodes[k];
            let st = &node.style;
            if node.is_text() || st.display == crate::style::Display::None || st.hidden {
                continue;
            }
            if !crate::dom::is_shape(&node.el.tag) {
                self.styled_shapes(canvas, k, view);
                continue;
            }
            let get = |a: &str| node.el.get(a);
            let Some(path) = crate::dom::shape_path(&node.el.tag, &get) else { continue };
            canvas.save();
            // The sheet's transform, about its origin in the svg's units; else the attribute's.
            if !st.transform.is_empty() {
                let at = |l: Length, of: f32| l.px(of, st.font_size);
                let (ox, oy) = (at(st.transform_origin.0, view[2]), at(st.transform_origin.1, view[3]));
                let mut m = Matrix::translate((ox, oy));
                for t in st.transform.iter() {
                    match t {
                        Transform::Translate(x, y) => {
                            m.pre_translate((at(*x, view[2]), at(*y, view[3])));
                        }
                        Transform::Scale(x, y) => {
                            m.pre_scale((*x, *y), None);
                        }
                        Transform::Rotate(d) => {
                            m.pre_rotate(*d, None);
                        }
                    }
                }
                m.pre_translate((-ox, -oy));
                canvas.concat(&m);
            } else if let Some(t) = get("transform") {
                canvas.concat(&svg_transform(t));
            }
            let layered = !st.filters.is_empty() || st.opacity < 1.0;
            if layered {
                let mut p = Paint::default();
                if let Some(f) = filter_chain_in(&st.filters, false, 1.0) {
                    p.set_image_filter(f);
                }
                p.set_alpha_f(st.opacity);
                canvas.save_layer(&SaveLayerRec::default().paint(&p));
            }
            if let Some(fill) = st.fill {
                let mut p = Paint::default();
                p.set_anti_alias(true);
                p.set_color4f(c4(fill), None);
                canvas.draw_path(&path, &p);
            }
            if let Some(stroke) = st.stroke {
                let mut p = Paint::default();
                p.set_anti_alias(true);
                p.set_style(PaintStyle::Stroke);
                p.set_stroke_width(st.stroke_width);
                p.set_stroke_cap(if st.round_caps { skia_safe::paint::Cap::Round } else { skia_safe::paint::Cap::Butt });
                p.set_stroke_join(if st.round_joins { skia_safe::paint::Join::Round } else { skia_safe::paint::Join::Miter });
                p.set_color4f(c4(stroke), None);
                // Dashes, in the length the shape says it has (pathLength), if it says one.
                if let Some(dashes) = get("stroke-dasharray") {
                    let mut d: Vec<f32> = dashes.split([' ', ',']).filter_map(|v| v.trim_end_matches("px").parse().ok()).collect();
                    if let Some(said) = get("pathLength").and_then(|v| v.parse::<f32>().ok()).filter(|l| *l > 0.0) {
                        let real = PathMeasure::new(&path, false, None).length();
                        d.iter_mut().for_each(|v| *v *= real / said);
                    }
                    if d.len() % 2 == 1 {
                        d.extend(d.clone());
                    }
                    if d.iter().any(|v| *v > 0.0) {
                        p.set_path_effect(skia_safe::PathEffect::dash(&d, 0.0));
                    }
                }
                canvas.draw_path(&path, &p);
            }
            if layered {
                canvas.restore();
            }
            canvas.restore();
        }
    }
}

/// An svg transform attribute: rotate, translate, scale or matrix, one after another.
fn svg_transform(t: &str) -> Matrix {
    let mut m = Matrix::new_identity();
    for part in t.split(')') {
        let Some((name, args)) = part.split_once('(') else { continue };
        let n: Vec<f32> = args.split([' ', ',']).filter_map(|v| v.parse().ok()).collect();
        match (name.trim(), n.as_slice()) {
            ("rotate", [a]) => {
                m.pre_rotate(*a, None);
            }
            ("rotate", [a, x, y]) => {
                m.pre_rotate(*a, Point::new(*x, *y));
            }
            ("translate", [x]) => {
                m.pre_translate((*x, 0.0));
            }
            ("translate", [x, y]) => {
                m.pre_translate((*x, *y));
            }
            ("scale", [x]) => {
                m.pre_scale((*x, *x), None);
            }
            ("scale", [x, y]) => {
                m.pre_scale((*x, *y), None);
            }
            ("matrix", [a, b, c, d, e, f]) => {
                m = Matrix::concat(&m, &Matrix::new_all(*a, *c, *e, *b, *d, *f, 0.0, 0.0, 1.0));
            }
            _ => {}
        }
    }
    m
}

/// Glass that blurs much, worked out as the browser's compositor works it out:
/// what is under it, as far as it blurs, taken at a half, a quarter or less of its
/// size, blurred there, and laid back under the glass drawn as large again. Skia
/// blurs on a canvas of half floats a pixel at a time at full size, which for so
/// wide a blur costs some ten times more, for what looks the same. False when it
/// cannot be done so, and Skia does it: inside a layer, turned or scaled, on a
/// canvas whose pixels cannot be read, or for a little blur.
fn quick_glass(canvas: &Canvas, r: Rect, filters: &[Filter], unit: f32) -> bool {
    if LAYERED.get() > 0 || std::env::var_os("FLIXUI_SKIAGLASS").is_some() {
        return false;
    }
    let blurs: Vec<f32> = filters.iter().filter_map(|f| if let Filter::Blur(s) = f { Some(*s * unit) } else { None }).collect();
    let [sigma] = blurs[..] else { return false };
    if sigma < 8.0 || filters.iter().any(|f| matches!(f, Filter::DropShadow(_))) {
        return false;
    }
    let m = canvas.local_to_device_as_3x3();
    if !m.is_translate() {
        return false;
    }
    let (tx, ty) = (m.translate_x(), m.translate_y());
    // Smaller by halves till the blur is four pixels or less there, as Skia does it
    // on the graphics card, where the browser's compositor blurs.
    let (mut k, mut s) = (1i32, sigma);
    while s > 4.0 {
        s /= 2.0;
        k *= 2;
    }
    // What of it is seen, and what is under that as far as it blurs: read where
    // it lies on the canvas, as Skia reads it, past what is cut off up to the
    // canvas's edges; in squares of k on the canvas's own, so that what it shows
    // somewhere is the same however much of it is painted.
    let Some(clip) = canvas.device_clip_bounds() else { return true };
    let own: skia_safe::IRect = skia_safe::RoundOut::round_out(&r.with_offset((tx, ty)));
    let Some(seen) = skia_safe::IRect::intersect(&own, &clip) else { return true };
    let size = canvas.base_layer_size();
    let reach = (3.0 * sigma).ceil() as i32 + k;
    let grid = |v: i32, up: bool| if up { (v + k - 1).div_euclid(k) * k } else { v.div_euclid(k) * k };
    let want = skia_safe::IRect::from_ltrb(grid(seen.left - reach, false), grid(seen.top - reach, false), grid(seen.right + reach, true), grid(seen.bottom + reach, true));
    let Some(d) = skia_safe::IRect::intersect(&want, &skia_safe::IRect::from_wh(size.width, size.height)) else { return true };
    let (w, h) = (d.width() as usize, d.height() as usize);
    let info = skia_safe::ImageInfo::new((w as i32, h as i32), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Premul, None);
    let mut px = vec![0u8; w * h * 4];
    if !canvas.read_pixels(&info, &mut px, w * 4, (d.left, d.top)) {
        return false;
    }
    let k = k as usize;
    let (sw, sh) = (w.div_ceil(k), h.div_ceil(k));
    // Each square of k by k as one pixel, its sum in whole numbers; what a square
    // holds past the edge, as at the edge.
    let mut small = vec![0f32; sw * sh * 4];
    let mut sums = vec![0u32; sw * 4];
    let share = 1.0 / (k * k) as f32;
    for sy in 0..sh {
        sums.iter_mut().for_each(|v| *v = 0);
        for y in sy * k..sy * k + k {
            let y = y.min(h - 1);
            let row = &px[y * w * 4..(y + 1) * w * 4];
            for (square, sum) in row.chunks(k * 4).zip(sums.chunks_exact_mut(4)) {
                let (mut r, mut g, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
                for p in square.chunks_exact(4) {
                    r += p[0] as u32;
                    g += p[1] as u32;
                    b += p[2] as u32;
                    a += p[3] as u32;
                }
                let short = (k - square.len() / 4) as u32;
                if short > 0 {
                    let p = &square[square.len() - 4..];
                    r += p[0] as u32 * short;
                    g += p[1] as u32 * short;
                    b += p[2] as u32 * short;
                    a += p[3] as u32 * short;
                }
                sum[0] += r;
                sum[1] += g;
                sum[2] += b;
                sum[3] += a;
            }
        }
        for (d, v) in small[sy * sw * 4..(sy + 1) * sw * 4].iter_mut().zip(&sums) {
            *d = *v as f32 * share;
        }
    }
    // The blur, one way and then the other, on rows made longer at both ends by what
    // is at their ends, so that what is beyond an edge is as at the edge.
    let reach = (3.0 * s).ceil() as usize;
    let mut weights: Vec<f32> = (0..=2 * reach).map(|i| { let d = i as f32 - reach as f32; (-(d * d) / (2.0 * s * s)).exp() }).collect();
    let total: f32 = weights.iter().sum();
    weights.iter_mut().for_each(|v| *v /= total);
    let blur_line = |line: &[[f32; 4]], out: &mut Vec<[f32; 4]>| {
        let n = line.len();
        let mut long = Vec::with_capacity(n + 2 * reach);
        long.extend(std::iter::repeat_n(line[0], reach));
        long.extend_from_slice(line);
        long.extend(std::iter::repeat_n(line[n - 1], reach));
        out.clear();
        for x in 0..n {
            let mut sum = [0f32; 4];
            for (p, wt) in long[x..x + 2 * reach + 1].iter().zip(&weights) {
                sum[0] += wt * p[0];
                sum[1] += wt * p[1];
                sum[2] += wt * p[2];
                sum[3] += wt * p[3];
            }
            out.push(sum);
        }
    };
    let pixels: Vec<[f32; 4]> = small.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
    let mut across = vec![[0f32; 4]; sw * sh];
    let mut line_out = Vec::with_capacity(sw.max(sh));
    for y in 0..sh {
        blur_line(&pixels[y * sw..(y + 1) * sw], &mut line_out);
        across[y * sw..(y + 1) * sw].copy_from_slice(&line_out);
    }
    let mut out = vec![0u8; sw * sh * 4];
    let mut column = Vec::with_capacity(sh);
    for x in 0..sw {
        column.clear();
        column.extend((0..sh).map(|y| across[y * sw + x]));
        blur_line(&column, &mut line_out);
        for (y, sum) in line_out.iter().enumerate() {
            let a = sum[3].round().clamp(0.0, 255.0);
            let at = (y * sw + x) * 4;
            out[at] = sum[0].round().clamp(0.0, a) as u8;
            out[at + 1] = sum[1].round().clamp(0.0, a) as u8;
            out[at + 2] = sum[2].round().clamp(0.0, a) as u8;
            out[at + 3] = a as u8;
        }
    }
    let small_info = skia_safe::ImageInfo::new((sw as i32, sh as i32), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Premul, None);
    let Some(img) = skia_safe::images::raster_from_data(&small_info, skia_safe::Data::new_copy(&out), sw * 4) else { return false };
    // What else the glass does to what it blurs: its colours.
    let mut paint = Paint::default();
    let mut colours: Option<skia_safe::ColorFilter> = None;
    for f in filters {
        let m = match f {
            Filter::HueRotate(deg) => hue_rotate(*deg),
            Filter::Saturate(v) => saturate(*v),
            Filter::Grayscale(v) => saturate(1.0 - v),
            Filter::Brightness(v) => {
                let mut m = ColorMatrix::default();
                m.set_scale(*v, *v, *v, None);
                m
            }
            Filter::Opacity(v) => {
                let mut m = ColorMatrix::default();
                m.set_scale(1.0, 1.0, 1.0, Some(*v));
                m
            }
            Filter::Blur(_) | Filter::DropShadow(_) => continue,
        };
        let next = color_filters::matrix(&m, None);
        colours = Some(match colours {
            Some(before) => next.composed(&before).unwrap_or(next),
            None => next,
        });
    }
    if let Some(cf) = colours {
        paint.set_color_filter(cf);
    }
    let dst = Rect::from_xywh(d.left as f32 - tx, d.top as f32 - ty, (sw * k) as f32, (sh * k) as f32);
    canvas.save();
    canvas.clip_rect(r, ClipOp::Intersect, false);
    canvas.draw_image_rect_with_sampling_options(&img, None, dst, skia_safe::SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::None), &paint);
    canvas.restore();
    true
}

/// Filters as image filters, their lengths so many pixels to one of theirs.
fn filter_chain_in(filters: &[Filter], backdrop: bool, unit: f32) -> Option<skia_safe::ImageFilter> {
    let scale = unit;
    {
        let mut chain: Option<skia_safe::ImageFilter> = None;
        for f in filters {
            let next = match f {
                Filter::Blur(sigma) => image_filters::blur((sigma * scale, sigma * scale), if backdrop { TileMode::Clamp } else { TileMode::Decal }, chain.clone(), None),
                // Here the length is the standard deviation itself, as in feGaussianBlur; not
                // half of it, as in box-shadow and text-shadow.
                Filter::DropShadow(sh) => image_filters::drop_shadow((sh.x * scale, sh.y * scale), (sh.blur * scale, sh.blur * scale), sk_color(sh.color), None, chain.clone(), None),
                Filter::HueRotate(deg) => image_filters::color_filter(color_filters::matrix(&hue_rotate(*deg), None), chain.clone(), None),
                Filter::Saturate(v) => image_filters::color_filter(color_filters::matrix(&saturate(*v), None), chain.clone(), None),
                Filter::Brightness(v) => {
                    let mut m = ColorMatrix::default();
                    m.set_scale(*v, *v, *v, None);
                    image_filters::color_filter(color_filters::matrix(&m, None), chain.clone(), None)
                }
                Filter::Grayscale(v) => image_filters::color_filter(color_filters::matrix(&saturate(1.0 - v), None), chain.clone(), None),
                Filter::Opacity(v) => {
                    let mut m = ColorMatrix::default();
                    m.set_scale(1.0, 1.0, 1.0, Some(*v));
                    image_filters::color_filter(color_filters::matrix(&m, None), chain.clone(), None)
                }
            };
            if next.is_some() {
                chain = next;
            }
        }
        chain
    }
}

impl<'a> Painter<'a> {
    fn mask(&self, canvas: &Canvas, item: &Item, s: &Style) {
        let r = item.rect;
        let radii = self.radii(s, r);
        let boxes = |kind: BoxKind| match kind {
            BoxKind::Border | BoxKind::Text => self.rrect(r, &radii),
            BoxKind::Padding => self.inner_of(item, &radii, item.border),
            BoxKind::Content => self.inner_of(item, &radii, [item.border[0] + item.padding[0], item.border[1] + item.padding[1], item.border[2] + item.padding[2], item.border[3] + item.padding[3]]),
        };
        // What the mask keeps, drawn into its own layer, then laid over with DstIn.
        let mut keep = Paint::default();
        keep.set_blend_mode(BlendMode::DstIn);
        canvas.save_layer(&SaveLayerRec::default().paint(&keep).bounds(&r));
        let mut first = true;
        for layer in s.mask.iter().rev() {
            let mut p = Paint::default();
            p.set_anti_alias(true);
            if let Some(shader) = self.shader(&layer.image, r, s) {
                p.set_shader(shader);
            }
            if !first && s.mask_exclude {
                p.set_blend_mode(BlendMode::Xor);
            }
            canvas.draw_rrect(boxes(layer.clip), &p);
            first = false;
        }
        canvas.restore();
    }

    fn icon(&self, canvas: &Canvas, item: &Item, s: &Style, svg: &crate::dom::Svg) {
        let [vx, vy, vw, vh] = svg.view;
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        // As the browser places an svg: at its exact size, from its corner set on a whole pixel.
        let e = item.exact;
        let k = (e.width() / vw).min(e.height() / vh);
        let (ox, oy) = (e.left.round() + (e.width() - vw * k) / 2.0, e.top.round() + (e.height() - vh * k) / 2.0);
        canvas.save();
        canvas.translate((ox, oy));
        canvas.scale((k, k));
        canvas.translate((-vx, -vy));
        for shape in &svg.shapes {
            let color = |v: &Option<String>, fallback: Option<Color>| -> Option<Color> {
                match v.as_deref() {
                    Some("none") => None,
                    Some("currentColor") => Some(s.color),
                    Some(c) => crate::values::parse_color(c, s.color),
                    None => fallback,
                }
            };
            let alpha = shape.opacity.unwrap_or(1.0);
            if let Some(fill) = color(&shape.fill, s.fill) {
                let mut p = Paint::default();
                p.set_anti_alias(true);
                p.set_color4f(c4(fill.with_alpha(alpha * shape.fill_opacity.unwrap_or(1.0))), None);
                canvas.draw_path(&shape.path, &p);
            }
            if let Some(stroke) = color(&shape.stroke, s.stroke) {
                let mut p = Paint::default();
                p.set_anti_alias(true);
                p.set_style(PaintStyle::Stroke);
                p.set_stroke_width(shape.stroke_width.unwrap_or(s.stroke_width));
                p.set_stroke_cap(if s.round_caps { skia_safe::paint::Cap::Round } else { skia_safe::paint::Cap::Butt });
                p.set_stroke_join(if s.round_joins { skia_safe::paint::Join::Round } else { skia_safe::paint::Join::Miter });
                p.set_color4f(c4(stroke.with_alpha(alpha)), None);
                canvas.draw_path(&shape.path, &p);
            }
        }
        self.styled_shapes(canvas, item.node, svg.view);
        canvas.restore();
    }

    fn words(&self, canvas: &Canvas, item: &Item, text: &crate::layout::Text) {
        // Gradient text: the background of the element is the paint of its words, and
        // of the words of what is in it, as the browser clips its background to them all.
        let mut at = Some(item.node);
        let mut owner_node = item.node;
        while let Some(n) = at {
            let st = &self.tree.nodes[n].style;
            if st.background_clip == BoxKind::Text && !st.background.is_empty() {
                owner_node = n;
                break;
            }
            at = self.tree.nodes[n].parent;
        }
        let s = &self.tree.nodes[owner_node].style;
        if s.background_clip == BoxKind::Text && !s.background.is_empty() {
            if let Some(&owner_item) = self.boxes.of.get(&owner_node) {
                let r = self.boxes.items[owner_item].rect;
                // As the browser clips to text: the words in opaque black make a mask,
                // which the gradient, laid on the box, fills. Black words take the
                // edges of dark text, as they do there.
                if let Some(shader) = s.background.first().and_then(|l: &Layer| self.shader(&l.image, r, s)) {
                    let mut black = Paint::default();
                    black.set_anti_alias(true);
                    black.set_color(skia_safe::Color::BLACK);
                    let words = self.words_of(text);
                    let pieces: Vec<Piece> = words.iter().map(|(t, st)| Piece::Words(t, st, Some((black.clone(), 1)))).collect();
                    let key = self.fonts.paragraph(s, &pieces, s.nowrap, self.scale);
                    self.used.borrow_mut().insert(key);
                    let drop = self.fonts.drop(key);
                    let shift = self.fonts.shift(key, text.width);
                    canvas.save_layer(&SaveLayerRec::default().bounds(&r));
                    self.fonts.with(key, text.width, |p| p.paint(canvas, (item.exact.left + shift, item.exact.top + drop)));
                    let mut fill = Paint::default();
                    fill.set_anti_alias(true);
                    fill.set_shader(shader);
                    fill.set_blend_mode(BlendMode::SrcIn);
                    canvas.draw_rect(r, &fill);
                    canvas.restore();
                    return;
                }
            }
        }
        let key = text.key;
        self.used.borrow_mut().insert(key);
        // Where the layout put the box, not where its edges are snapped; the baseline where the browser sets it.
        let drop = self.fonts.drop(key);
        let shift = self.fonts.shift(key, text.width);
        // As wide as the browser has the line, which is up to the next 64th: words that end at the
        // right begin that much further left, as do those in the middle by half of it; and where they
        // begin is cut down to a 64th, half of one on the whole.
        let up = self.fonts.with(key, text.width, |p| {
            let (left, wide) = p.get_line_metrics().first().map_or((0.0, 0.0), |m| (m.left as f32, m.width as f32));
            let up = (wide * 64.0 - 1e-3).ceil() / 64.0 - wide;
            let after = p.max_width() - left - wide;
            if left <= 0.02 { 0.0 } else if after <= 0.02 { up } else { up / 2.0 }
        }).unwrap_or(0.0);
        let (left, top) = (item.exact.left + shift - up - 1.0 / 128.0, self.words_top(item) + drop);
        // Each line on the whole pixel the browser rounds it to: Skia rounds how far each is from
        // the first, so with lines of 20.25 a later one can be a pixel off, and is painted alone.
        let own = self.fonts.lines(key);
        self.fonts.with(key, text.width, |p| {
            let all = p.get_line_metrics();
            let off: Vec<f32> = all.iter().enumerate().map(|(i, m)| (self.words_top(item) + own.raise + own.baseline + i as f32 * own.height).round() - (top + (m.baseline as f32).round()).round()).collect();
            if own.raise > 0.0 || own.sink > 0.0 || off.iter().skip(1).all(|o| *o == off[0]) {
                p.paint(canvas, (left, top));
                return;
            }
            let mut y = top;
            for (i, m) in all.iter().enumerate() {
                let end = y + m.height as f32;
                let by = off[i] - off[0];
                canvas.save();
                canvas.clip_rect(Rect::from_ltrb(-1e6, if i == 0 { -1e6 } else { y.round() + by }, 1e6, if i + 1 == all.len() { 1e6 } else { end.round() + off[i + 1] - off[0] }), None, false);
                p.paint(canvas, (left, top + by));
                canvas.restore();
                y = end;
            }
        });
        self.stroked(canvas, item, text);
    }

    /// -webkit-text-stroke: a line around each letter, over its fill.
    fn stroked(&self, canvas: &Canvas, item: &Item, text: &crate::layout::Text) {
        let words = self.words_of(text);
        if !words.iter().any(|(_, st)| st.text_stroke.is_some()) {
            return;
        }
        let block = &self.tree.nodes[item.node].style;
        let mut paints = Vec::new();
        for (_, st) in &words {
            let mut p = Paint::default();
            p.set_anti_alias(true);
            match st.text_stroke {
                Some((w, c)) => {
                    p.set_style(PaintStyle::Stroke);
                    p.set_stroke_width(w * self.scale);
                    p.set_color4f(c4(c), None);
                }
                None => {
                    p.set_color(skia_safe::Color::TRANSPARENT);
                }
            }
            paints.push(p);
        }
        let pieces: Vec<Piece> = words.iter().zip(paints).map(|((t, st), p)| Piece::Words(t, st, Some((p, 2)))).collect();
        let key = self.fonts.paragraph(block, &pieces, block.nowrap, self.scale);
        self.used.borrow_mut().insert(key);
        let drop = self.fonts.drop(key);
        let shift = self.fonts.shift(key, text.width);
        self.fonts.with(key, text.width, |p| p.paint(canvas, (item.exact.left + shift, item.exact.top + drop)));
    }

    /// The words of a box of inline content, with the style of each.
    /// Where letters of a field are on the page, each run's box with its direction: across
    /// where Skia sets them; up and down as Chromium sets a run, from the baseline the
    /// font's ascent and descent each rounded to whole pixels, as tall as the letters
    /// and not the line (measured on Edge).
    fn letters(&self, item: &Item, text: &crate::layout::Text, (a, b): (usize, usize)) -> Vec<(Rect, bool)> {
        use skia_safe::textlayout::{RectHeightStyle, RectWidthStyle, TextDirection};
        let shift = self.fonts.shift(text.key, text.width);
        let lines = self.fonts.lines(text.key);
        self.fonts
            .with(text.key, text.width, |p| {
                let metrics = p.get_line_metrics();
                let first = metrics.first().map_or(0.0, |m| m.baseline as f32);
                p.get_rects_for_range(a..b, RectHeightStyle::Tight, RectWidthStyle::Tight)
                    .iter()
                    .map(|t| {
                        let middle = t.rect.center_y() as f64;
                        let line = metrics.iter().find(|m| middle <= m.baseline + m.descent).or(metrics.last()).map_or(first, |m| m.baseline as f32);
                        let base = item.exact.top + lines.baseline + lines.raise + (line - first);
                        let (up, down) = ((line - t.rect.top).round(), (t.rect.bottom - line).round());
                        (Rect::from_ltrb(item.exact.left + shift + t.rect.left, base - up, item.exact.left + shift + t.rect.right, base + down), t.direct == TextDirection::LTR)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The words chosen in a field: the ground behind them, as tall as the letters of the font
    /// (measured on Edge), then, over the words, the words again in white there.
    fn chosen(&self, canvas: &Canvas, item: &Item, text: &crate::layout::Text, m: crate::scene::EditMark, over: bool) {
        let Some(range) = m.chosen else {
            return;
        };
        // In whole pixels, as Chromium snaps a choice.
        let rects: Vec<Rect> = self.letters(item, text, range).into_iter().map(|(r, _)| Rect::from_ltrb(r.left.round(), r.top.round(), r.right.round(), r.bottom.round())).collect();
        let mut paint = Paint::default();
        paint.set_anti_alias(false);
        if !over {
            paint.set_color(crate::scene::CHOSEN);
            for r in &rects {
                canvas.draw_rect(r, &paint);
            }
            return;
        }
        let drop = self.fonts.drop(text.key);
        let shift = self.fonts.shift(text.key, text.width);
        for r in &rects {
            canvas.save();
            canvas.clip_rect(r, ClipOp::Intersect, false);
            canvas.save_layer(&SaveLayerRec::default().bounds(r));
            self.fonts.with(text.key, text.width, |p| p.paint(canvas, (item.exact.left + shift, item.exact.top + drop)));
            paint.set_color(crate::scene::CHOSEN_WORDS);
            paint.set_blend_mode(BlendMode::SrcIn);
            canvas.draw_rect(r, &paint);
            canvas.restore();
            canvas.restore();
        }
    }

    /// The caret: a line as tall as the letters of the font, in the color of the words, before
    /// the letter it is at; at the start of the field when it is empty.
    fn caret(&self, canvas: &Canvas, item: &Item, m: crate::scene::EditMark) {
        let Some(at) = m.caret else {
            return;
        };
        let s = &self.tree.nodes[item.node].style;
        let width = self.scale.round().max(1.0);
        let place = item.text.as_ref().and_then(|text| {
            let after = self.letters(item, text, (at, at + 1));
            let before = if at > 0 { self.letters(item, text, (at - 1, at)) } else { Vec::new() };
            // Before the letter it is at, or after the one before it at the end.
            let (r, start, ltr) = after.first().map(|&(r, l)| (r, true, l)).or_else(|| before.last().map(|&(r, l)| (r, false, l)))?;
            let x = if ltr == start { r.left } else { r.right };
            let x = if x >= item.exact.right - width { x - width } else { x };
            Some(Rect::from_ltrb(x, r.top, x + width, r.bottom))
        });
        let r = place.unwrap_or_else(|| {
            // An empty field: at its start, as tall as a line in its font.
            let tall = (s.font_size * self.scale * 1.09).min(item.exact.height()).max(1.0);
            let top = item.exact.top + (item.exact.height() - tall).max(0.0) / 2.0;
            let left = if s.rtl { item.exact.right - width } else { item.exact.left };
            Rect::from_xywh(left, top, width, tall)
        });
        let mut paint = Paint::default();
        paint.set_anti_alias(false);
        paint.set_color(sk_color(s.color));
        canvas.draw_rect(Rect::from_ltrb(r.left.round(), r.top.round(), r.left.round() + width, r.bottom.round()), &paint);
    }

    fn words_of(&self, text: &crate::layout::Text) -> Vec<(String, &Style)> {
        text.words.iter().map(|&k| (self.tree.nodes[k].el.text.clone().unwrap_or_default(), &self.tree.nodes[k].style)).collect()
    }
}

/// The matrices of the Filter Effects specification.
fn hue_rotate(deg: f32) -> ColorMatrix {
    let (c, s) = (deg.to_radians().cos(), deg.to_radians().sin());
    ColorMatrix::new(
        0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928, 0.0, 0.0,
        0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283, 0.0, 0.0,
        0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0,
    )
}

fn saturate(v: f32) -> ColorMatrix {
    ColorMatrix::new(
        0.213 + 0.787 * v, 0.715 - 0.715 * v, 0.072 - 0.072 * v, 0.0, 0.0,
        0.213 - 0.213 * v, 0.715 + 0.285 * v, 0.072 - 0.072 * v, 0.0, 0.0,
        0.213 - 0.213 * v, 0.715 - 0.715 * v, 0.072 + 0.928 * v, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0,
    )
}

/// Where two rects meet, if they do.
fn cut(a: &Rect, b: &Rect) -> Option<Rect> {
    let mut r = *a;
    r.intersect(b).then_some(r)
}

/// The ring of the box, within its border and padding, as pieces in whole
/// pixels that do not overlap: a square at each corner as large as its curve,
/// which bends the ring inwards, and a strip along each side between them.
fn strips(item: &Item, corner: f32) -> Vec<Rect> {
    let r = item.rect;
    let (l, t, rt, b) = (r.left.floor(), r.top.floor(), r.right.ceil(), r.bottom.ceil());
    let side = |i: usize| (item.border[i] + item.padding[i] + 1.0).ceil();
    let (top, right, bottom, left) = (side(0), side(1), side(2), side(3));
    let cx = corner.ceil().max(left).max(right).min(((rt - l) / 2.0).floor());
    let cy = corner.ceil().max(top).max(bottom).min(((b - t) / 2.0).floor());
    vec![
        Rect::from_ltrb(l, t, l + cx, t + cy),
        Rect::from_ltrb(rt - cx, t, rt, t + cy),
        Rect::from_ltrb(l, b - cy, l + cx, b),
        Rect::from_ltrb(rt - cx, b - cy, rt, b),
        Rect::from_ltrb(l + cx, t, rt - cx, (t + top).min(b)),
        Rect::from_ltrb(l + cx, (b - bottom).max(t), rt - cx, b),
        Rect::from_ltrb(l, t + cy, (l + left).min(rt), b - cy),
        Rect::from_ltrb((rt - right).max(l), t + cy, rt, b - cy),
    ]
    .into_iter()
    .filter(|r| !r.is_empty())
    .collect()
}

/// Of these, what lies on the ring of the box: within its border and padding,
/// where a mask that leaves out the content shows it.
fn ring(item: &Item, rects: &[Rect], corner: f32) -> Vec<Rect> {
    let pieces = strips(item, corner);
    rects.iter().flat_map(|x| pieces.iter().filter_map(move |s| cut(x, s))).collect()
}
