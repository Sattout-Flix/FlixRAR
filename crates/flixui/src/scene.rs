//! A page that lives: its elements styled, laid out and painted, and what the
//! pointer does to it. The window gives it pixels and events, nothing else.
use skia_safe::Contains;
mod band;
mod edges;
mod edit;
mod focus;
mod glide;
mod layer;
mod popup;
pub use edit::EditMark;
pub(crate) use edit::{CHOSEN, CHOSEN_WORDS};
use crate::css::Sheet;
use crate::dom::{El, Event};
use crate::layout::{layout, Boxes};
use crate::paint::Painter;
use crate::keep::Keep;
use crate::style::{Cursor, Node, States, Style, Styler, Tree};
use crate::text::Fonts;
use skia_safe::{Canvas, Image};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// How the browser styles elements before the page's sheet does.
pub const BROWSER: &str = "
html, body, div, section, main, aside, nav, header, footer, p, h1, h2, h3, h4, h5, h6, ul, ol, li, details, summary, form, figure, output, dl, dt, dd, fieldset, legend, article, menu, hr { display: block; }
html { color: #000; font: 16px \"Times New Roman\"; }
button, input, select, textarea, img, svg, canvas, progress, meter { display: inline-block; }
h1 { font-size: 2em; font-weight: bold; } h2 { font-size: 1.5em; font-weight: bold; } h3 { font-size: 1.17em; font-weight: bold; }
b, strong { font-weight: bolder; } small { font-size: 83.3333%; } i, em { font-style: italic; }
button { text-align: center; padding: 1px 6px; }
input { padding: 1px 2px; }
input[type=checkbox] { width: 13px; height: 13px; }
select, input[type=checkbox], input[type=radio], [pseudo=-webkit-slider-thumb] { box-sizing: border-box; }
input[type=range] { display: inline-flex; margin: 2px; padding: 0; border: none; }
[pseudo=-webkit-slider-container] { flex: 1; min-width: 0; display: flex; }
[pseudo=-webkit-slider-runnable-track] { flex: 1; min-width: 0; align-self: center; display: block; }
[pseudo=-webkit-slider-thumb] { display: block; }
input[type=number], input:not([type]), input[type=text] { display: inline-flex; align-items: center; padding: 1px 2px; border: 2px inset; overflow: hidden; }
[pseudo=-internal-inner-editor] { flex: 1; min-width: 0; white-space: pre; overflow: hidden; }
textarea { padding: 2px; border: 1px solid; white-space: pre-wrap; overflow-wrap: break-word; }
textarea > [pseudo=-internal-inner-editor] { display: block; white-space: pre-wrap; overflow: visible; }
[pseudo=-webkit-input-placeholder] { color: #757575; white-space: pre; overflow: hidden; pointer-events: none; }
select { display: inline-flex; align-items: center; overflow: hidden; border: 1px solid; }
[pseudo=-internal-menulist-text] { flex: 1; min-width: 0; white-space: pre; overflow: hidden; }
svg { overflow: hidden; }
[hidden] { display: none; }
select > option { display: none; }
[pseudo=-internal-popup] { position: fixed; z-index: 2147483647; display: block; overflow: hidden; border-radius: 8px; background-color: transparent; color: black; font-weight: 400; font-style: normal; line-height: normal; letter-spacing: normal; text-align: start; text-shadow: none; white-space: nowrap; cursor: default; pointer-events: auto; opacity: 1; font-variant-numeric: normal; }
[pseudo=-internal-list-box] { display: block; box-sizing: border-box; overflow-x: hidden; overflow-y: auto; border: 1px solid #c9ced8; border-radius: 8px; }
[data-scheme=dark] > [pseudo=-internal-list-box] { border-color: #3a3f4c; }
[pseudo=-internal-option] { display: block; padding: 6px 10px; min-height: 1.2em; }
[pseudo=-internal-option][selected] { background-color: #ff8a1f; color: #1a0f04; }
[data-scheme=dark] [pseudo=-internal-option][selected] { background-color: #ff8a1f; color: #1a0f04; }
";

pub struct Scene {
    styler: Styler,
    pub fonts: Fonts,
    pub tree: Tree,
    pub boxes: Boxes,
    pub states: States,
    pub scrolled: HashMap<u64, f32>,
    images: RefCell<HashMap<String, Option<Image>>>,
    load: Box<dyn Fn(&str) -> Option<Vec<u8>>>,
    pub scale: f32,
    pub size: (f32, f32),
    root: El,
    /// Where the pointer is, in pixels of the screen.
    pub pointer: Option<(f32, f32)>,
    /// Where the page looks different from when it was last painted.
    pub damage: Vec<skia_safe::Rect>,
    /// What moves, and the styles as the sheet gives them, under what moves.
    motion: crate::anim::Motion,
    still: Vec<crate::style::Style>,
    clock: std::time::Instant,
    /// For tests: the time held still, in ms on the clock.
    held_time: Option<f64>,
    /// What was painted and is the same, kept as pictures.
    keep: Keep,
    keeping: std::cell::Cell<bool>,
    /// The slider the button went down on, by its key, while it is held.
    dragging: Option<u64>,
    /// A select's list, while it is open.
    popup: Option<popup::Popup>,
    /// What is dragged on (on_drag), by its key, while the button is held.
    holding: Option<u64>,
    /// The rectangle dragged to choose in a list, while the button is held.
    band: Option<band::Band>,
    /// The field typed in, while it has the focus.
    edit: Option<edit::Editing>,
    /// What else has the focus: an element that takes keys, pressed.
    focused: Option<u64>,
    /// Where Tab goes on from: what had the focus or was pressed last.
    start: Option<u64>,
    /// The box whose bar is dragged, and how far below the top of what is dragged it was taken.
    bar: Option<(u64, f32)>,
    /// The screen is so fine (150% or more) that letters need no colored edges.
    pub fine: std::cell::Cell<bool>,
    /// What Space holds down.
    space: Option<u64>,
    /// The fields that took the focus as they came (autofocus), not to take it again.
    autofocused: std::collections::HashSet<u64>,
    /// The element last scrolled into view (data-into-view).
    viewed: Option<u64>,
    /// What a box that scrolls holds, kept to slide (layer.rs); whether the window keeps one.
    layer: Option<layer::Layer>,
    layers: bool,
    want_layer: bool,
    /// The layer slid since it was last painted as it is.
    unsettled: bool,
    /// The boxes that glide to where the wheel sent them, by their keys.
    glides: HashMap<u64, glide::Glide>,
    /// What the window is painted on, under all.
    pub ground: std::cell::Cell<skia_safe::Color>,
}

thread_local! {
    static TYPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a field has the keys, while a key is told to the page.
pub fn typing() -> bool {
    TYPING.get()
}

impl Scene {
    /// Notes for `typing` whether a field has the keys now.
    pub(crate) fn note_typing(&self) {
        TYPING.set(self.edit.is_some());
    }

    /// `sheet` is the page's sheet; `fonts` its font files; `load` reads its other files.
    pub fn new(sheet: &str, fonts: &[(&str, &[u8])], load: impl Fn(&str) -> Option<Vec<u8>> + 'static) -> Scene {
        let mut all = Sheet::parse(BROWSER);
        all.page_from = all.rules.len();
        all.add(Sheet::parse(sheet));
        let styler = Styler::new(Rc::new(all));
        Scene {
            styler,
            fonts: Fonts::new(fonts),
            tree: Tree::new(crate::dom::h("html")),
            boxes: Boxes { items: Vec::new(), root: 0, of: HashMap::new() },
            states: States::default(),
            scrolled: HashMap::new(),
            images: RefCell::new(HashMap::new()),
            load: Box::new(load),
            scale: 1.0,
            size: (0.0, 0.0),
            root: crate::dom::h("html"),
            pointer: None,
            damage: Vec::new(),
            motion: Default::default(),
            still: Vec::new(),
            clock: std::time::Instant::now(),
            held_time: None,
            keep: Keep::default(),
            keeping: std::cell::Cell::new(std::env::var_os("FLIXUI_NOKEEP").is_none()),
            dragging: None,
            popup: None,
            holding: None,
            band: None,
            edit: None,
            focused: None,
            start: None,
            space: None,
            fine: Default::default(),
            bar: None,
            autofocused: Default::default(),
            viewed: None,
            layer: None,
            layers: false,
            want_layer: false,
            unsettled: false,
            glides: HashMap::new(),
            ground: std::cell::Cell::new(skia_safe::Color::from_rgb(0x0b, 0x0d, 0x12)),
        }
    }

    pub fn image(&self, src: &str) -> Option<Image> {
        if let Some(found) = self.images.borrow().get(src) {
            return found.clone();
        }
        // Kept by who made it, and gone when that lets it go.
        if src.starts_with(crate::pictures::MADE) {
            return crate::pictures::get(src);
        }
        let made = (self.load)(src).and_then(|bytes| Image::from_encoded(skia_safe::Data::new_copy(&bytes)));
        let mut all = self.images.borrow_mut();
        // Pictures made for a moment go when the same picture of another moment is
        // made: all but the time the same, so that the straight and the wavy clock,
        // both shown, do not put each other out to be made again at each paint.
        if src.starts_with("glass/") {
            let but_time = |k: &str| k.split('/').enumerate().filter(|&(n, _)| n != 1).map(|(_, p)| p).collect::<Vec<_>>().join("/");
            let mine = but_time(src);
            all.retain(|k, _| !k.starts_with("glass/") || k == src || but_time(k) != mine);
            let keep: std::collections::HashSet<&str> = self.tree.nodes.iter().filter_map(|n| n.el.get("src")).collect();
            all.retain(|k, _| !k.starts_with("glass/") || keep.contains(k.as_str()));
        }
        all.insert(src.to_string(), made.clone());
        made
    }

    /// The page anew, as render() built it.
    pub fn set(&mut self, mut root: El) {
        if self.popup.is_some() {
            self.with_popup(&mut root);
        }
        if self.edit.is_some() {
            self.with_edit(&mut root);
        }
        self.with_edges(&mut root);
        let quick = self.quick(&root);
        self.root = root;
        if !quick {
            self.rebuild();
        }
        self.follow_edges();
        self.autofocus();
        self.into_view();
        if let Some(n) = crate::dom::show_asked().and_then(|id| self.tree.nodes.iter().position(|n| n.el.id.as_deref() == Some(id.as_str()))) {
            self.bring(n, true);
        }
    }

    /// When the page is built alike but for the style="", classes, attributes
    /// or words of some elements, as when the light or the beam moves or a
    /// switch is turned: these and what is in them are styled again, the
    /// others keep their styles, and boxes are laid out again only where their
    /// sizes may change. False when the page must be styled anew.
    fn quick(&mut self, root: &El) -> bool {
        if self.boxes.items.is_empty() || self.still.len() != self.tree.nodes.len() {
            return false;
        }
        let mut changed = Vec::new();
        let mut words = Vec::new();
        let mut alone = Vec::new();
        if !alike(&self.root, root, &mut 0, &mut changed, &mut words, &mut alone) {
            return false;
        }
        // What is done on the elements is made anew with the page.
        adopt(&mut self.tree, root, &mut 0);
        self.restyle_after(changed, words, false, alone) && self.follow_containers()
    }

    /// The elements with these keys.
    fn nodes_of(&self, keys: &std::collections::HashSet<u64>) -> Vec<usize> {
        self.tree.nodes.iter().enumerate().filter(|(_, n)| !n.is_text() && keys.contains(&n.key)).map(|(i, _)| i).collect()
    }

    /// These elements may be styled otherwise now: they, what is in them, and
    /// the elements after them, which `+` and `~` reach, are styled again; laid
    /// out again where their boxes change, or where words changed (`words`).
    /// False when the page must be styled anew.
    fn restyle_these(&mut self, changed: Vec<usize>, words: Vec<usize>) -> bool {
        self.restyle_after(changed, words, false, Vec::new()) && self.follow_containers()
    }

    /// As `restyle_these`, for elements whose states flipped: hovered, pressed, checked.
    fn restyle_flipped(&mut self, flipped: Vec<usize>) -> bool {
        self.restyle_after(flipped, Vec::new(), true, Vec::new()) && self.follow_containers()
    }

    /// `alone`: elements only their style="" changed in, which no selector reads:
    /// they and what is in them are styled again, not what comes after them, as
    /// when a script sets a property on one (the light that follows the pointer).
    fn restyle_after(&mut self, mut changed: Vec<usize>, words: Vec<usize>, flipped: bool, alone: Vec<usize>) -> bool {
        if changed.is_empty() && words.is_empty() && alone.is_empty() {
            return true;
        }
        // What comes after them, which a selector may reach: for states, the styler knows which.
        let after: Vec<usize> = if flipped { Vec::new() } else { changed.clone() }
            .iter()
            .filter_map(|&n| {
                let p = self.tree.nodes[n].parent?;
                let kids = &self.tree.nodes[p].kids;
                let at = kids.iter().position(|&k| k == n)?;
                Some(kids[at + 1..].iter().copied().filter(|&k| !self.tree.nodes[k].is_text()).collect::<Vec<_>>())
            })
            .flatten()
            .collect();
        changed.extend(after);
        changed.extend(alone);
        changed.sort_unstable();
        changed.dedup();
        let width = self.size.0 / self.scale;
        let timing = std::env::var_os("FLIXUI_TIMES").is_some();
        let t0 = std::time::Instant::now();
        let restyled = if flipped { self.styler.restyle_flipped(&mut self.tree, &changed, &self.states, width) } else { self.styler.restyle(&mut self.tree, &changed, &self.states, width) };
        let Some(mut old) = restyled else {
            return false;
        };
        if timing {
            println!("  restyle {} of {} elements: {:.2} ms", old.len(), self.tree.nodes.len(), t0.elapsed().as_secs_f64() * 1e3);
        }
        for (n, _) in &old {
            self.still[*n] = self.tree.nodes[*n].style.clone();
        }
        let now = self.now();
        {
            let (styler, tree) = (&self.styler, &self.tree);
            let stops = |n: usize, name: &str| styler.stops(tree, n, name);
            self.motion.restyled_some(&old, tree, now, &stops);
        }
        // What moves is moved from where it rests.
        let restyled: std::collections::HashSet<usize> = old.iter().map(|o| o.0).collect();
        for n in self.moving_nodes() {
            let rest = self.still[n].clone();
            let was = std::mem::replace(&mut self.tree.nodes[n].style, rest);
            if !restyled.contains(&n) {
                old.push((n, was));
            }
        }
        let moved = self.motion.apply(&mut self.tree, now);
        let resized: Vec<usize> = old.iter().filter(|(n, s)| !same_boxes(s, &self.tree.nodes[*n].style)).map(|(n, _)| *n).collect();
        // Words or boxes that changed in boxes that keep their sizes whatever they hold: laid out there only.
        if !moved && (!words.is_empty() || !resized.is_empty()) {
            let at: Vec<usize> = words.iter().chain(&resized).copied().collect();
            if let Some(parts) = self.bounds_of(&at) {
                self.restyled_within(old, &parts);
                return true;
            }
        }
        self.restyled(old, moved || !resized.is_empty() || !words.is_empty());
        true
    }

    /// For each of these words or elements, the nearest element around it whose box nothing
    /// in it can change: as large as its style says, whatever it holds, as a slider or a
    /// number field is. None when one has no such element around it.
    fn bounds_of(&self, words: &[usize]) -> Option<Vec<usize>> {
        let mut parts: Vec<usize> = Vec::new();
        for &t in words {
            let mut at = self.tree.nodes[t].parent;
            let found = loop {
                let n = at?;
                if self.fixed_box(n) {
                    break n;
                }
                at = self.tree.nodes[n].parent;
            };
            if !parts.contains(&found) {
                parts.push(found);
            }
        }
        // One inside another: the outer one holds both.
        let within = |n: usize, of: usize| {
            let mut at = self.tree.nodes[n].parent;
            while let Some(p) = at {
                if p == of {
                    return true;
                }
                at = self.tree.nodes[p].parent;
            }
            false
        };
        let all = parts.clone();
        parts.retain(|&n| !all.iter().any(|&o| o != n && within(n, o)));
        Some(parts)
    }

    fn fixed_box(&self, n: usize) -> bool {
        let node = &self.tree.nodes[n];
        let s = &node.style;
        let Some(&i) = self.boxes.of.get(&n) else {
            return false;
        };
        let item = &self.boxes.items[i];
        // A box of its parent's, not a room in its parent's words.
        let placed = node.parent.and_then(|p| self.boxes.of.get(&p)).is_some_and(|&pi| self.boxes.items[pi].kids.contains(&i));
        let definite = |l: crate::values::Length| -> Option<f32> {
            match l {
                crate::values::Length::Px(v) => Some(v),
                crate::values::Length::Em(e) => Some(e * s.font_size),
                _ => None,
            }
        };
        let (Some(w), Some(h)) = (definite(s.width), definite(s.height)) else {
            return false;
        };
        // As large as it says: not stretched or shrunk by what is around it.
        let exact = |v: f32, laid: f32| (crate::layout::fixed(v * self.scale) - laid).abs() < 0.01;
        placed && !item.anonymous && exact(w, item.exact.width()) && exact(h, item.exact.height())
    }

    /// Some elements have new styles that move no box, and words changed in
    /// these elements: only what is in them is laid out again.
    fn restyled_within(&mut self, old: Vec<(usize, Style)>, parts: &[usize]) {
        let timing = std::env::var_os("FLIXUI_TIMES").is_some();
        let t0 = std::time::Instant::now();
        let mut old_tree = self.tree.clone();
        for (n, s) in old {
            old_tree.nodes[n].style = s;
        }
        let old_boxes = self.boxes.clone();
        let mut whole = false;
        for &n in parts {
            if !self.lay_out_part(n) {
                whole = true;
                break;
            }
        }
        if whole {
            self.boxes = self.lay_out();
            self.keep_scrolls();
        }
        self.compare(&old_tree, &old_boxes);
        if timing {
            println!("  laid out {} within, {}: {:.2} ms", parts.len(), if whole { "then all" } else { "only there" }, t0.elapsed().as_secs_f64() * 1e3);
        }
    }

    /// What is in element `n` laid out again, its box where it was; its items
    /// put where its old ones were. False when they are not alike in number and kind.
    fn lay_out_part(&mut self, n: usize) -> bool {
        let Some(&at) = self.boxes.of.get(&n) else {
            return false;
        };
        let e = self.boxes.items[at].exact;
        let images = &self.images;
        let load = &self.load;
        let natural = |node: &Node| -> Option<(f32, f32)> {
            if node.el.tag == "img" {
                let src = node.el.get("src")?;
                if src.starts_with(crate::pictures::MADE) {
                    return None;
                }
                let image = images.borrow_mut().entry(src.to_string()).or_insert_with(|| load(src).and_then(|b| Image::from_encoded(skia_safe::Data::new_copy(&b)))).clone()?;
                return Some((image.width() as f32, image.height() as f32));
            }
            None
        };
        let Some(new) = crate::layout::layout_part(&self.tree, &self.fonts, self.scale, n, (e.left, e.top, e.width(), e.height()), &natural) else {
            return false;
        };
        // The old items of what is in it, which `layout` made one after another.
        let mut held = vec![at];
        let mut stack = vec![at];
        while let Some(i) = stack.pop() {
            let item = &self.boxes.items[i];
            let inner = item.kids.iter().chain(item.text.iter().flat_map(|t| t.rooms.iter()));
            for &k in inner {
                held.push(k);
                stack.push(k);
            }
        }
        held.sort_unstable();
        if held.len() != new.items.len() || held.last() != Some(&(at + held.len() - 1)) || new.root != 0 {
            return false;
        }
        // What overflows the box would change how far what is around it scrolls: unless
        // the box cuts it off, all of it stays inside, before and after.
        let s = &self.tree.nodes[n].style;
        if !(s.overflow.0.clips() && s.overflow.1.clips()) {
            let inside = |r: &skia_safe::Rect| r.left >= e.left - 0.01 && r.top >= e.top - 0.01 && r.right <= e.right + 0.01 && r.bottom <= e.bottom + 0.01;
            if !held.iter().all(|&i| inside(&self.boxes.items[i].exact)) || !new.items.iter().all(|i| inside(&i.exact)) {
                return false;
            }
        }
        if new.items.iter().enumerate().any(|(j, item)| item.node != self.boxes.items[at + j].node || item.anonymous != self.boxes.items[at + j].anonymous) {
            return false;
        }
        for (j, mut item) in new.items.into_iter().enumerate() {
            for k in item.kids.iter_mut() {
                *k += at;
            }
            if let Some(t) = item.text.as_mut() {
                for r in t.rooms.iter_mut() {
                    *r += at;
                }
            }
            self.boxes.items[at + j] = item;
        }
        for (node, i) in new.of {
            self.boxes.of.insert(node, i + at);
        }
        true
    }

    /// The elements that move now, by their places in the tree.
    fn moving_nodes(&self) -> Vec<usize> {
        let keys = self.motion.keys();
        if keys.is_empty() {
            return Vec::new();
        }
        self.tree.nodes.iter().enumerate().filter(|(_, n)| !n.is_text() && keys.contains(&n.key)).map(|(i, _)| i).collect()
    }

    /// Some elements have new styles, each given with the one it was painted
    /// with: what looks different, laid out again if it must be.
    fn restyled(&mut self, mut old: Vec<(usize, Style)>, lays_out: bool) {
        if lays_out {
            let timing = std::env::var_os("FLIXUI_TIMES").is_some();
            let t0 = std::time::Instant::now();
            let mut old_tree = self.tree.clone();
            for (n, s) in old {
                old_tree.nodes[n].style = s;
            }
            let t1 = t0.elapsed();
            let boxes = self.lay_out();
            let t2 = t0.elapsed();
            let old_boxes = std::mem::replace(&mut self.boxes, boxes);
            self.keep_scrolls();
            self.compare(&old_tree, &old_boxes);
            if timing {
                let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
                println!("  relayout: copy {:.2} layout {:.2} compare {:.2} ms", ms(t1), ms(t2 - t1), ms(t0.elapsed() - t2));
            }
            return;
        }
        // Custom properties paint nothing of themselves: what they change in it is compared.
        old.retain(|(n, s)| {
            let now = &self.tree.nodes[*n].style;
            Style { vars: now.vars.clone(), ..s.clone() } != *now
        });
        if old.is_empty() {
            return;
        }
        for (n, _) in &old {
            self.keep.changed(&self.tree, *n);
        }
        // Where they were, with the styles they had; then where they are.
        let swap = |tree: &mut Tree, old: &mut Vec<(usize, Style)>| {
            for (n, s) in old.iter_mut() {
                std::mem::swap(&mut tree.nodes[*n].style, s);
            }
        };
        // What is within the layer is painted into it.
        let (inner, outer): (Vec<_>, Vec<_>) = old.into_iter().partition(|(n, _)| self.in_layer(&self.tree, *n));
        for (inside, mut old) in [(true, inner), (false, outer)] {
            if old.is_empty() {
                continue;
            }
            swap(&mut self.tree, &mut old);
            let mut damage = self.damage_of_nodes(&old);
            swap(&mut self.tree, &mut old);
            damage.extend(self.damage_of_nodes(&old));
            self.route(inside, damage);
        }
        self.merge_damage();
    }

    /// The damage made into few rects. Glass blurs what is painted behind it:
    /// where any of it is painted again, all of it is, or it would blur what it
    /// made of itself before.
    fn merge_damage(&mut self) {
        let mut damage = merge(std::mem::take(&mut self.damage));
        if !damage.is_empty() {
            let glass: Vec<skia_safe::Rect> = self.boxes.items.iter().filter(|i| !i.anonymous && !self.tree.nodes[i.node].style.backdrop.is_empty()).map(|i| i.rect.with_outset((1.0, 1.0))).collect();
            let touched: Vec<skia_safe::Rect> = glass.into_iter().filter(|g| damage.iter().any(|d| d.intersects(*g))).collect();
            if !touched.is_empty() {
                damage.extend(touched);
                damage = merge(damage);
            }
        }
        self.damage = damage;
    }

    fn damage_of_nodes(&self, nodes: &[(usize, Style)]) -> Vec<skia_safe::Rect> {
        let none = |_: &str| None;
        let painter = Painter { tree: &self.tree, boxes: &self.boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images: &none, used: Default::default(), covers: Default::default(), keep: None, edit: None, skip: None };
        nodes.iter().filter_map(|(n, _)| self.boxes.of.get(n).copied()).flat_map(|i| painter.damage_of(i)).collect()
    }

    /// The boxes of the page as it is styled now.
    fn lay_out(&self) -> Boxes {
        let images = &self.images;
        let load = &self.load;
        let natural = |node: &Node| -> Option<(f32, f32)> {
            if node.el.tag == "img" {
                let src = node.el.get("src")?;
                if src.starts_with(crate::pictures::MADE) {
                    return None;
                }
                let image = images.borrow_mut().entry(src.to_string()).or_insert_with(|| load(src).and_then(|b| Image::from_encoded(skia_safe::Data::new_copy(&b)))).clone()?;
                return Some((image.width() as f32, image.height() as f32));
            }
            None
        };
        layout(&self.tree, &self.fonts, self.scale, self.size.0, self.size.1, &natural)
    }

    /// What scrolls stays within what there is to scroll.
    fn keep_scrolls(&mut self) {
        let limits: Vec<(u64, f32)> = self.boxes.items.iter().filter(|i| !i.anonymous && self.tree.nodes[i.node].style.overflow.1.scrolls()).map(|i| (self.tree.nodes[i.node].key, most_scroll(i))).collect();
        for (key, most) in limits {
            if let Some(s) = self.scrolled.get_mut(&key) {
                *s = s.clamp(0.0, most);
            }
        }
    }

    /// Styles and lays out again: after the states or the size changed.
    pub fn rebuild(&mut self) {
        let timing = std::env::var_os("FLIXUI_TIMES").is_some();
        let t0 = std::time::Instant::now();
        let old_tree = std::mem::replace(&mut self.tree, Tree::new(self.root.clone()));
        let t1 = t0.elapsed();
        self.styler.style(&mut self.tree, &self.states, self.size.0 / self.scale);
        // What changes in what moves begins to move from where it was painted.
        self.still = self.tree.nodes.iter().map(|n| n.style.clone()).collect();
        let now = self.now();
        {
            let (styler, tree) = (&self.styler, &self.tree);
            let stops = |n: usize, name: &str| styler.stops(tree, n, name);
            self.motion.restyled(&old_tree, tree, now, &stops);
        }
        self.motion.apply(&mut self.tree, now);
        let t2 = t0.elapsed();
        let boxes = self.lay_out();
        let old_boxes = std::mem::replace(&mut self.boxes, boxes);
        self.slide_moved(&old_tree, &old_boxes, now);
        self.keep_scrolls();
        let t3 = t0.elapsed();
        self.compare(&old_tree, &old_boxes);
        if !self.follow_containers() {
            self.rebuild();
            return;
        }
        if timing {
            let (m, c) = crate::style::TIMES.with(|t| std::mem::take(&mut *t.borrow_mut()));
            eprintln!("  (match {:.2} compute {:.2} ms)", m * 1e3, c * 1e3);
            eprintln!("  tree {:.2} style {:.2} layout {:.2} compare {:.2} ms", t1.as_secs_f64() * 1e3, (t2 - t1).as_secs_f64() * 1e3, (t3 - t2).as_secs_f64() * 1e3, (t0.elapsed() - t3).as_secs_f64() * 1e3);
        }
    }

    /// What looks different now from the page before: each box that moved or
    /// is styled otherwise, where it was and where it is.
    fn compare(&mut self, old_tree: &Tree, old_boxes: &Boxes) {
        fn boxes_by_key(tree: &Tree, boxes: &Boxes) -> HashMap<(u64, u32), usize> {
            let mut nth: HashMap<u64, u32> = HashMap::new();
            let mut out = HashMap::with_capacity(boxes.items.len());
            for (i, item) in boxes.items.iter().enumerate() {
                let key = tree.nodes[item.node].key;
                let n = if item.anonymous {
                    let c = nth.entry(key).or_insert(0);
                    *c += 1;
                    *c
                } else {
                    0
                };
                out.insert((key, n), i);
            }
            out
        }
        self.keep.laid_out(&self.tree, &self.boxes);
        if old_boxes.items.is_empty() {
            return;
        }
        let none = |_: &str| None;
        let before = Painter { tree: old_tree, boxes: old_boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images: &none, used: Default::default(), covers: Default::default(), keep: None, edit: None, skip: None };
        let now = Painter { tree: &self.tree, boxes: &self.boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images: &none, used: Default::default(), covers: Default::default(), keep: None, edit: None, skip: None };
        let (old, new) = (boxes_by_key(old_tree, old_boxes), boxes_by_key(&self.tree, &self.boxes));
        // What is within the layer is painted into it.
        let (mut inner, mut outer) = (Vec::new(), Vec::new());
        let was_in = |i: usize| self.in_layer(old_tree, old_boxes.items[i].node);
        let is_in = |j: usize| self.in_layer(&self.tree, self.boxes.items[j].node);
        for (key, &j) in &new {
            match old.get(key) {
                Some(&i) if same(old_tree, &old_boxes.items[i], &self.tree, &self.boxes.items[j]) => {
                    // Where it is to a fraction of a pixel, which the pictures kept keep.
                    let (a, b) = (&old_boxes.items[i], &self.boxes.items[j]);
                    if a.exact != b.exact || a.border != b.border || a.padding != b.padding || a.kids.len() != b.kids.len() {
                        self.keep.changed(&self.tree, b.node);
                    }
                }
                Some(&i) => {
                    if was_in(i) { &mut inner } else { &mut outer }.extend(before.damage_of(i));
                    if is_in(j) { &mut inner } else { &mut outer }.extend(now.damage_of(j));
                    self.keep.changed(&self.tree, self.boxes.items[j].node);
                }
                None => {
                    if is_in(j) { &mut inner } else { &mut outer }.extend(now.damage_of(j));
                    self.keep.changed(&self.tree, self.boxes.items[j].node);
                }
            }
        }
        for (key, &i) in &old {
            if !new.contains_key(key) {
                if was_in(i) { &mut inner } else { &mut outer }.extend(before.damage_of(i));
                self.keep.changed(old_tree, old_boxes.items[i].node);
            }
        }
        drop((before, now));
        self.route(true, inner);
        self.route(false, outer);
        self.merge_damage();
    }

    fn now(&self) -> f64 {
        self.held_time.unwrap_or_else(|| self.clock.elapsed().as_secs_f64() * 1e3)
    }

    /// For tests: the time stays at `at` ms on the clock until let go with None.
    pub fn hold_time(&mut self, at: Option<f64>) {
        self.held_time = at;
    }

    /// The time on the clock, in ms.
    pub fn time(&self) -> f64 {
        self.now()
    }

    /// Everything that moves at its end at once: for a picture of the page at rest.
    pub fn settle(&mut self) {
        self.glides.clear();
        self.motion = Default::default();
        for (node, still) in self.tree.nodes.iter_mut().zip(&self.still) {
            node.style = still.clone();
        }
        self.rebuild();
        self.motion = Default::default();
        self.damage.clear();
    }

    /// Whether something moves: then `tick` is called as often as the screen shows a picture.
    pub fn moving(&self) -> bool {
        self.motion.moving() || !self.glides.is_empty() || self.band_scrolls()
    }

    /// What moves, a step further. True while it still moves.
    pub fn tick(&mut self) -> bool {
        self.glide_on();
        self.scroll_band();
        if !self.motion.moving() {
            return !self.glides.is_empty() || self.band_scrolls();
        }
        // Only what moves is styled again: from where it rests, to where it is now.
        let mut old = Vec::new();
        for n in self.moving_nodes() {
            let rest = self.still[n].clone();
            old.push((n, std::mem::replace(&mut self.tree.nodes[n].style, rest)));
        }
        let now = self.now();
        let lays_out = self.motion.apply(&mut self.tree, now);
        self.restyled(old, lays_out);
        self.moving()
    }

    /// What glides, a step further: by whole pixels; where the pointer is lit
    /// again once all came to rest, as the browser does after it scrolls.
    fn glide_on(&mut self) {
        if self.glides.is_empty() {
            return;
        }
        let now = self.now();
        let mut rested = false;
        for (key, g) in self.glides.clone() {
            let found = self.tree.nodes.iter().position(|n| n.key == key).and_then(|n| self.boxes.of.get(&n).map(|&i| (n, i)));
            let Some((n, i)) = found else {
                self.glides.remove(&key);
                continue;
            };
            let most = most_scroll(&self.boxes.items[i]);
            let at = (g.at(now) as f32).round().clamp(0.0, most);
            if at != self.scrolled.get(&key).copied().unwrap_or(0.0) {
                self.scroll_to(n, i, at);
            }
            if now >= g.end() {
                self.glides.remove(&key);
                rested = true;
            }
        }
        if rested && self.glides.is_empty() {
            if let Some((x, y)) = self.pointer {
                self.moved(x, y);
            }
        }
    }

    /// Whether what a box that scrolls holds is kept, to slide it as it scrolls: for the window.
    pub fn set_layers(&mut self, on: bool) {
        self.layers = on;
        if !on {
            self.layer = None;
        }
    }

    /// The layer goes, for when the window is not seen: it is painted anew when shown.
    pub fn forget_layer(&mut self) {
        self.layer = None;
    }

    /// Whether the layer slid since it was last painted as it is: the window has it
    /// painted again so a while after it rests (settle_layer).
    pub fn take_unsettled(&mut self) -> bool {
        std::mem::take(&mut self.unsettled)
    }

    /// Where the page looks different, taken by who paints it.
    pub fn take_damage(&mut self) -> Vec<skia_safe::Rect> {
        std::mem::take(&mut self.damage)
    }

    pub fn resize(&mut self, width: f32, height: f32, scale: f32) {
        if (width, height, scale) != (self.size.0, self.size.1, self.scale) {
            self.size = (width, height);
            self.scale = scale;
            self.layer = None;
            // As the browser does, the list shuts when the window changes.
            if self.close_popup() {
                return self.resize(width, height, scale);
            }
            self.rebuild();
            self.follow_edges();
            self.tell_outside(&[], f32::NAN, f32::NAN);
        }
    }

    /// Where an element is seen, moved by its transforms and those of the boxes
    /// it is in, as getBoundingClientRect gives it.
    /// Where an item is on the screen: its bounding box, less how far what holds it is scrolled.
    pub fn on_screen(&self, i: usize) -> skia_safe::Rect {
        let mut r = self.bounding(i);
        let mut n = self.tree.nodes[self.boxes.items[i].node].parent;
        while let Some(k) = n {
            r.offset((0.0, -self.scrolled.get(&self.tree.nodes[k].key).copied().unwrap_or(0.0)));
            n = self.tree.nodes[k].parent;
        }
        r
    }

    pub fn bounding(&self, i: usize) -> skia_safe::Rect {
        let none = |_: &str| None;
        let painter = Painter { tree: &self.tree, boxes: &self.boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images: &none, used: Default::default(), covers: Default::default(), keep: None, edit: None, skip: None };
        let mut r = self.boxes.items[i].exact;
        let mut n = Some(self.boxes.items[i].node);
        while let Some(k) = n {
            if let Some(&j) = self.boxes.of.get(&k) {
                if let Some(m) = painter.placement(&self.boxes.items[j], &self.tree.nodes[k].style) {
                    r = m.map_rect(r).0;
                }
            }
            n = self.tree.nodes[k].parent;
        }
        r
    }

    /// Whether words have the colored edges of ClearType, as far as Windows is set so. Chromium
    /// gives them gray ones all over the page where something with glass behind it is a layer of
    /// its own, as it is on the page of what moves in a layer (`will-change`): the first page,
    /// with the light that runs around its picture. And on a screen at 150% or more all are gray.
    pub fn colored(&self) -> bool {
        let shown = |test: &dyn Fn(&crate::style::Style) -> bool| self.tree.nodes.iter().enumerate().any(|(k, n)| test(&n.style) && self.boxes.of.contains_key(&k));
        !self.fine.get() && !(shown(&|s| s.moves) && shown(&|s| !s.backdrop.is_empty()))
    }

    /// A canvas `w` × `h` for this page.
    pub fn canvas(&self, w: i32, h: i32) -> Option<skia_safe::Surface> {
        if self.colored() { crate::host::canvas_for(w, h) } else { crate::host::canvas_over(w, h) }
    }

    pub fn paint(&self, canvas: &Canvas) {
        let images = |src: &str| self.image(src);
        let painter = Painter { tree: &self.tree, boxes: &self.boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images: &images, used: Default::default(), covers: Default::default(), keep: self.kept(false), edit: self.edit_mark(), skip: None };
        painter.paint(canvas);
    }

    /// What was painted and is the same, for a paint that begins, of parts or of
    /// all of the page: none when keeping is off.
    fn kept(&self, parts: bool) -> Option<&Keep> {
        if !self.keeping.get() {
            return None;
        }
        self.keep.begin(parts);
        Some(&self.keep)
    }

    /// All that is kept goes: for when the window rests.
    pub fn trim(&self) {
        self.keep.clear();
    }

    /// Whether what was painted and is the same is kept and copied; else all is painted anew.
    pub fn set_keeping(&self, on: bool) {
        self.keeping.set(on);
    }

    /// What is kept: how many pictures, and their pixels.
    pub fn held(&self) -> (usize, usize) {
        self.keep.held()
    }

    /// What is kept, each with the element it is of, with all in it or itself, and its size.
    pub fn held_list(&self) -> Vec<(usize, bool, i32, i32)> {
        self.keep.list().into_iter().filter_map(|(bk, whole, w, h)| self.tree.nodes.iter().position(|n| n.key == bk.0).map(|n| (n, whole, w, h))).collect()
    }

    /// Paints again only these parts of a picture that holds the page as it was,
    /// one after another: what is filtered is then filtered only there.
    pub fn paint_parts(&self, canvas: &Canvas, parts: &[skia_safe::Rect], ground: skia_safe::Color) {
        self.paint_parts_then(canvas, parts, ground, |_, _| {});
    }

    /// Paints the parts one at a time, each with a margin: where a clip cuts the
    /// edge of a shape Skia shades that edge a little otherwise, so no pixel of
    /// a part lies at the edge of what is painted. `then` is given each part as
    /// soon as it is painted, to take its pixels before the margin of another
    /// part paints over them.
    pub fn paint_parts_then(&self, canvas: &Canvas, parts: &[skia_safe::Rect], ground: skia_safe::Color, mut then: impl FnMut(&Canvas, &skia_safe::Rect)) {
        let images = |src: &str| self.image(src);
        let painter = Painter { tree: &self.tree, boxes: &self.boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images: &images, used: Default::default(), covers: Default::default(), keep: self.kept(true), edit: self.edit_mark(), skip: None };
        for part in parts {
            let with_margin = skia_safe::Rect::from_ltrb(part.left.floor() - 6.0, part.top.floor() - 6.0, part.right.ceil() + 6.0, part.bottom.ceil() + 6.0);
            canvas.save();
            canvas.clip_rect(with_margin, skia_safe::ClipOp::Intersect, false);
            canvas.draw_color(ground, skia_safe::BlendMode::Src);
            painter.paint(canvas);
            canvas.restore();
            then(canvas, part);
        }
    }

    /// The words that explain what the pointer is on (`title`), and which element's they are.
    pub fn title(&self) -> Option<(u64, String)> {
        let (x, y) = self.pointer.filter(|_| self.popup.is_none() && self.holding.is_none())?;
        self.hit(x, y).into_iter().find_map(|n| {
            let node = &self.tree.nodes[n];
            node.el.get("title").map(|t| (node.key, t.to_string()))
        }).filter(|t| !t.1.is_empty())
    }

    /// The elements under a point, the deepest first.
    pub fn hit(&self, x: f32, y: f32) -> Vec<usize> {
        let mut out = Vec::new();
        if let Some(item) = self.hit_item(self.boxes.root, x, y) {
            let mut n = Some(self.boxes.items[item].node);
            while let Some(k) = n {
                out.push(k);
                n = self.tree.nodes[k].parent;
            }
        }
        out
    }

    fn hit_item(&self, i: usize, x: f32, y: f32) -> Option<usize> {
        let item = &self.boxes.items[i];
        let s = &self.tree.nodes[item.node].style;
        let inside = item.rect.contains(skia_safe::Point::new(x, y));
        if !item.anonymous && (s.overflow.0.clips() || s.overflow.1.clips()) && !inside {
            return None;
        }
        let scroll = self.scrolled.get(&self.tree.nodes[item.node].key).copied().unwrap_or(0.0);
        // Those painted last are on top.
        let mut kids: Vec<(i32, usize, usize)> = item
            .kids
            .iter()
            .enumerate()
            .map(|(n, &k)| {
                let ks = &self.tree.nodes[self.boxes.items[k].node].style;
                let layer = if self.boxes.items[k].anonymous { None } else { ks.layer(s.lays_out_items()) };
                (layer.map_or(-1, |z| if z < 0 { (i32::MIN / 2).saturating_add(z) } else { z.saturating_mul(2).saturating_add(i32::from(z > 0)) }), n, k)
            })
            .collect();
        kids.sort();
        for &(_, _, k) in kids.iter().rev() {
            if let Some(found) = self.hit_item(k, x, y + scroll) {
                return Some(found);
            }
        }
        if let Some(text) = &item.text {
            for &room in text.rooms.iter().rev() {
                if self.boxes.items[room].rect.contains(skia_safe::Point::new(x, y)) && self.tree.nodes[self.boxes.items[room].node].style.pointer_events {
                    return Some(room);
                }
            }
        }
        (inside && s.pointer_events && !item.anonymous && s.display != crate::style::Display::None || inside && item.anonymous && s.pointer_events).then_some(i)
    }

    /// The pointer moved: true when something looks different now.
    pub fn moved(&mut self, x: f32, y: f32) -> bool {
        self.pointer = Some((x, y));
        if self.bar.is_some() {
            return self.drag_bar(y);
        }
        if let Some(key) = self.dragging {
            if let Some(n) = self.tree.nodes.iter().position(|node| node.key == key) {
                self.slide(n, x);
            }
        }
        if let Some(key) = self.holding {
            if let Some(n) = self.tree.nodes.iter().position(|node| node.key == key && !node.is_text()) {
                self.drag_to(n, x, y);
            }
        }
        let chose = self.drag_field(x, y);
        let banded = self.drag_band(x, y);
        let lit = self.popup.is_some() && self.popup_moved(&self.hit(x, y)) || chose || banded;
        let hover: std::collections::HashSet<u64> = self.hit(x, y).into_iter().map(|n| self.tree.nodes[n].key).collect();
        for n in self.hit(x, y) {
            if let Some(f) = &self.tree.nodes[n].el.on_move {
                let r = self.boxes.of.get(&n).map(|&i| self.boxes.items[i].rect).unwrap_or_default();
                f(&Event::Move((x - r.left) / self.scale, (y - r.top) / self.scale));
            }
        }
        if hover != self.states.hover {
            let flipped = self.nodes_of(&hover.symmetric_difference(&self.states.hover).copied().collect());
            self.states.hover = hover;
            if !self.restyle_flipped(flipped) {
                self.rebuild();
            }
            return true;
        }
        lit
    }

    pub fn left(&mut self) -> bool {
        self.pointer = None;
        if self.states.hover.is_empty() && self.states.active.is_empty() {
            return false;
        }
        let flipped = self.nodes_of(&self.states.hover.union(&self.states.active).copied().collect());
        self.states.hover.clear();
        self.states.active.clear();
        if !self.restyle_flipped(flipped) {
            self.rebuild();
        }
        true
    }

    pub fn pressed(&mut self, x: f32, y: f32) -> bool {
        let mut chain = self.hit(x, y);
        // The list open: a press in it is its own; a press outside shuts it, and on its select
        // only shuts it, as the browser's list does.
        let mut shut = false;
        if let Some(select) = self.popup.as_ref().map(|p| p.select()) {
            if chain.iter().any(|&n| self.in_popup(n)) {
                return true;
            }
            shut = chain.iter().any(|&n| self.tree.nodes[n].key == select);
            self.close_popup();
            chain = self.hit(x, y);
        }
        if self.press_bar(&chain, x, y) {
            return true;
        }
        // What listens for presses away from it hears of this one; what is dragged on takes it.
        self.tell_outside(&chain, x, y);
        let chain = self.hit(x, y);
        // A field pressed takes the focus and the caret; a press elsewhere takes the focus from it.
        // What keeps the focus where it is (as preventDefault on mousedown) takes nothing.
        let keep = chain.iter().any(|&n| self.tree.nodes[n].el.get("data-keep-focus").is_some());
        let field = chain.iter().copied().find(|&n| edit::editable(&self.tree.nodes[n].el));
        match field {
            Some(n) => self.press_field(n, x, y),
            None if keep => {}
            None => {
                self.blur();
                let takes = chain.iter().copied().find(|&n| self.tree.nodes[n].el.on_key.is_some() || self.takes_focus(n));
                self.focus_thing(takes);
                self.ring(false);
            }
        }
        if !keep {
            self.start = chain.first().map(|&n| self.tree.nodes[n].key);
        }
        let chain = self.hit(x, y);
        if let Some(&n) = chain.iter().find(|&&n| self.tree.nodes[n].el.on_drag.is_some()) {
            self.holding = Some(self.tree.nodes[n].key);
            self.drag_to(n, x, y);
        } else if field.is_none() {
            self.press_band(&chain, x, y);
        }
        // A select opens its list as the button goes down.
        let opens = if shut { None } else { chain.iter().copied().find(|&n| self.tree.nodes[n].el.tag == "select") };
        // A slider takes the value where it was pressed, and follows the pointer until the button comes up.
        if let Some(&n) = chain.iter().find(|&&n| self.tree.nodes[n].el.range.is_some() && self.tree.nodes[n].el.on_input.is_some()) {
            self.dragging = Some(self.tree.nodes[n].key);
            self.slide(n, x);
        }
        let active: std::collections::HashSet<u64> = chain.into_iter().map(|n| self.tree.nodes[n].key).collect();
        let flipped = self.nodes_of(&active.symmetric_difference(&self.states.active).copied().collect());
        self.states.active = active;
        if !self.restyle_flipped(flipped) {
            self.rebuild();
        }
        if let Some(key) = opens.map(|n| self.tree.nodes[n].key) {
            if let Some(n) = self.tree.nodes.iter().position(|node| node.key == key && !node.is_text()) {
                self.open_popup(n);
            }
        }
        true
    }

    /// A press on the bar of a box that scrolls: what is dragged there is taken, an arrow or
    /// the room beside it scrolls. True when it was on one.
    fn press_bar(&mut self, chain: &[usize], x: f32, y: f32) -> bool {
        for &n in chain {
            let Some(&i) = self.boxes.of.get(&n) else { continue };
            let (key, k) = (self.tree.nodes[n].key, self.scale);
            let at = self.scrolled.get(&key).copied().unwrap_or(0.0);
            let Some((bar, thumb)) = bar_of(&self.boxes.items[i], &self.tree.nodes[n].style, k, at) else { continue };
            if !bar.contains(skia_safe::Point::new(x, y)) {
                continue;
            }
            let end = 12.0 * k;
            let page = bar.height() * 0.875;
            match y {
                y if y >= thumb.top && y < thumb.bottom => self.bar = Some((key, y - thumb.top)),
                y if y < bar.top + end => drop(self.scroll_these(&[n], -40.0 * k, true)),
                y if y >= bar.bottom - end => drop(self.scroll_these(&[n], 40.0 * k, true)),
                y => drop(self.scroll_these(&[n], if y < thumb.top { -page } else { page }, true)),
            }
            return true;
        }
        false
    }

    fn drag_bar(&mut self, y: f32) -> bool {
        let Some((key, held)) = self.bar else { return false };
        let Some((n, i)) = self.tree.nodes.iter().position(|n| n.key == key && !n.is_text()).and_then(|n| Some((n, *self.boxes.of.get(&n)?))) else { return false };
        let at = self.scrolled.get(&key).copied().unwrap_or(0.0);
        let Some((bar, thumb)) = bar_of(&self.boxes.items[i], &self.tree.nodes[n].style, self.scale, at) else { return false };
        let room = bar.height() - 24.0 * self.scale - thumb.height();
        let most = most_scroll(&self.boxes.items[i]);
        let to = ((y - held - bar.top - 12.0 * self.scale) / room.max(1.0) * most).clamp(0.0, most).round();
        self.scroll_these(&[n], to - at, false)
    }

    /// Those that listen for it (on_outside) and are not among these elements are told of
    /// a press or the wheel at this point of the screen; NaN when the window changed.
    fn tell_outside(&mut self, chain: &[usize], x: f32, y: f32) {
        let told: Vec<crate::dom::Handler> = self.tree.nodes.iter().enumerate().filter(|(k, _)| !chain.contains(k)).filter_map(|(_, n)| n.el.on_outside.clone()).collect();
        for f in told {
            f(&Event::Outside(x / self.scale, y / self.scale));
        }
    }

    /// Where the pointer is from the corner of what is dragged on, as it is told; with where
    /// it is in the page, and where what holds it and its sisters are (dom::target, siblings).
    fn drag_to(&mut self, n: usize, x: f32, y: f32) {
        let (Some(f), Some(&i)) = (self.tree.nodes[n].el.on_drag.clone(), self.boxes.of.get(&n)) else {
            return;
        };
        let r = self.on_screen(i);
        let k = self.scale;
        let page = |r: skia_safe::Rect| [r.left / k, r.top / k, r.width() / k, r.height() / k];
        self.set_drag_places(n);
        crate::dom::set_target(Some((page(r), [self.size.0 / k, self.size.1 / k])));
        f(&Event::Drag((x - r.left) / k, (y - r.top) / k, r.width() / k, r.height() / k));
        crate::dom::set_target(None);
        crate::dom::set_siblings(None);
    }

    /// Where what holds this element is, and where each element it holds is, for the page.
    fn set_drag_places(&self, n: usize) {
        let k = self.scale;
        let page = |r: skia_safe::Rect| [r.left / k, r.top / k, r.width() / k, r.height() / k];
        let parent = self.tree.nodes[n].parent;
        let places = parent.and_then(|p| {
            let frame = page(self.on_screen(*self.boxes.of.get(&p)?));
            let kids = self.tree.nodes[p].kids.iter().filter(|&&c| !self.tree.nodes[c].is_text()).filter_map(|c| self.boxes.of.get(c)).map(|&i| page(self.on_screen(i))).collect();
            Some((frame, kids))
        });
        crate::dom::set_siblings(places);
    }

    /// The drag ends: what was dragged on is told, let go or given up.
    fn end_drag(&mut self, done: bool) -> bool {
        let Some(key) = self.holding.take() else {
            return false;
        };
        let Some(n) = self.tree.nodes.iter().position(|node| node.key == key && !node.is_text()) else {
            return false;
        };
        let Some(f) = self.tree.nodes[n].el.on_drop.clone() else {
            return false;
        };
        self.set_drag_places(n);
        f(&Event::Drop(done));
        crate::dom::set_siblings(None);
        true
    }

    /// The window was left, or Escape pressed: a drag is given up.
    pub fn cancel_drag(&mut self) -> bool {
        let banded = self.end_band();
        self.end_drag(false) || banded
    }

    /// The button came up: a click on what is under it, as the browser clicks.
    pub fn released(&mut self, x: f32, y: f32) {
        if self.bar.take().is_some() {
            return;
        }
        self.end_drag(true);
        self.release_field();
        // A rectangle that was dragged clicks nothing.
        if self.end_band() {
            let was = std::mem::take(&mut self.states.active);
            let flipped = self.nodes_of(&was);
            if !self.restyle_flipped(flipped) {
                self.rebuild();
            }
            return;
        }
        let was: std::collections::HashSet<u64> = std::mem::take(&mut self.states.active);
        let mut flipped = self.nodes_of(&was);
        // A drag of a slider ends; it clicks nothing.
        if self.dragging.take().is_some() {
            if !self.restyle_flipped(flipped) {
                self.rebuild();
            }
            return;
        }
        let chain = self.hit(x, y);
        // Over the list: a row chosen, or nothing.
        if self.popup.is_some() && self.popup_released(&chain) {
            // The list shut: the elements have other places now.
            flipped = self.nodes_of(&was);
            if !self.restyle_flipped(flipped) {
                self.rebuild();
            }
            return;
        }
        // Only a click that ends where it began.
        if !chain.iter().any(|&n| was.contains(&self.tree.nodes[n].key)) {
            if !self.restyle_flipped(flipped) {
                self.rebuild();
            }
            return;
        }
        self.click(&chain, flipped);
    }

    /// These elements are clicked, the deepest first; `flipped` look otherwise since.
    fn click(&mut self, chain: &[usize], mut flipped: Vec<usize>) {
        let mut handlers = Vec::new();
        for &n in chain {
            let node = &self.tree.nodes[n];
            if let Some(f) = &node.el.on_click {
                handlers.push((f.clone(), Event::Click, n));
            }
            // A label, or a checkbox itself, turns the checkbox.
            let checkbox = if node.el.tag == "input" && node.el.get("type") == Some("checkbox") {
                Some(n)
            } else if node.el.tag == "label" {
                self.descendants(n).into_iter().find(|&k| self.tree.nodes[k].el.tag == "input" && self.tree.nodes[k].el.get("type") == Some("checkbox"))
            } else {
                None
            };
            if let Some(c) = checkbox {
                let now = !self.tree.nodes[c].el.checked;
                if let Some(path) = self.path_of(c) {
                    if let Some(el) = Self::el_at(&mut self.root, &path) {
                        el.checked = now;
                    }
                }
                self.tree.nodes[c].el.checked = now;
                flipped.push(c);
                if let Some(f) = &self.tree.nodes[c].el.on_change {
                    handlers.push((f.clone(), Event::Change(now), c));
                }
                break;
            }
        }
        // Each is told where its element is, as the page asks getBoundingClientRect.
        let k = self.scale;
        let page = [self.size.0 / k, self.size.1 / k];
        for (f, e, n) in handlers {
            let place = self.boxes.of.get(&n).map(|&i| self.on_screen(i)).map(|r| ([r.left / k, r.top / k, r.width() / k, r.height() / k], page));
            crate::dom::set_target(place);
            f(&e);
            crate::dom::set_target(None);
        }
        if !self.restyle_flipped(flipped) {
            self.rebuild();
        }
        self.blur_if_asked();
    }

    /// A slider's value where the pointer is along its track, as the browser sets it: the
    /// thumb's middle under the pointer, in steps; told to the page while it changes.
    fn slide(&mut self, n: usize, x: f32) -> bool {
        let el = &self.tree.nodes[n].el;
        let (Some((min, max)), Some(f)) = (el.range, el.on_input.clone()) else {
            return false;
        };
        let step = el.get("step").and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0).unwrap_or(1.0);
        let now = el.value;
        let inside = self.descendants(n);
        let rect = |k: usize| self.boxes.of.get(&k).map(|&i| self.bounding(i));
        let part = |name: &str| inside.iter().copied().find(|&k| self.tree.nodes[k].el.get("pseudo") == Some(name)).and_then(rect);
        let Some(track) = part("-webkit-slider-runnable-track").or_else(|| rect(n)) else {
            return false;
        };
        let thumb = part("-webkit-slider-thumb").map_or(0.0, |r| r.width());
        let mut at = (((x - track.left - thumb / 2.0) / (track.width() - thumb).max(1.0)).clamp(0.0, 1.0)) as f64;
        if self.tree.nodes[n].style.rtl {
            at = 1.0 - at;
        }
        let (low, high) = (min.min(max), max.max(min));
        let value = (min + (at * (max - min) / step).round() * step).clamp(low, high);
        // As the page reads it: no 46.00000001 from the sums above.
        let value = (value * 1e9).round() / 1e9;
        if now == Some(value) {
            return false;
        }
        self.tree.nodes[n].el.value = Some(value);
        f(&Event::Input(value));
        true
    }

    fn descendants(&self, n: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = self.tree.nodes[n].kids.clone();
        while let Some(k) = stack.pop() {
            out.push(k);
            stack.extend(self.tree.nodes[k].kids.iter().copied());
        }
        out
    }

    /// Where an element is in the tree it was built from: the index at each level.
    fn path_of(&self, n: usize) -> Option<Vec<usize>> {
        let mut path = Vec::new();
        let mut at = n;
        while let Some(p) = self.tree.nodes[at].parent {
            let index = self.tree.nodes[p].kids.iter().filter(|&&k| self.tree.nodes[k].made.is_none()).position(|&k| k == at)?;
            path.push(index);
            at = p;
        }
        path.reverse();
        Some(path)
    }

    fn el_at<'a>(root: &'a mut El, path: &[usize]) -> Option<&'a mut El> {
        let mut el = root;
        for &i in path {
            el = el.kids.get_mut(i)?;
        }
        Some(el)
    }

    /// Files dragged from outside over the window, at a point of it: told to the element that
    /// takes them (on_files), wherever it is, with where it is and where each element in it
    /// is, as set_drag_places tells a drag. False when none takes them.
    pub fn files(&mut self, what: crate::dom::Files) -> bool {
        use crate::dom::Files;
        let Some(n) = self.tree.nodes.iter().position(|n| n.el.on_files.is_some()) else {
            return false;
        };
        let Some(f) = self.tree.nodes[n].el.on_files.clone() else {
            return false;
        };
        let k = self.scale;
        let page = |r: skia_safe::Rect| [r.left / k, r.top / k, r.width() / k, r.height() / k];
        let places = self.boxes.of.get(&n).map(|&i| {
            let kids = self.tree.nodes[n].kids.iter().filter(|&&c| !self.tree.nodes[c].is_text()).filter_map(|c| self.boxes.of.get(c)).map(|&i| page(self.on_screen(i))).collect();
            (page(self.on_screen(i)), kids)
        });
        crate::dom::set_target(places.as_ref().map(|p| (p.0, [self.size.0 / k, self.size.1 / k])));
        crate::dom::set_siblings(places);
        f(&Event::Files(match what {
            Files::Over(x, y) => Files::Over(x / k, y / k),
            Files::Drop(paths, x, y) => Files::Drop(paths, x / k, y / k),
            Files::Leave => Files::Leave,
        }));
        crate::dom::set_target(None);
        crate::dom::set_siblings(None);
        true
    }

    /// The wheel turned over a point: the nearest box that scrolls moves.
    pub fn wheel(&mut self, x: f32, y: f32, by: f32) -> bool {
        // The wheel turned outside the list shuts it.
        let mut shut = false;
        if self.popup.is_some() && !self.hit(x, y).iter().any(|&n| self.in_popup(n)) {
            shut = self.close_popup();
        }
        let chain = self.hit(x, y);
        self.tell_outside(&chain, x, y);
        shut | self.scroll_at(x, y, by, false)
    }

    /// A notch of the wheel turned over a point: the nearest box that scrolls
    /// glides there, as the browser's does.
    pub fn wheel_notch(&mut self, x: f32, y: f32, by: f32) -> bool {
        let mut shut = false;
        if self.popup.is_some() && !self.hit(x, y).iter().any(|&n| self.in_popup(n)) {
            shut = self.close_popup();
        }
        let chain = self.hit(x, y);
        self.tell_outside(&chain, x, y);
        shut | self.scroll_at(x, y, by, true)
    }

    fn scroll_at(&mut self, x: f32, y: f32, by: f32, glides: bool) -> bool {
        self.scroll_these(&self.hit(x, y), by, glides)
    }

    /// The first of these that scrolls, scrolled that far.
    fn scroll_these(&mut self, chain: &[usize], by: f32, glides: bool) -> bool {
        for &n in chain {
            let node = &self.tree.nodes[n];
            if node.style.overflow.1.scrolls() {
                if let Some(&i) = self.boxes.of.get(&n) {
                    let item = &self.boxes.items[i];
                    let most = most_scroll(item);
                    if most <= 0.0 {
                        continue;
                    }
                    let key = node.key;
                    let now = self.scrolled.get(&key).copied().unwrap_or(0.0);
                    // Kept to slide as it scrolls, when it is large enough: made when next painted.
                    if self.layers && self.layer.as_ref().is_none_or(|l| l.key != key && !self.in_layer(&self.tree, n)) {
                        self.want_layer = true;
                    }
                    if glides {
                        let going = self.glides.get(&key).copied();
                        let aim = (going.map_or(now as f64, |g| g.to) + by as f64).clamp(0.0, most as f64).round();
                        if going.is_some_and(|g| g.to == aim) || (going.is_none() && aim == now as f64) {
                            return false;
                        }
                        let t = self.now();
                        match going.map(|g| g.toward(aim, t)) {
                            Some(Some(next)) => { self.glides.insert(key, next); }
                            Some(None) => {
                                self.glides.remove(&key);
                                self.scroll_to(n, i, aim as f32);
                            }
                            None => { self.glides.insert(key, glide::Glide::new(now as f64, aim, t)); }
                        }
                        return true;
                    }
                    let next = (now + by).clamp(0.0, most).round();
                    self.glides.remove(&key);
                    if next != now {
                        self.scroll_to(n, i, next);
                        return true;
                    }
                    return false;
                }
            }
        }
        false
    }

    /// A box that scrolls, scrolled this far: its layer slides, or it is painted again.
    fn scroll_to(&mut self, n: usize, i: usize, next: f32) {
        let key = self.tree.nodes[n].key;
        let node_edges = self.tree.nodes[n].el.get("data-edges").is_some();
        self.scrolled.insert(key, next);
        self.keep.moved_within(&self.tree, n);
        if self.layer.as_ref().is_some_and(|l| l.key == key) {
            self.unsettled = true;
        } else {
            let none = |_: &str| None;
            let painter = Painter { tree: &self.tree, boxes: &self.boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images: &none, used: Default::default(), covers: Default::default(), keep: None, edit: None, skip: None };
            let damage = painter.damage_of(i);
            drop(painter);
            let inside = self.in_layer(&self.tree, n);
            self.route(inside, damage);
            self.merge_damage();
        }
        if node_edges {
            self.follow_edges();
        }
    }

    /// Whether the window is dragged from here, as data-tauri-drag-region says.
    pub fn drags(&self, x: f32, y: f32) -> bool {
        self.hit(x, y).first().is_some_and(|&n| self.tree.nodes[n].el.get("data-tauri-drag-region").is_some())
    }

    pub fn cursor(&self, x: f32, y: f32) -> Cursor {
        self.hit(x, y).first().map(|&n| self.tree.nodes[n].style.cursor).unwrap_or_default()
    }
}

/// Whether a box is painted the same in both pages.
/// Whether two pages are built alike but for the style="" of some elements:
/// those are put in `changed`, by their places in the tree as Tree::new
/// numbers them, the root first and each element before its children.
/// Whether two pages are built alike: the same elements in the same places,
/// each with the same picture. What differs in them else is noted: the places
/// of the elements styled otherwise, and whether words changed.
fn alike(a: &El, b: &El, at: &mut usize, changed: &mut Vec<usize>, words: &mut Vec<usize>, alone: &mut Vec<usize>) -> bool {
    let me = *at;
    *at += 1;
    let pictures = match (&a.svg, &b.svg) {
        (Some(x), Some(y)) => Rc::ptr_eq(x, y),
        (None, None) => true,
        _ => false,
    };
    let handlers = |e: &El| [e.on_click.is_some(), e.on_change.is_some(), e.on_input.is_some(), e.on_move.is_some(), e.on_drag.is_some(), e.on_outside.is_some(), e.on_edit.is_some(), e.on_commit.is_some(), e.on_key.is_some(), e.on_blur.is_some(), e.on_drop.is_some(), e.on_files.is_some(), e.on_band.is_some()];
    // A picture of another size is laid out otherwise: the page is built anew.
    if !pictures || a.tag != b.tag || a.key != b.key || a.kids.len() != b.kids.len() || handlers(a) != handlers(b) || a.get("src") != b.get("src") || a.text.is_some() != b.text.is_some() {
        return false;
    }
    if a.text != b.text {
        words.push(me);
    }
    if a.id != b.id || a.classes != b.classes || a.attrs != b.attrs || a.checked != b.checked || a.disabled != b.disabled || a.value != b.value || a.range != b.range {
        changed.push(me);
    } else if a.style != b.style {
        alone.push(me);
    }
    a.kids.iter().zip(&b.kids).all(|(x, y)| alike(x, y, at, changed, words, alone))
}

/// The elements of the tree take what is done on them, and their style="",
/// from a page built alike.
fn adopt(tree: &mut Tree, el: &El, at: &mut usize) {
    let node = &mut tree.nodes[*at].el;
    node.on_click = el.on_click.clone();
    node.on_change = el.on_change.clone();
    node.on_input = el.on_input.clone();
    node.on_move = el.on_move.clone();
    node.on_drag = el.on_drag.clone();
    node.on_outside = el.on_outside.clone();
    node.on_edit = el.on_edit.clone();
    node.on_commit = el.on_commit.clone();
    node.on_key = el.on_key.clone();
    node.on_blur = el.on_blur.clone();
    node.on_drop = el.on_drop.clone();
    node.on_files = el.on_files.clone();
    node.on_band = el.on_band.clone();
    if node.style != el.style {
        node.style = el.style.clone();
    }
    if node.text != el.text {
        node.text = el.text.clone();
    }
    if node.id != el.id || node.classes != el.classes || node.attrs != el.attrs {
        node.id = el.id.clone();
        node.classes = el.classes.clone();
        node.attrs = el.attrs.clone();
    }
    (node.checked, node.disabled, node.value, node.range) = (el.checked, el.disabled, el.value, el.range);
    *at += 1;
    for k in &el.kids {
        adopt(tree, k, at);
    }
}

/// Whether two styles make the same boxes: all is alike but what is only
/// painted. The color and shadow of words are in their paragraphs, so count.
fn same_boxes(a: &Style, b: &Style) -> bool {
    let painted = Style {
        vars: a.vars.clone(),
        cursor: a.cursor,
        pointer_events: a.pointer_events,
        hidden: a.hidden,
        fill: a.fill,
        stroke: a.stroke,
        stroke_width: a.stroke_width,
        round_caps: a.round_caps,
        round_joins: a.round_joins,
        border_color: a.border_color,
        dashed: a.dashed,
        radius: a.radius,
        z_index: a.z_index,
        isolate: a.isolate,
        background: a.background.clone(),
        background_color: a.background_color,
        background_clip: a.background_clip,
        shadows: a.shadows.clone(),
        opacity: a.opacity,
        filters: a.filters.clone(),
        backdrop: a.backdrop.clone(),
        mask: a.mask.clone(),
        mask_exclude: a.mask_exclude,
        transform: a.transform.clone(),
        translate: a.translate,
        transform_origin: a.transform_origin,
        transitions: a.transitions.clone(),
        animation: a.animation.clone(),
        offset_path: a.offset_path,
        offset_distance: a.offset_distance,
        outline: a.outline,
        ..b.clone()
    };
    painted == *a
}

fn same(ta: &Tree, a: &crate::layout::Item, tb: &Tree, b: &crate::layout::Item) -> bool {
    if a.rect != b.rect || a.anonymous != b.anonymous || a.text.as_ref().map(|t| (t.key, t.width.to_bits())) != b.text.as_ref().map(|t| (t.key, t.width.to_bits())) {
        return false;
    }
    if a.anonymous {
        return true;
    }
    let (na, nb) = (&ta.nodes[a.node], &tb.nodes[b.node]);
    let pictures = match (&na.el.svg, &nb.el.svg) {
        (Some(x), Some(y)) => Rc::ptr_eq(x, y),
        (None, None) => true,
        _ => false,
    };
    // Custom properties paint nothing of themselves: what they change in it is compared.
    pictures && na.el.get("src") == nb.el.get("src") && na.el.checked == nb.el.checked && crate::style::Style { vars: nb.style.vars.clone(), ..na.style.clone() } == nb.style
}

/// Rects that overlap or nearly touch become one; many become their bounds.
fn merge(mut rects: Vec<skia_safe::Rect>) -> Vec<skia_safe::Rect> {
    rects.retain(|r| !r.is_empty());
    let mut changed = true;
    while changed {
        changed = false;
        'outer: for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let (a, b) = (rects[i], rects[j]);
                let joined = { let mut u = a; u.join(b); u };
                // Joined when that paints little more than both apart.
                if joined.width() * joined.height() <= (a.width() * a.height() + b.width() * b.height()) * 1.3 {
                    rects[i] = joined;
                    rects.swap_remove(j);
                    changed = true;
                    break 'outer;
                }
            }
        }
    }
    if rects.len() > 24 {
        let mut all = rects[0];
        for r in &rects[1..] {
            all.join(*r);
        }
        return vec![all];
    }
    rects
}
/// How far a box scrolls at most: as Chromium has it, from the bottom of what it holds and
/// its own bottom, each on whole pixels, so a page ends where it does there.
/// Where the bar of a box that scrolls is, and in it what is dragged: as long as the part of it
/// that is seen, where that part is.
pub(crate) fn bar_of(item: &crate::layout::Item, s: &Style, scale: f32, scroll: f32) -> Option<(skia_safe::Rect, skia_safe::Rect)> {
    let most = most_scroll(item);
    if s.bar.is_none() || !s.overflow.1.scrolls() || most <= 0.0 {
        return None;
    }
    let (r, wide) = (item.rect, (crate::layout::BAR * scale).round());
    let left = if s.rtl { r.left + item.border[3] } else { r.right - item.border[1] - wide };
    let bar = skia_safe::Rect::from_ltrb(left, r.top + item.border[0], left + wide, r.bottom - item.border[2]);
    let end = 12.0 * scale;
    let room = (bar.height() - 2.0 * end).max(1.0);
    let long = (room * bar.height() / (bar.height() + most)).max(17.0 * scale).min(room).round();
    let top = (bar.top + end + (room - long) * scroll / most).round();
    let in_ = (2.0 * scale).round();
    Some((bar, skia_safe::Rect::from_ltrb(bar.left + in_, top, bar.right - in_, top + long)))
}

fn most_scroll(item: &crate::layout::Item) -> f32 {
    ((item.exact.top + item.content.1).round() - item.exact.bottom.round()).max(0.0)
}
