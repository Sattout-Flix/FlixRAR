//! What was painted and has not changed since, kept as pictures: painting a
//! part of the page again then copies them, and does not paint all under the
//! part anew. Two kinds are kept: an element that is filtered or masked with
//! all in it, and what an element paints of itself (its shadows, background,
//! border and picture) where that costs much.
//!
//! Painting over a transparent picture and then laying it over the page is the
//! same as painting on the page, for all is laid over what is under it; so the
//! copy looks as the element painted again does, but for a pixel here and there
//! at the edge of a shape: Skia smooths an edge a little otherwise where it lies
//! elsewhere on the canvas, as it does when the page is painted lower.
//!
//! Only what is painted again and again as it is gets kept: what lies where
//! something moves. What is not used for a while goes, and all of it when the
//! window rests (`clear`).
use crate::layout::Boxes;
use crate::style::Tree;
use skia_safe::{Canvas, Image};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// The largest picture kept, and all of them together, in pixels.
const MOST: i32 = 640_000;
const ALL: usize = 1_500_000;
/// After how many paints a picture that was not used goes.
const UNUSED: u64 = 900;

/// An element's box by what stays when the page is built again: the key of its
/// element, and which of the boxes of the content of that element it is.
pub type BoxKey = (u64, u32);

struct Kept {
    image: Image,
    /// Where its top left corner was on the screen.
    at: (f32, f32),
    /// How far the canvas was moved when it was painted: only where it is moved
    /// by whole pixels from there is the copy the same.
    moved: (f32, f32),
    made: u64,
    used: u64,
}

#[derive(Default)]
pub struct Keep {
    /// How many times the page was painted.
    paints: Cell<u64>,
    /// When each element last looked different, by its key: itself, and itself
    /// or anything in it.
    own: RefCell<HashMap<u64, u64>>,
    all: RefCell<HashMap<u64, u64>>,
    /// In how many paints an element was painted as it is, by its key and kind:
    /// the last of them, and how many.
    seen: RefCell<HashMap<(u64, bool), (u64, u64)>>,
    /// In how many paints an element must be painted as it is before it is
    /// kept: more each time a kept picture of it was soon thrown away.
    wait: RefCell<HashMap<(u64, bool), u64>>,
    kept: RefCell<HashMap<(BoxKey, bool), Kept>>,
    /// The box key of each box of the page, by its place.
    pub keys: RefCell<Vec<BoxKey>>,
    /// Whether pictures are made in this paint: not when all of the page is
    /// painted, for that would keep all of it.
    making: Cell<bool>,
    /// Whether a picture was made in this paint: one at most, so that no paint
    /// takes long for all of them.
    made: Cell<bool>,
    pixels: Cell<usize>,
}

impl Keep {
    /// A paint begins: of parts of the page, or of all of it.
    pub fn begin(&self, parts: bool) {
        self.making.set(parts);
        self.made.set(false);
        let now = self.paints.get() + 1;
        self.paints.set(now);
        if now % 64 == 0 {
            let old = now.saturating_sub(UNUSED);
            let mut pixels = self.pixels.get();
            self.kept.borrow_mut().retain(|_, k| {
                let keep = k.used >= old;
                if !keep {
                    pixels -= (k.image.width() * k.image.height()) as usize;
                }
                keep
            });
            self.pixels.set(pixels);
            self.seen.borrow_mut().retain(|_, s| s.0 >= old);
        }
    }

    /// The boxes were laid out anew.
    pub fn laid_out(&self, tree: &Tree, boxes: &Boxes) {
        *self.keys.borrow_mut() = box_keys(tree, boxes);
    }

    /// An element looks different: what it paints itself, and all that holds it.
    pub fn changed(&self, tree: &Tree, n: usize) {
        let now = self.paints.get();
        let mut keys = vec![(tree.nodes[n].key, true)];
        // The words of an element are painted by the element.
        let mut up = tree.nodes[n].parent;
        if tree.nodes[n].is_text() {
            if let Some(p) = up {
                keys.push((tree.nodes[p].key, true));
            }
        }
        while let Some(a) = up {
            keys.push((tree.nodes[a].key, false));
            up = tree.nodes[a].parent;
        }
        self.mark(&keys, now);
    }

    /// What is in an element moved, as when it scrolls: all that holds it looks different.
    pub fn moved_within(&self, tree: &Tree, n: usize) {
        let now = self.paints.get();
        let mut keys = Vec::new();
        let mut up = Some(n);
        while let Some(a) = up {
            keys.push((tree.nodes[a].key, false));
            up = tree.nodes[a].parent;
        }
        self.mark(&keys, now);
    }

    /// Each key, with whether the element itself changed or only something in it.
    fn mark(&self, keys: &[(u64, bool)], now: u64) {
        let (mut own, mut all) = (self.own.borrow_mut(), self.all.borrow_mut());
        let mut thrown = Vec::new();
        for &(key, itself) in keys {
            all.insert(key, now);
            if itself {
                own.insert(key, now);
            }
            thrown.push((key, true));
            if itself {
                thrown.push((key, false));
            }
        }
        drop((own, all));
        {
            let mut seen = self.seen.borrow_mut();
            for t in &thrown {
                seen.remove(t);
            }
        }
        // What was kept of these is of no more use; what is thrown away soon after
        // it was kept is kept later the next time.
        let mut kept = self.kept.borrow_mut();
        let mut wait = self.wait.borrow_mut();
        let mut pixels = self.pixels.get();
        kept.retain(|(bk, whole), k| {
            if !thrown.contains(&(bk.0, *whole)) {
                return true;
            }
            pixels -= (k.image.width() * k.image.height()) as usize;
            let w = wait.entry((bk.0, *whole)).or_insert(2);
            if now.saturating_sub(k.made) < 30 {
                *w = (*w * 2).min(256);
            }
            false
        });
        self.pixels.set(pixels);
    }

    /// Lays the kept picture of this box over the canvas, kept now if it was not
    /// and may be: `paint` paints it on a canvas of its own. `whole` is for the
    /// element with all in it, else for what it paints itself. `bounds` is where
    /// it paints, on the canvas as it is now. False when it was not kept: then
    /// it is to be painted.
    pub fn lay(&self, canvas: &Canvas, tree: &Tree, i: usize, node: usize, whole: bool, bounds: skia_safe::Rect, paint: impl FnOnce(&Canvas)) -> bool {
        let m = canvas.local_to_device_as_3x3();
        if !m.is_translate() {
            return false;
        }
        let (tx, ty) = (m.translate_x(), m.translate_y());
        let Some(&bk) = self.keys.borrow().get(i) else {
            return false;
        };
        let key = tree.nodes[node].key;
        let changed = if whole { self.all.borrow().get(&key).copied() } else { self.own.borrow().get(&key).copied() }.unwrap_or(0);
        let now = self.paints.get();
        {
            let mut kept = self.kept.borrow_mut();
            if let Some(k) = kept.get_mut(&(bk, whole)) {
                let (dx, dy) = (tx - k.moved.0, ty - k.moved.1);
                if k.made > changed && (dx - dx.round()).abs() < 1e-3 && (dy - dy.round()).abs() < 1e-3 {
                    k.used = now;
                    canvas.save();
                    canvas.reset_matrix();
                    canvas.draw_image(&k.image, (k.at.0 + dx.round(), k.at.1 + dy.round()), None);
                    canvas.restore();
                    return true;
                }
            }
        }
        if !self.making.get() || self.made.get() {
            return false;
        }
        // Kept from the third paint it is in as it is, or later if it was soon thrown away before.
        let wait = self.wait.borrow().get(&(key, whole)).copied().unwrap_or(2);
        let times = {
            let mut seen = self.seen.borrow_mut();
            let s = seen.entry((key, whole)).or_insert((0, 0));
            if s.0 != now {
                *s = (now, s.1 + 1);
            }
            s.1
        };
        if times <= wait {
            return false;
        }
        let on = bounds.with_offset((tx, ty));
        let (left, top) = (on.left.floor(), on.top.floor());
        let (w, h) = ((on.right.ceil() - left) as i32, (on.bottom.ceil() - top) as i32);
        if w <= 0 || h <= 0 || w.saturating_mul(h) > MOST {
            return false;
        }
        let Some(mut surface) = crate::host::canvas_over(w, h) else {
            return false;
        };
        self.made.set(true);
        {
            let c = surface.canvas();
            c.clear(skia_safe::Color::TRANSPARENT);
            c.translate((tx - left, ty - top));
            paint(c);
        }
        let image = surface.image_snapshot();
        canvas.save();
        canvas.reset_matrix();
        canvas.draw_image(&image, (left, top), None);
        canvas.restore();
        self.make_room((w * h) as usize);
        self.pixels.set(self.pixels.get() + (w * h) as usize);
        self.kept.borrow_mut().insert((bk, whole), Kept { image, at: (left, top), moved: (tx, ty), made: now, used: now });
        true
    }

    /// The pictures used longest ago go, till this many more pixels fit.
    fn make_room(&self, more: usize) {
        let mut kept = self.kept.borrow_mut();
        while self.pixels.get() + more > ALL && !kept.is_empty() {
            let oldest = *kept.iter().min_by_key(|(_, k)| k.used).map(|(key, _)| key).unwrap();
            if let Some(k) = kept.remove(&oldest) {
                self.pixels.set(self.pixels.get() - (k.image.width() * k.image.height()) as usize);
            }
        }
    }

    /// All that is kept goes: when the window waits unseen, or is small.
    pub fn clear(&self) {
        self.kept.borrow_mut().clear();
        self.seen.borrow_mut().clear();
        self.pixels.set(0);
    }

    /// What is kept: the key of each and its size.
    pub fn list(&self) -> Vec<(BoxKey, bool, i32, i32)> {
        self.kept.borrow().iter().map(|((bk, whole), k)| (*bk, *whole, k.image.width(), k.image.height())).collect()
    }

    /// How many pictures are kept, and their pixels.
    pub fn held(&self) -> (usize, usize) {
        (self.kept.borrow().len(), self.pixels.get())
    }
}

/// The key of each box, by its place.
pub fn box_keys(tree: &Tree, boxes: &Boxes) -> Vec<BoxKey> {
    let mut nth: HashMap<u64, u32> = HashMap::new();
    boxes
        .items
        .iter()
        .map(|item| {
            let key = tree.nodes[item.node].key;
            let n = if item.anonymous {
                let c = nth.entry(key).or_insert(0);
                *c += 1;
                *c
            } else {
                0
            };
            (key, n)
        })
        .collect()
}
