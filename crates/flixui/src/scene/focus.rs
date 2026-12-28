//! The page used from the keyboard, as the browser lets it be: Tab goes from one thing to the
//! next in the order of the page, with the ring around it; Space and Enter press it; the
//! arrows change a select or a slider, or scroll.
use super::{most_scroll, Scene};
use crate::dom::{El, Event};

/// How far an arrow scrolls, in the page's pixels, and how much of what is seen a page does.
const LINE: f32 = 40.0;
const PAGE: f32 = 0.875;

/// Whether Tab stops at it.
fn stops(el: &El) -> bool {
    if el.disabled || el.get("pseudo").is_some() {
        return false;
    }
    match el.get("tabindex").and_then(|t| t.parse::<i32>().ok()) {
        Some(t) => t >= 0,
        None => matches!(el.tag.as_str(), "button" | "input" | "select" | "textarea" | "summary") || el.tag == "a" && el.get("href").is_some(),
    }
}

impl Scene {
    /// Whether an element takes the focus now: it shows, and nothing that holds it is switched off.
    pub(super) fn takes_focus(&self, n: usize) -> bool {
        let node = &self.tree.nodes[n];
        if !stops(&node.el) || node.style.hidden || !self.boxes.of.contains_key(&n) {
            return false;
        }
        let mut up = Some(n);
        while let Some(k) = up {
            let el = &self.tree.nodes[k].el;
            // The page makes the rows of a part that is off inert.
            if el.get("inert").is_some() || el.classes.iter().any(|c| c == "off") && el.classes.iter().any(|c| c == "rows") {
                return false;
            }
            up = self.tree.nodes[k].parent;
        }
        true
    }

    fn inside(&self, mut n: usize, of: usize) -> bool {
        loop {
            if n == of {
                return true;
            }
            match self.tree.nodes[n].parent {
                Some(p) => n = p,
                None => return false,
            }
        }
    }

    /// The window laid over the page (What is new), if there is one.
    fn modal(&self) -> Option<usize> {
        self.tree.nodes.iter().position(|n| n.el.get("aria-modal") == Some("true"))
    }

    /// What has the focus, unless a window came over it since.
    pub(super) fn with_focus(&self) -> Option<usize> {
        let key = self.edit.as_ref().map(|e| e.key).or(self.focused)?;
        let n = self.tree.nodes.iter().position(|n| n.key == key && !n.is_text())?;
        self.modal().is_none_or(|m| self.inside(n, m)).then_some(n)
    }

    /// What has the focus, in a few words (for tests).
    pub fn focus_named(&self) -> String {
        let Some(n) = self.with_focus() else { return "none".into() };
        let el = &self.tree.nodes[n].el;
        let words: String = self.descendants(n).into_iter().rev().filter_map(|k| self.tree.nodes[k].el.text.clone()).collect();
        format!("{} {} {}", el.tag, el.classes.first().map_or("", |c| c), words.trim().chars().take(12).collect::<String>())
    }

    /// The next to stop at, or the one before; past the last nothing has the focus, then the first.
    pub(super) fn tab(&mut self, back: bool) -> bool {
        // In the order of the page: the tree is built in another.
        let mut order = Vec::new();
        let mut stack = vec![0];
        while let Some(n) = stack.pop() {
            order.push(n);
            stack.extend(self.tree.nodes[n].kids.iter().rev().copied());
        }
        let all: Vec<usize> = order.iter().copied().filter(|&n| self.takes_focus(n)).collect();
        if all.is_empty() {
            return false;
        }
        // From what has the focus; else from where it was pressed last, or from the window laid over it.
        let modal = self.modal().and_then(|m| all.iter().copied().filter(|&n| self.inside(n, m)).last());
        let from = self.with_focus().or(modal).or_else(|| self.start.and_then(|k| self.tree.nodes.iter().position(|n| n.key == k)));
        let place = |n: usize| order.iter().position(|&o| o == n).unwrap_or(0);
        let next = match from.map(place) {
            Some(at) if back => all.iter().rev().copied().find(|&n| place(n) < at),
            Some(at) => all.iter().copied().find(|&n| place(n) > at),
            None if back => all.last().copied(),
            None => all.first().copied(),
        };
        let Some(next) = next else {
            self.blur();
            self.focus_thing(None);
            self.start = None;
            return true;
        };
        let key = self.tree.nodes[next].key;
        if super::edit::editable(&self.tree.nodes[next].el) {
            self.focus_field(next);
            self.choose_all();
        } else {
            self.blur();
            // Leaving a field may have built the page again.
            let Some(n) = self.tree.nodes.iter().position(|n| n.key == key && !n.is_text()) else { return true };
            self.focus_thing(Some(n));
            self.ring(true);
        }
        self.start = Some(key);
        if let Some(n) = self.tree.nodes.iter().position(|n| n.key == key && !n.is_text()) {
            self.bring(n, false);
        }
        true
    }

    /// The ring around what has the focus: there from the keyboard, not after a press.
    pub(super) fn ring(&mut self, on: bool) {
        if self.states.focus_visible == on || self.edit.is_some() {
            return;
        }
        self.states.focus_visible = on;
        let flipped = self.focused.map(|k| self.nodes_of(&std::iter::once(k).collect())).unwrap_or_default();
        if !self.restyle_flipped(flipped) {
            self.rebuild();
        }
    }

    /// Scrolled to be seen as focus() does: not when it is seen; to the nearer edge when
    /// part of it is, else to the middle; or to the middle in any case.
    pub(super) fn bring(&mut self, n: usize, middle: bool) {
        let Some(&i) = self.boxes.of.get(&n) else { return };
        let mut up = self.tree.nodes[n].parent;
        while let Some(p) = up {
            up = self.tree.nodes[p].parent;
            let Some(&j) = self.boxes.of.get(&p) else { continue };
            if !self.tree.nodes[p].style.overflow.1.scrolls() || most_scroll(&self.boxes.items[j]) <= 0.0 {
                continue;
            }
            let (it, frame) = (self.on_screen(i), self.on_screen(j));
            let border = self.boxes.items[j].border;
            let (top, bottom) = (frame.top + border[0], frame.bottom - border[2]);
            let by = if middle {
                (it.top + it.bottom - top - bottom) / 2.0
            } else if it.top >= top && it.bottom <= bottom {
                0.0
            } else if it.bottom <= top || it.top >= bottom {
                (it.top + it.bottom - top - bottom) / 2.0
            } else if (it.top < top) == (it.height() <= bottom - top) {
                it.top - top
            } else {
                it.bottom - bottom
            };
            if by != 0.0 {
                self.scroll_these(&[p], by, false);
            }
        }
    }

    /// A key, to what has the focus and is no field. True when it does something there.
    pub(super) fn press_key(&mut self, code: u32) -> bool {
        if crate::host::held(0x11) || self.edit.is_some() {
            return false;
        }
        let alt = crate::host::held(0x12);
        let Some(n) = self.with_focus() else {
            return !alt && self.modal().is_none() && self.key_scrolls(code);
        };
        // A button that is no real one hears the keyboard only once Tab has come to it: after a
        // press of the mouse, Enter still belongs to the page.
        let ringed = self.states.focus_visible;
        let node = &self.tree.nodes[n];
        let (tag, checkbox) = (node.el.tag.clone(), node.el.get("type") == Some("checkbox"));
        match (tag.as_str(), code) {
            ("select", 0x20 | 0x0D | 0x73) if !alt => {
                self.open_popup(n);
                true
            }
            ("select", 0x26 | 0x28) if alt => {
                self.open_popup(n);
                true
            }
            ("select", 0x21..=0x28) => {
                self.step_select(n, code);
                true
            }
            _ if alt => false,
            // Pressed as the key goes down, clicked as it comes up (key_up).
            ("button" | "input" | "summary", 0x20) | ("div", 0x20) if node.el.range.is_none() && (tag != "div" || ringed) => {
                self.space = Some(node.key);
                let mut keys = std::collections::HashSet::new();
                let mut up = Some(n);
                while let Some(k) = up {
                    keys.insert(self.tree.nodes[k].key);
                    up = self.tree.nodes[k].parent;
                }
                let flipped = self.nodes_of(&keys);
                self.states.active = keys;
                if !self.restyle_flipped(flipped) {
                    self.rebuild();
                }
                true
            }
            ("div", 0x0D) if ringed => {
                self.click_on(n);
                true
            }
            ("button" | "a" | "summary", 0x0D) => {
                self.click_on(n);
                true
            }
            ("input", 0x21..=0x28) if node.el.range.is_some() => {
                self.step_range(n, code);
                true
            }
            ("input", 0x20 | 0x0D) if checkbox => true,
            _ => self.key_scrolls(code),
        }
    }

    /// A key came up: Space clicks what it pressed.
    pub fn key_up(&mut self, code: u32) -> bool {
        if code != 0x20 {
            return false;
        }
        let Some(key) = self.space.take() else { return false };
        let was = std::mem::take(&mut self.states.active);
        let flipped = self.nodes_of(&was);
        if !self.restyle_flipped(flipped) {
            self.rebuild();
        }
        if let Some(n) = self.with_focus().filter(|&n| self.tree.nodes[n].key == key) {
            self.click_on(n);
        }
        true
    }

    /// A click on an element from the keyboard, heard by all that holds it too.
    fn click_on(&mut self, n: usize) {
        let mut chain = vec![n];
        while let Some(p) = self.tree.nodes[chain[chain.len() - 1]].parent {
            chain.push(p);
        }
        self.click(&chain, Vec::new());
    }

    /// Another option of a select whose list is shut, as the browser's changes with the arrows.
    fn step_select(&mut self, n: usize, code: u32) {
        let options: Vec<(String, bool)> = self.tree.nodes[n].kids.iter().map(|&k| &self.tree.nodes[k].el).filter(|e| e.tag == "option").map(|e| (e.get("value").unwrap_or("").to_string(), e.checked)).collect();
        if options.is_empty() {
            return;
        }
        let (now, last) = (options.iter().position(|o| o.1).unwrap_or(0), options.len() - 1);
        let to = match code {
            0x21 => now.saturating_sub(3),
            0x22 => (now + 3).min(last),
            0x23 => last,
            0x24 => 0,
            0x25 | 0x26 => now.saturating_sub(1),
            _ => (now + 1).min(last),
        };
        if to != now {
            if let Some(f) = self.tree.nodes[n].el.on_change.clone() {
                f(&Event::Pick(options[to].0.clone()));
            }
        }
    }

    /// A slider a step further, or a tenth of it, or to an end.
    fn step_range(&mut self, n: usize, code: u32) {
        let node = &self.tree.nodes[n];
        let (Some((min, max)), Some(now), Some(f)) = (node.el.range, node.el.value, node.el.on_input.clone()) else { return };
        let step = node.el.get("step").and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0).unwrap_or(1.0);
        let page = ((max - min) / 10.0 / step).round().max(1.0) * step;
        let on = if node.style.rtl { -step } else { step };
        let to = match code {
            0x21 => now + page,
            0x22 => now - page,
            0x23 => max,
            0x24 => min,
            0x25 => now - on,
            0x26 => now + step,
            0x27 => now + on,
            _ => now - step,
        };
        let to = (to.clamp(min.min(max), max.max(min)) * 1e9).round() / 1e9;
        if to != now {
            self.tree.nodes[n].el.value = Some(to);
            f(&Event::Input(to));
        }
    }

    /// The keys that scroll: the box that holds what has the focus, or what was pressed last.
    fn key_scrolls(&mut self, code: u32) -> bool {
        let from = self.with_focus().or_else(|| self.start.and_then(|k| self.tree.nodes.iter().position(|n| n.key == k)));
        let mut up = from;
        while let Some(n) = up {
            up = self.tree.nodes[n].parent;
            let Some(&i) = self.boxes.of.get(&n) else { continue };
            let most = most_scroll(&self.boxes.items[i]);
            if !self.tree.nodes[n].style.overflow.1.scrolls() || most <= 0.0 {
                continue;
            }
            let border = self.boxes.items[i].border;
            let seen = self.boxes.items[i].rect.height() - border[0] - border[2];
            let page = (seen * PAGE).max(seen - 40.0 * self.scale).max(1.0);
            let by = match code {
                0x20 => if crate::host::held(0x10) { -page } else { page },
                0x21 => -page,
                0x22 => page,
                0x23 => most * 2.0,
                0x24 => -most * 2.0,
                0x26 => -LINE * self.scale,
                0x28 => LINE * self.scale,
                _ => return false,
            };
            return self.scroll_these(&[n], by, true);
        }
        false
    }
}
