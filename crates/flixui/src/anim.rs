//! What moves in the page, as the browser moves it: transitions from the value
//! that was painted to the new one, and the animations of @keyframes.
use crate::style::{Style, Tree};
use crate::values::{Color, Easing, Length, Shadow, Transform};
use std::collections::HashMap;
use std::rc::Rc;

/// The properties that move, as the sheet names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prop {
    Opacity,
    Transform,
    Translate,
    Color,
    Background,
    BorderColor,
    Shadows,
    Radius,
    Width,
    Height,
    Inset,
}

impl Prop {
    const ALL: [Prop; 11] = [Prop::Opacity, Prop::Transform, Prop::Translate, Prop::Color, Prop::Background, Prop::BorderColor, Prop::Shadows, Prop::Radius, Prop::Width, Prop::Height, Prop::Inset];

    fn named(name: &str) -> &'static [Prop] {
        match name {
            "all" => &Prop::ALL,
            "opacity" => &[Prop::Opacity],
            "transform" => &[Prop::Transform],
            "translate" => &[Prop::Translate],
            "color" => &[Prop::Color],
            "background" | "background-color" => &[Prop::Background],
            "border-color" | "border" => &[Prop::BorderColor],
            "box-shadow" => &[Prop::Shadows],
            "border-radius" => &[Prop::Radius],
            "width" => &[Prop::Width],
            "height" => &[Prop::Height],
            "inset" | "left" | "right" | "top" | "bottom" | "inset-inline-start" | "inset-inline-end" | "inset-inline" => &[Prop::Inset],
            _ => &[],
        }
    }

    /// Whether boxes are laid out again when it moves.
    pub fn lays_out(self) -> bool {
        matches!(self, Prop::Width | Prop::Height | Prop::Inset)
    }
}

/// A value of a property that moves.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Number(f32),
    Color(Color),
    Colors([Color; 4]),
    Lengths([Length; 4]),
    Length(Length),
    Transforms(Rc<Vec<Transform>>),
    Shadows(Rc<Vec<Shadow>>),
}

fn read(s: &Style, p: Prop) -> Value {
    match p {
        Prop::Opacity => Value::Number(s.opacity),
        Prop::Transform => Value::Transforms(s.transform.clone()),
        Prop::Translate => {
            let (x, y) = s.translate.unwrap_or((Length::Px(0.0), Length::Px(0.0)));
            Value::Lengths([x, y, Length::Px(0.0), Length::Px(0.0)])
        }
        Prop::Color => Value::Color(s.color),
        Prop::Background => Value::Color(s.background_color),
        Prop::BorderColor => Value::Colors(s.border_color),
        Prop::Shadows => Value::Shadows(s.shadows.clone()),
        Prop::Radius => Value::Lengths(s.radius),
        Prop::Width => Value::Length(s.width),
        Prop::Height => Value::Length(s.height),
        Prop::Inset => Value::Lengths(s.inset),
    }
}

fn write(s: &mut Style, v: Value) {
    match v {
        Value::Number(n) => s.opacity = n,
        Value::Transforms(t) => s.transform = t,
        Value::Shadows(sh) => s.shadows = sh,
        // The others are told apart by the property; see `put`.
        _ => {}
    }
}

fn put(s: &mut Style, p: Prop, v: Value) {
    match (p, v) {
        (Prop::Color, Value::Color(c)) => s.color = c,
        (Prop::Background, Value::Color(c)) => s.background_color = c,
        (Prop::BorderColor, Value::Colors(c)) => s.border_color = c,
        (Prop::Radius, Value::Lengths(l)) => s.radius = l,
        (Prop::Inset, Value::Lengths(l)) => s.inset = l,
        (Prop::Translate, Value::Lengths(l)) => s.translate = Some((l[0], l[1])),
        (Prop::Width, Value::Length(l)) => s.width = l,
        (Prop::Height, Value::Length(l)) => s.height = l,
        (_, v) => write(s, v),
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Lengths of different kinds meet as px and percent together, as calc() does.
fn length(a: Length, b: Length, t: f32, em: f32) -> Option<Length> {
    let parts = |l: Length| match l {
        Length::Px(v) => Some((v, 0.0)),
        Length::Percent(p) => Some((0.0, p)),
        Length::Mixed(v, p) => Some((v, p)),
        Length::Em(e) => Some((e * em, 0.0)),
        Length::Auto | Length::MaxContent | Length::MinContent | Length::FitContent => None,
    };
    let ((av, ap), (bv, bp)) = (parts(a)?, parts(b)?);
    let (v, p) = (lerp(av, bv, t), lerp(ap, bp, t));
    Some(if p == 0.0 { Length::Px(v) } else if v == 0.0 { Length::Percent(p) } else { Length::Mixed(v, p) })
}

fn same_kind(a: &Transform, b: &Transform) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// The function that changes nothing, of the kind of this one.
fn identity(of: &Transform) -> Transform {
    match of {
        Transform::Translate(..) => Transform::Translate(Length::Px(0.0), Length::Px(0.0)),
        Transform::Scale(..) => Transform::Scale(1.0, 1.0),
        Transform::Rotate(_) => Transform::Rotate(0.0),
    }
}

fn transforms(a: &[Transform], b: &[Transform], t: f32, em: f32) -> Option<Vec<Transform>> {
    let (a, b): (Vec<Transform>, Vec<Transform>) = match (a.is_empty(), b.is_empty()) {
        (true, false) => (b.iter().map(identity).collect(), b.to_vec()),
        (false, true) => (a.to_vec(), a.iter().map(identity).collect()),
        _ => (a.to_vec(), b.to_vec()),
    };
    if a.len() != b.len() || a.iter().zip(&b).any(|(x, y)| !same_kind(x, y)) {
        return None;
    }
    a.iter()
        .zip(&b)
        .map(|(x, y)| match (x, y) {
            (Transform::Translate(x1, y1), Transform::Translate(x2, y2)) => Some(Transform::Translate(length(*x1, *x2, t, em)?, length(*y1, *y2, t, em)?)),
            (Transform::Scale(x1, y1), Transform::Scale(x2, y2)) => Some(Transform::Scale(lerp(*x1, *x2, t), lerp(*y1, *y2, t))),
            (Transform::Rotate(a1), Transform::Rotate(a2)) => Some(Transform::Rotate(lerp(*a1, *a2, t))),
            _ => None,
        })
        .collect()
}

fn shadows(a: &[Shadow], b: &[Shadow], t: f32) -> Option<Vec<Shadow>> {
    // The shorter list is made as long with shadows that show nothing.
    let n = a.len().max(b.len());
    let none = |like: &Shadow| Shadow { inset: like.inset, color: Color::TRANSPARENT, ..Default::default() };
    (0..n)
        .map(|i| {
            let (x, y) = match (a.get(i), b.get(i)) {
                (Some(x), Some(y)) => (x.clone(), y.clone()),
                (Some(x), None) => (x.clone(), none(x)),
                (None, Some(y)) => (none(y), y.clone()),
                (None, None) => unreachable!(),
            };
            if x.inset != y.inset {
                return None;
            }
            Some(Shadow { inset: x.inset, x: lerp(x.x, y.x, t), y: lerp(x.y, y.y, t), blur: lerp(x.blur, y.blur, t), spread: lerp(x.spread, y.spread, t), color: x.color.mix(y.color, t) })
        })
        .collect()
}

/// Between two values; those that cannot meet change halfway, as the browser does.
fn between(a: &Value, b: &Value, t: f32, em: f32) -> Value {
    let met = match (a, b) {
        (Value::Number(x), Value::Number(y)) => Some(Value::Number(lerp(*x, *y, t))),
        (Value::Color(x), Value::Color(y)) => Some(Value::Color(x.mix(*y, t))),
        (Value::Colors(x), Value::Colors(y)) => Some(Value::Colors([0, 1, 2, 3].map(|i| x[i].mix(y[i], t)))),
        (Value::Length(x), Value::Length(y)) => length(*x, *y, t, em).map(Value::Length),
        (Value::Lengths(x), Value::Lengths(y)) => {
            let l: Option<Vec<Length>> = (0..4).map(|i| length(x[i], y[i], t, em)).collect();
            l.map(|l| Value::Lengths([l[0], l[1], l[2], l[3]]))
        }
        (Value::Transforms(x), Value::Transforms(y)) => transforms(x, y, t, em).map(|v| Value::Transforms(Rc::new(v))),
        (Value::Shadows(x), Value::Shadows(y)) => shadows(x, y, t).map(|v| Value::Shadows(Rc::new(v))),
        _ => None,
    };
    met.unwrap_or_else(|| if t < 0.5 { a.clone() } else { b.clone() })
}

struct Transition {
    from: Value,
    to: Value,
    start: f64,
    duration: f64,
    easing: Easing,
}

struct Running {
    name: String,
    start: f64,
    duration: f64,
    easing: Easing,
    iterations: f32,
    alternate: bool,
    /// Each stop, from 0 to 1, with the style it gives: the element's own style where it says nothing.
    stops: Vec<(f32, Style)>,
}

/// What moves now, by the key of each element.
#[derive(Default)]
pub struct Motion {
    transitions: HashMap<(u64, Prop), Transition>,
    animations: HashMap<u64, Running>,
    /// Elements sliding from where they were to where they are, as element.animate() moves
    /// them: what the sheet says does not stop these.
    slides: HashMap<u64, Transition>,
}

impl Motion {
    pub fn moving(&self) -> bool {
        !self.transitions.is_empty() || !self.animations.is_empty() || !self.slides.is_empty()
    }

    /// An element moved in the page by this much, in pixels of the page: it slides there
    /// from where it was over `ms`, as animate([{ transform: translate(dx, dy) }, { transform:
    /// 'none' }], { duration, easing: 'ease-out' }) does.
    pub fn slide(&mut self, key: u64, dx: f32, dy: f32, now: f64, ms: f64) {
        // A new one takes the place of one on the way, from where the box was: as a second
        // animate() on it does.
        let from = Value::Lengths([Length::Px(dx), Length::Px(dy), Length::Px(0.0), Length::Px(0.0)]);
        let to = Value::Lengths([Length::Px(0.0); 4]);
        self.slides.insert(key, Transition { from, to, start: now, duration: ms, easing: Easing::Bezier(0.0, 0.0, 0.58, 1.0) });
    }

    /// The elements that move now, by their keys.
    pub fn keys(&self) -> std::collections::HashSet<u64> {
        self.transitions.keys().map(|k| k.0).chain(self.animations.keys().copied()).chain(self.slides.keys().copied()).collect()
    }

    /// The page was styled anew: what changes in a property that moves begins
    /// to move, from where it was painted; animations begin where they appear.
    /// `stops` gives the styles of an animation's stops for an element.
    pub fn restyled(&mut self, old: &Tree, new: &Tree, now: f64, stops: &dyn Fn(usize, &str) -> Option<Vec<(f32, Style)>>) {
        let before: HashMap<u64, usize> = old.nodes.iter().enumerate().filter(|(_, n)| !n.is_text()).map(|(i, n)| (n.key, i)).collect();
        let mut alive: std::collections::HashSet<u64> = std::collections::HashSet::new();
        for (j, node) in new.nodes.iter().enumerate() {
            if node.is_text() || node.style.display == crate::style::Display::None {
                continue;
            }
            alive.insert(node.key);
            let was = before.get(&node.key).map(|&i| &old.nodes[i].style).filter(|s| s.display != crate::style::Display::None);
            self.node(node.key, j, &node.style, was, now, stops);
        }
        self.transitions.retain(|(k, _), _| alive.contains(k));
        self.animations.retain(|k, _| alive.contains(k));
    }

    /// Some elements were styled anew, each given with the style it was painted with.
    pub fn restyled_some(&mut self, old: &[(usize, Style)], new: &Tree, now: f64, stops: &dyn Fn(usize, &str) -> Option<Vec<(f32, Style)>>) {
        for (j, was) in old {
            let node = &new.nodes[*j];
            if node.is_text() {
                continue;
            }
            if node.style.display == crate::style::Display::None {
                self.transitions.retain(|(k, _), _| *k != node.key);
                self.animations.remove(&node.key);
                continue;
            }
            let was = Some(was).filter(|s| s.display != crate::style::Display::None);
            self.node(node.key, *j, &node.style, was, now, stops);
        }
    }

    /// One element with its style now and the one it was painted with, if it was.
    fn node(&mut self, key: u64, j: usize, style: &Style, was: Option<&Style>, now: f64, stops: &dyn Fn(usize, &str) -> Option<Vec<(f32, Style)>>) {
        // Animations: begun when the element has one it did not have, or appears.
        match &style.animation {
            Some(a) if a.duration > 0.0 => {
                let running = self.animations.get(&key).is_some_and(|r| r.name == a.name);
                let had = was.and_then(|w| w.animation.as_ref()).is_some_and(|w| w.name == a.name);
                if !running && !had {
                    if let Some(stops) = stops(j, &a.name) {
                        self.animations.insert(key, Running { name: a.name.clone(), start: now + a.delay as f64 * 1e3, duration: a.duration as f64 * 1e3, easing: a.easing, iterations: a.iterations, alternate: a.alternate, stops });
                    }
                } else if running {
                    // The style it ends at may be another now.
                    if let (Some(r), Some(s)) = (self.animations.get_mut(&key), stops(j, &a.name)) {
                        r.stops = s;
                    }
                }
            }
            _ => {
                self.animations.remove(&key);
            }
        }
        // Transitions: from what was painted to what is now.
        let Some(was) = was else { return };
        for t in style.transitions.iter().filter(|t| t.duration > 0.0) {
            for &p in Prop::named(&t.property) {
                let to = read(style, p);
                let k = (key, p);
                if let Some(running) = self.transitions.get(&k) {
                    if running.to == to {
                        continue;
                    }
                }
                let from = read(was, p);
                if from == to {
                    // Back where it is painted before it moved: what was going elsewhere stops.
                    self.transitions.remove(&k);
                    continue;
                }
                self.transitions.insert(k, Transition { from, to, start: now + t.delay as f64 * 1e3, duration: t.duration as f64 * 1e3, easing: t.easing });
            }
        }
        // Those that it no longer has stop where they are.
        self.transitions.retain(|(k, p), _| *k != key || style.transitions.iter().any(|t| Prop::named(&t.property).contains(p)));
    }

    /// Gives the styles of the page what moves, at this time. Returns whether
    /// what moved changes the layout; what ended is let go.
    pub fn apply(&mut self, tree: &mut Tree, now: f64) -> bool {
        let at: HashMap<u64, usize> = tree.nodes.iter().enumerate().map(|(i, n)| (n.key, i)).collect();
        let mut lays_out = false;
        self.animations.retain(|key, a| {
            let Some(&n) = at.get(key) else { return false };
            let elapsed = now - a.start;
            if elapsed < 0.0 {
                return true;
            }
            let turns = elapsed / a.duration.max(1.0);
            let done = a.iterations.is_finite() && turns >= a.iterations as f64;
            if done {
                return false;
            }
            let turn = turns.floor();
            let mut p = (turns - turn) as f32;
            if a.alternate && turn as u64 % 2 == 1 {
                p = 1.0 - p;
            }
            let style = &mut tree.nodes[n].style;
            let own = style.clone();
            // The stops on either side, the element's own style at 0 and 1 where none is.
            let mut stops: Vec<(f32, &Style)> = a.stops.iter().map(|(o, s)| (*o, s)).collect();
            if !stops.iter().any(|s| s.0 == 0.0) {
                stops.insert(0, (0.0, &own));
            }
            if !stops.iter().any(|s| s.0 == 1.0) {
                stops.push((1.0, &own));
            }
            let i = stops.iter().rposition(|s| s.0 <= p).unwrap_or(0).min(stops.len() - 2);
            let (o1, s1) = stops[i];
            let (o2, s2) = stops[i + 1];
            let local = if o2 > o1 { a.easing.at((p - o1) / (o2 - o1)) } else { 1.0 };
            let em = own.font_size;
            let mut out = own.clone();
            for p in Prop::ALL {
                let (x, y) = (read(s1, p), read(s2, p));
                if x != y || read(&own, p) != x {
                    lays_out |= p.lays_out() && x != y;
                    put(&mut out, p, between(&x, &y, local, em));
                }
            }
            *style = out;
            true
        });
        self.transitions.retain(|(key, p), t| {
            let Some(&n) = at.get(key) else { return false };
            let elapsed = now - t.start;
            let style = &mut tree.nodes[n].style;
            if elapsed >= t.duration {
                return false;
            }
            let k = if elapsed <= 0.0 { 0.0 } else { t.easing.at((elapsed / t.duration) as f32) };
            let em = style.font_size;
            put(style, *p, between(&t.from, &t.to, k, em));
            lays_out |= p.lays_out();
            true
        });
        // On top of where it rests, as an animation added to its own transform.
        self.slides.retain(|key, t| {
            let Some(&n) = at.get(key) else { return false };
            let elapsed = now - t.start;
            if elapsed >= t.duration {
                return false;
            }
            let k = if elapsed <= 0.0 { 0.0 } else { t.easing.at((elapsed / t.duration) as f32) };
            let (Value::Lengths([Length::Px(fx), Length::Px(fy), ..]), style) = (&t.from, &mut tree.nodes[n].style) else { return false };
            let (ox, oy) = (fx * (1.0 - k), fy * (1.0 - k));
            let add = |l: Length, o: f32| match l {
                Length::Px(v) => Length::Px(v + o),
                other => other,
            };
            let (x, y) = style.translate.unwrap_or((Length::Px(0.0), Length::Px(0.0)));
            style.translate = Some((add(x, ox), add(y, oy)));
            true
        });
        lays_out
    }
}
