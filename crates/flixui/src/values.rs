//! What the values of the sheet mean: colors, lengths, gradients, shadows,
//! filters, transforms and times, read from their text after var() is gone.
use crate::css::split_top;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    pub const WHITE: Color = Color { r: 255.0, g: 255.0, b: 255.0, a: 1.0 };

    pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Color { r, g, b, a }
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Color { a: self.a * a, ..self }
    }

    pub fn mix(self, other: Color, t: f32) -> Color {
        // As the browser interpolates: in premultiplied form.
        let (a1, a2) = (self.a, other.a);
        let a = a1 + (a2 - a1) * t;
        if a <= 0.0 {
            return Color::TRANSPARENT;
        }
        let ch = |c1: f32, c2: f32| (c1 * a1 + (c2 * a2 - c1 * a1) * t) / a;
        Color { r: ch(self.r, other.r), g: ch(self.g, other.g), b: ch(self.b, other.b), a }
    }
}

/// A length as it is written, before what it is relative to is known.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Length {
    #[default]
    Auto,
    Px(f32),
    Percent(f32),
    /// Pixels and percent together, from calc().
    Mixed(f32, f32),
    Em(f32),
    /// As wide as what is in it on one line, or broken everywhere, or the first within the room.
    MaxContent,
    MinContent,
    FitContent,
}

impl Length {
    pub fn px(self, of: f32, em: f32) -> f32 {
        match self {
            Length::Auto => 0.0,
            Length::Px(v) => v,
            Length::Percent(p) => of * p / 100.0,
            Length::Mixed(v, p) => v + of * p / 100.0,
            Length::Em(e) => e * em,
            Length::MaxContent | Length::MinContent | Length::FitContent => 0.0,
        }
    }

    pub fn is_auto(self) -> bool {
        self == Length::Auto
    }
}

pub fn parse_length(text: &str) -> Option<Length> {
    let t = text.trim();
    match t {
        "auto" => return Some(Length::Auto),
        "max-content" => return Some(Length::MaxContent),
        "min-content" => return Some(Length::MinContent),
        "fit-content" => return Some(Length::FitContent),
        _ => {}
    }
    if let Some(inner) = t.strip_prefix("calc(").and_then(|s| s.strip_suffix(')')) {
        return calc(inner);
    }
    for name in ["clamp", "min", "max"] {
        if let Some(inner) = t.strip_prefix(name).and_then(|s| s.strip_prefix('(')).and_then(|s| s.strip_suffix(')')) {
            return pick(name, inner);
        }
    }
    if let Some(v) = t.strip_suffix("px") {
        return v.trim().parse().ok().map(Length::Px);
    }
    if let Some(v) = t.strip_suffix('%') {
        return v.trim().parse().ok().map(Length::Percent);
    }
    if let Some(v) = t.strip_suffix("rem") {
        return v.trim().parse::<f32>().ok().map(|v| Length::Px(v * 15.0));
    }
    if let Some(v) = t.strip_suffix("em") {
        return v.trim().parse().ok().map(Length::Em);
    }
    t.parse::<f32>().ok().filter(|v| *v == 0.0).map(Length::Px)
}

/// A number, or pixels and percent together, while calc() is worked out.
#[derive(Clone, Copy)]
enum Quantity {
    Number(f32),
    Length(f32, f32),
}

fn quantity(word: &str) -> Option<Quantity> {
    let w = word.trim();
    if let Some(inner) = w.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return sum(inner);
    }
    if let Some(inner) = w.strip_prefix("calc(").and_then(|s| s.strip_suffix(')')) {
        return sum(inner);
    }
    if let Ok(n) = w.parse::<f32>() {
        return Some(Quantity::Number(n));
    }
    match parse_length(w)? {
        Length::Px(v) => Some(Quantity::Length(v, 0.0)),
        Length::Percent(p) => Some(Quantity::Length(0.0, p)),
        Length::Mixed(v, p) => Some(Quantity::Length(v, p)),
        _ => None,
    }
}

/// Sums of products, with + and - between terms and * and / within them.
fn sum(text: &str) -> Option<Quantity> {
    use Quantity::*;
    let mut words = Vec::new();
    for w in split_top(text, ' ').into_iter().filter(|w| !w.is_empty()) {
        if w == "*" || w == "/" || w == "+" || w == "-" {
            words.push(w);
            continue;
        }
        let parts = split_top(w, '*');
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                words.push("*");
            }
            if !part.is_empty() {
                words.push(part);
            }
        }
    }
    let add = |a: Option<Quantity>, b: Quantity, sign: f32| -> Option<Quantity> {
        Some(match (a, b) {
            (None, Number(n)) => Number(sign * n),
            (None, Length(v, p)) => Length(sign * v, sign * p),
            (Some(Number(x)), Number(n)) => Number(x + sign * n),
            (Some(Length(v, p)), Length(w, q)) => Length(v + sign * w, p + sign * q),
            (Some(Length(v, p)), Number(n)) if n == 0.0 => Length(v, p),
            (Some(Number(x)), Length(w, q)) if x == 0.0 => Length(sign * w, sign * q),
            _ => return None,
        })
    };
    let (mut total, mut term, mut sign, mut op) = (None, None::<Quantity>, 1.0, None);
    for w in words {
        match w {
            "+" | "-" => {
                total = add(total, term.take()?, sign)?.into();
                sign = if w == "+" { 1.0 } else { -1.0 };
            }
            "*" | "/" => op = Some(w),
            _ => {
                let q = quantity(w)?;
                term = Some(match (term, op.take()) {
                    (None, None) => q,
                    (Some(Number(a)), Some("*")) => match q {
                        Number(b) => Number(a * b),
                        Length(v, p) => Length(a * v, a * p),
                    },
                    (Some(Length(v, p)), Some("*")) => match q {
                        Number(b) => Length(v * b, p * b),
                        Length(..) => return None,
                    },
                    (Some(a), Some("/")) => match (a, q) {
                        (Number(a), Number(b)) if b != 0.0 => Number(a / b),
                        (Length(v, p), Number(b)) if b != 0.0 => Length(v / b, p / b),
                        _ => return None,
                    },
                    _ => return None,
                });
            }
        }
    }
    add(total, term?, sign)
}

fn length_of(q: Quantity) -> Option<Length> {
    match q {
        Quantity::Length(px, pc) => Some(if pc == 0.0 { Length::Px(px) } else if px == 0.0 { Length::Percent(pc) } else { Length::Mixed(px, pc) }),
        Quantity::Number(n) if n == 0.0 => Some(Length::Px(0.0)),
        Quantity::Number(_) => None,
    }
}

/// Sums of pixels and percent, and products with plain numbers.
fn calc(text: &str) -> Option<Length> {
    length_of(sum(text)?)
}

/// clamp(), min() and max(), worked out when the lengths are of one kind (zero goes with either);
/// otherwise the preferred value (clamp) or the first one.
fn pick(name: &str, inner: &str) -> Option<Length> {
    let args: Vec<Length> = split_top(inner, ',').into_iter().map(|a| parse_length(a.trim())).collect::<Option<_>>()?;
    let kind = |l: &Length| match *l {
        Length::Px(v) if v == 0.0 => Some(0),
        Length::Px(_) => Some(1),
        Length::Percent(p) if p == 0.0 => Some(0),
        Length::Percent(_) => Some(2),
        _ => None,
    };
    let kinds: Option<Vec<u8>> = args.iter().map(kind).collect();
    let fallback = if name == "clamp" { args.get(1).copied() } else { args.first().copied() };
    let Some(kinds) = kinds else { return fallback };
    let one = kinds.iter().copied().filter(|k| *k != 0).max().unwrap_or(1);
    if kinds.iter().any(|k| *k != 0 && *k != one) {
        return fallback;
    }
    let n: Vec<f32> = args.iter().map(|l| match *l {
        Length::Px(v) | Length::Percent(v) => v,
        _ => 0.0,
    }).collect();
    let v = match (name, n.as_slice()) {
        ("clamp", [lo, mid, hi]) => mid.max(*lo).min(*hi),
        ("min", list) if !list.is_empty() => list.iter().copied().fold(f32::INFINITY, f32::min),
        ("max", list) if !list.is_empty() => list.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        _ => return fallback,
    };
    Some(if one == 2 { Length::Percent(v) } else { Length::Px(v) })
}

pub fn parse_number(text: &str) -> Option<f32> {
    let t = text.trim();
    match t.strip_suffix('%') {
        Some(p) => p.parse::<f32>().ok().map(|p| p / 100.0),
        None => t.parse().ok(),
    }
}

/// In degrees.
pub fn parse_angle(text: &str) -> Option<f32> {
    let t = text.trim();
    if let Some(v) = t.strip_suffix("deg") {
        return v.parse().ok();
    }
    if let Some(v) = t.strip_suffix("turn") {
        return v.parse::<f32>().ok().map(|v| v * 360.0);
    }
    if let Some(v) = t.strip_suffix("rad") {
        return v.parse::<f32>().ok().map(f32::to_degrees);
    }
    (t == "0").then_some(0.0)
}

/// In seconds.
pub fn parse_time(text: &str) -> Option<f32> {
    let t = text.trim();
    if let Some(v) = t.strip_suffix("ms") {
        return v.parse::<f32>().ok().map(|v| v / 1000.0);
    }
    t.strip_suffix('s').and_then(|v| v.parse().ok())
}

pub fn parse_color(text: &str, current: Color) -> Option<Color> {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    match lower.as_str() {
        "transparent" => return Some(Color::TRANSPARENT),
        "currentcolor" => return Some(current),
        "white" => return Some(Color::WHITE),
        "black" => return Some(Color::BLACK),
        "red" => return Some(Color::rgba(255.0, 0.0, 0.0, 1.0)),
        "darkgray" | "darkgrey" => return Some(Color::rgba(169.0, 169.0, 169.0, 1.0)),
        "gray" | "grey" => return Some(Color::rgba(128.0, 128.0, 128.0, 1.0)),
        _ => {}
    }
    if let Some(hex) = t.strip_prefix('#') {
        let d: Vec<f32> = hex.chars().map(|c| c.to_digit(16).map(|d| d as f32)).collect::<Option<_>>()?;
        return Some(match d.len() {
            3 => Color::rgba(d[0] * 17.0, d[1] * 17.0, d[2] * 17.0, 1.0),
            4 => Color::rgba(d[0] * 17.0, d[1] * 17.0, d[2] * 17.0, d[3] * 17.0 / 255.0),
            6 => Color::rgba(d[0] * 16.0 + d[1], d[2] * 16.0 + d[3], d[4] * 16.0 + d[5], 1.0),
            8 => Color::rgba(d[0] * 16.0 + d[1], d[2] * 16.0 + d[3], d[4] * 16.0 + d[5], (d[6] * 16.0 + d[7]) / 255.0),
            _ => return None,
        });
    }
    let (name, inner) = t.split_once('(')?;
    let inner = inner.strip_suffix(')')?;
    match name.trim() {
        "rgb" | "rgba" => {
            let (channels, alpha) = match inner.split_once('/') {
                Some((c, a)) => (c, Some(a)),
                None => (inner, None),
            };
            let parts: Vec<&str> = channels.split([',', ' ']).filter(|p| !p.is_empty()).collect();
            let channel = |p: &str| -> Option<f32> { if let Some(v) = p.strip_suffix('%') { v.parse::<f32>().ok().map(|v| v * 2.55) } else { p.parse().ok() } };
            let (r, g, b) = (channel(parts.first()?)?, channel(parts.get(1)?)?, channel(parts.get(2)?)?);
            let a = match alpha.or(parts.get(3).copied()) {
                Some(a) => parse_number(a)?,
                None => 1.0,
            };
            Some(Color::rgba(r, g, b, a.clamp(0.0, 1.0)))
        }
        "color-mix" => {
            // color-mix(in srgb, A p%, B q%)
            let parts = split_top(inner, ',');
            if parts.len() != 3 {
                return None;
            }
            let side = |s: &str| -> Option<(Color, Option<f32>)> {
                let words = split_top(s.trim(), ' ');
                let (mut color, mut amount) = (None, None);
                for w in words.into_iter().filter(|w| !w.is_empty()) {
                    if w.ends_with('%') && parse_number(w).is_some() {
                        amount = parse_number(w);
                    } else {
                        color = parse_color(w, current);
                    }
                }
                Some((color?, amount))
            };
            let ((a, pa), (b, pb)) = (side(parts[1])?, side(parts[2])?);
            let (pa, pb) = match (pa, pb) {
                (Some(x), Some(y)) => (x, y),
                (Some(x), None) => (x, 1.0 - x),
                (None, Some(y)) => (1.0 - y, y),
                (None, None) => (0.5, 0.5),
            };
            let total = pa + pb;
            let mut out = a.mix(b, pb / total);
            if total < 1.0 {
                out.a *= total;
            }
            Some(out)
        }
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub color: Color,
    /// Along the line: a length or a percent, or left to be spread out.
    pub at: Option<Length>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RadialSize {
    /// Radii along x and y.
    Explicit(Length, Length),
    FarthestCorner,
    ClosestSide,
    FarthestSide,
    ClosestCorner,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Image {
    /// The angle in degrees: 180 goes down.
    Linear { angle: f32, stops: Vec<Stop>, repeating: bool },
    Radial { circle: bool, size: RadialSize, at: (Length, Length), stops: Vec<Stop>, repeating: bool },
    Conic { from: f32, at: (Length, Length), stops: Vec<Stop>, repeating: bool },
    Url(String),
}

/// One layer of a background or of a mask.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub image: Image,
    /// Where the layer is drawn: the content box, the padding box or the border box.
    pub clip: BoxKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BoxKind {
    #[default]
    Border,
    Padding,
    Content,
    Text,
}

/// Layers from the top one down, and the color under all of them.
pub fn parse_background(text: &str, current: Color) -> (Vec<Layer>, Option<Color>) {
    let (mut layers, mut color) = (Vec::new(), None);
    if text.trim() == "none" {
        return (layers, color);
    }
    for part in split_top(text, ',') {
        let part = part.trim();
        let mut clip = BoxKind::Border;
        let mut image = None;
        for word in split_top(part, ' ').into_iter().filter(|w| !w.is_empty()) {
            match word {
                "content-box" => clip = BoxKind::Content,
                "padding-box" => clip = BoxKind::Padding,
                "border-box" => clip = BoxKind::Border,
                "no-repeat" | "center" | "repeat" => {}
                _ => {
                    if let Some(i) = parse_image(word, current) {
                        image = Some(i);
                    } else if let Some(c) = parse_color(word, current) {
                        color = Some(c);
                    }
                }
            }
        }
        if let Some(image) = image {
            layers.push(Layer { image, clip });
        }
    }
    (layers, color)
}

pub fn parse_image(text: &str, current: Color) -> Option<Image> {
    let (name, inner) = text.trim().split_once('(')?;
    let inner = inner.strip_suffix(')')?;
    let repeating = name.starts_with("repeating-");
    let name = name.trim_start_matches("repeating-");
    let mut args = split_top(inner, ',').into_iter().map(str::trim).collect::<Vec<_>>();
    match name {
        "url" => Some(Image::Url(inner.trim().trim_matches(['"', '\'']).to_string())),
        "linear-gradient" => {
            let mut angle = 180.0;
            if let Some(first) = args.first() {
                if let Some(a) = parse_angle(first) {
                    angle = a;
                    args.remove(0);
                } else if let Some(side) = first.strip_prefix("to ") {
                    angle = match side.trim() {
                        "top" => 0.0,
                        "right" => 90.0,
                        "bottom" => 180.0,
                        "left" => 270.0,
                        "top right" | "right top" => 45.0,
                        "bottom right" | "right bottom" => 135.0,
                        "bottom left" | "left bottom" => 225.0,
                        "top left" | "left top" => 315.0,
                        _ => return None,
                    };
                    args.remove(0);
                }
            }
            Some(Image::Linear { angle, stops: stops(&args, current)?, repeating })
        }
        "radial-gradient" => {
            let (mut circle, mut size, mut at) = (false, RadialSize::FarthestCorner, (Length::Percent(50.0), Length::Percent(50.0)));
            if let Some(first) = args.first().copied() {
                if parse_color(split_top(first, ' ')[0], current).is_none() {
                    let (shape, position) = match first.split_once(" at ") {
                        Some((s, p)) => (s.trim(), Some(p.trim())),
                        None if first.starts_with("at ") => ("", Some(first[3..].trim())),
                        None => (first, None),
                    };
                    let mut radii = Vec::new();
                    for w in shape.split_whitespace() {
                        match w {
                            "circle" => circle = true,
                            "ellipse" => {}
                            "closest-side" => size = RadialSize::ClosestSide,
                            "farthest-side" => size = RadialSize::FarthestSide,
                            "closest-corner" => size = RadialSize::ClosestCorner,
                            "farthest-corner" => size = RadialSize::FarthestCorner,
                            _ => radii.push(parse_length(w)?),
                        }
                    }
                    match radii[..] {
                        [r] => {
                            circle = true;
                            size = RadialSize::Explicit(r, r);
                        }
                        [x, y] => size = RadialSize::Explicit(x, y),
                        _ => {}
                    }
                    if let Some(p) = position {
                        at = parse_position(p)?;
                    }
                    args.remove(0);
                }
            }
            Some(Image::Radial { circle, size, at, stops: stops(&args, current)?, repeating })
        }
        "conic-gradient" => {
            let (mut from, mut at) = (0.0, (Length::Percent(50.0), Length::Percent(50.0)));
            if let Some(first) = args.first().copied() {
                if first.starts_with("from ") || first.starts_with("at ") {
                    let (f, p) = match first.split_once("at ") {
                        Some((f, p)) => (f, Some(p)),
                        None => (first, None),
                    };
                    if let Some(a) = f.trim().strip_prefix("from ") {
                        from = parse_angle(a)?;
                    }
                    if let Some(p) = p {
                        at = parse_position(p)?;
                    }
                    args.remove(0);
                }
            }
            Some(Image::Conic { from, at, stops: stops(&args, current)?, repeating })
        }
        _ => None,
    }
}

/// x and y of "85% -10%", "center", "left top" and the like.
pub fn parse_position(text: &str) -> Option<(Length, Length)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let key = |w: &str| match w {
        "left" | "top" => Some(Length::Percent(0.0)),
        "center" => Some(Length::Percent(50.0)),
        "right" | "bottom" => Some(Length::Percent(100.0)),
        _ => parse_length(w),
    };
    match words[..] {
        [one] => {
            let v = key(one)?;
            Some(if matches!(one, "top" | "bottom") { (Length::Percent(50.0), v) } else { (v, Length::Percent(50.0)) })
        }
        [a, b] => {
            if matches!(a, "top" | "bottom") || matches!(b, "left" | "right") {
                Some((key(b)?, key(a)?))
            } else {
                Some((key(a)?, key(b)?))
            }
        }
        _ => None,
    }
}

/// Stops; a color with two places stands for two stops.
fn stops(args: &[&str], current: Color) -> Option<Vec<Stop>> {
    let mut out = Vec::new();
    for arg in args {
        let words: Vec<&str> = split_top(arg, ' ').into_iter().filter(|w| !w.is_empty()).collect();
        let color = parse_color(words.first()?, current)?;
        let places: Vec<Length> = words[1..].iter().map(|w| parse_length(w).or_else(|| parse_angle(w).map(|d| Length::Percent(d / 3.6)))).collect::<Option<_>>()?;
        match places[..] {
            [] => out.push(Stop { color, at: None }),
            [a] => out.push(Stop { color, at: Some(a) }),
            [a, b] => {
                out.push(Stop { color, at: Some(a) });
                out.push(Stop { color, at: Some(b) });
            }
            _ => return None,
        }
    }
    (out.len() >= 1).then_some(out)
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Shadow {
    pub inset: bool,
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

pub fn parse_shadows(text: &str, current: Color, em: f32) -> Option<Vec<Shadow>> {
    if text.trim() == "none" {
        return Some(Vec::new());
    }
    split_top(text, ',').into_iter().map(|one| parse_shadow(one, current, em)).collect()
}

pub fn parse_shadow(text: &str, current: Color, em: f32) -> Option<Shadow> {
    let mut s = Shadow { color: current, ..Default::default() };
    let mut numbers = Vec::new();
    for w in split_top(text.trim(), ' ').into_iter().filter(|w| !w.is_empty()) {
        if w == "inset" {
            s.inset = true;
        } else if let Some(Length::Px(v)) = parse_length(w) {
            numbers.push(v);
        } else if let Some(Length::Em(v)) = parse_length(w) {
            numbers.push(v * em);
        } else {
            s.color = parse_color(w, current)?;
        }
    }
    let n = |i: usize| numbers.get(i).copied().unwrap_or(0.0);
    (s.x, s.y, s.blur, s.spread) = (n(0), n(1), n(2), n(3));
    (numbers.len() >= 2).then_some(s)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    DropShadow(Shadow),
    HueRotate(f32),
    Saturate(f32),
    Brightness(f32),
    Grayscale(f32),
    Opacity(f32),
    Blur(f32),
}

pub fn parse_filters(text: &str, current: Color) -> Option<Vec<Filter>> {
    if text.trim() == "none" {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for f in split_top(text.trim(), ' ').into_iter().filter(|w| !w.is_empty()) {
        let (name, inner) = f.split_once('(')?;
        let inner = inner.strip_suffix(')')?;
        out.push(match name {
            "drop-shadow" => Filter::DropShadow(parse_shadow(inner, current, 16.0)?),
            "hue-rotate" => Filter::HueRotate(parse_angle(inner)?),
            "saturate" => Filter::Saturate(parse_number(inner)?),
            "brightness" => Filter::Brightness(parse_number(inner)?),
            "grayscale" => Filter::Grayscale(parse_number(inner)?),
            "opacity" => Filter::Opacity(parse_number(inner)?),
            "blur" => Filter::Blur(parse_length(inner)?.px(0.0, 0.0)),
            _ => return None,
        });
    }
    Some(out)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Transform {
    Translate(Length, Length),
    Scale(f32, f32),
    Rotate(f32),
}

pub fn parse_transforms(text: &str) -> Option<Vec<Transform>> {
    if text.trim() == "none" {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for f in split_top(text.trim(), ' ').into_iter().filter(|w| !w.is_empty()) {
        let (name, inner) = f.split_once('(')?;
        let args: Vec<&str> = split_top(inner.strip_suffix(')')?, ',').into_iter().map(str::trim).collect();
        out.push(match name {
            "translate" => Transform::Translate(parse_length(args[0])?, args.get(1).map_or(Some(Length::Px(0.0)), |a| parse_length(a))?),
            "translateX" => Transform::Translate(parse_length(args[0])?, Length::Px(0.0)),
            "translateY" => Transform::Translate(Length::Px(0.0), parse_length(args[0])?),
            "scale" => {
                let x = parse_number(args[0])?;
                Transform::Scale(x, args.get(1).map_or(Some(x), |a| parse_number(a))?)
            }
            "scaleX" => Transform::Scale(parse_number(args[0])?, 1.0),
            "scaleY" => Transform::Scale(1.0, parse_number(args[0])?),
            "rotate" => Transform::Rotate(parse_angle(args[0])?),
            _ => return None,
        });
    }
    Some(out)
}

/// How a change goes over time: a cubic Bézier from 0,0 to 1,1, or steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Bezier(f32, f32, f32, f32),
    Linear,
}

impl Easing {
    pub const EASE: Easing = Easing::Bezier(0.25, 0.1, 0.25, 1.0);

    pub fn parse(text: &str) -> Option<Easing> {
        Some(match text.trim() {
            "ease" => Easing::EASE,
            "linear" => Easing::Linear,
            "ease-in" => Easing::Bezier(0.42, 0.0, 1.0, 1.0),
            "ease-out" => Easing::Bezier(0.0, 0.0, 0.58, 1.0),
            "ease-in-out" => Easing::Bezier(0.42, 0.0, 0.58, 1.0),
            t => {
                let inner = t.strip_prefix("cubic-bezier(")?.strip_suffix(')')?;
                let n: Vec<f32> = inner.split(',').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
                Easing::Bezier(*n.first()?, *n.get(1)?, *n.get(2)?, *n.get(3)?)
            }
        })
    }

    /// Where it is at this part of the time.
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::Bezier(x1, y1, x2, y2) => {
                let curve = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s) * (1.0 - s) + 3.0 * b * s * s * (1.0 - s) + s * s * s;
                // The s at which x is t, by halving.
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                for _ in 0..24 {
                    let mid = (lo + hi) / 2.0;
                    if curve(x1, x2, mid) < t {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                curve(y1, y2, (lo + hi) / 2.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_read_as_the_browser_reads_them() {
        let c = |t: &str| parse_color(t, Color::BLACK).unwrap();
        assert_eq!(c("#ff7a00"), Color::rgba(255.0, 122.0, 0.0, 1.0));
        assert_eq!(c("rgb(47 125 246 / .13)"), Color::rgba(47.0, 125.0, 246.0, 0.13));
        assert_eq!(c("rgba(255,255,255,.06)"), Color::rgba(255.0, 255.0, 255.0, 0.06));
        let mixed = c("color-mix(in srgb, #ff0000 70%, #000)");
        assert!((mixed.r - 178.5).abs() < 0.01 && mixed.g == 0.0 && mixed.a == 1.0);
    }

    #[test]
    fn gradients_keep_their_stops_and_places() {
        let (layers, color) = parse_background("linear-gradient(180deg, rgba(255,255,255,.04), rgba(255,255,255,.01)), #12151d", Color::BLACK);
        assert_eq!(layers.len(), 1);
        assert_eq!(color, Some(Color::rgba(18.0, 21.0, 29.0, 1.0)));
        let Image::Radial { size, at, .. } = parse_image("radial-gradient(900px 500px at 85% -10%, rgb(47 125 246 / .13), transparent 60%)", Color::BLACK).unwrap() else { panic!() };
        assert_eq!(size, RadialSize::Explicit(Length::Px(900.0), Length::Px(500.0)));
        assert_eq!(at, (Length::Percent(85.0), Length::Percent(-10.0)));
        let (mask, _) = parse_background("linear-gradient(#000 0 0) content-box, linear-gradient(#000 0 0)", Color::BLACK);
        assert_eq!(mask[0].clip, BoxKind::Content);
        let Image::Linear { stops, .. } = &mask[1].image else { panic!() };
        assert_eq!(stops.len(), 2);
    }

    #[test]
    fn shadows_and_times() {
        let s = parse_shadows("inset 0 1px 0 rgba(255,255,255,.07), 0 8px 24px rgba(0,0,0,.18)", Color::BLACK, 16.0).unwrap();
        assert!(s[0].inset && s[1].blur == 24.0 && s[1].y == 8.0);
        assert_eq!(parse_time(".25s"), Some(0.25));
        assert!((Easing::EASE.at(0.5) - 0.8024).abs() < 0.01);
        assert_eq!(parse_length("calc(36px + 14px)"), Some(Length::Px(50.0)));
    }
}
