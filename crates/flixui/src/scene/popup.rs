//! A select's list, as Chromium opens it (list_picker.js): a listbox select of twenty
//! rows in a window of its own under the select, as wide as the select or as what it
//! holds, above it when there is more room there; styled as the select is (its
//! background, color and font) and each row as its option. The page has no window for
//! it here: it is laid over the page, at the place and size that window would have.
use super::Scene;
use crate::dom::{h, El, Event};
use crate::values::{Color, Length};

/// The rows the list shows at most before it scrolls (`select.size = 20`).
const ROWS: f32 = 20.0;

#[derive(Clone)]
pub(super) struct Popup {
    /// The select, by its key.
    select: u64,
    /// Each option's value and words.
    options: Vec<(String, String)>,
    /// The option chosen when the list opened.
    chosen: usize,
    /// The option lit: the chosen one, then the one the pointer is over, which the list
    /// selects as it goes (highlightOption_), or the keys move to.
    lit: usize,
    /// Where the window is and how large, in pixels of the page, once it was laid out.
    at: Option<[f32; 4]>,
}

impl Popup {
    pub(super) fn select(&self) -> u64 {
        self.select
    }
}

pub(super) const WINDOW: &str = "-internal-popup";
const LIST: &str = "-internal-list-box";
const OPTION: &str = "-internal-option";

fn css(c: Color) -> String {
    format!("rgba({}, {}, {}, {})", c.r, c.g, c.b, c.a)
}

/// Takes the list out of a page, where it was laid over it.
fn strip(root: &mut El) {
    if root.tag == "body" {
        root.kids.retain(|k| k.get("pseudo") != Some(WINDOW));
    } else if let Some(body) = root.kids.iter_mut().find(|k| k.tag == "body") {
        body.kids.retain(|k| k.get("pseudo") != Some(WINDOW));
    }
}

impl Scene {
    fn node_of(&self, key: u64) -> Option<usize> {
        self.tree.nodes.iter().position(|n| n.key == key && !n.is_text())
    }

    /// Whether an element is the list or in it.
    pub(super) fn in_popup(&self, n: usize) -> bool {
        let mut at = Some(n);
        while let Some(k) = at {
            if self.tree.nodes[k].el.get("pseudo") == Some(WINDOW) {
                return true;
            }
            at = self.tree.nodes[k].parent;
        }
        false
    }

    /// Which option of the list is among these elements.
    fn option_in(&self, chain: &[usize]) -> Option<usize> {
        chain.iter().find_map(|&n| (self.tree.nodes[n].el.get("pseudo") == Some(OPTION)).then(|| self.tree.nodes[n].el.get("data-index")?.parse().ok()).flatten())
    }

    pub fn popup_open(&self) -> bool {
        self.popup.is_some()
    }

    /// The select pressed: its list opens, if it has options to choose.
    pub(super) fn open_popup(&mut self, n: usize) {
        let node = &self.tree.nodes[n];
        if node.el.disabled {
            return;
        }
        let words = |k: usize| self.tree.nodes[k].kids.iter().filter_map(|&t| self.tree.nodes[t].el.text.clone()).collect::<String>();
        let options: Vec<(usize, String, String, bool)> = node
            .kids
            .iter()
            .filter(|&&k| self.tree.nodes[k].el.tag == "option")
            .map(|&k| (k, self.tree.nodes[k].el.get("value").unwrap_or("").to_string(), words(k), self.tree.nodes[k].el.checked))
            .collect();
        if options.is_empty() {
            return;
        }
        let chosen = options.iter().position(|o| o.3).unwrap_or(0);
        self.popup = Some(Popup { select: node.key, options: options.into_iter().map(|o| (o.1, o.2)).collect(), chosen, lit: chosen, at: None });
        self.show_popup();
        self.fit_popup();
    }

    /// The list shuts, nothing chosen.
    pub fn close_popup(&mut self) -> bool {
        if self.popup.take().is_none() {
            return false;
        }
        self.show_popup();
        true
    }

    /// The page again with the list as it is now laid over it, or with none.
    fn show_popup(&mut self) {
        let mut root = self.root.clone();
        strip(&mut root);
        self.set(root);
    }

    /// The list laid over this page, if it is open and its select is still there.
    pub(super) fn with_popup(&mut self, root: &mut El) {
        let Some(el) = self.popup_el() else {
            self.popup = None;
            return;
        };
        // The page may be the body itself, with nothing around it.
        if root.tag == "body" {
            root.kids.push(el);
        } else if let Some(body) = root.kids.iter_mut().find(|k| k.tag == "body") {
            body.kids.push(el);
        }
    }

    /// The list's window and rows, styled as list_picker.js styles them from the select.
    fn popup_el(&self) -> Option<El> {
        let p = self.popup.as_ref()?;
        let n = self.node_of(p.select)?;
        let s = &self.tree.nodes[n].style;
        let px = |l: Length| match l {
            Length::Px(v) => v,
            Length::Em(e) => e * s.font_size,
            _ => 0.0,
        };
        // Where the select's words begin within it, as paddingStart says.
        let start = px(if s.rtl { s.padding[1] } else { s.padding[3] });
        let family = s.font_family.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(", ");
        let dark = s.dark;
        // The page's sheet does not reach the list's own page: what it sets on every element is undone.
        let mut win = h("div").attr("pseudo", WINDOW).attr("data-scheme", if dark { "dark" } else { "light" }).var("direction", if s.rtl { "rtl" } else { "ltr" }).var("box-sizing", "content-box");
        let mut list = h("div").attr("pseudo", LIST)
            .var("box-sizing", "border-box")
            .var("background-color", css(s.background_color))
            .var("color", css(s.color))
            .var("font-size", format!("{}px", s.font_size))
            .var("font-family", family)
            .var("font-style", if s.italic { "italic" } else { "normal" });
        match p.at {
            Some([x, y, w, ht]) => {
                win = win.var("left", format!("{x}px")).var("top", format!("{y}px")).var("width", format!("{w}px")).var("height", format!("{ht}px"));
                list = list.var("width", format!("{w}px")).var("height", format!("{ht}px"));
            }
            None => {
                // First as wide as the select or what it holds, and as tall as all its rows: then measured.
                let r = self.boxes.of.get(&n).map(|&i| self.on_screen(i)).unwrap_or_default();
                let (k, width) = (self.scale, self.size.0 / self.scale);
                win = win.var("top", format!("{}px", r.bottom / k)).var("min-width", format!("{}px", r.width() / k));
                win = if s.rtl { win.var("right", format!("{}px", width - r.right / k)) } else { win.var("left", format!("{}px", r.left / k)) };
            }
        }
        list = list.children(p.options.iter().enumerate().map(|(i, (_, words))| {
            h("div").attr("pseudo", OPTION).attr("data-index", i.to_string()).attr_if("selected", "", i == p.lit).var("box-sizing", "content-box").var("padding", "5px 10px").var("padding-inline-start", format!("{start}px")).text(words.clone())
        }));
        Some(win.child(list))
    }

    /// The window measured, then placed as adjustWindowRect places it: under the select,
    /// or above it when it does not fit below and there is more room above; at most
    /// twenty rows tall, scrolling then; on the select's end side when it is wider.
    fn fit_popup(&mut self) {
        let Some(p) = self.popup.clone() else {
            return;
        };
        let k = self.scale;
        let find = |name: &str| self.tree.nodes.iter().position(|n| n.el.get("pseudo") == Some(name)).and_then(|n| self.boxes.of.get(&n).copied());
        let (Some(sel), Some(win), Some(first)) = (self.node_of(p.select).and_then(|n| self.boxes.of.get(&n).copied()), find(WINDOW), find(OPTION)) else {
            self.close_popup();
            return;
        };
        let rtl = self.tree.nodes[self.boxes.items[sel].node].style.rtl;
        let r = self.on_screen(sel);
        let (left, top, right, bottom) = (r.left / k, r.top / k, r.right / k, r.bottom / k);
        let laid = self.boxes.items[win].rect;
        let row = self.boxes.items[first].rect.height() / k;
        let (mut width, mut height) = (laid.width() / k, laid.height() / k);
        height = height.min(ROWS * row + 2.0);
        let (vw, vh) = (self.size.0 / k, self.size.1 / k);
        width = width.min(vw);
        let mut x = left;
        let end_aligned = x + (right - left) - width;
        if end_aligned >= 0.0 && (x + width > vw || rtl) {
            x = end_aligned;
        }
        let above = top.clamp(0.0, vh);
        let below = (vh - bottom).clamp(0.0, vh);
        let y = if height > below && below < above {
            height = height.min(above);
            top - height
        } else {
            height = height.min(below);
            bottom
        };
        if let Some(p) = &mut self.popup {
            p.at = Some([x, y, width, height]);
        }
        self.show_popup();
        self.keep_lit_seen();
    }

    /// The list scrolled as little as shows the lit row.
    fn keep_lit_seen(&mut self) {
        let Some(p) = &self.popup else {
            return;
        };
        let lit = p.lit.to_string();
        let k = self.scale;
        let Some(list) = self.tree.nodes.iter().position(|n| n.el.get("pseudo") == Some(LIST)) else {
            return;
        };
        let Some(row) = self.tree.nodes.iter().position(|n| n.el.get("pseudo") == Some(OPTION) && n.el.get("data-index") == Some(lit.as_str())) else {
            return;
        };
        let (Some(&li), Some(&ri)) = (self.boxes.of.get(&list), self.boxes.of.get(&row)) else {
            return;
        };
        let key = self.tree.nodes[list].key;
        let (lr, rr) = (self.boxes.items[li].rect, self.boxes.items[ri].rect);
        let now = self.scrolled.get(&key).copied().unwrap_or(0.0);
        // Rows where they are unscrolled, within the list's border.
        let (rt, rb) = ((rr.top - lr.top) / k - 1.0, (rr.bottom - lr.top) / k - 1.0);
        let seen = lr.height() / k - 2.0;
        let next = if rt < now { rt } else if rb > now + seen { rb - seen } else { now };
        if next != now {
            self.scrolled.insert(key, next.max(0.0));
            self.keep_scrolls();
            self.route(false, vec![lr]);
        }
    }

    fn light(&mut self, i: usize) -> bool {
        match &mut self.popup {
            Some(p) if p.lit != i && i < p.options.len() => p.lit = i,
            _ => return false,
        }
        self.show_popup();
        true
    }

    /// The pointer over the list: the row under it lit.
    pub(super) fn popup_moved(&mut self, chain: &[usize]) -> bool {
        match self.option_in(chain) {
            Some(i) => self.light(i),
            None => false,
        }
    }

    /// An option chosen: the list shuts, and the select is told, if it changed.
    fn pick(&mut self, i: usize) {
        let Some(p) = self.popup.clone() else {
            return;
        };
        let handler = self.node_of(p.select).and_then(|n| self.tree.nodes[n].el.on_change.clone());
        self.close_popup();
        if i != p.chosen {
            if let (Some(f), Some((value, _))) = (handler, p.options.get(i)) {
                f(&Event::Pick(value.clone()));
            }
        }
    }

    /// The button came up over the list: on a row, it is chosen. True when the list took it.
    pub(super) fn popup_released(&mut self, chain: &[usize]) -> bool {
        if let Some(i) = self.option_in(chain) {
            self.pick(i);
            return true;
        }
        chain.iter().any(|&n| self.in_popup(n))
    }

    /// A key pressed, as the list takes keys: the arrows, Home and End, the pages move what is
    /// lit; Enter or Tab chooses it; Escape shuts the list. True when it was taken.
    pub fn key(&mut self, code: u32) -> bool {
        let Some(p) = &self.popup else {
            // Escape gives up a drag, as the dock's does.
            if code == 0x1B && self.cancel_drag() {
                return true;
            }
            return self.focus_key(code);
        };
        let (lit, last) = (p.lit, p.options.len().saturating_sub(1));
        let page = p.at.map_or(ROWS as usize, |a| {
            let row = self.tree.nodes.iter().position(|n| n.el.get("pseudo") == Some(OPTION)).and_then(|n| self.boxes.of.get(&n)).map_or(20.0, |&i| self.boxes.items[i].rect.height() / self.scale);
            (((a[3] - 2.0) / row).floor() as usize).max(2) - 1
        });
        let to = match code {
            0x1B => return self.close_popup(),
            0x0D | 0x09 => {
                self.pick(lit);
                return true;
            }
            0x26 => lit.saturating_sub(1),
            0x28 => (lit + 1).min(last),
            0x24 => 0,
            0x23 => last,
            0x21 => lit.saturating_sub(page),
            0x22 => (lit + page).min(last),
            _ => return false,
        };
        if self.light(to) {
            self.keep_lit_seen();
        }
        true
    }
}
