//! The page's style sheet as it is written: its rules, what each chooses, and
//! what it says. Only what the sheets of Flix Desk use is understood; anything
//! else is kept out, and `Sheet::unknown` tells what that was.
use std::collections::HashMap;

/// One property with its value, still as text: the value can hold var().
#[derive(Clone, Debug)]
pub struct Decl {
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub decls: Vec<Decl>,
    /// Whether the rule holds only while motion is to be less (prefers-reduced-motion).
    pub less_motion: bool,
    /// The largest width of the container that it holds for (@container max-width).
    pub container_max: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct Keyframes {
    /// From 0 to 1, each with what it says.
    pub stops: Vec<(f32, Vec<Decl>)>,
}

#[derive(Clone, Debug)]
pub struct FontFace {
    pub family: String,
    pub src: String,
    pub weight: u16,
    pub italic: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub rules: Vec<Rule>,
    pub keyframes: HashMap<String, Keyframes>,
    pub fonts: Vec<FontFace>,
    /// Selectors that could not be read.
    pub unknown: Vec<String>,
    /// The rules before this one are the browser's own, and lose to any of the page's.
    pub page_from: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
    Next,
    Later,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AttrTest {
    Exists,
    Equals(String),
    /// ^=, $=, *=: begins, ends or has it somewhere.
    Begins(String),
    Ends(String),
    Has(String),
    /// ~=: one of its words; |=: it, or it and a dash.
    Word(String),
    Dash(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pseudo {
    Hover,
    Active,
    Focus,
    FocusVisible,
    FirstChild,
    LastChild,
    /// an+b
    NthChild(i32, i32),
    Empty,
    Checked,
    Disabled,
    Root,
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    /// Each is relative: it begins with a combinator from the element.
    Has(Vec<Selector>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PseudoElement {
    Before,
    After,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, AttrTest)>,
    pub pseudos: Vec<Pseudo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    /// From left to right; the combinator is the one before each part, and
    /// the first part's is only used by relative selectors (inside :has).
    pub parts: Vec<(Combinator, Compound)>,
    pub element: Option<PseudoElement>,
    /// Ids, classes and the like, tags.
    pub specificity: (u16, u16, u16),
}

impl Sheet {
    pub fn parse(text: &str) -> Sheet {
        let mut sheet = Sheet::default();
        let text = strip_comments(text);
        parse_block(&text, &mut sheet, false, None);
        sheet
    }

    /// More rules after these, as a second sheet that the page links.
    pub fn add(&mut self, other: Sheet) {
        self.rules.extend(other.rules);
        self.keyframes.extend(other.keyframes);
        self.fonts.extend(other.fonts);
        self.unknown.extend(other.unknown);
    }
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        rest = rest[at + 2..].find("*/").map_or("", |end| &rest[at + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

/// The part up to the brace that closes the one just opened, and what follows.
fn until_close(text: &str) -> (&str, &str) {
    let (mut depth, mut quote) = (1, None);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '{') => depth += 1,
            (None, '}') => {
                depth -= 1;
                if depth == 0 {
                    return (&text[..i], &text[i + 1..]);
                }
            }
            _ => {}
        }
    }
    (text, "")
}

fn parse_block(mut text: &str, sheet: &mut Sheet, less_motion: bool, container_max: Option<f32>) {
    loop {
        text = text.trim_start();
        if text.is_empty() {
            return;
        }
        let Some(open) = text.find('{') else { return };
        let head = text[..open].trim();
        let (body, rest) = until_close(&text[open + 1..]);
        text = rest;
        if let Some(at) = head.strip_prefix('@') {
            let (name, prelude) = at.split_once(char::is_whitespace).unwrap_or((at, ""));
            match name {
                "font-face" => {
                    let decls = parse_decls(body);
                    let get = |k: &str| decls.iter().find(|d| d.name == k).map(|d| d.value.clone()).unwrap_or_default();
                    let src = get("src");
                    let src = src.split("url(").nth(1).and_then(|s| s.split(')').next()).unwrap_or("").trim_matches(['"', '\'']).to_string();
                    sheet.fonts.push(FontFace { family: get("font-family").trim_matches(['"', '\'']).to_string(), src, weight: get("font-weight").parse().unwrap_or(400), italic: get("font-style") == "italic" });
                }
                "keyframes" => {
                    let mut frames = Keyframes::default();
                    let mut inner = body;
                    loop {
                        inner = inner.trim_start();
                        let Some(open) = inner.find('{') else { break };
                        let at = inner[..open].trim();
                        let (decls, rest) = until_close(&inner[open + 1..]);
                        for one in at.split(',') {
                            let one = one.trim();
                            let t = match one {
                                "from" => 0.0,
                                "to" => 1.0,
                                _ => one.trim_end_matches('%').parse::<f32>().unwrap_or(0.0) / 100.0,
                            };
                            frames.stops.push((t, parse_decls(decls)));
                        }
                        inner = rest;
                    }
                    frames.stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                    sheet.keyframes.insert(prelude.trim().to_string(), frames);
                }
                "media" => parse_block(body, sheet, less_motion || prelude.contains("prefers-reduced-motion"), container_max),
                "container" => {
                    let max = prelude.split("max-width:").nth(1).and_then(|s| s.trim().trim_end_matches(')').trim().trim_end_matches("px").parse().ok());
                    parse_block(body, sheet, less_motion, max.or(container_max));
                }
                _ => {}
            }
            continue;
        }
        let mut selectors = Vec::new();
        for one in split_top(head, ',') {
            match parse_selector(one.trim(), false) {
                Some(s) => selectors.push(s),
                None => sheet.unknown.push(one.trim().to_string()),
            }
        }
        if !selectors.is_empty() {
            sheet.rules.push(Rule { selectors, decls: parse_decls(body), less_motion, container_max });
        }
    }
}

/// Splits at `by`, but not inside parentheses, brackets or quotes.
pub fn split_top(text: &str, by: char) -> Vec<&str> {
    let (mut out, mut depth, mut start, mut quote) = (Vec::new(), 0i32, 0, None);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth -= 1,
            (None, _) if c == by && depth == 0 => {
                out.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

pub fn parse_decls(body: &str) -> Vec<Decl> {
    split_top(body, ';')
        .into_iter()
        .filter_map(|d| {
            let (name, value) = d.split_once(':')?;
            let (name, mut value) = (name.trim().to_ascii_lowercase(), value.trim().to_string());
            let important = value.ends_with("!important");
            if important {
                value = value.trim_end_matches("!important").trim().to_string();
            }
            (!name.is_empty() && !value.is_empty()).then_some(Decl { name, value, important })
        })
        .collect()
}

/// One selector, or with `relative` one that begins with a combinator (inside :has).
pub fn parse_selector(text: &str, relative: bool) -> Option<Selector> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut parts = Vec::new();
    let mut element = None;
    // A part of a control that the browser builds inside it, as the track and
    // the thumb of a slider: an element within it here, with pseudo="...".
    let mut shadow: Option<String> = None;
    let mut combinator = Combinator::Descendant;
    let skip_space = |i: &mut usize| {
        while *i < chars.len() && chars[*i].is_whitespace() {
            *i += 1;
        }
    };
    skip_space(&mut i);
    if relative {
        match chars.get(i) {
            Some('>') => (combinator, i) = (Combinator::Child, i + 1),
            Some('+') => (combinator, i) = (Combinator::Next, i + 1),
            Some('~') => (combinator, i) = (Combinator::Later, i + 1),
            _ => {}
        }
        skip_space(&mut i);
    }
    while i < chars.len() {
        let mut compound = Compound::default();
        let mut any = false;
        loop {
            match chars.get(i) {
                Some('*') => {
                    i += 1;
                    any = true;
                }
                Some('.') => {
                    i += 1;
                    compound.classes.push(ident(&chars, &mut i)?);
                    any = true;
                }
                Some('#') => {
                    i += 1;
                    compound.id = Some(ident(&chars, &mut i)?);
                    any = true;
                }
                Some('[') => {
                    let end = i + chars[i..].iter().position(|&c| c == ']')?;
                    let inner: String = chars[i + 1..end].iter().collect();
                    let test = match inner.split_once('=') {
                        Some((k, v)) => {
                            let v = v.trim().trim_matches(['"', '\'']).to_string();
                            let k = k.trim();
                            match k.chars().last() {
                                Some('^') => (k[..k.len() - 1].trim().to_string(), AttrTest::Begins(v)),
                                Some('$') => (k[..k.len() - 1].trim().to_string(), AttrTest::Ends(v)),
                                Some('*') => (k[..k.len() - 1].trim().to_string(), AttrTest::Has(v)),
                                Some('~') => (k[..k.len() - 1].trim().to_string(), AttrTest::Word(v)),
                                Some('|') => (k[..k.len() - 1].trim().to_string(), AttrTest::Dash(v)),
                                _ => (k.to_string(), AttrTest::Equals(v)),
                            }
                        }
                        None => (inner.trim().to_string(), AttrTest::Exists),
                    };
                    compound.attrs.push(test);
                    i = end + 1;
                    any = true;
                }
                Some(':') if chars.get(i + 1) == Some(&':') => {
                    i += 2;
                    let name = ident(&chars, &mut i)?;
                    match name.as_str() {
                        "before" => element = Some(PseudoElement::Before),
                        "after" => element = Some(PseudoElement::After),
                        "-webkit-slider-container" | "-webkit-slider-runnable-track" | "-webkit-slider-thumb" => shadow = Some(name),
                        _ => return None,
                    }
                    any = true;
                }
                Some(':') => {
                    i += 1;
                    let name = ident(&chars, &mut i)?;
                    let argument = if chars.get(i) == Some(&'(') {
                        let (mut depth, start) = (0, i + 1);
                        while i < chars.len() {
                            match chars[i] {
                                '(' => depth += 1,
                                ')' => {
                                    depth -= 1;
                                    if depth == 0 {
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            i += 1;
                        }
                        let inner: String = chars[start..i].iter().collect();
                        i += 1;
                        Some(inner)
                    } else {
                        None
                    };
                    let list = |rel: bool| -> Option<Vec<Selector>> { split_top(argument.as_deref()?, ',').into_iter().map(|s| parse_selector(s.trim(), rel)).collect() };
                    compound.pseudos.push(match name.as_str() {
                        "hover" => Pseudo::Hover,
                        "active" => Pseudo::Active,
                        "focus" => Pseudo::Focus,
                        "focus-visible" => Pseudo::FocusVisible,
                        "first-child" => Pseudo::FirstChild,
                        "last-child" => Pseudo::LastChild,
                        "empty" => Pseudo::Empty,
                        "checked" => Pseudo::Checked,
                        "disabled" => Pseudo::Disabled,
                        "root" => Pseudo::Root,
                        // The old names of the two that make content.
                        "before" => {
                            element = Some(PseudoElement::Before);
                            continue;
                        }
                        "after" => {
                            element = Some(PseudoElement::After);
                            continue;
                        }
                        "nth-child" => {
                            let a = argument?.replace(' ', "");
                            let (a, b) = match a.split_once('n') {
                                Some((a, b)) => (if a.is_empty() { 1 } else if a == "-" { -1 } else { a.parse().ok()? }, if b.is_empty() { 0 } else { b.parse().ok()? }),
                                None => (0, a.parse().ok()?),
                            };
                            Pseudo::NthChild(a, b)
                        }
                        "not" => Pseudo::Not(list(false)?),
                        "is" | "where" => Pseudo::Is(list(false)?),
                        "has" => Pseudo::Has(list(true)?),
                        _ => return None,
                    });
                    any = true;
                }
                Some(c) if c.is_alphabetic() || *c == '-' || *c == '_' => {
                    compound.tag = Some(ident(&chars, &mut i)?.to_ascii_lowercase());
                    any = true;
                }
                _ => break,
            }
        }
        if !any {
            return None;
        }
        parts.push((combinator, compound));
        if let Some(name) = shadow.take() {
            parts.push((Combinator::Descendant, Compound { attrs: vec![("pseudo".into(), AttrTest::Equals(name))], ..Default::default() }));
        }
        let before = i;
        skip_space(&mut i);
        combinator = match chars.get(i) {
            None => break,
            Some('>') => Combinator::Child,
            Some('+') => Combinator::Next,
            Some('~') => Combinator::Later,
            _ if i > before => Combinator::Descendant,
            _ => return None,
        };
        if combinator != Combinator::Descendant {
            i += 1;
            skip_space(&mut i);
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut s = Selector { parts, element, specificity: (0, 0, 0) };
    s.specificity = specificity(&s);
    Some(s)
}

fn ident(chars: &[char], i: &mut usize) -> Option<String> {
    let start = *i;
    while *i < chars.len() && (chars[*i].is_alphanumeric() || matches!(chars[*i], '-' | '_')) {
        *i += 1;
    }
    (*i > start).then(|| chars[start..*i].iter().collect())
}

fn specificity(s: &Selector) -> (u16, u16, u16) {
    let mut out = (0, 0, s.element.is_some() as u16);
    for (_, c) in &s.parts {
        let add = compound_specificity(c);
        out = (out.0 + add.0, out.1 + add.1, out.2 + add.2);
    }
    out
}

fn compound_specificity(c: &Compound) -> (u16, u16, u16) {
    let mut out = (c.id.is_some() as u16, (c.classes.len() + c.attrs.len()) as u16, c.tag.is_some() as u16);
    for p in &c.pseudos {
        let add = match p {
            Pseudo::Not(l) | Pseudo::Is(l) | Pseudo::Has(l) => l.iter().map(|s| s.specificity).max().unwrap_or_default(),
            _ => (0, 1, 0),
        };
        out = (out.0 + add.0, out.1 + add.1, out.2 + add.2);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_of_the_program_is_read_whole() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../flixrar-ui/src/");
        for file in ["sheet.css"] {
            let sheet = Sheet::parse(&std::fs::read_to_string(format!("{root}{file}")).unwrap());
            assert!(sheet.unknown.iter().all(|s| s.contains("::-webkit") || s.contains("::placeholder")), "{file}: {:?}", sheet.unknown);
            assert!(sheet.rules.len() > 10, "{file}");
        }
    }

    #[test]
    fn selectors_count_as_in_a_browser() {
        let s = |t: &str| parse_selector(t, false).unwrap().specificity;
        assert_eq!(s(".a .b"), (0, 2, 0));
        assert_eq!(s("#x > p.c:hover::after"), (1, 2, 2));
        assert_eq!(s(":is(.a, #b) span"), (1, 0, 1));
        assert_eq!(s(".switch input:checked + i::after"), (0, 2, 3));
        let has = parse_selector(".n:has(> :first-child:empty)", false).unwrap();
        assert!(matches!(&has.parts[0].1.pseudos[0], Pseudo::Has(l) if l[0].parts[0].0 == Combinator::Child));
    }
}
