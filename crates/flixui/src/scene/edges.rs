//! Boxes that fade where there is more of them to see (data-edges, with an id): the classes
//! up and down while more than 4 px is hidden above or below, as the page sets them from
//! scrollTop when the box scrolls and when its size changes (news' edges()).
use super::{most_scroll, Scene};
use crate::dom::El;

impl Scene {
    /// Each marked box as it is laid out and scrolled now: its id, more above, more below.
    fn edges_now(&self) -> Vec<(String, bool, bool)> {
        self.boxes
            .items
            .iter()
            .filter(|i| !i.anonymous)
            .filter_map(|i| {
                let node = &self.tree.nodes[i.node];
                node.el.get("data-edges")?;
                let id = node.el.id.clone()?;
                let top = self.scrolled.get(&node.key).copied().unwrap_or(0.0);
                Some((id, top > 4.0, top < most_scroll(i) - 4.0))
            })
            .collect()
    }

    /// The page built anew keeps the classes its marked boxes have, before it is compared
    /// with the page before.
    pub(super) fn with_edges(&self, root: &mut El) {
        let now = self.edges_now();
        if now.is_empty() {
            return;
        }
        fn walk(el: &mut El, now: &[(String, bool, bool)]) {
            if let Some((_, up, down)) = el.id.as_ref().and_then(|id| now.iter().find(|e| &e.0 == id)) {
                mark(el, *up, *down);
            }
            for k in &mut el.kids {
                walk(k, now);
            }
        }
        walk(root, &now);
    }

    /// After a scroll, or the page laid out again: the classes follow, and the boxes whose
    /// classes changed are styled again.
    pub(super) fn follow_edges(&mut self) {
        let mut changed = Vec::new();
        for (id, up, down) in self.edges_now() {
            let Some(n) = self.tree.nodes.iter().position(|n| !n.is_text() && n.el.id.as_deref() == Some(id.as_str())) else {
                continue;
            };
            let has = |c: &str| self.tree.nodes[n].el.classes.iter().any(|k| k == c);
            if has("up") == up && has("down") == down {
                continue;
            }
            if let Some(path) = self.path_of(n) {
                if let Some(el) = Self::el_at(&mut self.root, &path) {
                    mark(el, up, down);
                }
            }
            mark(&mut self.tree.nodes[n].el, up, down);
            changed.push(n);
        }
        if !changed.is_empty() && !self.restyle_these(changed, Vec::new()) {
            self.rebuild();
        }
    }
}

impl Scene {
    /// Each container (container-type) as it is laid out now: when its content box is
    /// another width than its elements were styled for, they are styled again for it, as
    /// Chromium styles what a container holds once it knows how wide it is. False when
    /// the page must be styled anew.
    pub(super) fn follow_containers(&mut self) -> bool {
        let k = self.scale;
        let now: Vec<(usize, u64, f32)> = self
            .boxes
            .items
            .iter()
            .filter(|i| !i.anonymous && self.tree.nodes[i.node].style.container)
            .map(|i| (i.node, self.tree.nodes[i.node].key, (i.exact.width() - i.border[1] - i.border[3] - i.padding[1] - i.padding[3]) / k))
            .collect();
        let mut changed = Vec::new();
        for (n, key, width) in now {
            let was = self.styler.containers.borrow().get(&key).copied();
            if was.is_none_or(|w| (w - width).abs() > 0.01) {
                self.styler.containers.borrow_mut().insert(key, width);
                changed.extend(self.descendants(n));
            }
        }
        changed.is_empty() || self.restyle_these(changed, Vec::new())
    }
}

fn mark(el: &mut El, up: bool, down: bool) {
    el.classes.retain(|c| c != "up" && c != "down");
    if up {
        el.classes.push("up".into());
    }
    if down {
        el.classes.push("down".into());
    }
}
