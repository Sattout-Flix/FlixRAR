//! Typing in a field, as the browser lets one: the field pressed takes the focus and its
//! ring, and a caret where it was pressed, which blinks; words are chosen by dragging, by
//! a double press, by Ctrl+A; the keys move, delete, copy, cut and paste; each change is
//! told to the page ('input'), and Enter or leaving the field tells it once more if it
//! changed ('change'). The page builds the field with the value it has: while it is
//! focused the field keeps what was typed, as the browser's field keeps its value, until
//! the page sets another.
use super::Scene;
use crate::dom::{h, text, El, Event};
use crate::style::{key_of, ROOT_KEY};
use std::time::Instant;

/// How long the caret shows, then hides: Windows' caret blink time, in seconds.
const BLINK: f64 = 0.53;
/// The page's colors for words chosen in a field, as Edge paints them.
pub(crate) const CHOSEN: skia_safe::Color = skia_safe::Color::from_rgb(3, 56, 163);
pub(crate) const CHOSEN_WORDS: skia_safe::Color = skia_safe::Color::WHITE;

pub(super) struct Editing {
    /// The field, by its key.
    pub(super) key: u64,
    /// Its value now.
    text: String,
    /// Where the caret is, and where the choice began, as byte offsets in the value.
    caret: usize,
    anchor: usize,
    /// The value the page last built the field with, the value last put in the field shown,
    /// and the value last told as a change.
    page: String,
    put: String,
    told: String,
    /// The page's next value is taken, whatever it is: it was told of a change and may set another.
    adopt: bool,
    /// The caret shows from then on, blinking.
    since: Instant,
    /// The button is held on the field: dragging chooses words.
    selecting: bool,
    /// When and where the last press was, and how many came quickly one after another.
    presses: (Instant, f32, f32, u32),
    /// A high surrogate typed, waiting for the rest of its letter.
    high: Option<u16>,
    /// Whether the caret is drawn now, and whether the window has the focus.
    shown: bool,
    active: bool,
}

/// What the painter draws over a field's words: the chosen part and the caret, in UTF-16
/// units of the words as Skia counts them.
#[derive(Clone, Copy)]
pub struct EditMark {
    /// The inner editor, whose words these are.
    pub node: usize,
    pub chosen: Option<(usize, usize)>,
    pub caret: Option<usize>,
    /// The field holds no words: the caret is at its start.
    pub empty: bool,
}

/// Whether an element takes typing.
pub(super) fn editable(el: &El) -> bool {
    !el.disabled && el.get("readonly").is_none() && (el.tag == "textarea" || el.tag == "input" && matches!(el.get("type"), None | Some("text" | "number" | "search" | "email" | "url" | "tel" | "password")))
}

fn utf16_at(s: &str, byte: usize) -> usize {
    s[..byte.min(s.len())].encode_utf16().count()
}

fn byte_at(s: &str, unit: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= unit {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

fn prev(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map_or(0, |(k, _)| k)
}

fn next(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(s.len(), |c| i + c.len_utf8())
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || ('\u{64b}'..='\u{65f}').contains(&c)
}

/// The end of the word the caret is before: past spaces, then past the word, as Ctrl+Right goes.
fn next_word(s: &str, mut i: usize) -> usize {
    while i < s.len() && !s[i..].chars().next().is_some_and(word_char) {
        i = next(s, i);
    }
    while i < s.len() && s[i..].chars().next().is_some_and(word_char) {
        i = next(s, i);
    }
    i
}

fn prev_word(s: &str, mut i: usize) -> usize {
    while i > 0 && !s[..i].chars().next_back().is_some_and(word_char) {
        i = prev(s, i);
    }
    while i > 0 && s[..i].chars().next_back().is_some_and(word_char) {
        i = prev(s, i);
    }
    i
}

/// The element with this key in a page as built, before it is a tree.
fn find_mut(el: &mut El, parent_key: u64, index: usize, key: u64) -> Option<&mut El> {
    let k = key_of(parent_key, index, el);
    if k == key {
        return Some(el);
    }
    el.kids.iter_mut().enumerate().find_map(|(i, kid)| find_mut(kid, k, i, key))
}

fn editor_mut(field: &mut El) -> Option<&mut El> {
    field.kids.iter_mut().find(|k| k.get("pseudo") == Some("-internal-inner-editor"))
}

/// A field's value as the page built it: the words of its inner editor.
fn value_of(field: &mut El) -> String {
    editor_mut(field).map(|e| e.kids.iter().filter_map(|k| k.text.clone()).collect()).unwrap_or_default()
}

/// A field shown with this value, or with its placeholder when the value is empty.
fn set_value(field: &mut El, value: &str) {
    let placeholder = field.get("placeholder").map(str::to_string);
    // A password is not shown: a dot for each of its letters, so that the caret stays in place.
    let hidden = field.get("data-hidden").is_some();
    if let Some(editor) = editor_mut(field) {
        editor.kids = if !value.is_empty() {
            vec![text(if hidden { "•".repeat(value.encode_utf16().count()) } else { value.to_owned() })]
        } else if let Some(p) = placeholder {
            vec![h("div").attr("pseudo", "-webkit-input-placeholder").text(p)]
        } else {
            Vec::new()
        };
    }
}

impl Scene {
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    fn field(&self) -> Option<usize> {
        let key = self.edit.as_ref()?.key;
        self.tree.nodes.iter().position(|n| n.key == key && !n.is_text())
    }

    fn editor_of(&self, field: usize) -> Option<usize> {
        self.tree.nodes[field].kids.iter().copied().find(|&k| self.tree.nodes[k].el.get("pseudo") == Some("-internal-inner-editor"))
    }

    /// The page as built, with the focused field holding what was typed; the field the page
    /// changed takes the page's value. When the field is gone, it no longer has the focus.
    pub(super) fn with_edit(&mut self, root: &mut El) {
        let Some(e) = &mut self.edit else {
            return;
        };
        let Some(field) = find_mut(root, ROOT_KEY, 0, e.key) else {
            self.edit = None;
            self.states.focus = None;
            self.states.focus_visible = false;
            return;
        };
        // What the page built in a password field is never taken: it does not hold the password.
        let hidden = field.get("data-hidden").is_some();
        let page = if hidden { e.put.clone() } else { value_of(field) };
        // The page as it was shown again, with what was put in the field: not the page's own value.
        if page != e.put {
            if (e.adopt || page != e.page) && page != e.text {
                e.text = page.clone();
                e.caret = e.text.len();
                e.anchor = e.caret;
                e.told = page.clone();
            }
            e.adopt = false;
            e.page = page;
        }
        e.put = e.text.clone();
        let typed = e.text.clone();
        set_value(field, &typed);
        // dir="auto": the way the words run follows what is typed, as the browser's does.
        if field.get("data-dir-auto").is_some() && typed.chars().any(char::is_alphabetic) {
            let dir = crate::controls::auto_dir(&typed);
            match field.attrs.iter_mut().find(|(k, _)| k == "dir") {
                Some(at) => at.1 = dir.to_string(),
                None => field.attrs.push(("dir".into(), dir.into())),
            }
        }
    }

    /// The page again with the field as it is now.
    fn refresh_field(&mut self) {
        let root = self.root.clone();
        self.set(root);
        self.mark_field();
    }

    /// The field looks different: painted again there.
    fn mark_field(&mut self) {
        let Some(field) = self.field() else {
            return;
        };
        if let Some(editor) = self.editor_of(field) {
            self.keep.changed(&self.tree, editor);
        }
        self.keep.changed(&self.tree, field);
        if let Some(&i) = self.boxes.of.get(&field) {
            let mut r = self.on_screen(i);
            r.outset((4.0, 4.0));
            let inside = self.in_layer(&self.tree, field);
            self.route(inside, vec![r]);
        }
    }

    /// The field pressed takes the focus, with the caret where it was pressed; pressed
    /// again quickly, the word there is chosen, then all of it.
    pub(super) fn press_field(&mut self, n: usize, x: f32, y: f32) {
        if self.focus_field(n) && self.tree.nodes[n].el.get("data-select-all").is_some() {
            return;
        }
        self.place_caret(n, x, y);
    }

    /// The field takes the focus, its ring and the caret at its end; a field that asks for it
    /// (data-select-all) has all it holds chosen, as select() on focus does. True when it
    /// had not the focus.
    pub(super) fn focus_field(&mut self, n: usize) -> bool {
        let key = self.tree.nodes[n].key;
        if self.edit.as_ref().map(|e| e.key) == Some(key) {
            return false;
        }
        {
            self.blur();
            self.leave_focused();
            // The marks of a password field are not its value: typing starts anew.
            let hidden = self.tree.nodes[n].el.get("data-hidden").is_some();
            let value = self.editor_of(n).filter(|_| !hidden).map(|ed| self.tree.nodes[ed].kids.iter().filter_map(|&t| self.tree.nodes[t].el.text.clone()).collect::<String>()).unwrap_or_default();
            // None so long ago when the computer was just started.
            let long_ago = Instant::now().checked_sub(std::time::Duration::from_secs(10)).unwrap_or_else(Instant::now);
            self.edit = Some(Editing { key, text: value.clone(), caret: value.len(), anchor: value.len(), page: value.clone(), put: value.clone(), told: value, adopt: false, since: Instant::now(), selecting: false, presses: (long_ago, 0.0, 0.0, 0), high: None, shown: true, active: true });
            self.states.focus = Some(key);
            self.states.focus_visible = true;
            if !self.restyle_flipped(vec![n]) {
                self.rebuild();
            }
            if self.tree.nodes[n].el.get("data-select-all").is_some() {
                if let Some(e) = &mut self.edit {
                    e.anchor = 0;
                    e.caret = e.text.len();
                }
            }
            self.mark_field();
        }
        true
    }

    /// The caret where the field was pressed; pressed again quickly, the word there is
    /// chosen, then all of it.
    fn place_caret(&mut self, n: usize, x: f32, y: f32) {
        let at = self.index_at(n, x, y);
        let shift = crate::host::held(0x10);
        let Some(e) = &mut self.edit else {
            return;
        };
        let (when, px, py, count) = e.presses;
        let count = if when.elapsed().as_secs_f64() < 0.5 && (px - x).abs() < 5.0 && (py - y).abs() < 5.0 { count % 3 + 1 } else { 1 };
        e.presses = (Instant::now(), x, y, count);
        match count {
            2 => {
                let (s, i) = (&e.text, at);
                let start = if i > 0 && s[..i].chars().next_back().is_some_and(word_char) { prev_word(s, i) } else { i };
                let end = if s[i..].chars().next().is_some_and(word_char) { next_word(s, i) } else { next(s, i) };
                e.anchor = start;
                e.caret = end;
            }
            3 => {
                e.anchor = 0;
                e.caret = e.text.len();
            }
            _ => {
                e.caret = at;
                if !shift {
                    e.anchor = at;
                }
                e.selecting = true;
            }
        }
        e.since = Instant::now();
        self.mark_field();
    }

    /// The pointer moved with the button held on the field: the words to it are chosen.
    pub(super) fn drag_field(&mut self, x: f32, y: f32) -> bool {
        if !self.edit.as_ref().is_some_and(|e| e.selecting) {
            return false;
        }
        let Some(field) = self.field() else {
            return false;
        };
        let at = self.index_at(field, x, y);
        let Some(e) = &mut self.edit else {
            return false;
        };
        if e.caret == at {
            return false;
        }
        e.caret = at;
        e.since = Instant::now();
        self.mark_field();
        true
    }

    pub(super) fn release_field(&mut self) {
        if let Some(e) = &mut self.edit {
            e.selecting = false;
        }
    }

    /// Where in the value a point of the screen falls, as the browser puts the caret there.
    fn index_at(&self, field: usize, x: f32, y: f32) -> usize {
        let Some(e) = &self.edit else {
            return 0;
        };
        if e.text.is_empty() {
            return 0;
        }
        // The box that holds the words: the editor's own, or one made in it for them.
        let Some(i) = self.editor_of(field).and_then(|ed| self.boxes.items.iter().position(|it| it.node == ed && it.text.is_some())) else {
            return e.text.len();
        };
        let Some(text) = self.boxes.items[i].text.as_ref() else {
            return e.text.len();
        };
        let r = self.on_screen(i);
        let drop = self.fonts.drop(text.key);
        let shift = self.fonts.shift(text.key, text.width);
        let unit = self.fonts.with(text.key, text.width, |p| p.get_glyph_position_at_coordinate((x - r.left - shift, y - r.top - drop)).position).unwrap_or(0);
        byte_at(&e.text, unit.max(0) as usize)
    }

    /// The field loses the focus: the page is told if its value changed.
    pub fn blur(&mut self) {
        let Some(field) = self.field() else {
            self.edit = None;
            return;
        };
        self.mark_field();
        let e = self.edit.take().expect("editing");
        self.states.focus = None;
        self.states.focus_visible = false;
        if !self.restyle_flipped(vec![field]) {
            self.rebuild();
        }
        if e.text != e.told {
            if let Some(f) = self.tree.nodes[field].el.on_commit.clone() {
                f(&Event::Commit(e.text));
            }
        }
        if let Some(f) = self.tree.nodes.get(field).and_then(|n| n.el.on_blur.clone()) {
            f(&Event::Blur);
        }
    }

    /// What is not a field and takes keys (on_key) has the focus, as an element with a
    /// tabindex pressed: without its ring, as a press gives none.
    pub(super) fn focus_thing(&mut self, n: Option<usize>) {
        let key = n.map(|n| self.tree.nodes[n].key);
        if key == self.focused {
            return;
        }
        self.leave_focused();
        if let Some(key) = key {
            self.focused = Some(key);
            self.states.focus = Some(key);
            self.states.focus_visible = false;
            let flipped = self.nodes_of(&std::iter::once(key).collect());
            if !self.restyle_flipped(flipped) {
                self.rebuild();
            }
        }
    }

    /// What is not a field loses the focus, and is told.
    pub(super) fn leave_focused(&mut self) {
        let Some(key) = self.focused.take() else {
            return;
        };
        if self.states.focus == Some(key) {
            self.states.focus = None;
        }
        let nodes = self.nodes_of(&std::iter::once(key).collect());
        if !self.restyle_flipped(nodes.clone()) {
            self.rebuild();
        }
        if let Some(f) = nodes.first().and_then(|&n| self.tree.nodes[n].el.on_blur.clone()) {
            f(&Event::Blur);
        }
    }

    /// A key, to what has the focus: the page hears it first and may take it; a field then
    /// does what the key does there.
    pub(super) fn focus_key(&mut self, code: u32) -> bool {
        let on = self.with_focus();
        // The one that has the focus, or what holds it.
        let mut hears = on;
        while let Some(n) = hears.filter(|&n| self.tree.nodes[n].el.on_key.is_none()) {
            hears = self.tree.nodes[n].parent;
        }
        if let Some(f) = hears.and_then(|n| self.tree.nodes[n].el.on_key.clone()) {
            f(&Event::Key(code));
            let taken = crate::dom::key_taken();
            if self.blur_if_asked() || taken {
                return true;
            }
        }
        if code == 0x09 && !crate::host::held(0x11) && !crate::host::held(0x12) {
            return self.tab(crate::host::held(0x10));
        }
        if self.edit.is_some() { self.edit_key(code) } else { self.press_key(code) }
    }

    /// All the field holds is chosen, as Tab to a field does; not in one of many lines.
    pub(super) fn choose_all(&mut self) {
        let Some(n) = self.field() else { return };
        if self.tree.nodes[n].el.tag == "textarea" {
            return;
        }
        if let Some(e) = &mut self.edit {
            e.anchor = 0;
            e.caret = e.text.len();
        }
        self.mark_field();
    }

    /// The page asked for the focus to go (blur_soon): it goes. True when it was asked.
    pub(super) fn blur_if_asked(&mut self) -> bool {
        if !crate::dom::blur_asked() {
            return false;
        }
        self.blur();
        self.leave_focused();
        true
    }

    /// The element the page marks (data-into-view) is scrolled into the box that scrolls it,
    /// as scrollIntoView({ block: 'nearest' }): only as far as it must, once each time
    /// another is marked.
    pub(super) fn into_view(&mut self) {
        let Some(n) = self.tree.nodes.iter().position(|n| n.el.get("data-into-view").is_some()) else {
            self.viewed = None;
            return;
        };
        let key = self.tree.nodes[n].key;
        if self.viewed == Some(key) {
            return;
        }
        self.viewed = Some(key);
        let Some(&i) = self.boxes.of.get(&n) else {
            return;
        };
        let mut up = self.tree.nodes[n].parent;
        while let Some(p) = up {
            up = self.tree.nodes[p].parent;
            if !self.tree.nodes[p].style.overflow.1.scrolls() {
                continue;
            }
            let Some(&j) = self.boxes.of.get(&p) else {
                return;
            };
            let most = super::most_scroll(&self.boxes.items[j]);
            if most <= 0.0 {
                continue;
            }
            let (it, frame) = (&self.boxes.items[i], &self.boxes.items[j]);
            let pk = self.tree.nodes[p].key;
            let now = self.scrolled.get(&pk).copied().unwrap_or(0.0);
            let (top, bottom) = (it.rect.top - frame.rect.top - frame.border[0], it.rect.bottom - frame.rect.top - frame.border[0]);
            let seen = frame.rect.height() - frame.border[0] - frame.border[2];
            let next = if top < now { top } else if bottom > now + seen { bottom - seen } else { now }.clamp(0.0, most);
            if next != now {
                self.scrolled.insert(pk, next);
                self.keep.moved_within(&self.tree, p);
                let none = |_: &str| None;
                let painter = crate::paint::Painter { tree: &self.tree, boxes: &self.boxes, fonts: &self.fonts, scale: self.scale, scrolled: &self.scrolled, images: &none, used: Default::default(), covers: Default::default(), keep: None, edit: None, skip: None };
                let damage = painter.damage_of(j);
                drop(painter);
                let inside = self.in_layer(&self.tree, p);
                self.route(inside, damage);
                self.merge_damage();
            }
            return;
        }
    }

    /// What the page lets slide (data-slide) and is somewhere else now slides there from
    /// where it was, as the page's FLIP with element.animate() does: 150 ms, ease-out.
    pub(super) fn slide_moved(&mut self, old_tree: &crate::style::Tree, old_boxes: &crate::layout::Boxes, now: f64) {
        let sliding: Vec<usize> = self.tree.nodes.iter().enumerate().filter(|(_, n)| n.el.get("data-slide").is_some()).map(|(i, _)| i).collect();
        if sliding.is_empty() {
            return;
        }
        // Where they were, whether they could slide then or not.
        let keys: std::collections::HashSet<u64> = sliding.iter().map(|&n| self.tree.nodes[n].key).collect();
        let was: std::collections::HashMap<u64, skia_safe::Rect> = old_tree.nodes.iter().enumerate().filter(|(_, n)| !n.is_text() && keys.contains(&n.key)).filter_map(|(i, n)| old_boxes.of.get(&i).map(|&b| (n.key, old_boxes.items[b].rect))).collect();
        let mut moved = false;
        for n in sliding {
            let key = self.tree.nodes[n].key;
            let (Some(old), Some(&b)) = (was.get(&key), self.boxes.of.get(&n)) else {
                continue;
            };
            let new = self.boxes.items[b].rect;
            // In whole pixels of the page, as offsetLeft and offsetTop give them.
            let at = |v: f32| (v / self.scale).round();
            let (dx, dy) = (at(old.left) - at(new.left), at(old.top) - at(new.top));
            if dx != 0.0 || dy != 0.0 {
                self.motion.slide(key, dx, dy, now, 150.0);
                moved = true;
            }
        }
        if moved {
            // From where they rest again, so what moved already does not move twice.
            for n in self.moving_nodes() {
                self.tree.nodes[n].style = self.still[n].clone();
            }
            self.motion.apply(&mut self.tree, now);
        }
    }

    /// A field the page shows for the first time with autofocus takes the focus.
    pub(super) fn autofocus(&mut self) {
        // One that went away and came back is shown for the first time again.
        let there: std::collections::HashSet<u64> = self.tree.nodes.iter().filter(|n| n.el.get("autofocus").is_some()).map(|n| n.key).collect();
        self.autofocused.retain(|k| there.contains(k));
        let Some(n) = self.tree.nodes.iter().position(|n| n.el.get("autofocus").is_some() && !self.autofocused.contains(&n.key) && editable(&n.el)) else {
            return;
        };
        self.autofocused.insert(self.tree.nodes[n].key);
        self.focus_field(n);
    }

    /// The window was left or came back: the caret hides or shows; leaving tells a change.
    pub fn window_focus(&mut self, on: bool) -> bool {
        let Some(e) = &mut self.edit else {
            return false;
        };
        e.active = on;
        e.since = Instant::now();
        if !on {
            self.commit();
        }
        self.blink();
        true
    }

    /// Tells the page of a change now, if there is one, as Enter does.
    fn commit(&mut self) {
        let Some(field) = self.field() else {
            return;
        };
        let Some(e) = &mut self.edit else {
            return;
        };
        if e.text == e.told {
            return;
        }
        e.told = e.text.clone();
        e.adopt = true;
        let value = e.text.clone();
        if let Some(f) = self.tree.nodes[field].el.on_commit.clone() {
            f(&Event::Commit(value));
        }
    }

    /// How long until the caret shows or hides, in milliseconds: none while nothing is typed in.
    pub fn blink_wait(&self) -> Option<u32> {
        let e = self.edit.as_ref().filter(|e| e.active)?;
        let t = e.since.elapsed().as_secs_f64();
        Some(((BLINK - t % BLINK) * 1e3).ceil() as u32 + 1)
    }

    /// The caret shows or hides as time goes: true when it changed.
    pub fn blink(&mut self) -> bool {
        let Some(e) = &mut self.edit else {
            return false;
        };
        let shown = e.active && (e.since.elapsed().as_secs_f64() / BLINK) as u64 % 2 == 0;
        if shown == e.shown {
            return false;
        }
        e.shown = shown;
        self.mark_field();
        true
    }

    /// The words chosen are replaced by these, as typing does: as many as the field may hold.
    fn replace(&mut self, with: &str) {
        let Some(field) = self.field() else {
            return;
        };
        let el = &self.tree.nodes[field].el;
        let number = el.get("type") == Some("number");
        let multiline = el.tag == "textarea";
        let most = el.get("maxlength").and_then(|m| m.parse::<usize>().ok());
        let Some(e) = &mut self.edit else {
            return;
        };
        let (a, b) = (e.anchor.min(e.caret), e.anchor.max(e.caret));
        let mut with: String = with.chars().filter(|&c| multiline && c == '\n' || !c.is_control()).collect();
        if number {
            with.retain(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'));
        }
        {
            // As many as the browser lets a field hold, when it says nothing itself.
            let most = most.unwrap_or(524_288);
            let left = most.saturating_sub(e.text.encode_utf16().count() - e.text[a..b].encode_utf16().count());
            let mut units = 0;
            with = with.chars().take_while(|c| {
                units += c.len_utf16();
                units <= left
            }).collect();
        }
        if with.is_empty() && a == b {
            return;
        }
        e.text.replace_range(a..b, &with);
        e.caret = a + with.len();
        e.anchor = e.caret;
        e.since = Instant::now();
        self.edited();
    }

    /// The page is told of the new value, and the field shows it.
    fn edited(&mut self) {
        let Some(field) = self.field() else {
            return;
        };
        let value = self.edit.as_ref().map(|e| e.text.clone()).unwrap_or_default();
        self.refresh_field();
        if let Some(f) = self.tree.nodes.get(field).and_then(|n| n.el.on_edit.clone()) {
            f(&Event::Edit(value));
        }
    }

    /// A letter typed (WM_CHAR, in UTF-16): true when a field took it.
    pub fn typed(&mut self, unit: u16) -> bool {
        let Some(e) = &mut self.edit else {
            return false;
        };
        let letter = match unit {
            0xD800..=0xDBFF => {
                e.high = Some(unit);
                return true;
            }
            0xDC00..=0xDFFF => match e.high.take() {
                Some(high) => String::from_utf16_lossy(&[high, unit]),
                None => return true,
            },
            // Control keys come as keys, not letters.
            u if u < 0x20 || u == 0x7F => return true,
            u => String::from_utf16_lossy(&[u]),
        };
        if crate::host::held(0x11) && !crate::host::held(0x12) {
            return true;
        }
        self.replace(&letter);
        true
    }

    /// A key pressed in the field: true when it took it.
    pub(super) fn edit_key(&mut self, code: u32) -> bool {
        let Some(field) = self.field() else {
            return false;
        };
        let (ctrl, shift) = (crate::host::held(0x11), crate::host::held(0x10));
        let el = &self.tree.nodes[field].el;
        let number = el.get("type") == Some("number");
        let multiline = el.tag == "textarea";
        let step = el.get("step").and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0).unwrap_or(1.0);
        let (min, max) = (el.get("min").and_then(|s| s.parse::<f64>().ok()), el.get("max").and_then(|s| s.parse::<f64>().ok()));
        let rtl = self.editor_of(field).map_or(self.tree.nodes[field].style.rtl, |ed| self.tree.nodes[ed].style.rtl);
        let Some(e) = &mut self.edit else {
            return false;
        };
        let (a, b) = (e.anchor.min(e.caret), e.anchor.max(e.caret));
        let to = |e: &mut Editing, at: usize| {
            e.caret = at;
            if !shift {
                e.anchor = at;
            }
            e.since = Instant::now();
        };
        match code {
            // Left and Right move as they point: in words from the right, Left goes on.
            0x25 | 0x27 => {
                let on = (code == 0x27) != rtl;
                let at = if !shift && a != b {
                    if on { b } else { a }
                } else if on {
                    if ctrl { next_word(&e.text, e.caret) } else { next(&e.text, e.caret) }
                } else if ctrl {
                    prev_word(&e.text, e.caret)
                } else {
                    prev(&e.text, e.caret)
                };
                to(e, at);
            }
            0x24 => to(e, 0),
            0x23 => {
                let end = e.text.len();
                to(e, end);
            }
            0x08 | 0x2E => {
                if a == b {
                    let back = code == 0x08;
                    let other = match (back, ctrl) {
                        (true, true) => prev_word(&e.text, a),
                        (true, false) => prev(&e.text, a),
                        (false, true) => next_word(&e.text, a),
                        (false, false) => next(&e.text, a),
                    };
                    e.anchor = other;
                }
                if e.anchor == e.caret {
                    return true;
                }
                self.replace("");
                return true;
            }
            0x41 if ctrl => {
                e.anchor = 0;
                e.caret = e.text.len();
            }
            0x43 | 0x58 if ctrl => {
                if a != b {
                    crate::host::set_clipboard(&e.text[a..b]);
                    if code == 0x58 {
                        self.replace("");
                        return true;
                    }
                }
                return true;
            }
            0x56 if ctrl => {
                let pasted = crate::host::clipboard().unwrap_or_default().replace("\r\n", "\n");
                let pasted = if multiline { pasted } else { pasted.replace('\n', "") };
                self.replace(&pasted);
                return true;
            }
            0x0D => {
                if multiline {
                    self.replace("\n");
                } else {
                    self.commit();
                }
                return true;
            }
            // In a number, the arrows step it, as the browser's field does.
            0x26 | 0x28 if number => {
                let now = e.text.trim().parse::<f64>().unwrap_or(0.0);
                let mut v = if code == 0x26 { now + step } else { now - step };
                if let Some(lo) = min {
                    v = v.max(lo);
                }
                if let Some(hi) = max {
                    v = v.min(hi);
                }
                let v = (v * 1e9).round() / 1e9;
                e.text = if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") };
                e.caret = e.text.len();
                e.anchor = e.caret;
                e.since = Instant::now();
                self.edited();
                // A step is a change at once, as the browser tells it.
                self.commit();
                return true;
            }
            0x26 if multiline => to(e, 0),
            0x28 if multiline => {
                let end = e.text.len();
                to(e, end);
            }
            _ => return false,
        }
        self.mark_field();
        true
    }

    /// The chosen words and the caret, for the painter.
    pub(super) fn edit_mark(&self) -> Option<EditMark> {
        let e = self.edit.as_ref()?;
        let node = self.editor_of(self.field()?)?;
        let (a, b) = (e.anchor.min(e.caret), e.anchor.max(e.caret));
        let chosen = (a != b).then(|| (utf16_at(&e.text, a), utf16_at(&e.text, b)));
        let caret = (e.shown && e.active && a == b).then(|| utf16_at(&e.text, e.caret));
        Some(EditMark { node, chosen, caret, empty: e.text.is_empty() })
    }
}
