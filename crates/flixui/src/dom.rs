//! The elements of the page, built as app.js built them with h(): a tag,
//! classes, attributes, children, and what happens when they are used.
use skia_safe::Path;
use std::rc::Rc;

/// What someone did to an element.
#[derive(Clone, Debug)]
pub enum Event {
    Click,
    /// A checkbox that is now on or off.
    Change(bool),
    /// A slider or a field with its new value, while it moves.
    Input(f64),
    /// The pointer over the element, in its own pixels.
    Move(f32, f32),
    /// A select's option chosen from its list: the option's value.
    Pick(String),
    /// A rectangle dragged over the element to choose in it: its left, top, width and height
    /// from the corner of what the element holds (none when it ends), the keys of the elements in
    /// it that are touched, and whether the button came up. All empty and done: a press on none.
    Band([f32; 4], Vec<String>, bool),
    /// The button held down on the element and the pointer moved, as a pointer it captured:
    /// where the pointer is from the element's corner, outside it too, and the element's
    /// width and height, in pixels of the page.
    Drag(f32, f32, f32, f32),
    /// A press or the wheel away from the element, at this point of the page; NaN when the
    /// window changed size.
    Outside(f32, f32),
    /// A field's words changed as someone typed: its value now, as 'input' tells.
    Edit(String),
    /// A field left, or Enter pressed in it, with its value changed since: as 'change' tells.
    Commit(String),
    /// A key pressed while the element has the focus (a virtual-key code), before the
    /// browser does what the key does; the page takes it with `take_key`, as preventDefault.
    Key(u32),
    /// The element lost the focus.
    Blur,
    /// The button held on what is dragged on came up (true), or the drag was given up, by
    /// Escape or the window left (false).
    Drop(bool),
    /// Files dragged from outside over the window, as the webview's drag-drop event tells.
    Files(Files),
}

/// Files dragged from outside: over this point of the page, gone from the window, or let go
/// at this point with their paths.
#[derive(Clone, Debug, PartialEq)]
pub enum Files {
    Over(f32, f32),
    Leave,
    Drop(Vec<String>, f32, f32),
}

thread_local! {
    /// Where the element whose click is told now is, in pixels of the page, and how large the
    /// page is: what getBoundingClientRect and innerWidth, innerHeight tell the page.
    static TARGET: std::cell::Cell<Option<([f32; 4], [f32; 2])>> = const { std::cell::Cell::new(None) };
    /// The key told was taken by the page; the page asked for the focus to go (blur()).
    static TAKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LEAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// While a drag is told: the box of what holds the element dragged, and the boxes of all
    /// it holds in order, in pixels of the page, as offsetLeft and offsetTop let the page see.
    static SIBLINGS: std::cell::RefCell<Option<([f32; 4], Vec<[f32; 4]>)>> = const { std::cell::RefCell::new(None) };
    /// A color is to be taken from the screen once the page is painted: what is told it.
    static SCREEN_PICK: std::cell::RefCell<Option<Box<dyn FnOnce(Option<[u8; 3]>)>>> = const { std::cell::RefCell::new(None) };
}

/// A color taken from the screen, as new EyeDropper().open(): `done` is told it, or None
/// if it was given up. The window opens the loupe after it painted what the page has now.
pub fn pick_from_screen(done: impl FnOnce(Option<[u8; 3]>) + 'static) {
    SCREEN_PICK.with(|s| *s.borrow_mut() = Some(Box::new(done)));
}

/// What asked for a color from the screen, once.
pub fn take_screen_pick() -> Option<Box<dyn FnOnce(Option<[u8; 3]>)>> {
    SCREEN_PICK.with(|s| s.borrow_mut().take())
}

/// The boxes of the element dragged's parent and of its children, while a drag is told.
pub fn siblings() -> Option<([f32; 4], Vec<[f32; 4]>)> {
    SIBLINGS.with(|s| s.borrow().clone())
}

pub(crate) fn set_siblings(v: Option<([f32; 4], Vec<[f32; 4]>)>) {
    SIBLINGS.with(|s| *s.borrow_mut() = v);
}

/// The key being told is the page's: the browser does nothing more with it.
pub fn take_key() {
    TAKEN.with(|t| t.set(true));
}

pub(crate) fn key_taken() -> bool {
    TAKEN.with(|t| t.replace(false))
}

thread_local! {
    static SHOW: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The element with this id is scrolled to the middle once the page is built, as
/// scrollIntoView({ block: 'center' }).
pub fn show_soon(id: &str) {
    SHOW.with(|s| *s.borrow_mut() = Some(id.into()));
}

pub(crate) fn show_asked() -> Option<String> {
    SHOW.with(|s| s.borrow_mut().take())
}

/// What has the focus loses it once the page is done, as element.blur().
pub fn blur_soon() {
    LEAVE.with(|t| t.set(true));
}

pub(crate) fn blur_asked() -> bool {
    LEAVE.with(|t| t.replace(false))
}

/// The clicked element's box (left, top, width, height) and the page's size, in pixels of the page.
pub fn target() -> Option<([f32; 4], [f32; 2])> {
    TARGET.with(|t| t.get())
}

pub(crate) fn set_target(t: Option<([f32; 4], [f32; 2])>) {
    TARGET.with(|c| c.set(t));
}

pub type Handler = Rc<dyn Fn(&Event)>;

/// A picture in vector form, as the page's icons are: a box and its shapes.
#[derive(Clone, Debug)]
pub struct Svg {
    pub view: [f32; 4],
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub path: Path,
    /// As written on the shape; otherwise as the svg element has it.
    pub fill: Option<String>,
    pub stroke: Option<String>,
    pub stroke_width: Option<f32>,
    pub opacity: Option<f32>,
    /// Of its inside alone (fill-opacity).
    pub fill_opacity: Option<f32>,
}

#[derive(Clone, Default)]
pub struct El {
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, String)>,
    /// Inline style, as style="..." has it.
    pub style: Vec<(String, String)>,
    /// For text alone ("#text").
    pub text: Option<String>,
    pub kids: Vec<El>,
    pub checked: bool,
    pub disabled: bool,
    pub svg: Option<Rc<Svg>>,
    pub key: Option<String>,
    pub on_click: Option<Handler>,
    pub on_change: Option<Handler>,
    pub on_input: Option<Handler>,
    pub on_move: Option<Handler>,
    pub on_drag: Option<Handler>,
    pub on_outside: Option<Handler>,
    pub on_edit: Option<Handler>,
    pub on_commit: Option<Handler>,
    pub on_key: Option<Handler>,
    pub on_blur: Option<Handler>,
    pub on_drop: Option<Handler>,
    pub on_files: Option<Handler>,
    pub on_band: Option<Handler>,
    /// What the slider or field holds.
    pub value: Option<f64>,
    pub range: Option<(f64, f64)>,
}

impl std::fmt::Debug for El {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{}", self.tag)?;
        if !self.classes.is_empty() {
            write!(f, " class={:?}", self.classes.join(" "))?;
        }
        if let Some(t) = &self.text {
            write!(f, " {t:?}")?;
        }
        write!(f, ">")?;
        for k in &self.kids {
            write!(f, "{k:?}")?;
        }
        Ok(())
    }
}

pub fn h(tag: &str) -> El {
    El { tag: tag.to_string(), ..Default::default() }
}

pub fn text(t: impl Into<String>) -> El {
    El { tag: "#text".into(), text: Some(t.into()), ..Default::default() }
}

impl El {
    pub fn class(mut self, names: &str) -> Self {
        self.classes.extend(names.split_whitespace().map(str::to_string));
        self
    }

    pub fn class_if(self, name: &str, on: bool) -> Self {
        if on {
            self.class(name)
        } else {
            self
        }
    }

    pub fn id(mut self, id: &str) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn attr(mut self, k: &str, v: impl Into<String>) -> Self {
        self.attrs.push((k.into(), v.into()));
        self
    }

    /// An attribute, only when `on`.
    pub fn attr_if(self, k: &str, v: impl Into<String>, on: bool) -> Self {
        if on { self.attr(k, v) } else { self }
    }

    pub fn var(mut self, k: &str, v: impl Into<String>) -> Self {
        self.style.push((k.into(), v.into()));
        self
    }

    pub fn key(mut self, k: impl Into<String>) -> Self {
        self.key = Some(k.into());
        self
    }

    /// As textContent: the words are all it holds; none, and it holds nothing, as :empty sees.
    pub fn text(mut self, t: impl Into<String>) -> Self {
        let t = t.into();
        self.kids = if t.is_empty() { Vec::new() } else { vec![text(t)] };
        self
    }

    /// As innerHTML, for the small pieces of markup the page writes.
    pub fn html(mut self, markup: &str) -> Self {
        self.kids = parse_html(markup);
        self
    }

    pub fn child(mut self, kid: El) -> Self {
        self.kids.push(kid);
        self
    }

    pub fn child_if(self, kid: Option<El>) -> Self {
        match kid {
            Some(k) => self.child(k),
            None => self,
        }
    }

    pub fn children(mut self, kids: impl IntoIterator<Item = El>) -> Self {
        self.kids.extend(kids);
        self
    }

    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }

    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(move |_| f()));
        self
    }

    pub fn on_change(mut self, f: impl Fn(bool) + 'static) -> Self {
        self.on_change = Some(Rc::new(move |e| {
            if let Event::Change(on) = e {
                f(*on)
            }
        }));
        self
    }

    /// Dragged on, as a pointer it captures: `f` is given where the pointer is and the element's size.
    pub fn on_drag(mut self, f: impl Fn(f32, f32, f32, f32) + 'static) -> Self {
        self.on_drag = Some(Rc::new(move |e| {
            if let Event::Drag(x, y, w, h) = e {
                f(*x, *y, *w, *h)
            }
        }));
        self
    }

    /// Something pressed away from the element, the wheel turned away from it, or the window resized.
    pub fn on_band(mut self, f: impl Fn([f32; 4], &[String], bool) + 'static) -> Self {
        self.on_band = Some(Rc::new(move |e| {
            if let Event::Band(rect, keys, done) = e {
                f(*rect, keys, *done);
            }
        }));
        self
    }

    pub fn on_outside(mut self, f: impl Fn(f32, f32) + 'static) -> Self {
        self.on_outside = Some(Rc::new(move |e| {
            if let Event::Outside(x, y) = e {
                f(*x, *y)
            }
        }));
        self
    }

    /// A field: `f` is given its value each time someone types in it ('input').
    pub fn on_edit(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_edit = Some(Rc::new(move |e| {
            if let Event::Edit(v) = e {
                f(v)
            }
        }));
        self
    }

    /// A field: `f` is given its value when it is left or Enter is pressed, if it changed ('change').
    pub fn on_commit(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_commit = Some(Rc::new(move |e| {
            if let Event::Commit(v) = e {
                f(v)
            }
        }));
        self
    }

    /// A select: `f` is given the value of the option chosen from its list.
    /// Keys pressed while it has the focus: true takes the key, as preventDefault.
    pub fn on_key(mut self, f: impl Fn(u32) -> bool + 'static) -> Self {
        self.on_key = Some(Rc::new(move |e| {
            if let Event::Key(code) = e {
                if f(*code) {
                    take_key();
                }
            }
        }));
        self
    }

    /// The drag on it ended: let go (true) or given up (false).
    pub fn on_drop(mut self, f: impl Fn(bool) + 'static) -> Self {
        self.on_drop = Some(Rc::new(move |e| {
            if let Event::Drop(done) = e {
                f(*done)
            }
        }));
        self
    }

    /// Files dragged from outside over the window, wherever they are, as the webview's
    /// onDragDropEvent: told with where this element is (target) and where each element in
    /// it is (siblings), in pixels of the page.
    pub fn on_files(mut self, f: impl Fn(&Files) + 'static) -> Self {
        self.on_files = Some(Rc::new(move |e| {
            if let Event::Files(what) = e {
                f(what)
            }
        }));
        self
    }

    pub fn on_blur(mut self, f: impl Fn() + 'static) -> Self {
        self.on_blur = Some(Rc::new(move |e| {
            if let Event::Blur = e {
                f()
            }
        }));
        self
    }

    pub fn on_pick(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_change = Some(Rc::new(move |e| {
            if let Event::Pick(v) = e {
                f(v)
            }
        }));
        self
    }

    /// A slider: from `min` to `max`, at `value`; `f` is given each value it is dragged to.
    pub fn slider(mut self, min: f64, max: f64, value: f64, f: impl Fn(f64) + 'static) -> Self {
        self.range = Some((min, max));
        self.value = Some(value);
        self.on_input = Some(Rc::new(move |e| {
            if let Event::Input(v) = e {
                f(*v)
            }
        }));
        self
    }

    pub fn hidden_if(self, hidden: bool) -> Self {
        if hidden {
            self.attr("hidden", "")
        } else {
            self
        }
    }

    pub fn get(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
}

/// Elements and text from a piece of markup: tags with attributes, words, and
/// svg whose shapes become paths.
pub fn parse_html(markup: &str) -> Vec<El> {
    let mut at = 0;
    parse_nodes(markup, &mut at, None)
}

fn parse_nodes(s: &str, at: &mut usize, until: Option<&str>) -> Vec<El> {
    let mut out = Vec::new();
    while *at < s.len() {
        let rest = &s[*at..];
        if let Some(close) = rest.strip_prefix("</") {
            let end = close.find('>').map_or(s.len(), |e| *at + 2 + e + 1);
            *at = end;
            if until.is_some() {
                return out;
            }
            continue;
        }
        if rest.starts_with('<') {
            let end = rest.find('>').map_or(s.len() - *at, |e| e);
            let inside = &rest[1..end];
            let closed = inside.ends_with('/');
            let inside = inside.trim_end_matches('/');
            let (tag, attrs) = inside.split_once(char::is_whitespace).unwrap_or((inside, ""));
            let attrs = parse_attrs(attrs);
            *at += end + 1;
            let mut el = h(tag);
            for (k, v) in attrs {
                match k.as_str() {
                    "class" => el = el.class(&v),
                    "id" => el.id = Some(v),
                    "style" => {
                        for d in v.split(';') {
                            if let Some((name, value)) = d.split_once(':') {
                                el = el.var(name.trim(), value.trim());
                            }
                        }
                    }
                    _ => el.attrs.push((k, v)),
                }
            }
            if tag == "svg" {
                let start = *at;
                let close = s[start..].find("</svg>").map_or(s.len(), |e| start + e);
                if s[start..close].contains(" class=") {
                    // Shapes the sheet styles by their classes: elements of their own.
                    el.svg = Some(Rc::new(Svg { view: view_box(el.get("viewBox").unwrap_or("0 0 24 24")), shapes: Vec::new() }));
                    el.kids = parse_nodes(&s[..close], at, Some("svg"));
                } else {
                    el.svg = Some(svg_of(el.get("viewBox").unwrap_or("0 0 24 24"), &s[start..close]));
                }
                *at = (close + 6).min(s.len());
            } else if !closed && !matches!(tag, "img" | "br" | "input") {
                el.kids = parse_nodes(s, at, Some(tag));
            }
            out.push(el);
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let words = unescape(&rest[..end]);
            if !words.is_empty() {
                out.push(text(words));
            }
            *at += end;
        }
    }
    out
}

fn parse_attrs(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let name_end = rest.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(rest.len());
        let name = rest[..name_end].to_string();
        rest = rest[name_end..].trim_start();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            let quote = r.chars().next().unwrap_or('"');
            let (value, after) = if quote == '"' || quote == '\'' {
                let body = &r[1..];
                let end = body.find(quote).unwrap_or(body.len());
                (&body[..end], &body[(end + 1).min(body.len())..])
            } else {
                let end = r.find(char::is_whitespace).unwrap_or(r.len());
                (&r[..end], &r[end..])
            };
            out.push((name, unescape(value)));
            rest = after.trim_start();
        } else {
            out.push((name, String::new()));
        }
    }
    out
}

fn unescape(t: &str) -> String {
    t.replace("&nbsp;", "\u{a0}").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

// Icons that were read, by their markup: the page is built again often, its icons are the same.
thread_local! {
    static ICONS: std::cell::RefCell<std::collections::HashMap<(String, String), Rc<Svg>>> = Default::default();
}

/// The icon of this markup, read once.
pub fn svg_of(view: &str, inner: &str) -> Rc<Svg> {
    ICONS.with(|icons| icons.borrow_mut().entry((view.to_string(), inner.to_string())).or_insert_with(|| Rc::new(parse_svg(view, inner))).clone())
}

/// The shapes of an icon: path, rect, circle, ellipse, line, polyline, polygon.
pub fn parse_svg(view: &str, inner: &str) -> Svg {
    let view = view_box(view);
    let mut shapes = Vec::new();
    let mut rest = inner;
    while let Some(open) = rest.find('<') {
        let end = rest[open..].find('>').map_or(rest.len(), |e| open + e);
        let inside = rest[open + 1..end].trim_end_matches('/');
        rest = &rest[(end + 1).min(rest.len())..];
        if inside.starts_with('/') || inside.starts_with('!') {
            continue;
        }
        let (tag, attrs) = inside.split_once(char::is_whitespace).unwrap_or((inside, ""));
        let attrs = parse_attrs(attrs);
        let get = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
        if let Some(path) = shape_path(tag, &get) {
            let opacity = get("opacity").and_then(|o| o.parse().ok());
            shapes.push(Shape { path, fill: get("fill").map(str::to_string), stroke: get("stroke").map(str::to_string), stroke_width: get("stroke-width").and_then(|w| w.parse().ok()), opacity, fill_opacity: get("fill-opacity").and_then(|o| o.parse().ok()) });
        }
    }
    Svg { view, shapes }
}

/// The four numbers of a viewBox.
pub fn view_box(view: &str) -> [f32; 4] {
    let v: Vec<f32> = view.split([' ', ',']).filter_map(|n| n.parse().ok()).collect();
    if v.len() == 4 { [v[0], v[1], v[2], v[3]] } else { [0.0, 0.0, 24.0, 24.0] }
}

/// Whether a tag is a shape of an svg.
pub fn is_shape(tag: &str) -> bool {
    matches!(tag, "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon")
}

/// The outline of a shape, from its attributes.
pub fn shape_path<'a>(tag: &str, get: &dyn Fn(&str) -> Option<&'a str>) -> Option<Path> {
    let num = |k: &str| get(k).and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).unwrap_or(0.0);
    {
        match tag {
            "path" => get("d").and_then(Path::from_svg),
            "rect" => {
                let r = skia_safe::Rect::from_xywh(num("x"), num("y"), num("width"), num("height"));
                let (rx, ry) = (get("rx").map(|_| num("rx")), get("ry").map(|_| num("ry")));
                let (rx, ry) = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                Some(Path::rrect(skia_safe::RRect::new_rect_xy(r, rx, ry), None))
            }
            "circle" => Some(Path::circle((num("cx"), num("cy")), num("r"), None)),
            "ellipse" => Some(Path::oval(skia_safe::Rect::from_xywh(num("cx") - num("rx"), num("cy") - num("ry"), 2.0 * num("rx"), 2.0 * num("ry")), None)),
            "line" => Some(Path::line((num("x1"), num("y1")), (num("x2"), num("y2")))),
            "polyline" | "polygon" => get("points").map(|p| {
                let n: Vec<f32> = p.split([' ', ',']).filter_map(|n| n.parse().ok()).collect();
                let points: Vec<skia_safe::Point> = n.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1]).into()).collect();
                Path::polygon(&points, tag == "polygon", None, None)
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_and_icons_are_read() {
        let kids = parse_html(r#"<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="M3 15.5h18M8 17.8h.01"/></svg><span>كل شيء</span>"#);
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[0].svg.as_ref().unwrap().shapes.len(), 2);
        assert_eq!(kids[1].tag, "span");
        assert_eq!(kids[1].kids[0].text.as_deref(), Some("كل شيء"));
        let b = parse_html("<b>42%</b>");
        assert_eq!(b[0].kids[0].text.as_deref(), Some("42%"));
    }
}
