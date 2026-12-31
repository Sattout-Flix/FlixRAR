//! The rectangle dragged over a list to choose in it, as Explorer's. The press is on a box
//! that listens for it (on_band); the box is told what the rectangle covers of the keyed
//! elements it holds, and scrolls when the pointer goes past its top or bottom.
use super::{most_scroll, Scene};
use crate::dom::Event;
use skia_safe::Rect;

/// The pointer must go this far, in pixels of the page, before it is not a click.
const SLACK: f32 = 5.0;

#[derive(Clone, Copy)]
pub(super) struct Band {
    /// The box, by its key.
    key: u64,
    /// Where it began: from the box's corner, in what it holds, not as it is scrolled.
    from: (f32, f32),
    /// Where the pointer is, on the screen.
    at: (f32, f32),
    moved: bool,
    /// The press was on none of the elements the box holds.
    empty: bool,
}

impl Scene {
    fn banded(&self, key: u64) -> Option<(usize, usize)> {
        let n = self.tree.nodes.iter().position(|node| node.key == key && !node.is_text())?;
        Some((n, *self.boxes.of.get(&n)?))
    }

    /// A press that drags nothing else: true when a rectangle may begin here.
    pub(super) fn press_band(&mut self, chain: &[usize], x: f32, y: f32) -> bool {
        let Some(at) = chain.iter().position(|&n| self.tree.nodes[n].el.on_band.is_some()) else { return false };
        let n = chain[at];
        let Some(&i) = self.boxes.of.get(&n) else { return false };
        let key = self.tree.nodes[n].key;
        let r = self.on_screen(i);
        let scrolled = self.scrolled.get(&key).copied().unwrap_or(0.0);
        let empty = !chain[..at].iter().any(|&k| self.tree.nodes[k].el.key.is_some());
        self.band = Some(Band { key, from: (x - r.left, y - r.top + scrolled), at: (x, y), moved: false, empty });
        true
    }

    /// The pointer moved while a rectangle is open: true when one is.
    pub(super) fn drag_band(&mut self, x: f32, y: f32) -> bool {
        let slack = SLACK * self.scale;
        let Some(band) = self.band.as_mut() else { return false };
        band.at = (x, y);
        if !band.moved {
            let Some((_, i)) = self.banded(self.band.unwrap().key) else { return false };
            let r = self.on_screen(i);
            let band = self.band.as_mut().unwrap();
            let scrolled = self.scrolled.get(&band.key).copied().unwrap_or(0.0);
            let (dx, dy) = (x - r.left - band.from.0, y - r.top + scrolled - band.from.1);
            if dx.hypot(dy) <= slack {
                return false;
            }
            band.moved = true;
        }
        self.tell_band(false);
        true
    }

    /// The rectangle, in what the box holds, and the keys of what it touches.
    fn tell_band(&mut self, done: bool) {
        let Some(band) = self.band else { return };
        let Some((n, i)) = self.banded(band.key) else { return };
        let Some(f) = self.tree.nodes[n].el.on_band.clone() else { return };
        let k = self.scale;
        let shown = self.on_screen(i);
        let item = &self.boxes.items[i];
        let scrolled = self.scrolled.get(&band.key).copied().unwrap_or(0.0);
        let (wide, tall) = (item.rect.width(), item.rect.height() + most_scroll(item));
        let to = (band.at.0 - shown.left, band.at.1 - shown.top + scrolled);
        let clamp = |v: f32, most: f32| v.clamp(0.0, most.max(0.0));
        let (ax, ay) = (clamp(band.from.0, wide), clamp(band.from.1, tall));
        let (bx, by) = (clamp(to.0, wide), clamp(to.1, tall));
        let area = Rect::from_ltrb(ax.min(bx), ay.min(by), ax.max(bx), ay.max(by));
        let keys = if band.moved {
            let origin = (item.rect.left, item.rect.top);
            self.tree.nodes[n]
                .kids
                .iter()
                .filter_map(|&c| {
                    let key = self.tree.nodes[c].el.key.clone()?;
                    let r = self.boxes.items[*self.boxes.of.get(&c)?].rect.with_offset((-origin.0, -origin.1));
                    (r.top < area.bottom && r.bottom > area.top && r.left < area.right && r.right > area.left).then_some(key)
                })
                .collect()
        } else {
            Vec::new()
        };
        let rect = if band.moved && !done { [area.left / k, area.top / k, area.width() / k, area.height() / k] } else { [0.0; 4] };
        f(&Event::Band(rect, keys, done));
    }

    /// The button came up, or the rectangle is given up. True when it was dragged: what is
    /// under the pointer is then not clicked.
    pub(super) fn end_band(&mut self) -> bool {
        let Some(band) = self.band else { return false };
        if band.moved || band.empty {
            self.tell_band(true);
        }
        self.band = None;
        band.moved
    }

    /// How far the box is to scroll in one frame, the pointer being past its top or bottom.
    fn band_step(&self) -> Option<(usize, usize, f32)> {
        let band = self.band.filter(|b| b.moved)?;
        let (n, i) = self.banded(band.key)?;
        let r = self.on_screen(i);
        let y = band.at.1;
        let past = if y < r.top { y - r.top } else if y > r.bottom { y - r.bottom } else { return None };
        let step = (past / 4.0).abs().clamp(4.0, 40.0).round().copysign(past) * self.scale;
        let now = self.scrolled.get(&band.key).copied().unwrap_or(0.0);
        let next = (now + step.round()).clamp(0.0, most_scroll(&self.boxes.items[i]).max(0.0));
        (next != now).then_some((n, i, next))
    }

    pub(super) fn band_scrolls(&self) -> bool {
        self.band_step().is_some()
    }

    /// A frame of that scrolling.
    pub(super) fn scroll_band(&mut self) {
        if let Some((n, i, next)) = self.band_step() {
            self.scroll_to(n, i, next);
            self.tell_band(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::dom::{h, El};
    use crate::scene::Scene;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Told = Rc<RefCell<Vec<(Vec<String>, bool)>>>;

    fn page(told: &Told) -> El {
        let told = told.clone();
        let mut list = h("div").class("list").key("list").on_band(move |_, keys, done| told.borrow_mut().push((keys.to_vec(), done)));
        for n in 0..10 {
            list = list.child(h("div").class("row").key(format!("r{n}")));
        }
        h("body").child(list)
    }

    fn scene(told: &Told) -> Scene {
        let mut scene = Scene::new("body { margin: 0 } .list { height: 100px; width: 200px; overflow-y: auto } .row { height: 20px; flex: none }", &[], |_| None);
        scene.resize(200.0, 100.0, 1.0);
        scene.set(page(told));
        scene
    }

    #[test]
    fn a_rectangle_chooses_what_it_touches() {
        let told = Told::default();
        let mut scene = scene(&told);
        scene.pressed(150.0, 25.0);
        scene.moved(151.0, 26.0);
        assert!(told.borrow().is_empty(), "a shaking hand is no rectangle");
        scene.moved(20.0, 65.0);
        assert_eq!(told.borrow().last().unwrap(), &(vec!["r1".to_owned(), "r2".to_owned(), "r3".to_owned()], false));
        scene.released(20.0, 65.0);
        assert_eq!(told.borrow().last().unwrap().1, true);
        assert!(!scene.moving());
    }

    #[test]
    fn past_the_bottom_the_list_scrolls_and_takes_more() {
        let told = Told::default();
        let mut scene = scene(&told);
        scene.pressed(100.0, 5.0);
        scene.moved(100.0, 160.0);
        assert!(scene.moving());
        for _ in 0..200 {
            scene.tick();
        }
        assert!(!scene.moving(), "it stops at the end");
        assert_eq!(told.borrow().last().unwrap().0.len(), 10);
    }

    #[test]
    fn a_press_on_nothing_tells_so_and_a_click_on_a_row_does_not() {
        let told = Told::default();
        let mut scene = scene(&told);
        scene.pressed(100.0, 10.0);
        scene.released(100.0, 10.0);
        assert!(told.borrow().is_empty());
        scene.set(h("body").child(h("div").class("list").key("list").on_band({
            let told = told.clone();
            move |_, keys, done| told.borrow_mut().push((keys.to_vec(), done))
        })));
        scene.pressed(100.0, 50.0);
        scene.released(100.0, 50.0);
        assert_eq!(*told.borrow(), [(Vec::new(), true)]);
    }
}
