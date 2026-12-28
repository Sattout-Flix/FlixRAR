//! Where each box goes, in pixels of the screen, as the browser places them:
//! Taffy for flex, grid and blocks, a paragraph for each run of inline content.
use crate::style::{Align, Display, Node, Overflow, Position, Style, Tree};
use crate::text::{Fonts, Piece};
use crate::values::Length;
use skia_safe::Rect;
use std::collections::HashMap;
use taffy::prelude::*;
use taffy::{GridTemplateRepetition, RepetitionCount, TrackSizingFunction};

/// A laid out box: an element's, or one the layout made for inline content.
#[derive(Clone, Debug)]
pub struct Item {
    /// The element; for a box of inline content, the element whose content it is.
    pub node: usize,
    pub anonymous: bool,
    /// The border box, in pixels of the page, before anything scrolls: each edge snapped to a whole pixel.
    pub rect: Rect,
    /// The border box where the layout put it, in fractions of a pixel.
    pub exact: Rect,
    pub border: [f32; 4],
    pub padding: [f32; 4],
    pub kids: Vec<usize>,
    pub text: Option<Text>,
    /// How large what is inside is, for boxes that scroll.
    pub content: (f32, f32),
}

#[derive(Clone, Debug)]
pub struct Text {
    pub key: u64,
    /// The width the paragraph was laid out at.
    pub width: f32,
    /// The inline boxes in it: their items, which the placeholders place.
    pub rooms: Vec<usize>,
    /// Its words: the text nodes of the run, in order.
    pub words: Vec<usize>,
}

#[derive(Clone)]
pub struct Boxes {
    pub items: Vec<Item>,
    pub root: usize,
    /// The item of each element.
    pub of: HashMap<usize, usize>,
}

enum Leaf {
    /// Inline content: the pieces' nodes, and the inline boxes in it.
    Words { key: u64, one_line: bool, rooms: Vec<usize>, words: Vec<usize> },
    /// An image or an icon: its own size, and whether it has its own proportions (a
    /// picture, or an svg with a viewBox): then a side left to it follows the other.
    Picture(f32, f32, bool),
}

struct Builder<'a> {
    /// The boxes that scroll and have a bar.
    bars: Vec<usize>,
    tree: &'a Tree,
    fonts: &'a Fonts,
    scale: f32,
    taffy: TaffyTree<Leaf>,
    /// For each taffy node: the element, and whether it is a box of inline content.
    nodes: HashMap<NodeId, (usize, bool)>,
    pictures: &'a dyn Fn(&Node) -> Option<(f32, f32)>,
    /// Boxes put out of the flow whose own parent is not positioned: taffy lays
    /// them out in that parent, the browser in the nearest one that is.
    escaped: Vec<(NodeId, usize)>,
    /// Where those are within their parent after all.
    moved: HashMap<NodeId, taffy::Point<f32>>,
    /// Inline blocks with something in them, among words: each laid out on its
    /// own, as wide as what is in it, and set where its room is.
    atoms: HashMap<usize, NodeId>,
}

/// Lays the tree out in a viewport of `width` by `height` pixels of the screen.
/// `scale` is how many of those a pixel of the sheet is.
pub fn layout(tree: &Tree, fonts: &Fonts, scale: f32, width: f32, height: f32, pictures: &dyn Fn(&Node) -> Option<(f32, f32)>) -> Boxes {
    let all = |bars: &[usize]| whole(tree, fonts, scale, width, height, pictures, bars);
    let out = all(&[]);
    match overflowing(tree, &out) {
        bars if bars.is_empty() => out,
        bars => all(&bars),
    }
}

/// How wide the bar of a box that scrolls is, in the page's pixels.
pub const BAR: f32 = 10.0;

/// The boxes that have a bar, for they hold more than they show: it takes some of their room.
fn overflowing(tree: &Tree, boxes: &Boxes) -> Vec<usize> {
    boxes.items.iter().filter(|i| !i.anonymous && tree.nodes[i.node].style.bar.is_some() && tree.nodes[i.node].style.overflow.1.scrolls() && i.exact.top + i.content.1 > i.exact.bottom + 0.5).map(|i| i.node).collect()
}

fn whole(tree: &Tree, fonts: &Fonts, scale: f32, width: f32, height: f32, pictures: &dyn Fn(&Node) -> Option<(f32, f32)>, bars: &[usize]) -> Boxes {
    let mut b = Builder { bars: bars.to_vec(), tree, fonts, scale, taffy: TaffyTree::new(), nodes: HashMap::new(), pictures, escaped: Vec::new(), moved: HashMap::new(), atoms: HashMap::new() };
    let root = b.build(0).expect("the root is shown");
    let _ = b.taffy.set_style(root, Style2 { size: Size { width: length(width), height: length(height) }, ..b.taffy.style(root).cloned().unwrap_or_default() });
    compute(&mut b, root, width, height);
    b.place_escaped();
    let mut out = Boxes { items: Vec::new(), root: 0, of: HashMap::new() };
    out.root = collect(&b, root, 0.0, 0.0, &mut out);
    out
}

/// Lays out again only what is in element `n`, whose border box stays as it
/// was, `width` by `height` with its corner at `(x, y)`: its items as
/// `layout` makes them, in the same order. None when it is not shown.
pub fn layout_part(tree: &Tree, fonts: &Fonts, scale: f32, n: usize, place: (f32, f32, f32, f32), pictures: &dyn Fn(&Node) -> Option<(f32, f32)>) -> Option<Boxes> {
    let out = part(tree, fonts, scale, n, place, pictures, &[])?;
    match overflowing(tree, &out) {
        bars if bars.is_empty() => Some(out),
        bars => part(tree, fonts, scale, n, place, pictures, &bars),
    }
}

fn part(tree: &Tree, fonts: &Fonts, scale: f32, n: usize, (x, y, width, height): (f32, f32, f32, f32), pictures: &dyn Fn(&Node) -> Option<(f32, f32)>, bars: &[usize]) -> Option<Boxes> {
    let mut b = Builder { bars: bars.to_vec(), tree, fonts, scale, taffy: TaffyTree::new(), nodes: HashMap::new(), pictures, escaped: Vec::new(), moved: HashMap::new(), atoms: HashMap::new() };
    let root = b.build(n)?;
    let zero = LengthPercentageAuto::length(0.0);
    let style = Style2 {
        size: Size { width: length(width), height: length(height) },
        min_size: Size::auto(),
        max_size: Size::auto(),
        margin: taffy::Rect { top: zero, right: zero, bottom: zero, left: zero },
        position: taffy::Position::Relative,
        inset: taffy::Rect::auto(),
        ..b.taffy.style(root).cloned().unwrap_or_default()
    };
    let _ = b.taffy.set_style(root, style);
    compute(&mut b, root, width, height);
    b.place_escaped();
    let mut out = Boxes { items: Vec::new(), root: 0, of: HashMap::new() };
    out.root = collect(&b, root, x, y, &mut out);
    Some(out)
}

/// Taffy lays the boxes out, the words measured as the browser measures them.
fn compute(b: &mut Builder, root: NodeId, width: f32, height: f32) {
    compute_in(b, root, Size { width: AvailableSpace::Definite(width), height: AvailableSpace::Definite(height) });
}

fn compute_in(b: &mut Builder, root: NodeId, room: Size<AvailableSpace>) {
    let fonts = b.fonts;
    // As the browser: sizes in fractions of a pixel, snapped to whole pixels only where painted.
    b.taffy.disable_rounding();
    let _ = b.taffy.compute_layout_with_measure(root, room, |inputs, _, context, style| {
        taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, |known, available| match context {
            // One side given, the other follows the picture's own proportions, as in the browser.
            Some(Leaf::Picture(w, h, kept)) => match (known.width, known.height) {
                (Some(kw), None) if *kept && *w > 0.0 && *h > 0.0 => Size { width: kw, height: kw * *h / *w },
                (None, Some(kh)) if *kept && *w > 0.0 && *h > 0.0 => Size { width: kh * *w / *h, height: kh },
                _ => Size { width: known.width.unwrap_or(*w), height: known.height.unwrap_or(*h) },
            },
            Some(Leaf::Words { key, one_line, .. }) => {
                let width = known.width.unwrap_or_else(|| {
                    // Rounded up, as the browser does, which never breaks words a fraction of a pixel short.
                    let (least, most) = fonts.widths(*key);
                    let (least, most) = (fixed_up(least), fixed_up(most));
                    match available.width {
                        AvailableSpace::MinContent => if *one_line { most } else { least },
                        AvailableSpace::MaxContent => most,
                        AvailableSpace::Definite(w) => if *one_line { most.min(w.max(0.0)) } else { most.min(w.max(least)) },
                    }
                });
                let height = known.height.unwrap_or_else(|| fonts.height_of(*key, (width + 0.01).max(1.0)));
                Size { width, height }
            }
            None => Size::ZERO,
        })
    });
}

type Style2 = taffy::Style;

impl Builder<'_> {
    fn style(&self, n: usize) -> &Style {
        &self.tree.nodes[n].style
    }

    fn px(&self, l: Length, em: f32) -> f32 {
        match l {
            Length::Em(e) => fixed(e * em * self.scale),
            Length::Px(v) => fixed(v * self.scale),
            _ => 0.0,
        }
    }

    fn lpa(&self, l: Length, em: f32) -> LengthPercentageAuto {
        match l {
            Length::Auto => LengthPercentageAuto::auto(),
            Length::Percent(p) => LengthPercentageAuto::percent(p / 100.0),
            Length::Mixed(v, _) => LengthPercentageAuto::length(fixed(v * self.scale)),
            _ => LengthPercentageAuto::length(self.px(l, em)),
        }
    }

    fn lp(&self, l: Length, em: f32) -> LengthPercentage {
        match l {
            Length::Percent(p) => LengthPercentage::percent(p / 100.0),
            Length::Auto => LengthPercentage::length(0.0),
            _ => LengthPercentage::length(self.px(l, em)),
        }
    }

    fn dim(&self, l: Length, em: f32) -> Dimension {
        match l {
            Length::Auto => Dimension::auto(),
            Length::MaxContent => Dimension::max_content(),
            Length::MinContent => Dimension::min_content(),
            Length::FitContent => Dimension::fit_content(),
            Length::Percent(p) => Dimension::percent(p / 100.0),
            _ => Dimension::length(self.px(l, em)),
        }
    }

    /// A border is a whole number of pixels of the screen, and at least one.
    fn border_px(&self, w: f32) -> f32 {
        let v = w * self.scale;
        if v > 0.0 && v < 1.0 {
            1.0
        } else {
            v.floor()
        }
    }

    fn taffy_style(&self, n: usize, blockified: bool) -> Style2 {
        let s = self.style(n);
        let em = s.font_size;
        let display = match s.display {
            Display::Flex | Display::InlineFlex => taffy::Display::Flex,
            Display::Grid | Display::InlineGrid => taffy::Display::Grid,
            Display::None => taffy::Display::None,
            _ => taffy::Display::Block,
        };
        let _ = blockified;
        let mut t = Style2 {
            display,
            box_sizing: if s.border_box { taffy::BoxSizing::BorderBox } else { taffy::BoxSizing::ContentBox },
            direction: if s.rtl { taffy::Direction::Rtl } else { taffy::Direction::Ltr },
            position: if matches!(s.position, Position::Absolute | Position::Fixed) { taffy::Position::Absolute } else { taffy::Position::Relative },
            inset: taffy::Rect { top: self.lpa(s.inset[0], em), right: self.lpa(s.inset[1], em), bottom: self.lpa(s.inset[2], em), left: self.lpa(s.inset[3], em) },
            size: Size { width: self.dim(s.width, em), height: self.dim(s.height, em) },
            min_size: Size { width: self.lpa(s.min_width, em), height: self.lpa(s.min_height, em) },
            max_size: Size { width: self.lpa(s.max_width, em), height: self.lpa(s.max_height, em) },
            aspect_ratio: s.aspect_ratio,
            margin: taffy::Rect { top: self.lpa(s.margin[0], em), right: self.lpa(s.margin[1], em), bottom: self.lpa(s.margin[2], em), left: self.lpa(s.margin[3], em) },
            padding: taffy::Rect { top: self.lp(s.padding[0], em), right: self.lp(s.padding[1], em), bottom: self.lp(s.padding[2], em), left: self.lp(s.padding[3], em) },
            border: taffy::Rect {
                top: LengthPercentage::length(self.border_px(s.border[0])),
                right: LengthPercentage::length(self.border_px(s.border[1])),
                bottom: LengthPercentage::length(self.border_px(s.border[2])),
                left: LengthPercentage::length(self.border_px(s.border[3])),
            },
            overflow: taffy::Point { x: overflow(s.overflow.0), y: overflow(s.overflow.1) },
            scrollbar_width: 0.0,
            gap: Size { width: self.lp(gap(s.gap.1), em), height: self.lp(gap(s.gap.0), em) },
            flex_direction: match (s.column, s.reverse) {
                (false, false) => FlexDirection::Row,
                (false, true) => FlexDirection::RowReverse,
                (true, false) => FlexDirection::Column,
                (true, true) => FlexDirection::ColumnReverse,
            },
            flex_wrap: if s.wrap { FlexWrap::Wrap } else { FlexWrap::NoWrap },
            flex_grow: s.grow,
            flex_shrink: s.shrink,
            flex_basis: self.dim(s.basis, em),
            justify_content: content(s.justify_content),
            align_content: content(s.align_content),
            align_items: items(s.align_items),
            justify_items: items(s.justify_items),
            align_self: (s.align_self != Align::Normal).then(|| items(s.align_self)),
            justify_self: (s.justify_self != Align::Normal).then(|| items(s.justify_self)),
            ..Default::default()
        };
        t.grid_auto_flow = match (s.flow_columns, s.dense) {
            (false, false) => taffy::GridAutoFlow::Row,
            (false, true) => taffy::GridAutoFlow::RowDense,
            (true, false) => taffy::GridAutoFlow::Column,
            (true, true) => taffy::GridAutoFlow::ColumnDense,
        };
        if let Some(c) = &s.columns {
            t.grid_template_columns = tracks(c, self.scale);
        }
        if let Some(r) = &s.rows {
            t.grid_template_rows = tracks(r, self.scale);
        }
        if let Some(c) = &s.auto_columns {
            t.grid_auto_columns = auto_tracks(c, self.scale);
        }
        if let Some(r) = &s.auto_rows {
            t.grid_auto_rows = auto_tracks(r, self.scale);
        }
        if let Some(c) = &s.grid_column {
            t.grid_column = placement(c);
        }
        if let Some(r) = &s.grid_row {
            t.grid_row = placement(r);
        }
        // Inside a <select>, the browser keeps room of its own around the word, in
        // whole pixels cut down: 4 at the start; at the end 1 and the arrow's 15.
        if self.bars.contains(&n) {
            let end = LengthPercentage::length(self.px(s.padding[if s.rtl { 3 } else { 1 }], em) + (BAR * self.scale).round());
            if s.rtl { t.padding.left = end } else { t.padding.right = end }
        }
        if self.tree.nodes[n].el.get("pseudo") == Some("-internal-menulist-text") {
            let (start, end) = (LengthPercentage::length((4.0 * self.scale).trunc()), LengthPercentage::length((16.0 * self.scale).trunc()));
            (t.padding.left, t.padding.right) = if s.rtl { (end, start) } else { (start, end) };
        }
        t
    }

    fn is_picture(node: &Node) -> bool {
        // A slider and a number field hold what the browser builds in them: they are laid out as boxes.
        let built_in = node.el.tag == "input" && matches!(node.el.get("type"), Some("range" | "number" | "text") | None) || matches!(node.el.tag.as_str(), "select" | "textarea");
        node.el.svg.is_some() || !built_in && matches!(node.el.tag.as_str(), "img" | "canvas" | "input" | "select" | "textarea")
    }

    fn out_of_flow(&self, n: usize) -> bool {
        matches!(self.style(n).position, Position::Absolute | Position::Fixed)
    }

    fn shown(&self, n: usize) -> bool {
        let node = &self.tree.nodes[n];
        if node.is_text() {
            return node.el.text.as_deref().is_some_and(|t| !t.is_empty());
        }
        node.style.display != Display::None
    }

    fn inline_level(&self, n: usize) -> bool {
        let node = &self.tree.nodes[n];
        node.is_text() || node.style.display.is_inline_level()
    }

    fn build(&mut self, n: usize) -> Option<NodeId> {
        if !self.shown(n) {
            return None;
        }
        let node = &self.tree.nodes[n];
        let mut style = self.taffy_style(n, true);
        if Self::is_picture(node) {
            let own = (self.pictures)(node);
            let kept = own.is_some_and(|(w, h)| w > 0.0 && h > 0.0);
            let natural = own.unwrap_or(if node.el.svg.is_some() { (300.0, 150.0) } else { (0.0, 0.0) });
            // Its own proportions, for the side the page leaves to it, within min and max too.
            if style.aspect_ratio.is_none() && kept {
                style.aspect_ratio = Some(natural.0 / natural.1);
            }
            let id = self.taffy.new_leaf_with_context(style, Leaf::Picture(natural.0 * self.scale, natural.1 * self.scale, kept)).ok()?;
            self.nodes.insert(id, (n, false));
            self.escapes(id, n);
            return Some(id);
        }
        // Buttons hold their content in the middle, from top to bottom.
        if node.el.tag == "button" && style.display == taffy::Display::Block {
            style.display = taffy::Display::Flex;
            style.flex_direction = FlexDirection::Column;
            style.justify_content = JustifyContent::CENTER;
        }
        let kids: Vec<usize> = node.kids.iter().copied().filter(|&k| self.shown(k)).collect();
        let flowing: Vec<usize> = kids.iter().copied().filter(|&k| !self.out_of_flow(k)).collect();
        let mut children = Vec::new();
        let flex_or_grid = matches!(style.display, taffy::Display::Flex | taffy::Display::Grid) && node.el.tag != "button" || matches!(self.style(n).display, Display::Flex | Display::Grid | Display::InlineFlex | Display::InlineGrid);
        if flex_or_grid {
            for &k in &kids {
                if self.tree.nodes[k].is_text() {
                    if let Some(id) = self.words(n, &[k]) {
                        children.push(id);
                    }
                } else if let Some(id) = self.build(k) {
                    children.push(id);
                }
            }
        } else {
            let any_block = flowing.iter().any(|&k| !self.inline_level(k));
            let mut run: Vec<usize> = Vec::new();
            for &k in &kids {
                if self.out_of_flow(k) {
                    if let Some(id) = self.build(k) {
                        children.push(id);
                    }
                } else if self.inline_level(k) && (any_block || true) {
                    run.push(k);
                    continue;
                } else {
                    if !run.is_empty() {
                        if let Some(id) = self.words(n, &run) {
                            children.push(id);
                        }
                        run.clear();
                    }
                    if let Some(id) = self.build(k) {
                        children.push(id);
                    }
                }
            }
            if !run.is_empty() {
                if let Some(id) = self.words(n, &run) {
                    children.push(id);
                }
            }
        }
        // A select is as wide as the widest of its options, in whole pixels, whichever is chosen.
        if self.tree.nodes[n].el.get("pseudo") == Some("-internal-menulist-text") {
            let tree = self.tree;
            let options = tree.nodes[n].parent.into_iter().flat_map(|p| tree.nodes[p].kids.iter()).filter(|&&k| tree.nodes[k].el.tag == "option");
            let words = options.flat_map(|&o| tree.nodes[o].kids.iter()).filter_map(|&t| tree.nodes[t].el.text.as_deref());
            let bs = self.style(n);
            let wide = words.map(|w| self.fonts.widths(self.fonts.paragraph(bs, &[Piece::Words(w, bs, None)], true, self.scale)).1.ceil()).fold(0.0, f32::max);
            let id = self.taffy.new_leaf(Style2 { size: Size { width: length(wide), height: length(0.0) }, ..Default::default() }).ok()?;
            self.nodes.insert(id, (n, true));
            children.push(id);
        }
        let id = self.taffy.new_with_children(style, &children).ok()?;
        self.nodes.insert(id, (n, false));
        self.escapes(id, n);
        Some(id)
    }

    /// Whether an element is where the boxes in it put out of the flow are laid out.
    fn positioned(&self, n: usize) -> bool {
        let s = self.style(n);
        n == 0 || s.position != Position::Static || !s.transform.is_empty() || !s.filters.is_empty()
    }

    /// Kept to be laid out again when it is absolutely positioned in a parent that is not
    /// positioned, or placed by a length and a share of its parent together, as
    /// calc(var(--s) * 100% - 9px), which Taffy takes only one of.
    fn escapes(&mut self, id: NodeId, n: usize) {
        let s = self.style(n);
        let mixed = s.inset.iter().chain([&s.width, &s.height]).any(|l| matches!(l, Length::Mixed(..)));
        if s.position == Position::Absolute && (mixed || self.tree.nodes[n].parent.is_some_and(|p| !self.positioned(p))) {
            self.escaped.push((id, n));
        }
    }

    /// The corner of a box on the page, as laid out so far.
    fn corner(&self, id: NodeId) -> (f32, f32) {
        let (mut x, mut y, mut at) = (0.0, 0.0, Some(id));
        while let Some(i) = at {
            let p = self.moved.get(&i).copied().unwrap_or_else(|| self.taffy.layout(i).map(|l| l.location).unwrap_or(taffy::Point::ZERO));
            x += p.x;
            y += p.y;
            at = self.taffy.parent(i);
        }
        (x, y)
    }

    /// Lays out again what is absolutely positioned in a parent that is not: in the padding box
    /// of its nearest positioned ancestor, as the browser does.
    fn place_escaped(&mut self) {
        if self.escaped.is_empty() {
            return;
        }
        let of: HashMap<usize, NodeId> = self.nodes.iter().filter(|(_, (_, anonymous))| !anonymous).map(|(&id, &(n, _))| (n, id)).collect();
        let mut all = std::mem::take(&mut self.escaped);
        // Those outside first: what is in them is placed after them.
        all.sort_by_key(|&(_, n)| n);
        for (id, n) in all {
            let mut c = self.tree.nodes[n].parent;
            while let Some(p) = c.filter(|&p| !self.positioned(p)) {
                c = self.tree.nodes[p].parent;
            }
            let (Some(cb), Some(parent)) = (c.and_then(|c| of.get(&c).copied()), self.taffy.parent(id)) else { continue };
            let (Ok(cl), Ok(me)) = (self.taffy.layout(cb).cloned(), self.taffy.layout(id).cloned()) else { continue };
            let (cx, cy) = self.corner(cb);
            let (px, py) = self.corner(parent);
            let (ox, oy) = (cx + cl.border.left, cy + cl.border.top);
            let (cw, ch) = (cl.size.width - cl.border.left - cl.border.right, cl.size.height - cl.border.top - cl.border.bottom);
            let s = self.style(n);
            let em = s.font_size;
            let at = |l: Length, of: f32| match l {
                Length::Auto => None,
                Length::Percent(p) => Some(p / 100.0 * of),
                Length::Mixed(v, p) => Some(v * self.scale + p / 100.0 * of),
                _ => Some(self.px(l, em)),
            };
            // A width or height as given is of the content box, unless it is of the border box.
            let (extra_w, extra_h) = if s.border_box { (0.0, 0.0) } else { (me.padding.left + me.padding.right + me.border.left + me.border.right, me.padding.top + me.padding.bottom + me.border.top + me.border.bottom) };
            let side = |start: Option<f32>, end: Option<f32>, size: Option<f32>, m0: f32, m1: f32, room: f32, now: f32, extra: f32| {
                let size = match (size, start, end) {
                    (Some(v), _, _) => v + extra,
                    (None, Some(a), Some(b)) => room - a - b - m0 - m1,
                    _ => now,
                };
                let at = match (start, end) {
                    (Some(a), _) => Some(a + m0),
                    (None, Some(b)) => Some(room - b - m1 - size),
                    _ => None,
                };
                (size.max(0.0), at)
            };
            let (m0x, m1x, m0y, m1y) = (at(s.margin[3], cw).unwrap_or(0.0), at(s.margin[1], cw).unwrap_or(0.0), at(s.margin[0], cw).unwrap_or(0.0), at(s.margin[2], cw).unwrap_or(0.0));
            let (w, x) = side(at(s.inset[3], cw), at(s.inset[1], cw), at(s.width, cw), m0x, m1x, cw, me.size.width, extra_w);
            let (h, y) = side(at(s.inset[0], ch), at(s.inset[2], ch), at(s.height, ch), m0y, m1y, ch, me.size.height, extra_h);
            let (ax, ay) = self.corner(id);
            let place = taffy::Point { x: x.map_or(ax, |x| ox + x) - px, y: y.map_or(ay, |y| oy + y) - py };
            if (w - me.size.width).abs() > 0.001 || (h - me.size.height).abs() > 0.001 {
                let mut style = self.taffy.style(id).cloned().unwrap_or_default();
                style.size = Size { width: length(w), height: length(h) };
                style.min_size = Size::auto();
                style.max_size = Size::auto();
                style.box_sizing = taffy::BoxSizing::BorderBox;
                style.inset = taffy::Rect::auto();
                style.margin = taffy::Rect::zero();
                let _ = self.taffy.set_style(id, style);
                compute(self, id, w, h);
            }
            self.moved.insert(id, place);
        }
    }

    /// A box for a run of inline content of `block`: its words and inline boxes.
    fn words(&mut self, block: usize, run: &[usize]) -> Option<NodeId> {
        let mut flat: Vec<(usize, bool)> = Vec::new();
        for &k in run {
            self.flatten(k, &mut flat);
        }
        if flat.is_empty() {
            return None;
        }
        let mut rooms = Vec::new();
        let mut pieces_src: Vec<(usize, bool, f32, f32, f32)> = Vec::new();
        for &(k, room) in &flat {
            if room {
                let tree = self.tree;
                let node = &tree.nodes[k];
                let atom = !Self::is_picture(node) && node.kids.iter().any(|&c| self.shown(c));
                let built = if atom { self.build(k) } else { None };
                let s = &tree.nodes[k].style;
                let em = s.font_size;
                let mut base = None;
                let (w, h) = if let Some(id) = built {
                    compute_in(self, id, Size { width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent });
                    self.atoms.insert(k, id);
                    let l = *self.taffy.layout(id).expect("laid out");
                    // Its baseline: a flex or grid box's is its first item's, or that item's
                    // bottom edge; an inline block's is its last line's.
                    base = if s.display == Display::InlineBlock {
                        self.baseline(id, true)
                    } else {
                        self.taffy.children(id).unwrap_or_default().into_iter().find(|&c| !self.out_of_flow(self.nodes[&c].0)).map(|c| {
                            let cl = self.taffy.layout(c).expect("laid out");
                            cl.location.y + self.baseline(c, false).unwrap_or(cl.size.height)
                        })
                    };
                    (l.size.width, l.size.height)
                } else {
                    let natural = (self.pictures)(node).unwrap_or((0.0, 0.0));
                    let ratio = (natural.0 > 0.0 && natural.1 > 0.0).then(|| natural.0 / natural.1);
                    match (s.width.is_auto(), s.height.is_auto(), ratio) {
                        (true, false, Some(r)) => (self.px(s.height, em) * r, self.px(s.height, em)),
                        (false, true, Some(r)) => (self.px(s.width, em), self.px(s.width, em) / r),
                        _ => (if s.width.is_auto() { natural.0 * self.scale } else { self.px(s.width, em) }, if s.height.is_auto() { natural.1 * self.scale } else { self.px(s.height, em) }),
                    }
                };
                let s = self.style(k);
                let wide = w + self.px(s.margin[1], em) + self.px(s.margin[3], em);
                let tall = h + self.px(s.margin[0], em) + self.px(s.margin[2], em);
                // Without a baseline of its own, the bottom of its margin box sits on the line's.
                let base = base.map_or(tall, |v| v + self.px(s.margin[0], em));
                pieces_src.push((k, true, wide, tall, base));
                rooms.push(k);
            } else {
                pieces_src.push((k, false, 0.0, 0.0, 0.0));
            }
        }
        let pieces: Vec<Piece> = pieces_src
            .iter()
            .map(|&(k, room, w, h, base)| {
                if room {
                    Piece::Room(w, h, base)
                } else {
                    let node = &self.tree.nodes[k];
                    Piece::Words(node.el.text.as_deref().unwrap_or(""), &node.style, None)
                }
            })
            .collect();
        let bs = self.style(block);
        let one_line = bs.nowrap;
        let key = self.fonts.paragraph(bs, &pieces, one_line, self.scale);
        let style = Style2 { display: taffy::Display::Block, direction: if bs.rtl { taffy::Direction::Rtl } else { taffy::Direction::Ltr }, ..Default::default() };
        let words = flat.iter().filter(|(_, room)| !room).map(|&(k, _)| k).collect();
        let id = self.taffy.new_leaf_with_context(style, Leaf::Words { key, one_line, rooms, words }).ok()?;
        self.nodes.insert(id, (block, true));
        Some(id)
    }

    /// From the top of a laid out box to the baseline of its first line, or of its last.
    fn baseline(&self, id: NodeId, last: bool) -> Option<f32> {
        if let Some(Leaf::Words { key, .. }) = self.taffy.get_node_context(id) {
            let lines = self.fonts.lines(*key);
            let more = if last { (self.taffy.layout(id).ok()?.size.height - lines.height).max(0.0) } else { 0.0 };
            return Some(more + lines.baseline + lines.raise);
        }
        let mut kids = self.taffy.children(id).ok()?;
        if last {
            kids.reverse();
        }
        kids.into_iter().filter(|c| !self.out_of_flow(self.nodes[c].0)).find_map(|c| Some(self.taffy.layout(c).ok()?.location.y + self.baseline(c, last)?))
    }

    /// Text in order, and inline boxes as rooms; inline elements are gone into their words.
    fn flatten(&self, n: usize, out: &mut Vec<(usize, bool)>) {
        if !self.shown(n) {
            return;
        }
        let node = &self.tree.nodes[n];
        if node.is_text() {
            out.push((n, false));
        } else if node.style.display == Display::Inline && !Self::is_picture(node) {
            for &k in &node.kids {
                self.flatten(k, out);
            }
        } else {
            out.push((n, true));
        }
    }
}

/// A length as Chromium's layout holds it: in 64ths of a pixel, the rest cut off.
pub fn fixed(v: f32) -> f32 {
    (v * 64.0).trunc() / 64.0
}

/// The width of words as Chromium's layout holds it: in 64ths of a pixel, rounded up.
pub fn fixed_up(v: f32) -> f32 {
    (v * 64.0 - 1e-3).ceil() / 64.0
}

fn collect(b: &Builder, id: NodeId, x: f32, y: f32, out: &mut Boxes) -> usize {
    let mut l = *b.taffy.layout(id).expect("laid out");
    if let Some(&p) = b.moved.get(&id) {
        l.location = p;
    }
    let l = &l;
    let (node, anonymous) = b.nodes[&id];
    // Where it is exactly; its edges snapped to whole pixels, each to the nearest.
    // Offsets down the page are in 64ths too, as the browser keeps them: what
    // centering halves is cut down. Across, the page runs from the right: not there.
    let at64 = |v: f32| ((v * 64.0 + 1e-3).trunc()) / 64.0;
    // From the right it is the room at its right that is cut down.
    let holder = b.taffy.parent(id);
    let across = match holder.filter(|p| b.nodes.get(p).is_some_and(|n| b.style(n.0).rtl)).and_then(|p| b.taffy.layout(p).ok()) {
        Some(p) => p.size.width - at64(p.size.width - l.location.x - l.size.width) - at64(l.size.width),
        None => at64(l.location.x),
    };
    let (ex, ey) = (x + across, y + at64(l.location.y));
    let mut rect = Rect::from_ltrb(ex.round(), ey.round(), (ex + l.size.width).round(), (ey + l.size.height).round());
    // As in Chromium, what is thinner than a pixel is not snapped away: it keeps one.
    if rect.width() == 0.0 && l.size.width > 4.0 / 64.0 {
        rect.right += 1.0;
    }
    if rect.height() == 0.0 && l.size.height > 4.0 / 64.0 {
        rect.bottom += 1.0;
    }
    let at = out.items.len();
    out.items.push(Item {
        node,
        anonymous,
        rect,
        exact: Rect::from_xywh(ex, ey, l.size.width, l.size.height),
        border: [l.border.top, l.border.right, l.border.bottom, l.border.left],
        padding: [l.padding.top, l.padding.right, l.padding.bottom, l.padding.left],
        kids: Vec::new(),
        text: None,
        content: { let r = l.scrollable_overflow_rect.rect(); (r.right.max(l.size.width), r.bottom.max(l.size.height)) },
    });
    if !anonymous {
        out.of.insert(node, at);
    }
    if let Some(Leaf::Words { key, rooms, words, .. }) = b.taffy.get_node_context(id) {
        let width = (l.size.width + 0.01).max(1.0);
        let mut room_items = Vec::new();
        let places = b.fonts.with(*key, width, |p| p.get_rects_for_placeholders()).unwrap_or_default();
        let shift = b.fonts.shift(*key, width);
        // The rooms among the words stand on the line where the browser has it, not where
        // Skia rounds the words to: from Skia's baseline of their line to the browser's.
        let own = b.fonts.lines(*key);
        let bases: Vec<f32> = b.fonts.with(*key, width, |p| p.get_line_metrics().iter().map(|m| m.baseline as f32).collect()).unwrap_or_default();
        let ends: Vec<f32> = b.fonts.with(*key, width, |p| p.get_line_metrics().iter().scan(0.0f32, |y, m| { *y += m.height as f32; Some(*y) }).collect()).unwrap_or_default();
        let drop_at = |middle: f32| {
            let i = ends.iter().position(|e| middle < *e).unwrap_or(ends.len().saturating_sub(1));
            bases.get(i).map_or(b.fonts.drop(*key), |base| i as f32 * own.height + own.baseline + own.raise - base)
        };
        for (i, &k) in rooms.iter().enumerate() {
            let s = &b.tree.nodes[k].style;
            let em = s.font_size;
            let place = places.get(i).map(|r| r.rect).unwrap_or(Rect::new_empty());
            let drop = drop_at(place.center_y());
            let (mt, ml) = (b.px(s.margin[0], em), b.px(s.margin[3], em));
            let (mr, mb) = (b.px(s.margin[1], em), b.px(s.margin[2], em));
            let exact = Rect::from_ltrb(ex + shift + place.left + ml, ey + drop + place.top + mt, ex + shift + place.right - mr, ey + drop + place.bottom - mb);
            if let Some(&atom) = b.atoms.get(&k) {
                let own = b.taffy.layout(atom).expect("laid out").location;
                room_items.push(collect(b, atom, exact.left - own.x, exact.top - own.y, out));
                continue;
            }
            let r = Rect::from_ltrb(exact.left.round(), exact.top.round(), exact.right.round(), exact.bottom.round());
            let item = out.items.len();
            out.items.push(Item { node: k, anonymous: false, rect: r, exact, border: [0.0; 4], padding: [0.0; 4], kids: Vec::new(), text: None, content: (0.0, 0.0) });
            out.of.insert(k, item);
            room_items.push(item);
        }
        out.items[at].text = Some(Text { key: *key, width, rooms: room_items, words: words.clone() });
    }
    let kids: Vec<usize> = b.taffy.children(id).unwrap_or_default().into_iter().map(|k| collect(b, k, ex, ey, out)).collect();
    out.items[at].kids = kids;
    at
}

fn gap(l: Length) -> Length {
    if l.is_auto() {
        Length::Px(0.0)
    } else {
        l
    }
}

fn overflow(o: Overflow) -> taffy::Overflow {
    match o {
        Overflow::Visible => taffy::Overflow::Visible,
        Overflow::Clip => taffy::Overflow::Clip,
        Overflow::Hidden => taffy::Overflow::Hidden,
        Overflow::Auto | Overflow::Scroll => taffy::Overflow::Scroll,
    }
}

fn content(a: Align) -> AlignContent {
    match a {
        Align::Normal => AlignContent::NORMAL,
        Align::Start | Align::Baseline => AlignContent::START,
        Align::End => AlignContent::END,
        Align::Center => AlignContent::CENTER,
        Align::Stretch => AlignContent::STRETCH,
        Align::SpaceBetween => AlignContent::SPACE_BETWEEN,
        Align::SpaceAround => AlignContent::SPACE_AROUND,
        Align::SpaceEvenly => AlignContent::SPACE_EVENLY,
    }
}

fn items(a: Align) -> AlignItems {
    match a {
        Align::Normal => AlignItems::NORMAL,
        Align::Start => AlignItems::START,
        Align::End => AlignItems::END,
        Align::Center | Align::SpaceAround | Align::SpaceEvenly => AlignItems::CENTER,
        Align::Stretch | Align::SpaceBetween => AlignItems::STRETCH,
        Align::Baseline => AlignItems::BASELINE,
    }
}

/// One track: a length, fr, auto, minmax().
fn track(w: &str, scale: f32) -> Option<TrackSizingFunction> {
    if let Some(inner) = w.strip_prefix("minmax(").and_then(|s| s.strip_suffix(')')) {
        let parts = crate::css::split_top(inner, ',');
        let [a, b] = parts.as_slice() else { return None };
        return Some(minmax(min_track(a.trim(), scale)?, max_track(b.trim(), scale)?));
    }
    Some(minmax(min_track(w, scale)?, max_track(w, scale)?))
}

/// The tracks of grid-auto-columns or grid-auto-rows, used in turn.
fn auto_tracks(text: &str, scale: f32) -> Vec<TrackSizingFunction> {
    crate::css::split_top(text.trim(), ' ').into_iter().filter(|w| !w.is_empty()).filter_map(|w| track(w, scale)).collect()
}

/// Tracks as grid-template-columns writes them: lengths, fr, auto, minmax(), repeat().
fn tracks(text: &str, scale: f32) -> Vec<GridTemplateComponent<String>> {
    let one = |w: &str| track(w, scale);
    let mut out = Vec::new();
    for w in crate::css::split_top(text.trim(), ' ').into_iter().filter(|w| !w.is_empty()) {
        if let Some(inner) = w.strip_prefix("repeat(").and_then(|s| s.strip_suffix(')')) {
            let parts = crate::css::split_top(inner, ',');
            let count = match parts[0].trim() {
                "auto-fit" => RepetitionCount::AutoFit,
                "auto-fill" => RepetitionCount::AutoFill,
                n => RepetitionCount::Count(n.parse().unwrap_or(1)),
            };
            let list: Vec<TrackSizingFunction> = crate::css::split_top(parts[1..].join(",").trim(), ' ').into_iter().filter(|w| !w.is_empty()).filter_map(one).collect();
            out.push(GridTemplateComponent::Repeat(GridTemplateRepetition { count, tracks: list, line_names: Vec::new() }));
        } else if let Some(t) = one(w) {
            out.push(GridTemplateComponent::Single(t));
        }
    }
    out
}

fn min_track(w: &str, scale: f32) -> Option<MinTrackSizingFunction> {
    Some(match w {
        "auto" => MinTrackSizingFunction::auto(),
        "min-content" => MinTrackSizingFunction::min_content(),
        "max-content" => MinTrackSizingFunction::max_content(),
        _ if w.ends_with("fr") => MinTrackSizingFunction::auto(),
        _ => match crate::values::parse_length(w)? {
            Length::Px(v) => MinTrackSizingFunction::length(fixed(v * scale)),
            Length::Percent(p) => MinTrackSizingFunction::percent(p / 100.0),
            _ => MinTrackSizingFunction::auto(),
        },
    })
}

fn max_track(w: &str, scale: f32) -> Option<MaxTrackSizingFunction> {
    Some(match w {
        "auto" => MaxTrackSizingFunction::auto(),
        "min-content" => MaxTrackSizingFunction::min_content(),
        "max-content" => MaxTrackSizingFunction::max_content(),
        _ if w.ends_with("fr") => MaxTrackSizingFunction::fr(w.trim_end_matches("fr").parse().ok()?),
        _ => match crate::values::parse_length(w)? {
            Length::Px(v) => MaxTrackSizingFunction::length(fixed(v * scale)),
            Length::Percent(p) => MaxTrackSizingFunction::percent(p / 100.0),
            _ => MaxTrackSizingFunction::auto(),
        },
    })
}

fn placement(text: &str) -> taffy::Line<GridPlacement<String>> {
    let one = |w: &str| -> GridPlacement<String> {
        let w = w.trim();
        if let Some(n) = w.strip_prefix("span") {
            return GridPlacement::Span(n.trim().parse().unwrap_or(1));
        }
        match w.parse::<i16>() {
            Ok(n) => GridPlacement::from_line_index(n),
            Err(_) => GridPlacement::Auto,
        }
    };
    match text.split_once('/') {
        Some((a, b)) => taffy::Line { start: one(a), end: one(b) },
        None => taffy::Line { start: one(text), end: GridPlacement::Auto },
    }
}
