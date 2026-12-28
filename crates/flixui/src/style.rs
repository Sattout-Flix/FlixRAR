//! Which rules hold for each element, and what its style comes to: the cascade
//! of a browser, for what the sheets of Flix Desk say.
use crate::css::{AttrTest, Combinator, Compound, Decl, Pseudo, PseudoElement, Rule, Selector, Sheet};
use crate::dom::{El, Handler, Svg};
use crate::values::*;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Display {
    None,
    #[default]
    Inline,
    Block,
    InlineBlock,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
}

impl Display {
    pub fn is_inline_level(self) -> bool {
        matches!(self, Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineGrid)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Clip,
    Auto,
    Scroll,
}

impl Overflow {
    pub fn scrolls(self) -> bool {
        matches!(self, Overflow::Auto | Overflow::Scroll)
    }
    pub fn clips(self) -> bool {
        self != Overflow::Visible
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Normal,
    Start,
    End,
    Center,
    Stretch,
    Baseline,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Start,
    End,
    Left,
    Right,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum LineHeight {
    #[default]
    Normal,
    Number(f32),
    Px(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Default,
    Pointer,
    Text,
    Grab,
    Grabbing,
    Cross,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    /// A property, or "all".
    pub property: String,
    pub duration: f32,
    pub easing: Easing,
    pub delay: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub duration: f32,
    pub easing: Easing,
    /// f32::INFINITY for ever.
    pub iterations: f32,
    pub alternate: bool,
    pub delay: f32,
}

/// What an element comes to. Lengths that depend on its box stay lengths.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub vars: Rc<HashMap<String, String>>,
    // Handed down to the children.
    pub color: Color,
    pub font_family: Rc<Vec<String>>,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub line_height: LineHeight,
    pub letter_spacing: f32,
    pub text_align: TextAlign,
    pub rtl: bool,
    pub nowrap: bool,
    /// overflow-wrap: anywhere or break-word: a word wider than the line is broken within.
    pub break_words: bool,
    pub hidden: bool,
    pub cursor: Cursor,
    pub pointer_events: bool,
    pub text_shadow: Rc<Vec<Shadow>>,
    pub tabular: bool,
    /// Whether color-scheme is dark: the browser's own colors, as a list's, are dark ones.
    pub dark: bool,
    pub fill: Option<Color>,
    pub stroke: Option<Color>,
    pub stroke_width: f32,
    pub round_caps: bool,
    pub round_joins: bool,
    /// -webkit-text-stroke: its width and color, around each letter.
    pub text_stroke: Option<(f32, Color)>,
    /// How much it and what is in it are enlarged, as the zoom property says:
    /// its own times its parent's. Lengths in pixels are computed so many times larger.
    pub zoom: f32,
    // Its own.
    pub display: Display,
    pub position: Position,
    /// top, right, bottom, left.
    pub inset: [Length; 4],
    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub min_height: Length,
    pub max_width: Length,
    pub max_height: Length,
    pub aspect_ratio: Option<f32>,
    pub margin: [Length; 4],
    pub padding: [Length; 4],
    pub border: [f32; 4],
    pub border_color: [Color; 4],
    pub dashed: bool,
    /// Top left, top right, bottom right, bottom left.
    pub radius: [Length; 4],
    /// Between rows, between columns.
    pub gap: (Length, Length),
    pub column: bool,
    pub reverse: bool,
    pub wrap: bool,
    pub grow: f32,
    pub shrink: f32,
    pub basis: Length,
    pub justify_content: Align,
    pub align_items: Align,
    pub align_self: Align,
    pub align_content: Align,
    pub justify_items: Align,
    pub justify_self: Align,
    pub columns: Option<Rc<String>>,
    pub rows: Option<Rc<String>>,
    /// grid-auto-columns and grid-auto-rows: the size of tracks the template has not.
    pub auto_columns: Option<Rc<String>>,
    pub auto_rows: Option<Rc<String>>,
    pub grid_column: Option<Rc<String>>,
    pub grid_row: Option<Rc<String>>,
    /// grid-auto-flow: by columns rather than by rows; and dense.
    pub flow_columns: bool,
    pub dense: bool,
    pub overflow: (Overflow, Overflow),
    pub z_index: Option<i32>,
    pub isolate: bool,
    /// container-type: inline-size: what it holds asks how wide it is (@container).
    pub container: bool,
    /// box-sizing: border-box; content-box at first, as ::before and ::after keep it when
    /// the page sets it on `*`, which does not reach them.
    pub border_box: bool,
    /// object-fit: cover, for a picture: as large as fills its box, cut at the sides.
    pub cover: bool,
    /// object-fit: contain: all of the picture in the middle of its box, never larger than it is.
    pub contain: bool,
    pub background: Rc<Vec<Layer>>,
    pub background_color: Color,
    pub background_clip: BoxKind,
    pub shadows: Rc<Vec<Shadow>>,
    pub opacity: f32,
    pub filters: Rc<Vec<Filter>>,
    pub backdrop: Rc<Vec<Filter>>,
    /// `will-change: transform`: it has a layer of its own in the browser.
    pub moves: bool,
    /// The color of the thin bar at its side where it scrolls (scrollbar-width: thin).
    pub bar: Option<Color>,
    pub mask: Rc<Vec<Layer>>,
    pub mask_exclude: bool,
    pub transform: Rc<Vec<Transform>>,
    /// The translate property, applied before transform.
    pub translate: Option<(Length, Length)>,
    pub transform_origin: (Length, Length),
    pub transitions: Rc<Vec<Transition>>,
    pub animation: Option<Rc<Animation>>,
    pub content: Option<Rc<String>>,
    /// The corner radius of the rectangle that offset-path follows.
    pub offset_path: Option<f32>,
    pub offset_distance: Length,
    pub ellipsis: bool,
    pub outline: Option<(f32, Color, f32)>,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            vars: Rc::default(),
            color: Color::BLACK,
            font_family: Rc::new(vec!["Segoe UI".into()]),
            font_size: 16.0,
            font_weight: 400,
            italic: false,
            line_height: LineHeight::Normal,
            letter_spacing: 0.0,
            text_align: TextAlign::Start,
            rtl: false,
            nowrap: false,
            break_words: false,
            hidden: false,
            cursor: Cursor::Default,
            pointer_events: true,
            text_shadow: Rc::default(),
            tabular: false,
            dark: false,
            fill: Some(Color::BLACK),
            stroke: None,
            stroke_width: 1.0,
            round_caps: false,
            round_joins: false,
            text_stroke: None,
            zoom: 1.0,
            display: Display::Inline,
            position: Position::Static,
            inset: [Length::Auto; 4],
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            aspect_ratio: None,
            margin: [Length::Px(0.0); 4],
            padding: [Length::Px(0.0); 4],
            border: [0.0; 4],
            border_color: [Color::BLACK; 4],
            dashed: false,
            radius: [Length::Px(0.0); 4],
            gap: (Length::Auto, Length::Auto),
            column: false,
            reverse: false,
            wrap: false,
            grow: 0.0,
            shrink: 1.0,
            basis: Length::Auto,
            justify_content: Align::Normal,
            align_items: Align::Normal,
            align_self: Align::Normal,
            align_content: Align::Normal,
            justify_items: Align::Normal,
            justify_self: Align::Normal,
            columns: None,
            rows: None,
            auto_columns: None,
            auto_rows: None,
            grid_column: None,
            grid_row: None,
            flow_columns: false,
            dense: false,
            overflow: (Overflow::Visible, Overflow::Visible),
            z_index: None,
            isolate: false,
            container: false,
            border_box: false,
            cover: false,
            contain: false,
            background: Rc::default(),
            background_color: Color::TRANSPARENT,
            background_clip: BoxKind::Border,
            shadows: Rc::default(),
            opacity: 1.0,
            filters: Rc::default(),
            backdrop: Rc::default(),
            moves: false,
            bar: None,
            mask: Rc::default(),
            mask_exclude: false,
            transform: Rc::default(),
            translate: None,
            transform_origin: (Length::Percent(50.0), Length::Percent(50.0)),
            transitions: Rc::default(),
            animation: None,
            content: None,
            offset_path: None,
            offset_distance: Length::Px(0.0),
            ellipsis: false,
            outline: None,
        }
    }
}

impl Style {
    /// What a child starts from: only what is handed down.
    fn inherit(&self) -> Style {
        Style {
            vars: self.vars.clone(),
            color: self.color,
            font_family: self.font_family.clone(),
            font_size: self.font_size,
            font_weight: self.font_weight,
            italic: self.italic,
            line_height: self.line_height,
            letter_spacing: self.letter_spacing,
            text_align: self.text_align,
            rtl: self.rtl,
            nowrap: self.nowrap,
            break_words: self.break_words,
            hidden: self.hidden,
            cursor: self.cursor,
            pointer_events: self.pointer_events,
            text_shadow: self.text_shadow.clone(),
            tabular: self.tabular,
            dark: self.dark,
            fill: self.fill,
            stroke: self.stroke,
            stroke_width: self.stroke_width,
            round_caps: self.round_caps,
            round_joins: self.round_joins,
            text_stroke: self.text_stroke,
            zoom: self.zoom,
            ..Style::default()
        }
    }

    /// Whether its children are laid out by flex or grid: then z-index counts
    /// for them without a position.
    pub fn lays_out_items(&self) -> bool {
        matches!(self.display, Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid)
    }

    /// In which layer of its parent's it is painted, if it is not painted in
    /// the flow: placed elements, flex items with a z-index, and those with a
    /// layer of their own are painted after the flow, by their z-index.
    pub fn layer(&self, item_of_flex: bool) -> Option<i32> {
        let z = self.z_index.filter(|_| self.position != Position::Static || item_of_flex);
        if z.is_some() {
            return z;
        }
        (self.position != Position::Static || self.opacity < 1.0 || !self.filters.is_empty() || !self.transform.is_empty() || self.translate.is_some() || !self.mask.is_empty() || !self.backdrop.is_empty() || self.offset_path.is_some()).then_some(0)
    }

    /// Whether the element makes a layer of its own when it is painted.
    pub fn stacks(&self) -> bool {
        self.z_index.is_some() && self.position != Position::Static || self.opacity < 1.0 || !self.filters.is_empty() || !self.transform.is_empty() || self.translate.is_some() || self.isolate || !self.backdrop.is_empty() || !self.mask.is_empty()
    }
}

thread_local! {
    /// Seconds spent matching rules, and computing styles, while measured.
    pub static TIMES: std::cell::RefCell<(f64, f64)> = const { std::cell::RefCell::new((0.0, 0.0)) };
}

/// One element of the page, or what ::before or ::after made.
#[derive(Clone)]
pub struct Node {
    pub el: El,
    pub parent: Option<usize>,
    pub kids: Vec<usize>,
    pub made: Option<PseudoElement>,
    pub key: u64,
    pub style: Style,
}

impl Node {
    pub fn is_text(&self) -> bool {
        self.el.tag == "#text"
    }
    pub fn handler(&self, which: fn(&El) -> &Option<Handler>) -> Option<Handler> {
        which(&self.el).clone()
    }
    pub fn svg(&self) -> Option<&Rc<Svg>> {
        self.el.svg.as_ref()
    }
}

/// What the pointer and the keyboard are on, by the keys of the elements.
#[derive(Default, Clone, Debug)]
pub struct States {
    pub hover: HashSet<u64>,
    pub active: HashSet<u64>,
    pub focus: Option<u64>,
    /// Keyboard focus that should show its ring.
    pub focus_visible: bool,
}

#[derive(Clone)]
pub struct Tree {
    pub nodes: Vec<Node>,
}

impl Tree {
    /// The elements in order, the root first; each knows its parent and its children.
    pub fn new(root: El) -> Tree {
        let mut tree = Tree { nodes: Vec::new() };
        tree.add(root, None, 0, ROOT_KEY);
        tree
    }

    fn add(&mut self, mut el: El, parent: Option<usize>, index: usize, parent_key: u64) -> usize {
        let kids = std::mem::take(&mut el.kids);
        let key = key_of(parent_key, index, &el);
        let at = self.nodes.len();
        self.nodes.push(Node { el, parent, kids: Vec::new(), made: None, key, style: Style::default() });
        let ids: Vec<usize> = kids.into_iter().enumerate().map(|(i, k)| self.add(k, Some(at), i, key)).collect();
        self.nodes[at].kids = ids;
        at
    }

    fn elements(&self, of: usize) -> impl Iterator<Item = usize> + '_ {
        self.nodes[of].kids.iter().copied().filter(|&k| !self.nodes[k].is_text() && self.nodes[k].made.is_none())
    }

    fn siblings(&self, n: usize) -> (Vec<usize>, usize) {
        match self.nodes[n].parent {
            Some(p) => {
                let all: Vec<usize> = self.elements(p).collect();
                let at = all.iter().position(|&k| k == n).unwrap_or(0);
                (all, at)
            }
            None => (vec![n], 0),
        }
    }
}

/// What the root's key is made from.
pub const ROOT_KEY: u64 = 0xcbf29ce484222325;

/// An element's key: the same element of a page built again has the same key. From its
/// parent's key and its own key, or its place among its parent's children and its tag.
pub fn key_of(parent_key: u64, index: usize, el: &El) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parent_key.hash(&mut h);
    match &el.key {
        Some(k) => k.hash(&mut h),
        None => {
            index.hash(&mut h);
            el.tag.hash(&mut h);
        }
    }
    h.finish()
}

/// Rules found quickly by the last part of their selectors.
pub struct Styler {
    sheet: Rc<Sheet>,
    index: HashMap<String, Vec<(usize, usize)>>,
    cache: std::cell::RefCell<Cache>,
    pub less_motion: bool,
    /// How wide each container's content box was laid out, by its key, in pixels of the
    /// page: what @container asks of the nearest container around an element.
    pub containers: std::cell::RefCell<HashMap<u64, f32>>,
    /// The parts of selectors before a combinator that hold or not as the pointer is over
    /// or pressed on an element, or as it is checked: whether what they reach is in it (or
    /// after it), and the part without those states; None when it cannot be told apart.
    flips: Vec<(bool, Option<Compound>)>,
}

/// The states that the pointer, or a click, turns on and off.
fn flipping(p: &Pseudo) -> bool {
    matches!(p, Pseudo::Hover | Pseudo::Active | Pseudo::Focus | Pseudo::FocusVisible | Pseudo::Checked | Pseudo::Disabled)
}

/// Whether a selector inside :is(), :not() or :has() of this part speaks of those states.
fn flips_within(c: &Compound) -> bool {
    c.pseudos.iter().any(|p| match p {
        Pseudo::Not(l) | Pseudo::Is(l) | Pseudo::Has(l) => l.iter().any(|s| s.parts.iter().any(|(_, c)| c.pseudos.iter().any(flipping) || flips_within(c))),
        _ => false,
    })
}

#[derive(Default)]
struct Cache {
    backgrounds: HashMap<(String, u32), Rc<(Vec<Layer>, Option<Color>)>>,
    shadows: HashMap<(String, u32), Rc<Vec<Shadow>>>,
    filters: HashMap<(String, u32), Rc<Vec<Filter>>>,
    transforms: HashMap<String, Rc<Vec<Transform>>>,
}

fn color_key(c: Color) -> u32 {
    ((c.r as u32) << 24) ^ ((c.g as u32) << 16) ^ ((c.b as u32) << 8) ^ (c.a * 255.0) as u32
}

fn index_key(c: &Compound) -> String {
    if let Some(id) = &c.id {
        return format!("#{id}");
    }
    if let Some(class) = c.classes.first() {
        return format!(".{class}");
    }
    if let Some(tag) = &c.tag {
        return tag.clone();
    }
    "*".into()
}

impl Styler {
    pub fn new(sheet: Rc<Sheet>) -> Styler {
        let mut index: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (r, rule) in sheet.rules.iter().enumerate() {
            for (s, sel) in rule.selectors.iter().enumerate() {
                index.entry(index_key(&sel.parts.last().unwrap().1)).or_default().push((r, s));
            }
        }
        let mut flips = Vec::new();
        for rule in &sheet.rules {
            for sel in &rule.selectors {
                for (i, (_, c)) in sel.parts.iter().enumerate() {
                    let Some((next, _)) = sel.parts.get(i + 1) else {
                        // The element itself: restyled whenever its states flip. What is
                        // within :is() and the like of it may speak of others.
                        if flips_within(c) {
                            flips.push((true, None));
                            flips.push((false, None));
                        }
                        continue;
                    };
                    if !(c.pseudos.iter().any(flipping) || flips_within(c)) {
                        continue;
                    }
                    let deep = matches!(next, Combinator::Descendant | Combinator::Child);
                    let bare = (!flips_within(c)).then(|| Compound { pseudos: c.pseudos.iter().filter(|p| !flipping(p)).cloned().collect(), ..c.clone() });
                    if !flips.contains(&(deep, bare.clone())) {
                        flips.push((deep, bare));
                    }
                }
            }
        }
        Styler { sheet, index, cache: Default::default(), less_motion: false, containers: Default::default(), flips }
    }

    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }

    /// Gives every element its style, and makes what ::before and ::after hold.
    pub fn style(&self, tree: &mut Tree, states: &States, container_width: f32) {
        let order: Vec<usize> = (0..tree.nodes.len()).collect();
        for n in order {
            if tree.nodes[n].made.is_some() {
                continue;
            }
            let parent = tree.nodes[n].parent.map(|p| tree.nodes[p].style.clone());
            let base = parent.as_ref().map(Style::inherit).unwrap_or_default();
            if tree.nodes[n].is_text() {
                tree.nodes[n].style = Style { display: Display::Inline, ..base };
                continue;
            }
            let t0 = std::time::Instant::now();
            let decls = self.matched(tree, n, None, states, container_width);
            let t1 = t0.elapsed();
            let style = self.compute(&decls, &tree.nodes[n].el, base, parent.as_ref());
            TIMES.with(|t| { let mut t = t.borrow_mut(); t.0 += t1.as_secs_f64(); t.1 += (t0.elapsed() - t1).as_secs_f64(); });
            tree.nodes[n].style = style;
            for which in [PseudoElement::Before, PseudoElement::After] {
                let Some(style) = self.pseudo(tree, n, which, states, container_width) else { continue };
                let key = {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (tree.nodes[n].key, which as u8).hash(&mut h);
                    h.finish()
                };
                let words = style.content.as_ref().map(|c| c.to_string()).unwrap_or_default();
                let mut el = El { tag: "::".into(), ..Default::default() };
                if !words.is_empty() {
                    el.kids = vec![crate::dom::text(words)];
                }
                let at = tree.nodes.len();
                let kids = std::mem::take(&mut el.kids);
                tree.nodes.push(Node { el, parent: Some(n), kids: Vec::new(), made: Some(which), key, style: style.clone() });
                for k in kids {
                    let t = tree.nodes.len();
                    tree.nodes.push(Node { el: k, parent: Some(at), kids: Vec::new(), made: Some(which), key: key ^ 1, style: Style { display: Display::Inline, ..style.inherit() } });
                    tree.nodes[at].kids.push(t);
                }
                match which {
                    PseudoElement::Before => tree.nodes[n].kids.insert(0, at),
                    PseudoElement::After => tree.nodes[n].kids.push(at),
                }
            }
        }
    }

    /// The style of what ::before or ::after makes in an element, if it makes something.
    fn pseudo(&self, tree: &Tree, n: usize, which: PseudoElement, states: &States, container_width: f32) -> Option<Style> {
        let decls = self.matched(tree, n, Some(which), states, container_width);
        if decls.is_empty() {
            return None;
        }
        let own = &tree.nodes[n].style;
        let style = self.compute(&decls, &El::default(), own.inherit(), Some(own));
        (style.content.is_some() && style.display != Display::None).then_some(style)
    }

    /// Styles again the elements whose own style="" changed, and all in them;
    /// the others keep their styles. Gives the styles they had. None, with
    /// nothing changed, where what ::before or ::after make would change: then
    /// the page is styled anew.
    pub fn restyle(&self, tree: &mut Tree, changed: &[usize], states: &States, container_width: f32) -> Option<Vec<(usize, Style)>> {
        let mut dirty = vec![false; tree.nodes.len()];
        for &n in changed {
            dirty[n] = true;
        }
        let mut old: Vec<(usize, Style)> = Vec::new();
        // Parents come before their children, those that ::before and ::after made too.
        for n in 0..tree.nodes.len() {
            if !dirty[n] && !tree.nodes[n].parent.is_some_and(|p| dirty[p]) {
                continue;
            }
            dirty[n] = true;
            let Some(style) = self.restyled(tree, n, states, container_width) else {
                for (k, s) in old {
                    tree.nodes[k].style = s;
                }
                return None;
            };
            old.push((n, std::mem::replace(&mut tree.nodes[n].style, style)));
            let node = &tree.nodes[n];
            if node.made.is_none() && !node.is_text() {
                for which in [PseudoElement::Before, PseudoElement::After] {
                    let has = node.kids.iter().any(|&k| tree.nodes[k].made == Some(which) && !tree.nodes[k].is_text());
                    if !has && self.pseudo(tree, n, which, states, container_width).is_some() {
                        for (k, s) in old {
                            tree.nodes[k].style = s;
                        }
                        return None;
                    }
                }
            }
        }
        Some(old)
    }

    /// Elements whose states flipped (hovered, pressed, checked): each restyled, and
    /// what is in it only when its style changed or a selector reaches into it from
    /// those states; what comes after it only when one reaches there. As `restyle`.
    pub fn restyle_flipped(&self, tree: &mut Tree, flipped: &[usize], states: &States, container_width: f32) -> Option<Vec<(usize, Style)>> {
        let count = tree.nodes.len();
        let (mut own, mut whole) = (vec![false; count], vec![false; count]);
        for &n in flipped {
            own[n] = true;
            for (deep, bare) in &self.flips {
                if !bare.as_ref().is_none_or(|c| self.compound(tree, c, n, states)) {
                    continue;
                }
                if *deep {
                    whole[n] = true;
                } else if let Some(p) = tree.nodes[n].parent {
                    let kids = &tree.nodes[p].kids;
                    if let Some(at) = kids.iter().position(|&k| k == n) {
                        for &k in &kids[at + 1..] {
                            whole[k] = true;
                        }
                    }
                }
            }
        }
        let (mut all_in, mut changed, mut done) = (vec![false; count], vec![false; count], vec![false; count]);
        let mut old: Vec<(usize, Style)> = Vec::new();
        // Parents come before their children, those that ::before and ::after made too.
        for n in 0..count {
            let parent = tree.nodes[n].parent;
            let under = |flags: &Vec<bool>| parent.is_some_and(|p| flags[p]);
            let made = tree.nodes[n].made.is_some() && under(&done);
            if !(own[n] || whole[n] || under(&all_in) || under(&changed) || made) {
                continue;
            }
            all_in[n] = whole[n] || under(&all_in);
            let Some(style) = self.restyled(tree, n, states, container_width) else {
                for (k, s) in old {
                    tree.nodes[k].style = s;
                }
                return None;
            };
            done[n] = true;
            changed[n] = style != tree.nodes[n].style;
            old.push((n, std::mem::replace(&mut tree.nodes[n].style, style)));
            let node = &tree.nodes[n];
            if node.made.is_none() && !node.is_text() {
                for which in [PseudoElement::Before, PseudoElement::After] {
                    let has = node.kids.iter().any(|&k| tree.nodes[k].made == Some(which) && !tree.nodes[k].is_text());
                    if !has && self.pseudo(tree, n, which, states, container_width).is_some() {
                        for (k, s) in old {
                            tree.nodes[k].style = s;
                        }
                        return None;
                    }
                }
            }
        }
        Some(old)
    }

    /// The style of one element anew, its parent's style being new already.
    fn restyled(&self, tree: &Tree, n: usize, states: &States, container_width: f32) -> Option<Style> {
        let node = &tree.nodes[n];
        let parent = node.parent.map(|p| &tree.nodes[p].style);
        let base = parent.map(Style::inherit).unwrap_or_default();
        if node.is_text() {
            return Some(Style { display: Display::Inline, ..base });
        }
        if let Some(which) = node.made {
            let style = self.pseudo(tree, node.parent?, which, states, container_width)?;
            return (style.content == node.style.content).then_some(style);
        }
        let decls = self.matched(tree, n, None, states, container_width);
        Some(self.compute(&decls, &node.el, base, parent))
    }

    /// The styles of the stops of an animation, for an element as it is styled.
    pub fn stops(&self, tree: &Tree, n: usize, name: &str) -> Option<Vec<(f32, Style)>> {
        let frames = self.sheet.keyframes.get(name)?;
        let node = &tree.nodes[n];
        let parent = node.parent.map(|p| &tree.nodes[p].style);
        Some(frames.stops.iter().map(|(at, decls)| (*at, self.compute(decls, &node.el, node.style.clone(), parent))).collect())
    }

    /// The declarations that hold, from the weakest to the strongest.
    /// How wide the nearest container around the element is, as it was laid out; none
    /// before it was, or when there is none: then @container does not hold.
    fn container_width(&self, tree: &Tree, n: usize) -> Option<f32> {
        let mut at = tree.nodes[n].parent;
        while let Some(p) = at {
            if tree.nodes[p].style.container {
                return self.containers.borrow().get(&tree.nodes[p].key).copied();
            }
            at = tree.nodes[p].parent;
        }
        None
    }

    fn matched(&self, tree: &Tree, n: usize, which: Option<PseudoElement>, states: &States, _viewport: f32) -> Vec<Decl> {
        let node = &tree.nodes[n];
        let mut keys = vec!["*".to_string(), node.el.tag.clone()];
        keys.extend(node.el.classes.iter().map(|c| format!(".{c}")));
        if let Some(id) = &node.el.id {
            keys.push(format!("#{id}"));
        }
        let mut found: Vec<((u16, u16, u16), usize, &Rule)> = Vec::new();
        let mut seen = HashSet::new();
        for k in &keys {
            for &(r, s) in self.index.get(k).map(Vec::as_slice).unwrap_or(&[]) {
                let rule = &self.sheet.rules[r];
                if rule.less_motion && !self.less_motion || rule.container_max.is_some_and(|m| self.container_width(tree, n).is_none_or(|w| w > m)) {
                    continue;
                }
                let sel = &rule.selectors[s];
                if sel.element != which || !self.matches(tree, sel, n, states) {
                    continue;
                }
                if seen.insert((r, s)) {
                    found.push((sel.specificity, r, rule));
                }
            }
        }
        // A rule with several selectors that hold counts once, as the strongest.
        found.sort_by(|a, b| (a.1, b.0).cmp(&(b.1, a.0)));
        found.dedup_by_key(|f| f.1);
        // The page's rules over the browser's, whatever their selectors; then by selector, then by order.
        let page = self.sheet.page_from;
        found.sort_by(|a, b| (a.1 >= page, a.0, a.1).cmp(&(b.1 >= page, b.0, b.1)));
        let mut normal: Vec<Decl> = Vec::new();
        let mut important: Vec<Decl> = Vec::new();
        // The attributes of an svg shape that style it, under every rule of the sheet.
        if which.is_none() && crate::dom::is_shape(&node.el.tag) {
            for k in ["fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "opacity"] {
                if let Some(v) = node.el.get(k) {
                    normal.push(Decl { name: k.to_string(), value: v.to_string(), important: false });
                }
            }
        }
        for (_, _, rule) in found {
            for d in &rule.decls {
                if d.important {
                    important.push(d.clone());
                } else {
                    normal.push(d.clone());
                }
            }
        }
        if which.is_none() {
            normal.extend(node.el.style.iter().map(|(k, v)| Decl { name: k.clone(), value: v.clone(), important: false }));
        }
        normal.extend(important);
        normal
    }

    pub fn matches(&self, tree: &Tree, s: &Selector, n: usize, states: &States) -> bool {
        self.match_from(tree, s, s.parts.len() - 1, n, states)
    }

    fn match_from(&self, tree: &Tree, s: &Selector, i: usize, n: usize, states: &States) -> bool {
        if !self.compound(tree, &s.parts[i].1, n, states) {
            return false;
        }
        if i == 0 {
            return true;
        }
        match s.parts[i].0 {
            Combinator::Child => tree.nodes[n].parent.is_some_and(|p| self.match_from(tree, s, i - 1, p, states)),
            Combinator::Descendant => {
                let mut up = tree.nodes[n].parent;
                while let Some(p) = up {
                    if self.match_from(tree, s, i - 1, p, states) {
                        return true;
                    }
                    up = tree.nodes[p].parent;
                }
                false
            }
            Combinator::Next => {
                let (all, at) = tree.siblings(n);
                at > 0 && self.match_from(tree, s, i - 1, all[at - 1], states)
            }
            Combinator::Later => {
                let (all, at) = tree.siblings(n);
                all[..at].iter().any(|&p| self.match_from(tree, s, i - 1, p, states))
            }
        }
    }

    fn compound(&self, tree: &Tree, c: &Compound, n: usize, states: &States) -> bool {
        let node = &tree.nodes[n];
        if node.is_text() || node.made.is_some() {
            return false;
        }
        let el = &node.el;
        if c.tag.as_ref().is_some_and(|t| *t != el.tag) || c.id.as_ref().is_some_and(|id| Some(id) != el.id.as_ref()) {
            return false;
        }
        if !c.classes.iter().all(|k| el.classes.contains(k)) {
            return false;
        }
        for (name, test) in &c.attrs {
            let value = match name.as_str() {
                "class" => Some(el.classes.join(" ")),
                "id" => el.id.clone(),
                _ => el.get(name).map(str::to_string),
            };
            match (test, value) {
                (_, None) => return false,
                (AttrTest::Exists, Some(_)) => {}
                (AttrTest::Equals(want), Some(v)) => {
                    if *want != v {
                        return false;
                    }
                }
                (AttrTest::Begins(want), Some(v)) => {
                    if want.is_empty() || !v.starts_with(want.as_str()) {
                        return false;
                    }
                }
                (AttrTest::Ends(want), Some(v)) => {
                    if want.is_empty() || !v.ends_with(want.as_str()) {
                        return false;
                    }
                }
                (AttrTest::Has(want), Some(v)) => {
                    if want.is_empty() || !v.contains(want.as_str()) {
                        return false;
                    }
                }
                (AttrTest::Word(want), Some(v)) => {
                    if !v.split_whitespace().any(|w| w == want) {
                        return false;
                    }
                }
                (AttrTest::Dash(want), Some(v)) => {
                    if v != *want && !v.starts_with(&format!("{want}-")) {
                        return false;
                    }
                }
            }
        }
        for p in &c.pseudos {
            let ok = match p {
                Pseudo::Hover => states.hover.contains(&node.key),
                Pseudo::Active => states.active.contains(&node.key),
                Pseudo::Focus => states.focus == Some(node.key),
                Pseudo::FocusVisible => states.focus_visible && states.focus == Some(node.key),
                Pseudo::Checked => el.checked,
                Pseudo::Disabled => el.disabled,
                Pseudo::Root => node.parent.is_none(),
                Pseudo::Empty => node.kids.iter().all(|&k| tree.nodes[k].made.is_some()),
                Pseudo::FirstChild => tree.siblings(n).1 == 0,
                Pseudo::LastChild => {
                    let (all, at) = tree.siblings(n);
                    at + 1 == all.len()
                }
                Pseudo::NthChild(a, b) => {
                    let i = tree.siblings(n).1 as i32 + 1;
                    if *a == 0 {
                        i == *b
                    } else {
                        (i - b) % a == 0 && (i - b) / a >= 0
                    }
                }
                Pseudo::Not(list) => !list.iter().any(|s| self.matches(tree, s, n, states)),
                Pseudo::Is(list) => list.iter().any(|s| self.matches(tree, s, n, states)),
                Pseudo::Has(list) => list.iter().any(|s| self.has(tree, s, n, states)),
            };
            if !ok {
                return false;
            }
        }
        true
    }

    /// Whether some element in the right relation matches the relative selector.
    fn has(&self, tree: &Tree, s: &Selector, n: usize, states: &States) -> bool {
        let candidates: Vec<usize> = match s.parts[0].0 {
            Combinator::Child => tree.elements(n).collect(),
            Combinator::Next | Combinator::Later => {
                let (all, at) = tree.siblings(n);
                if s.parts[0].0 == Combinator::Next {
                    all.get(at + 1).copied().into_iter().collect()
                } else {
                    all[at + 1..].to_vec()
                }
            }
            Combinator::Descendant => {
                let mut out = Vec::new();
                let mut stack: Vec<usize> = tree.elements(n).collect();
                while let Some(k) = stack.pop() {
                    out.push(k);
                    stack.extend(tree.elements(k));
                }
                out
            }
        };
        candidates.into_iter().any(|k| self.matches(tree, s, k, states))
    }

    /// The style from the declarations that hold, over what the parent handed down.
    fn compute(&self, decls: &[Decl], el: &El, mut s: Style, parent: Option<&Style>) -> Style {
        let parent_default = Style::default();
        let parent = parent.unwrap_or(&parent_default);
        // The variables first: the others read them.
        let own: Vec<&Decl> = decls.iter().filter(|d| d.name.starts_with("--")).collect();
        if !own.is_empty() {
            let mut vars = (*s.vars).clone();
            let mut raw: HashMap<&str, &str> = HashMap::new();
            for d in &own {
                raw.insert(&d.name, &d.value);
            }
            let done: std::cell::RefCell<HashMap<String, String>> = Default::default();
            fn resolve(name: &str, raw: &HashMap<&str, &str>, vars: &HashMap<String, String>, done: &std::cell::RefCell<HashMap<String, String>>, depth: u8) -> Option<String> {
                if let Some(v) = done.borrow().get(name) {
                    return Some(v.clone());
                }
                let v = match raw.get(name) {
                    Some(text) if depth < 16 => substitute(text, &|k| resolve(k, raw, vars, done, depth + 1))?,
                    _ => vars.get(name).cloned()?,
                };
                done.borrow_mut().insert(name.to_string(), v.clone());
                Some(v)
            }
            for d in &own {
                // One that reads a variable that is not there is not there itself, here and below.
                match resolve(&d.name, &raw, &s.vars, &done, 0) {
                    Some(v) => vars.insert(d.name.clone(), v),
                    None => vars.remove(&d.name),
                };
            }
            s.vars = Rc::new(vars);
        }
        // The direction before anything that depends on it.
        let mut specified: Vec<(&str, String)> = Vec::new();
        for d in decls.iter().filter(|d| !d.name.starts_with("--")) {
            let value = if d.value.contains("var(") { substitute(&d.value, &|k| s.vars.get(k).cloned()) } else { Some(d.value.clone()) };
            match value {
                Some(v) => specified.push((d.name.as_str(), v)),
                // Invalid when it is computed: as if nothing had set it.
                None => specified.retain(|(k, _)| *k != d.name.as_str()),
            }
        }
        // Zoom: what is in pixels here is so many times larger, as Chromium computes it.
        if let Some((_, z)) = specified.iter().rev().find(|(k, _)| *k == "zoom") {
            let z = z.trim();
            let own = z.strip_suffix('%').map_or_else(|| z.parse::<f32>().ok(), |p| p.parse::<f32>().ok().map(|p| p / 100.0)).filter(|z| *z > 0.0).unwrap_or(1.0);
            s.zoom = parent.zoom * own;
        }
        // Inside an svg, its own units: what zoom enlarges is the svg itself.
        if s.zoom != 1.0 && !crate::dom::is_shape(&el.tag) {
            for (name, value) in specified.iter_mut() {
                if *name != "zoom" {
                    *value = zoomed(value, s.zoom);
                }
            }
        }
        if let Some((_, dir)) = specified.iter().rev().find(|(k, _)| *k == "direction") {
            s.rtl = dir.trim() == "rtl";
        }
        if let Some(dir) = el.get("dir") {
            s.rtl = dir == "rtl";
        }
        // Then what the colors depend on.
        if let Some((_, c)) = specified.iter().rev().find(|(k, _)| *k == "color") {
            s.color = if c == "inherit" { parent.color } else { parse_color(c, parent.color).unwrap_or(s.color) };
        }
        // The size of the font: from font-size or from the font shorthand, whichever
        // comes last in the cascade, as each sets it.
        for (name, f) in &specified {
            match *name {
                "font-size" => s.font_size = font_size(f, parent.font_size).unwrap_or(s.font_size),
                "font" if f.trim() == "inherit" => s.font_size = parent.font_size,
                "font" => {
                    if let Some(size) = f.split_whitespace().find_map(|w| font_size(w.split('/').next().unwrap_or(w), parent.font_size)) {
                        s.font_size = size;
                    }
                }
                _ => {}
            }
        }
        for (name, value) in &specified {
            self.apply(&mut s, parent, name, value);
        }
        s
    }

    fn apply(&self, s: &mut Style, parent: &Style, name: &str, v: &str) {
        let v = v.trim();
        let current = s.color;
        let (start, end) = if s.rtl { (1usize, 3usize) } else { (3, 1) };
        let length = |t: &str| parse_length(t);
        let four = |t: &str| -> Option<[Length; 4]> {
            let l: Vec<Length> = t.split_whitespace().map(parse_length).collect::<Option<_>>()?;
            Some(match l[..] {
                [a] => [a; 4],
                [a, b] => [a, b, a, b],
                [a, b, c] => [a, b, c, b],
                [a, b, c, d] => [a, b, c, d],
                _ => return None,
            })
        };
        let pair = |t: &str| -> Option<(Length, Length)> {
            let l: Vec<Length> = t.split_whitespace().map(parse_length).collect::<Option<_>>()?;
            Some(match l[..] {
                [a] => (a, a),
                [a, b] => (a, b),
                _ => return None,
            })
        };
        match name {
            "display" => {
                s.display = match v {
                    "none" => Display::None,
                    "block" | "list-item" => Display::Block,
                    "inline" => Display::Inline,
                    "inline-block" => Display::InlineBlock,
                    "flex" => Display::Flex,
                    "inline-flex" => Display::InlineFlex,
                    "grid" => Display::Grid,
                    "inline-grid" => Display::InlineGrid,
                    "contents" => Display::Block,
                    _ => s.display,
                }
            }
            "position" => {
                s.position = match v {
                    "relative" => Position::Relative,
                    "absolute" => Position::Absolute,
                    "fixed" => Position::Fixed,
                    "sticky" => Position::Sticky,
                    _ => Position::Static,
                }
            }
            "top" => s.inset[0] = length(v).unwrap_or(s.inset[0]),
            "right" => s.inset[1] = length(v).unwrap_or(s.inset[1]),
            "bottom" => s.inset[2] = length(v).unwrap_or(s.inset[2]),
            "left" => s.inset[3] = length(v).unwrap_or(s.inset[3]),
            "inset" => {
                if let Some(f) = four(v) {
                    s.inset = f;
                }
            }
            "inset-inline" => {
                if let Some((a, b)) = pair(v) {
                    (s.inset[start], s.inset[end]) = (a, b);
                }
            }
            "inset-inline-start" => s.inset[start] = length(v).unwrap_or(s.inset[start]),
            "inset-inline-end" => s.inset[end] = length(v).unwrap_or(s.inset[end]),
            "inset-block" => {
                if let Some((a, b)) = pair(v) {
                    (s.inset[0], s.inset[2]) = (a, b);
                }
            }
            "width" => s.width = length(v).unwrap_or(s.width),
            "height" => s.height = length(v).unwrap_or(s.height),
            "min-width" => s.min_width = length(v).unwrap_or(s.min_width),
            "min-height" => s.min_height = length(v).unwrap_or(s.min_height),
            "max-width" => s.max_width = if v == "none" { Length::Auto } else { length(v).unwrap_or(s.max_width) },
            "max-height" => s.max_height = if v == "none" { Length::Auto } else { length(v).unwrap_or(s.max_height) },
            "aspect-ratio" => {
                s.aspect_ratio = match v.split_once('/') {
                    Some((a, b)) => a.trim().parse::<f32>().ok().zip(b.trim().parse::<f32>().ok()).map(|(a, b)| a / b),
                    None => v.parse().ok(),
                }
            }
            "margin" => {
                if let Some(f) = four(v) {
                    s.margin = f;
                }
            }
            "margin-top" => s.margin[0] = length(v).unwrap_or(s.margin[0]),
            "margin-right" => s.margin[1] = length(v).unwrap_or(s.margin[1]),
            "margin-bottom" => s.margin[2] = length(v).unwrap_or(s.margin[2]),
            "margin-left" => s.margin[3] = length(v).unwrap_or(s.margin[3]),
            "margin-inline" => {
                if let Some((a, b)) = pair(v) {
                    (s.margin[start], s.margin[end]) = (a, b);
                }
            }
            "margin-inline-start" => s.margin[start] = length(v).unwrap_or(s.margin[start]),
            "margin-inline-end" => s.margin[end] = length(v).unwrap_or(s.margin[end]),
            "margin-block" => {
                if let Some((a, b)) = pair(v) {
                    (s.margin[0], s.margin[2]) = (a, b);
                }
            }
            "padding" => {
                if let Some(f) = four(v) {
                    s.padding = f;
                }
            }
            "padding-top" => s.padding[0] = length(v).unwrap_or(s.padding[0]),
            "padding-right" => s.padding[1] = length(v).unwrap_or(s.padding[1]),
            "padding-bottom" => s.padding[2] = length(v).unwrap_or(s.padding[2]),
            "padding-left" => s.padding[3] = length(v).unwrap_or(s.padding[3]),
            "padding-inline" => {
                if let Some((a, b)) = pair(v) {
                    (s.padding[start], s.padding[end]) = (a, b);
                }
            }
            "padding-inline-start" => s.padding[start] = length(v).unwrap_or(s.padding[start]),
            "padding-inline-end" => s.padding[end] = length(v).unwrap_or(s.padding[end]),
            "padding-block" => {
                if let Some((a, b)) = pair(v) {
                    (s.padding[0], s.padding[2]) = (a, b);
                }
            }
            "border" => self.border(s, &[0, 1, 2, 3], v),
            "border-top" => self.border(s, &[0], v),
            "border-right" => self.border(s, &[1], v),
            "border-bottom" => self.border(s, &[2], v),
            "border-left" => self.border(s, &[3], v),
            "border-inline-start" => self.border(s, &[start], v),
            "border-inline-end" => self.border(s, &[end], v),
            "border-inline" => self.border(s, &[start, end], v),
            "border-block" => self.border(s, &[0, 2], v),
            "border-width" => {
                if let Some(f) = four(v) {
                    s.border = f.map(|l| l.px(0.0, s.font_size));
                }
            }
            "border-color" => {
                if let Some(c) = parse_color(v, current) {
                    s.border_color = [c; 4];
                }
            }
            "border-top-color" => s.border_color[0] = parse_color(v, current).unwrap_or(s.border_color[0]),
            "border-inline-start-color" => s.border_color[start] = parse_color(v, current).unwrap_or(s.border_color[start]),
            "border-inline-end-color" => s.border_color[end] = parse_color(v, current).unwrap_or(s.border_color[end]),
            "border-style" => s.dashed = v == "dashed",
            "border-radius" => {
                if v == "inherit" {
                    s.radius = parent.radius;
                } else if let Some(f) = four(v.split('/').next().unwrap_or(v)) {
                    s.radius = f;
                }
            }
            "border-top-left-radius" => s.radius[0] = length(v).unwrap_or(s.radius[0]),
            "border-top-right-radius" => s.radius[1] = length(v).unwrap_or(s.radius[1]),
            "border-bottom-right-radius" => s.radius[2] = length(v).unwrap_or(s.radius[2]),
            "border-bottom-left-radius" => s.radius[3] = length(v).unwrap_or(s.radius[3]),
            "border-start-start-radius" => s.radius[if s.rtl { 1 } else { 0 }] = length(v).unwrap_or_default(),
            "border-start-end-radius" => s.radius[if s.rtl { 0 } else { 1 }] = length(v).unwrap_or_default(),
            "border-end-end-radius" => s.radius[if s.rtl { 3 } else { 2 }] = length(v).unwrap_or_default(),
            "border-end-start-radius" => s.radius[if s.rtl { 2 } else { 3 }] = length(v).unwrap_or_default(),
            "gap" => {
                if let Some((a, b)) = pair(v) {
                    s.gap = (a, b);
                }
            }
            "row-gap" => s.gap.0 = length(v).unwrap_or(s.gap.0),
            "column-gap" => s.gap.1 = length(v).unwrap_or(s.gap.1),
            "flex-direction" => {
                s.column = v.starts_with("column");
                s.reverse = v.ends_with("reverse");
            }
            "flex-wrap" => s.wrap = v == "wrap",
            "flex-flow" => {
                for w in v.split_whitespace() {
                    self.apply(s, parent, if w.contains("wrap") { "flex-wrap" } else { "flex-direction" }, w);
                }
            }
            "flex" => {
                let w: Vec<&str> = v.split_whitespace().collect();
                (s.grow, s.shrink, s.basis) = match w[..] {
                    ["none"] => (0.0, 0.0, Length::Auto),
                    ["auto"] => (1.0, 1.0, Length::Auto),
                    [g] if g.parse::<f32>().is_ok() => (g.parse().unwrap(), 1.0, Length::Percent(0.0)),
                    [b] => (1.0, 1.0, length(b).unwrap_or(Length::Auto)),
                    [g, sh] if sh.parse::<f32>().is_ok() => (g.parse().unwrap_or(0.0), sh.parse().unwrap(), Length::Percent(0.0)),
                    [g, b] => (g.parse().unwrap_or(0.0), 1.0, length(b).unwrap_or(Length::Auto)),
                    [g, sh, b] => (g.parse().unwrap_or(0.0), sh.parse().unwrap_or(1.0), length(b).unwrap_or(Length::Auto)),
                    _ => (s.grow, s.shrink, s.basis),
                };
            }
            "flex-grow" => s.grow = v.parse().unwrap_or(s.grow),
            "flex-shrink" => s.shrink = v.parse().unwrap_or(s.shrink),
            "flex-basis" => s.basis = length(v).unwrap_or(s.basis),
            "justify-content" => s.justify_content = align(v),
            "align-items" => s.align_items = align(v),
            "align-self" => s.align_self = align(v),
            "align-content" => s.align_content = align(v),
            "justify-items" => s.justify_items = align(v),
            "justify-self" => s.justify_self = align(v),
            "place-items" => {
                let w: Vec<&str> = v.split_whitespace().collect();
                s.align_items = align(w[0]);
                s.justify_items = align(w.get(1).unwrap_or(&w[0]));
            }
            "place-self" => {
                let w: Vec<&str> = v.split_whitespace().collect();
                s.align_self = align(w[0]);
                s.justify_self = align(w.get(1).unwrap_or(&w[0]));
            }
            "place-content" => {
                let w: Vec<&str> = v.split_whitespace().collect();
                s.align_content = align(w[0]);
                s.justify_content = align(w.get(1).unwrap_or(&w[0]));
            }
            "grid-template-columns" => s.columns = (v != "none").then(|| Rc::new(v.to_string())),
            "grid-template-rows" => s.rows = (v != "none").then(|| Rc::new(v.to_string())),
            "grid-auto-columns" => s.auto_columns = (v != "auto").then(|| Rc::new(v.to_string())),
            "grid-auto-rows" => s.auto_rows = (v != "auto").then(|| Rc::new(v.to_string())),
            // Rows / columns; the form with the names of areas is not used.
            "grid-template" => {
                let parts = crate::css::split_top(v, '/');
                let (rows, columns) = match parts.as_slice() {
                    [r, c] => (r.trim(), c.trim()),
                    _ => ("none", "none"),
                };
                s.rows = (rows != "none").then(|| Rc::new(rows.to_string()));
                s.columns = (columns != "none").then(|| Rc::new(columns.to_string()));
            }
            "grid-auto-flow" => {
                s.flow_columns = v.contains("column");
                s.dense = v.contains("dense");
            }
            "grid-column" => s.grid_column = Some(Rc::new(v.to_string())),
            "grid-row" => s.grid_row = Some(Rc::new(v.to_string())),
            "grid-area" => {
                let parts: Vec<&str> = v.split('/').map(str::trim).collect();
                if parts.len() == 4 {
                    s.grid_row = Some(Rc::new(format!("{} / {}", parts[0], parts[2])));
                    s.grid_column = Some(Rc::new(format!("{} / {}", parts[1], parts[3])));
                }
            }
            "overflow" => {
                let w: Vec<Overflow> = v.split_whitespace().map(overflow).collect();
                s.overflow = (w[0], *w.get(1).unwrap_or(&w[0]));
            }
            "overflow-x" => s.overflow.0 = overflow(v),
            "overflow-y" => s.overflow.1 = overflow(v),
            "z-index" => s.z_index = v.parse().ok(),
            "isolation" => s.isolate = v == "isolate",
            "box-sizing" => s.border_box = v.trim() == "border-box",
            "object-fit" => (s.cover, s.contain) = (v.trim() == "cover", v.trim() == "contain"),
            "direction" => s.rtl = v == "rtl",
            "visibility" => s.hidden = v == "hidden",
            "pointer-events" => s.pointer_events = v != "none",
            "cursor" => {
                s.cursor = match v {
                    "pointer" => Cursor::Pointer,
                    "text" => Cursor::Text,
                    "grab" => Cursor::Grab,
                    "grabbing" => Cursor::Grabbing,
                    "crosshair" => Cursor::Cross,
                    "inherit" => parent.cursor,
                    _ => Cursor::Default,
                }
            }
            "background" | "background-image" => {
                let key = (v.to_string(), color_key(current));
                let parsed = self.cache.borrow_mut().backgrounds.entry(key).or_insert_with(|| Rc::new(parse_background(v, current))).clone();
                s.background = Rc::new(parsed.0.clone());
                if name == "background" {
                    s.background_color = parsed.1.unwrap_or(Color::TRANSPARENT);
                    s.background_clip = BoxKind::Border;
                }
            }
            "background-color" => s.background_color = parse_color(v, current).unwrap_or(s.background_color),
            "background-clip" | "-webkit-background-clip" => {
                s.background_clip = match v {
                    "text" => BoxKind::Text,
                    "padding-box" => BoxKind::Padding,
                    "content-box" => BoxKind::Content,
                    _ => BoxKind::Border,
                }
            }
            "box-shadow" => {
                // In ems it goes by the size of the words, which a kept one does not tell.
                let key = (if v.contains("em") { format!("{v}|{}", s.font_size) } else { v.to_string() }, color_key(current));
                let em = s.font_size;
                s.shadows = self.cache.borrow_mut().shadows.entry(key).or_insert_with(|| Rc::new(parse_shadows(v, current, em).unwrap_or_default())).clone();
            }
            "text-shadow" => s.text_shadow = Rc::new(parse_shadows(v, current, s.font_size).unwrap_or_default()),
            "opacity" => s.opacity = parse_number(v).unwrap_or(1.0),
            "filter" => {
                let key = (v.to_string(), color_key(current));
                s.filters = self.cache.borrow_mut().filters.entry(key).or_insert_with(|| Rc::new(parse_filters(v, current).unwrap_or_default())).clone();
            }
            "scrollbar-width" => s.bar = (v == "thin").then_some(s.bar.unwrap_or(current)),
            // Its bar, and the ground under it, of which there is none here.
            "scrollbar-color" => s.bar = crate::css::split_top(v, ' ').first().and_then(|c| parse_color(c, current)),
            "will-change" => s.moves = v.contains("transform"),
            "backdrop-filter" | "-webkit-backdrop-filter" => s.backdrop = Rc::new(parse_filters(v, current).unwrap_or_default()),
            "mask" | "-webkit-mask" => {
                // The shorthand sets how its layers go together too: exclude (or xor) among a layer's words.
                let layers = crate::css::split_top(v, ',');
                s.mask_exclude = layers.iter().any(|l| l.split_whitespace().any(|w| matches!(w, "exclude" | "xor")));
                let plain: Vec<String> = layers.iter().map(|l| l.split_whitespace().filter(|w| !matches!(*w, "exclude" | "xor" | "add" | "intersect" | "subtract")).collect::<Vec<_>>().join(" ")).collect();
                s.mask = Rc::new(parse_background(&plain.join(", "), current).0);
            }
            "mask-image" | "-webkit-mask-image" => s.mask = Rc::new(parse_background(v, current).0),
            "mask-composite" | "-webkit-mask-composite" => s.mask_exclude = matches!(v, "exclude" | "xor"),
            "transform" => s.transform = self.cache.borrow_mut().transforms.entry(v.to_string()).or_insert_with(|| Rc::new(parse_transforms(v).unwrap_or_default())).clone(),
            "translate" => {
                let l: Option<Vec<Length>> = v.split_whitespace().map(parse_length).collect();
                s.translate = match l.as_deref() {
                    _ if v.trim() == "none" => None,
                    Some([x]) => Some((*x, Length::Px(0.0))),
                    Some([x, y, ..]) => Some((*x, *y)),
                    _ => s.translate,
                };
            }
            "transform-origin" => s.transform_origin = parse_position(v).unwrap_or(s.transform_origin),
            "transition" => s.transitions = Rc::new(parse_transitions(v)),
            "animation" => s.animation = parse_animation(v).map(Rc::new),
            "content" => {
                s.content = match v {
                    "none" | "normal" => None,
                    _ => Some(Rc::new(v.trim_matches(['"', '\'']).to_string())),
                }
            }
            "offset-path" => s.offset_path = v.split("round").nth(1).and_then(|r| r.trim().trim_end_matches(')').trim().trim_end_matches("px").parse().ok()).or(Some(0.0)),
            "offset-distance" => s.offset_distance = length(v).unwrap_or(s.offset_distance),
            "text-overflow" => s.ellipsis = v == "ellipsis",
            "white-space" => s.nowrap = matches!(v, "nowrap" | "pre"),
            "container-type" => s.container = v != "normal",
            "container" => s.container = v.split('/').nth(1).is_some_and(|t| t.trim() != "normal"),
            "overflow-wrap" | "word-wrap" => s.break_words = matches!(v, "anywhere" | "break-word"),
            "text-align" => {
                s.text_align = match v {
                    "start" => TextAlign::Start,
                    "end" => TextAlign::End,
                    "left" => TextAlign::Left,
                    "right" => TextAlign::Right,
                    "center" => TextAlign::Center,
                    _ => s.text_align,
                }
            }
            "letter-spacing" => s.letter_spacing = if v == "normal" { 0.0 } else { length(v).map(|l| l.px(0.0, s.font_size)).unwrap_or(0.0) },
            "line-height" => s.line_height = line_height(v, s.font_size).unwrap_or(s.line_height),
            "font-family" => s.font_family = Rc::new(families(v)),
            "font-weight" => s.font_weight = weight(v, parent.font_weight).unwrap_or(s.font_weight),
            "font-style" => s.italic = v == "italic",
            "font" => {
                if v == "inherit" {
                    // The size is already settled, above.
                    (s.font_family, s.font_weight, s.italic, s.line_height, s.tabular) = (parent.font_family.clone(), parent.font_weight, parent.italic, parent.line_height, parent.tabular);
                } else {
                    // The shorthand sets the variants of the font back as well: digits as wide as each is.
                    s.tabular = false;
                    let (mut italic, mut w, mut lh, mut fam) = (false, 400, LineHeight::Normal, None);
                    let words: Vec<&str> = crate::css::split_top(v, ' ').into_iter().filter(|w| !w.is_empty()).collect();
                    for (i, word) in words.iter().enumerate() {
                        if *word == "italic" {
                            italic = true;
                        } else if let Some(n) = weight(word, parent.font_weight) {
                            w = n;
                        } else if font_size(word.split('/').next().unwrap_or(word), parent.font_size).is_some() {
                            if let Some((_, l)) = word.split_once('/') {
                                lh = line_height(l, s.font_size).unwrap_or(LineHeight::Normal);
                            }
                            fam = Some(families(&words[i + 1..].join(" ")));
                            break;
                        }
                    }
                    s.italic = italic;
                    s.font_weight = w;
                    s.line_height = lh;
                    if let Some(f) = fam {
                        s.font_family = Rc::new(f);
                    }
                }
            }
            "font-variant-numeric" => s.tabular = v.contains("tabular-nums"),
            "color-scheme" => s.dark = v.split_whitespace().find(|w| *w == "dark" || *w == "light") == Some("dark"),
            "fill" => s.fill = if v == "none" { None } else { parse_color(v, current) },
            "stroke" => s.stroke = if v == "none" { None } else { parse_color(v, current) },
            "stroke-width" => s.stroke_width = v.trim_end_matches("px").parse().unwrap_or(s.stroke_width),
            "stroke-linecap" => s.round_caps = v == "round",
            "-webkit-text-stroke" => {
                // A width and a color, in either order; none or 0 is none.
                let mut width = None;
                let mut color = current;
                for part in crate::css::split_top(v, ' ').into_iter().map(str::trim).filter(|p| !p.is_empty()) {
                    match parse_length(part) {
                        Some(Length::Px(w)) => width = Some(w),
                        _ => color = parse_color(part, current).unwrap_or(color),
                    }
                }
                s.text_stroke = width.filter(|w| *w > 0.0).map(|w| (w, color));
            }
            "stroke-linejoin" => s.round_joins = v == "round",
            "outline" => {
                let words: Vec<&str> = crate::css::split_top(v, ' ').into_iter().filter(|w| !w.is_empty()).collect();
                let width = words.iter().find_map(|w| parse_length(w)).map(|l| l.px(0.0, s.font_size)).unwrap_or(0.0);
                let color = words.iter().find_map(|w| parse_color(w, current)).unwrap_or(current);
                s.outline = (v != "none" && width > 0.0).then_some((width, color, s.outline.map_or(0.0, |o| o.2)));
            }
            "outline-offset" => {
                if let Some(o) = &mut s.outline {
                    o.2 = parse_length(v).map(|l| l.px(0.0, 0.0)).unwrap_or(0.0);
                }
            }
            _ => {}
        }
    }

    fn border(&self, s: &mut Style, sides: &[usize], v: &str) {
        let current = s.color;
        if matches!(v, "0" | "none" | "0px") {
            for &i in sides {
                s.border[i] = 0.0;
            }
            return;
        }
        let (mut width, mut color, mut style) = (3.0f32, current, true);
        for w in crate::css::split_top(v, ' ').into_iter().filter(|w| !w.is_empty()) {
            if let Some(l) = parse_length(w) {
                width = l.px(0.0, s.font_size);
            } else if matches!(w, "solid" | "dashed" | "dotted") {
                s.dashed = w != "solid";
            } else if w == "none" {
                style = false;
            } else if let Some(c) = parse_color(w, current) {
                color = c;
            }
        }
        for &i in sides {
            s.border[i] = if style { width } else { 0.0 };
            s.border_color[i] = color;
        }
    }
}

/// The value with each var() put in, or its fallback; None when one has neither,
/// which makes the whole declaration invalid, as the browser has it.
pub fn substitute(text: &str, get: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("var(") {
        out.push_str(&rest[..at]);
        let inner_start = at + 4;
        let (mut depth, mut end) = (1, rest.len());
        for (i, c) in rest[inner_start..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = inner_start + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let inner = &rest[inner_start..end];
        let (name, fallback) = match crate::css::split_top(inner, ',').as_slice() {
            [n] => (n.trim(), None),
            [n, rest @ ..] => (n.trim(), Some(rest.join(",").trim().to_string())),
            [] => ("", None),
        };
        match get(name) {
            Some(v) => out.push_str(&v),
            None => out.push_str(&substitute(&fallback?, get)?),
        }
        rest = &rest[(end + 1).min(rest.len())..];
    }
    out.push_str(rest);
    Some(out)
}

fn align(v: &str) -> Align {
    match v.trim().trim_start_matches("safe ") {
        "start" | "flex-start" | "self-start" | "left" => Align::Start,
        "end" | "flex-end" | "self-end" | "right" => Align::End,
        "center" => Align::Center,
        "stretch" => Align::Stretch,
        "baseline" | "first baseline" => Align::Baseline,
        "space-between" => Align::SpaceBetween,
        "space-around" => Align::SpaceAround,
        "space-evenly" => Align::SpaceEvenly,
        _ => Align::Normal,
    }
}

fn overflow(v: &str) -> Overflow {
    match v {
        "hidden" => Overflow::Hidden,
        "clip" => Overflow::Clip,
        "auto" => Overflow::Auto,
        "scroll" => Overflow::Scroll,
        _ => Overflow::Visible,
    }
}

fn font_size(v: &str, parent: f32) -> Option<f32> {
    match parse_length(v)? {
        Length::Px(p) => Some(p),
        Length::Em(e) => Some(e * parent),
        Length::Percent(p) => Some(p * parent / 100.0),
        _ => None,
    }
}

fn line_height(v: &str, size: f32) -> Option<LineHeight> {
    if v == "normal" {
        return Some(LineHeight::Normal);
    }
    if let Ok(n) = v.parse::<f32>() {
        return Some(LineHeight::Number(n));
    }
    Some(LineHeight::Px(parse_length(v)?.px(size, size)))
}

fn weight(v: &str, parent: u16) -> Option<u16> {
    match v {
        "normal" => Some(400),
        "inherit" => Some(parent),
        "bold" => Some(700),
        // As the table of the fonts module has them.
        "bolder" => Some(match parent {
            0..=349 => 400,
            350..=549 => 700,
            550..=899 => 900,
            _ => parent,
        }),
        "lighter" => Some(match parent {
            0..=99 => parent,
            100..=549 => 100,
            550..=749 => 400,
            _ => 700,
        }),
        _ => v.parse().ok().filter(|w| (1..=1000).contains(w)),
    }
}

fn families(v: &str) -> Vec<String> {
    v.split(',').map(|f| f.trim().trim_matches(['"', '\'']).to_string()).filter(|f| !f.is_empty()).collect()
}

fn parse_transitions(v: &str) -> Vec<Transition> {
    crate::css::split_top(v, ',')
        .into_iter()
        .filter_map(|one| {
            let mut t = Transition { property: "all".into(), duration: 0.0, easing: Easing::EASE, delay: 0.0 };
            let mut times = 0;
            for w in crate::css::split_top(one.trim(), ' ').into_iter().filter(|w| !w.is_empty()) {
                if let Some(time) = parse_time(w) {
                    if times == 0 {
                        t.duration = time;
                    } else {
                        t.delay = time;
                    }
                    times += 1;
                } else if let Some(e) = Easing::parse(w) {
                    t.easing = e;
                } else {
                    t.property = w.to_string();
                }
            }
            (t.duration > 0.0 && t.property != "none").then_some(t)
        })
        .collect()
}

fn parse_animation(v: &str) -> Option<Animation> {
    if v == "none" {
        return None;
    }
    let mut a = Animation { name: String::new(), duration: 0.0, easing: Easing::EASE, iterations: 1.0, alternate: false, delay: 0.0 };
    let mut times = 0;
    for w in crate::css::split_top(v.trim(), ' ').into_iter().filter(|w| !w.is_empty()) {
        if let Some(time) = parse_time(w) {
            if times == 0 {
                a.duration = time;
            } else {
                a.delay = time;
            }
            times += 1;
        } else if let Some(e) = Easing::parse(w) {
            a.easing = e;
        } else if w == "infinite" {
            a.iterations = f32::INFINITY;
        } else if let Ok(n) = w.parse::<f32>() {
            a.iterations = n;
        } else if w == "alternate" {
            a.alternate = true;
        } else if !matches!(w, "normal" | "forwards" | "backwards" | "both" | "running") {
            a.name = w.to_string();
        }
    }
    (!a.name.is_empty()).then_some(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::h;

    fn styled(css: &str, root: El) -> Tree {
        let styler = Styler::new(Rc::new(Sheet::parse(css)));
        let mut tree = Tree::new(root);
        styler.style(&mut tree, &States::default(), 1000.0);
        tree
    }

    #[test]
    fn variables_inheritance_and_the_strongest_rule() {
        let css = ":root { --a: 255 122 0; --accent: rgb(var(--a)); color: #fff; } [data-accent=blue] { --a: 47 125 246; } .x { color: var(--accent); padding-inline: 28px 8px; } #y.x { color: red; }";
        let tree = styled(css, h("html").attr("data-accent", "blue").attr("dir", "rtl").child(h("div").class("x")).child(h("div").class("x").id("y")).child(h("span")));
        let (x, y, span) = (&tree.nodes[1].style, &tree.nodes[2].style, &tree.nodes[3].style);
        assert_eq!(x.color, Color::rgba(47.0, 125.0, 246.0, 1.0));
        assert_eq!(y.color, Color::rgba(255.0, 0.0, 0.0, 1.0));
        assert_eq!(span.color, Color::WHITE);
        // In Arabic the start of a line is on the right.
        assert_eq!(x.padding[1], Length::Px(28.0));
        assert_eq!(x.padding[3], Length::Px(8.0));
    }

    #[test]
    fn before_and_after_are_made_where_they_have_content() {
        let css = ".state::before { content: \"\"; width: 8px; } .switch input:checked + i::after { content: \"\"; left: 26px; }";
        let tree = styled(css, h("div").child(h("span").class("state").text("on")).child(h("label").class("switch").child(h("input").checked(true)).child(h("i"))));
        let state = &tree.nodes[1];
        assert_eq!(tree.nodes[state.kids[0]].made, Some(PseudoElement::Before));
        let i = tree.nodes.iter().position(|n| n.el.tag == "i").unwrap();
        let after = *tree.nodes[i].kids.last().unwrap();
        assert_eq!(tree.nodes[after].style.inset[3], Length::Px(26.0));
    }

    #[test]
    fn the_font_shorthand_and_line_height() {
        let tree = styled("body { font: 15px/1.5 Archivo, \"Segoe UI\", Tahoma, sans-serif; } .w { font: italic 900 19px ArchivoBlack; }", h("body").child(h("span").class("w")));
        let (body, w) = (&tree.nodes[0].style, &tree.nodes[1].style);
        assert_eq!((body.font_size, body.line_height), (15.0, LineHeight::Number(1.5)));
        assert_eq!(body.font_family.as_slice(), ["Archivo", "Segoe UI", "Tahoma", "sans-serif"]);
        assert!(w.italic && w.font_weight == 900 && w.font_size == 19.0 && w.font_family[0] == "ArchivoBlack");
    }
}

/// A value with each length in pixels so many times larger, as zoom makes it.
fn zoomed(v: &str, z: f32) -> String {
    let b = v.as_bytes();
    let mut out = String::with_capacity(v.len() + 8);
    let mut i = 0;
    while i < b.len() {
        // A number begins here when no letter, digit or '#' comes just before it.
        let starts = (b[i].is_ascii_digit() || b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit) || b[i] == b'-' && b.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == b'.'))
            && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'#' || b[i - 1] == b'-' || b[i - 1] == b'_'));
        if starts {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.' || (b[j] == b'e' && b.get(j + 1).is_some_and(|c| c.is_ascii_digit() || *c == b'-'))) {
                j += 1;
            }
            let unit_end = (j..b.len()).find(|&k| !b[k].is_ascii_alphabetic()).unwrap_or(b.len());
            if &v[j..unit_end] == "px" {
                if let Ok(n) = v[i..j].parse::<f32>() {
                    out.push_str(&format!("{}px", n * z));
                    i = unit_end;
                    continue;
                }
            }
            out.push_str(&v[i..j]);
            i = j;
            continue;
        }
        let ch = v[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
