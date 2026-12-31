//! The page: built anew from the state after anything happens.
use crate::browse::Kind;
use crate::i18n::{Language, trf_os};
use crate::rows::{self, Row};
use crate::shortcuts::Where;
use crate::state::{self, App, Doing, Folder, Job, New, Peek, Place, Sheet, Sort, State, Tab, Theme, View, PAGE, REPO, SITE, size};
use crate::{file_types, settings};
pub use crate::state::VERSION;
use crate::work::Doubt;
use flixrar_core::{ArchiveFormat, CompressionLevel, ExtractTarget, NameEncoding};
use flixui::dom::{h, El, Files};
use flixui::host;
use std::rc::Rc;

pub const OPEN: &str = r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#;
pub const PLUS: &str = r#"<path d="M12 5v14M5 12h14"/>"#;
const BOLT: &str = r#"<path d="M13 3 5 14h6l-1 7 8-11h-6z"/>"#;
pub const CHECK: &str = r#"<path d="m5 12.5 4.5 4.5L19 7.5"/>"#;
pub const CROSS: &str = r#"<path d="M6 6l12 12M18 6 6 18"/>"#;
const GEAR: &str = r#"<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9 7 7M17 17l2.100 2.100M4.9 19.100 7 17M17 7l2.100-2.100"/>"#;
const INFO: &str = r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/>"#;
const UP: &str = r#"<path d="M12 19V5M6 11l6-6 6 6"/>"#;
pub const FILE: &str = r#"<path d="M7 3h7l5 5v11a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM14 3v5h5"/>"#;
const GLOBE: &str = r#"<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18"/>"#;
const CODE: &str = "<path d=\"M8 6l-6 6 6 6M16 6l6 6-6 6\"/>";
const SUN: &str = r#"<circle cx="12" cy="12" r="4"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2"/>"#;
pub const MENU: &str = r#"<path d="M5 6h14M5 12h14M5 18h9"/>"#;
pub const BOX: &str = r#"<path d="M4 8h16v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2zM3 4h18v4H3zM10 12h4"/>"#;
const EYE: &str = r#"<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>"#;
const EYE_OFF: &str = r#"<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12zM4 4l16 16"/><circle cx="12" cy="12" r="3"/>"#;
const CLOCK: &str = r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.500 2"/>"#;
pub const MIN: &str = r#"<path d="M5 12h14"/>"#;
const MAX: &str = r#"<rect x="5" y="5" width="14" height="14" rx="2"/>"#;
const PEN: &str = r#"<path d="M4 20h4L19 9l-4-4L4 16zM13 7l4 4"/>"#;
const TRASH: &str = r#"<path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5"/>"#;
const SWAP: &str = r#"<path d="M4 8h14M14 4l4 4-4 4M20 16H6M10 12l-4 4 4 4"/>"#;
const LOCK: &str = r#"<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>"#;
const HOME: &str = r#"<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M12 16v4M8 20h8"/>"#;
const DRIVE: &str = r#"<rect x="3" y="7" width="18" height="10" rx="2"/><path d="M7 12h5M17 12h.01"/>"#;
const PICTURE: &str = r#"<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="10" r="1.6"/><path d="m4 18 5-4 3 2 4-4 4 4"/>"#;
const LEFT: &str = r#"<path d="M19 12H5M11 6l-6 6 6 6"/>"#;
const RIGHT: &str = r#"<path d="M5 12h14M13 6l6 6-6 6"/>"#;
const AGAIN: &str = r#"<path d="M20 11a8 8 0 1 0-2.300 6.300M20 5v6h-6"/>"#;

/// Sizes of the parts a new archive can be split into.
const SPLITS: [&str; 6] = ["", "10M", "100M", "700M", "2G", "4G"];
const FORMATS: [(ArchiveFormat, &str); 6] = [
    (ArchiveFormat::Zip, "ZIP"),
    (ArchiveFormat::SevenZ, "7Z"),
    (ArchiveFormat::Rar, "RAR"),
    (ArchiveFormat::TarGz, "TAR.GZ"),
    (ArchiveFormat::Tar, "TAR"),
    (ArchiveFormat::TarZst, "TAR.ZST"),
];

pub fn div(class: &str) -> El {
    h("div").class(class)
}

pub fn words(tag: &str, class: &str, text: impl Into<String>) -> El {
    h(tag).class(class).text(text)
}

pub fn icon(paths: &str) -> El {
    h("i").class("ic").html(&format!(r#"<svg viewBox="0 0 24 24">{paths}</svg>"#))
}

pub fn img(src: &str) -> El {
    h("img").attr("src", src)
}

fn l(s: &State, en: &'static str, ar: &'static str) -> String {
    state::l(s.lang, en, ar).to_owned()
}

/// A text field: what it holds is the words of its inner editor, as a browser builds it.
fn field(class: &str, kind: &str, value: &str, placeholder: &str) -> El {
    let inner = if value.is_empty() {
        h("div").attr("pseudo", "-webkit-input-placeholder").text(placeholder)
    } else {
        flixui::dom::text(value)
    };
    h("input")
        .class(class)
        .attr("type", kind)
        .attr("placeholder", placeholder)
        .child(h("div").attr("pseudo", "-internal-inner-editor").child(inner))
}

fn button(app: &Rc<App>, label: String, class: &str, f: impl Fn(&Rc<App>) + 'static) -> El {
    let app = app.clone();
    div("btn").class(class).attr("tabindex", "0").text(label).on_click(move || f(&app))
}

pub fn page(app: &Rc<App>) -> El {
    app.receive();
    let s = app.st.borrow();
    let body = h("body").class(if s.dark() { "dark" } else { "light" }).class_if("rtl", s.rtl());
    if s.quick.is_some() {
        return body.child(quick(app, &s));
    }
    let files = {
        let a = app.clone();
        move |what: &Files| match what {
            Files::Over(..) => a.over(true),
            Files::Leave => a.over(false),
            Files::Drop(paths, ..) => a.dropped(paths.clone()),
        }
    };
    let main = div("main").child(title_bar(&s, true)).child(match s.view {
        View::Files if s.viewer.is_some() => viewer(app, &s),
        View::Files => files_view(app, &s),
        View::Settings => settings_view(app, &s),
        View::About => about_view(app, &s),
    });
    let over = s.over.then(|| {
        div("veil drop").child(div("target").child(icon(PLUS)).child(words("b", "", l(&s, "Let go to open the archive, or to compress the files", "أفلت لفتح الأرشيف، أو لضغط الملفات"))))
    });
    body.on_files(files)
        .child(div("app").child(sidebar(app, &s)).child(main))
        .child_if(sheet(app, &s).map(|card| div("veil").attr("aria-modal", "true").child(bar(String::new(), true).class("over")).child(card)))
        .child_if(over)
}

fn title_bar(s: &State, sizes: bool) -> El {
    let title = match s.view {
        _ if !sizes => "FlixRAR".to_owned(),
        View::Files => String::new(),
        View::Settings => s.t("Settings"),
        View::About => l(s, "About", "حول"),
    };
    bar(title, sizes)
}

/// The buttons of the window. A sheet has them over it too, so the window can always be put away.
fn bar(title: String, sizes: bool) -> El {
    let cap = |paths: &str, class: &str, f: fn()| div("cap").class(class).child(icon(paths)).on_click(f);
    div("bar")
        .child(words("div", "bar-title", title).attr("data-tauri-drag-region", ""))
        .child(cap(MIN, "", host::minimize))
        .child_if(sizes.then(|| cap(MAX, "", host::toggle_maximize)))
        .child(cap(CROSS, "x", host::close))
}

fn sidebar(app: &Rc<App>, s: &State) -> El {
    let ready = s.archive().is_some();
    let nav = |paths: &str, label: String, on: bool, live: bool, f: fn(&Rc<App>)| {
        let a = app.clone();
        let item = div("nav").class_if("on", on).class_if("off", !live).child(icon(paths)).child(words("span", "", label));
        if live { item.on_click(move || f(&a)) } else { item }
    };
    let files = s.view == View::Files;
    div("side")
        .attr("data-tauri-drag-region", "")
        .child(div("brand").attr("data-tauri-drag-region", "").child(img("logo")).child(words("span", "word", "FLIXRAR")))
        .child(nav(HOME, l(s, "This PC", "هذا الجهاز"), files && s.listing.is_none(), true, |a| a.go(Place::Computer, true)))
        .child(nav(OPEN, s.t("Open"), false, true, |a| a.open()))
        .child(nav(PLUS, l(s, "Compress", "ضغط ملفات"), false, true, |a| a.add()))
        .child(div("sep"))
        .child(nav(BOLT, s.t("Smart Extract"), false, ready, |a| a.smart_extract()))
        .child(nav(CHECK, s.t("Test"), false, ready, |a| a.test()))
        .child(nav(CROSS, s.t("Close Archive"), false, s.listing.is_some(), |a| a.close_archive()))
        .child(div("grow").attr("data-tauri-drag-region", ""))
        .child(nav(GEAR, s.t("Settings"), s.view == View::Settings, true, |a| a.show_settings()))
        .child(nav(INFO, l(s, "About", "حول"), s.view == View::About, true, |a| a.act(|s| s.view = View::About)))
        .child(div("foot").child(words("span", "word", "FLIX")).child(words("span", "", VERSION)))
}

fn banner(app: &Rc<App>, s: &State) -> Option<El> {
    let info = s.update.as_ref().filter(|u| u.update_available)?;
    let share = match (s.downloading, info.installer_size) {
        _ if s.installing => 1.0,
        (Some(done), Some(size)) if size > 0 => (done as f64 / size as f64).min(1.0),
        _ => 0.0,
    };
    let text = if s.installing {
        s.t("Installing the update. FlixRAR closes and comes back by itself.")
    } else if s.downloading.is_some() {
        s.t("Downloading the update")
    } else if let Some(e) = &s.update_error {
        format!("{}: {e}", s.t("Update failed"))
    } else {
        trf_os(s.lang, "New version: {}", &[&info.latest_version])
    };
    let mut bar = div("banner");
    if share > 0.0 {
        bar = bar.child(div("fill").var("width", format!("{:.1}%", share * 100.0)));
    }
    bar = bar.child(words("b", "", text));
    if s.downloading.is_none() {
        bar = bar
            .child(button(app, s.t("What's new"), "", |a| a.show_notes()))
            .child(button(app, s.t("Update now"), "primary", |a| a.update_now()));
    } else if !s.installing {
        bar = bar.child(words("span", "pct", format!("{:.0}%", share * 100.0)));
    }
    Some(bar)
}

/// A number with its unit stays left to right inside Arabic.
fn ltr(text: String) -> String {
    format!("\u{2066}{text}\u{2069}")
}

/// A value beside its name; a number stays left to right.
fn stat(label: String, value: String) -> El {
    let value = if crate::arabic::has_rtl(&value) { value } else { ltr(value) };
    div("stat").child(words("span", "", label)).child(words("b", "", value))
}

fn tool(paths: &str, title: String, live: bool, f: impl Fn() + 'static) -> El {
    let it = div("tool").class_if("off", !live).attr("title", title).child(icon(paths));
    if live { it.on_click(f) } else { it }
}

/// Where the list is: each part of the way goes there.
fn trail(app: &Rc<App>, s: &State) -> El {
    let mut parts = s.trail();
    let mut cut = false;
    if parts.len() > 3 {
        parts.drain(1..parts.len() - 2);
        cut = true;
    }
    let last = parts.len() - 1;
    let sep = || words("span", "way", "›");
    let mut way = div("trail");
    for (n, (name, to)) in parts.into_iter().enumerate() {
        if n > 0 {
            way = way.child(sep());
        }
        if n == 1 && cut {
            way = way.child(words("span", "way", "…")).child(sep());
        }
        let a = app.clone();
        // The computer is known by its picture: the room is for the names after it.
        let it = if n == 0 && last > 0 { div("crumb").attr("title", name).child(icon(HOME)) } else { words("div", "crumb", ltr(name)) };
        way = way.child(it.class_if("last", n == last).on_click(move || a.go(to.clone(), true)));
    }
    way
}

fn kind_of(s: &State, row: &Row) -> String {
    match row.kind {
        Kind::Folder => s.t("File folder"),
        Kind::Drive => l(s, "Drive", "محرك أقراص"),
        _ => match row.name.rsplit_once('.') {
            Some((_, ext)) if !ext.is_empty() && ext.len() <= 6 => trf_os(s.lang, "{} File", &[&ext.to_uppercase()]),
            _ => s.t("File"),
        },
    }
}

fn files_view(app: &Rc<App>, s: &State) -> El {
    let inside = s.listing.is_some();
    let (back, up, again, search) = (app.clone(), app.clone(), app.clone(), app.clone());
    let mut tools = div("tools")
        .child(tool(if s.rtl() { RIGHT } else { LEFT }, l(s, "Back", "رجوع"), s.can_go_back(), move || back.back()))
        .child(tool(UP, l(s, "Up", "للأعلى"), s.can_go_up(), move || up.up()))
        .child(trail(app, s));
    if !inside {
        tools = tools.child(tool(AGAIN, l(s, "Refresh", "تحديث"), true, move || again.reload()));
    }
    // Asked for from the keyboard, it is made anew: a new field takes the focus.
    let find = field("search", "text", &s.search, &l(s, "Search files...", "ابحث في الملفات...")).key(format!("find:{}", s.find)).attr_if("autofocus", "", s.find > 0);
    tools = tools.child(find.on_edit(move |v| {
        search.act(|s| s.search_for(v))
    }));

    let change = s.listing.as_ref().map(|open| {
        let can = s.can_change();
        let chosen = s.picked.len();
        let act = |paths: &str, label: String, live: bool, f: fn(&Rc<App>)| {
            let a = app.clone();
            let it = div("act").class_if("off", !live).attr("title", label.clone()).child(icon(paths)).child(words("span", "", label));
            if live { it.on_click(move || f(&a)) } else { it }
        };
        div("acts")
            .child(act(PLUS, s.t("Add Files"), can, |a| a.add_files()))
            .child(act(PEN, l(s, "Rename", "إعادة تسمية"), can && chosen == 1, |a| a.ask_rename()))
            .child(act(TRASH, l(s, "Delete", "حذف"), can && chosen > 0, |a| a.ask_delete()))
            .child(act(SWAP, l(s, "Convert", "تحويل"), true, |a| a.convert()))
            .child(div("grow"))
            .child_if((open.format == ArchiveFormat::Zip).then(|| names(app, s)))
    });

    let head = |class: &str, label: String, by: Option<Sort>| {
        let label = match by {
            Some(by) if s.sort.0 == by => format!("{label} {}", if s.sort.1 { "↑" } else { "↓" }),
            _ => label,
        };
        let cell = words("div", class, label);
        let Some(by) = by else { return cell };
        let a = app.clone();
        cell.on_click(move || a.act(|s| s.sort = (by, s.sort.0 != by || !s.sort.1)))
    };
    let header = div("tr th")
        .child(div("pick").var("visibility", "hidden"))
        .child(head("c name", s.t("Name"), Some(Sort::Name)))
        .child(head("c size", s.t("Size"), Some(Sort::Size)))
        .child(head("c kind", s.t("Type"), None))
        .child_if(inside.then(|| head("c packed", s.t("Packed"), None)))
        .child(head("c date", s.t("Modified"), Some(Sort::Date)));

    let list = rows::rows(s);
    let keys = app.clone();
    let place = s.folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default();
    let mut table = div("rows").key(format!("rows:{inside}:{place}:{}:{}:{:?}", s.dir, s.search, s.sort)).on_key(move |code| !host::held(0x11) && keys.list_key(code, false));
    for (n, row) in list.iter().take(s.shown).enumerate() {
        table = table.child(line(app, s, n, row, inside));
    }
    if list.len() > s.shown {
        let a = app.clone();
        let more = l(s, "Show more", "عرض المزيد");
        table = table.child(words("div", "more", format!("{more} ({})", list.len() - s.shown)).on_click(move || a.act(|s| s.shown += PAGE)));
    }
    if let Some(([x, y, w, h], _)) = s.band {
        let px = |v: f32| format!("{v}px");
        table = table.child(div("band").var("left", px(x)).var("top", px(y)).var("width", px(w)).var("height", px(h)));
    }
    let marks = app.clone();
    table = table.on_band(move |rect, keys, done| marks.band(rect, keys, done));
    if list.is_empty() {
        table = table.child(words("div", "none", if s.search.trim().is_empty() { l(s, "Nothing here", "لا يوجد شيء هنا") } else { l(s, "Nothing found", "لا توجد نتائج") }));
    }
    let col = div("col").child_if(banner(app, s)).child(div("box list").child(tools).child_if(change).child(header).child(table));
    div("files").child(div("body").class_if("rtlx", s.rtl()).child(col).child(info(app, s))).child(status(s))
}

fn line(app: &Rc<App>, s: &State, n: usize, row: &Row, inside: bool) -> El {
    let (check, press, hold, drop) = (app.clone(), app.clone(), app.clone(), app.clone());
    let (checked, pressed, held) = (row.path.clone(), row.path.clone(), row.path.clone());
    let look = match row.kind {
        Kind::Folder => OPEN,
        Kind::Drive => DRIVE,
        Kind::Archive => BOX,
        Kind::File if state::is_picture(&row.name) => PICTURE,
        Kind::File => FILE,
    };
    let sizes = match row.kind {
        Kind::Folder => String::new(),
        _ => ltr(size(row.size)),
    };
    let date = match row.kind {
        Kind::Drive => format!("{} {}", l(s, "Free:", "المتاح:"), ltr(size(row.free))),
        _ => ltr(row.date.clone()),
    };
    // As Explorer's list: a chosen line is dragged from anywhere in it, another by its name;
    // elsewhere in a line that is not chosen, a rectangle is dragged over the lines.
    let chosen = s.picked.contains(&row.path) && s.band.is_none();
    let drags = |it: El| {
        let (app, end, path) = (hold.clone(), drop.clone(), held.clone());
        it.on_drag(move |x, y, _, _| app.hold(&path, x, y)).on_drop(move |_| end.let_go())
    };
    let name = if row.kind == Kind::Drive { state::isolate(&row.name) } else { ltr(row.name.clone()) };
    let grab = div("grab").child(icon(look)).child(words("span", "", name));
    let grab = if chosen { grab } else { drags(grab) };
    let cells = div("cells")
        .on_click(move || press.press(&pressed))
        .child(div("c name").class_if("dir", row.kind != Kind::File).child(grab))
        .child(words("div", "c size", sizes))
        .child(words("div", "c kind", kind_of(s, row)))
        .child_if(inside.then(|| words("div", "c packed", row.packed.map(|p| ltr(size(p))).unwrap_or_default())))
        .child(words("div", "c date", date));
    let cells = if chosen { drags(cells) } else { cells };
    // The box is beside what is pressed and dragged, not in it: it only adds the line.
    div("tr row")
        .key(row.path.clone())
        .id(&format!("row-{n}"))
        .class_if("sel", s.picked.contains(&row.path))
        .child(pick(s.picked.contains(&row.path)).on_click(move || check.check(&checked)))
        .child(cells)
}

/// How the names of a .zip are read: old ones do not say it.
fn names(app: &Rc<App>, s: &State) -> El {
    let a = app.clone();
    let label = |e: NameEncoding| if e == NameEncoding::Auto { s.t("Automatic") } else { e.label().to_owned() };
    let now = s.encoding();
    let mut select = h("select")
        .class("names")
        .attr("title", s.t("File name encoding"))
        .child(h("div").attr("pseudo", "-internal-menulist-text").text(label(now)))
        .children(NameEncoding::ALL.iter().map(|e| h("option").attr("value", e.label()).checked(*e == now).text(label(*e))));
    if now != NameEncoding::Auto {
        select = select.child(h("option").attr("value", "copy").text(s.t("Save a copy with UTF-8 names")));
    }
    select.on_pick(move |v| match NameEncoding::ALL.iter().find(|e| e.label() == v) {
        Some(e) => a.read_names(*e),
        None => a.copy_names(),
    })
}

/// The panel beside the list: what is open or chosen, and what can be done with it.
fn info(app: &Rc<App>, s: &State) -> El {
    let panel = div("box info");
    let row = s.single();
    let extract = |main: String| {
        [
            button(app, main, "primary", |a| a.extract(ExtractTarget::Here)),
            button(app, s.t("Extract to Folder"), "", |a| a.extract(ExtractTarget::ToFolder)),
            button(app, s.t("Extract To..."), "", |a| a.extract_to()),
        ]
    };
    let mount = |path: &std::path::Path| {
        let iso = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso"));
        iso.then(|| button(app, l(s, "Mount as a drive", "تركيب كمحرك أقراص"), "", |a| a.mount()))
    };
    if let Some(open) = &s.listing {
        if let Some(row) = &row {
            let peek = match s.peek.as_ref().filter(|p| p.0 == row.path).map(|p| &p.2) {
                // Another file is shown from its beginning.
                Some(Peek::Text(text)) => note_box(text).key(format!("peek:{}", row.path)),
                Some(Peek::Picture(name)) => div("peek").child(img(name)),
                Some(Peek::Loading) => div("peek mid").child(words("span", "", s.t("Loading..."))),
                _ => {
                    let locked = s.password.is_none() && open.entries.iter().any(|e| e.encrypted && e.path == row.path);
                    div("peek mid").child(icon(if row.dir() { OPEN } else if locked { LOCK } else { FILE }))
                }
            };
            let label = if row.dir() { l(s, "Open", "فتح") } else { l(s, "Open without extracting", "فتح دون استخراج") };
            return panel
                .child(peek)
                .child(words("h2", "", ltr(row.name.clone())))
                .child(stat(s.t("Type"), kind_of(s, row)))
                .child_if((!row.dir()).then(|| stat(s.t("Size"), size(row.size))))
                .child(button(app, label, "primary", |a| a.open_picked()))
                .children(extract(l(s, "Extract it here", "استخراجه هنا")).map(|b| b.class("plain")));
        }
        let saved = saved(open).map_or("—".to_owned(), |p| format!("{p:.1}%"));
        let here = if s.picked.is_empty() { s.t("Extract Here") } else { format!("{} ({})", l(s, "Extract selected", "استخراج المحدد"), s.picked.len()) };
        return panel
            .child(img("logo"))
            .child(words("h2", "", ltr(state::file_name(&open.archive_path))))
            .child(words("div", "path", open.archive_path.display().to_string()))
            .child(stat(s.t("Type"), open.format_label.clone()))
            .child(stat(s.t("Files"), open.entry_count.to_string()))
            .child(stat(s.t("Folders"), open.folder_count.to_string()))
            .child(stat(s.t("Size"), size(open.total_uncompressed)))
            .child(stat(s.t("Packed"), size(open.total_compressed)))
            .child(stat(l(s, "Saved", "التوفير"), saved))
            .children(s.details.as_ref().map(|d| d.comment.trim()).filter(|c| !c.is_empty()).into_iter().flat_map(|c| [words("div", "lately-title", l(s, "Comment", "التعليق")), note_box(c).class("said")]))
            .child(div("grow"))
            .child(
                div("pair")
                    .child(button(app, l(s, "Details", "التفاصيل"), "small", |a| a.show_info()).attr("title", "Ctrl+I"))
                    .child(button(app, l(s, "Virus scan", "فحص فيروسات"), "small", |a| a.scan()).attr("title", "Microsoft Defender")),
            )
            .children(extract(here))
            .child_if(mount(&open.archive_path));
    }
    let compress = |n: usize| button(app, format!("{} ({n})", l(s, "Compress", "ضغط")), "", |a| a.add());
    let erase = || button(app, l(s, "Delete", "حذف"), "", |a| a.ask_delete()).attr("title", "Delete");
    // Files of a folder can go; drives, and the places of this computer, cannot.
    let erasable = s.folder.is_some();
    match (&row, s.picked.len()) {
        (Some(row), _) => {
            let look = match row.kind {
                Kind::Archive => img("logo"),
                Kind::Drive => div("big").child(icon(DRIVE)),
                Kind::Folder => div("big").child(icon(OPEN)),
                Kind::File => div("big").child(icon(if state::is_picture(&row.name) { PICTURE } else { FILE })),
            };
            let open = button(app, l(s, "Open", "فتح"), "", |a| a.open_picked());
            let panel = panel
                .child(look)
                .child(words("h2", "", ltr(row.name.clone())))
                .child(words("div", "path", row.path.clone()))
                .child(stat(s.t("Type"), kind_of(s, row)))
                .child_if((row.kind != Kind::Folder).then(|| stat(s.t("Size"), size(row.size))))
                .child_if((row.kind == Kind::Drive).then(|| stat(l(s, "Free", "المتاح"), size(row.free))))
                .child_if((!row.date.is_empty()).then(|| stat(s.t("Modified"), row.date.clone())))
                .child(div("grow"));
            match row.kind {
                Kind::Archive => panel.child(button(app, l(s, "Virus scan", "فحص فيروسات"), "", |a| a.scan())).child(open).child_if(erasable.then(erase)).children(extract(s.t("Extract Here"))).child_if(mount(std::path::Path::new(&row.path))),
                Kind::Drive => panel.child(open.class("primary")),
                _ => panel.child(open).child_if(erasable.then(erase)).child(compress(1).class("primary")),
            }
        }
        (None, 0) => panel
            .child(img("logo"))
            .child(words("h2", "", "FlixRAR"))
            .child(words("p", "", l(s, "Double-click an archive to open it, choose files to compress them, or drop them here.", "اضغط مرتين على أرشيف لفتحه، أو حدد ملفات لضغطها، أو أفلتها هنا.")))
            .child_if((!s.prefs.recent.is_empty()).then(|| words("div", "lately-title", l(s, "Recent", "المفتوحة مؤخرًا"))))
            .children(s.prefs.recent.iter().take(6).map(|p| {
                let (a, path) = (app.clone(), std::path::PathBuf::from(p));
                div("lately").attr("tabindex", "0").attr("title", p.clone()).child(icon(BOX)).child(words("span", "", ltr(state::file_name(&path)))).on_click(move || a.list(path.clone(), true))
            }))
            .child(div("grow"))
            .child(button(app, s.t("Open"), "primary", |a| a.open()))
            .child(button(app, l(s, "Compress files", "ضغط ملفات"), "", |a| a.add())),
        (None, n) => {
            let all = rows::rows(s);
            let bytes = all.iter().filter(|r| s.picked.contains(&r.path) && r.kind != Kind::Drive).map(|r| r.size).sum();
            panel
                .child(div("big").child(icon(FILE)))
                .child(words("h2", "", format!("{} {n}", l(s, "Chosen:", "المحدد:"))))
                .child(stat(s.t("Size"), size(bytes)))
                .child(div("grow"))
                .child_if(erasable.then(erase))
                .child(compress(n).class("primary"))
        }
    }
}

fn pick(on: bool) -> El {
    div("pick").child_if(on.then(|| icon(CHECK)))
}

/// How much smaller the archive is than its files.
fn saved(open: &flixrar_core::ArchiveListing) -> Option<f64> {
    (open.total_uncompressed > 0 && open.total_compressed > 0).then(|| (1.0 - open.total_compressed as f64 / open.total_uncompressed as f64).max(0.0) * 100.0)
}

/// The first lines of a comment, on the side its letters begin.
fn note_box(text: &str) -> El {
    div("peek text").class_if("rtlt", starts_rtl(text)).children(text.lines().take(PEEK_LINES + 1).map(|t| words("div", "", if t.is_empty() { " " } else { t })))
}

/// As many lines of a file as the side holds; a line past them says that there is more.
const PEEK_LINES: usize = state::PEEK_LINES;

fn starts_rtl(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(|c| ('\u{0590}'..='\u{08FF}').contains(&c))
}

fn status(s: &State) -> El {
    words("div", "status", s.status.clone()).class_if("bad", s.status_bad).class_if("ok", !s.status_bad)
}

/// A picture of the archive, over the room of the list.
fn viewer(app: &Rc<App>, s: &State) -> El {
    let Some(v) = &s.viewer else { return div("files") };
    let name = v.entries.get(v.now).map(|e| e.rsplit('/').next().unwrap_or(e).to_owned()).unwrap_or_default();
    let more = v.entries.len() > 1;
    let (prev, next, shut) = (app.clone(), app.clone(), app.clone());
    let (before, after) = if s.rtl() { (RIGHT, LEFT) } else { (LEFT, RIGHT) };
    let (body, dims) = match &v.shown {
        None => (words("span", "", s.t("Loading...")), String::new()),
        Some(Err(e)) => (words("span", "", e.clone()), String::new()),
        Some(Ok((name, (w, h)))) => (img(name), format!("{w} × {h}")),
    };
    let tools = div("tools")
        .child(tool(CROSS, s.t("Close"), true, move || shut.close_viewer()))
        .child(words("div", "crumb last", flixrar_core::visible_name(&name).into_owned()))
        .child(div("grow"))
        .child(words("span", "way", ltr(dims)))
        .child(words("span", "way", ltr(format!("{} / {}", v.now + 1, v.entries.len()))))
        .child(tool(before, s.t("Previous image"), more, move || prev.turn_picture(-1)))
        .child(tool(after, s.t("Next image"), more, move || next.turn_picture(1)))
        .child(button(app, l(s, "Open in its program", "فتح في برنامجه"), "", |a| {
            let entry = a.st.borrow().viewer.as_ref().and_then(|v| v.entries.get(v.now).cloned());
            if let Some(entry) = entry {
                a.open_entry(entry, None);
            }
        }));
    div("files").child(div("body").child(div("box list").child(tools).child(div("photo").child(body)))).child(status(s))
}

/// The small window of the Explorer menus.
fn quick(app: &Rc<App>, s: &State) -> El {
    let Some(q) = &s.quick else { return div("app") };
    let body = if let Some(card) = sheet(app, s) {
        card
    } else {
        let done = match &q.outcome {
            None => return div("quick").child(title_bar(s, false)),
            Some(Ok(text)) => div("sheet").child(div("mark").child(icon(CHECK))).child(words("h2", "", ltr(q.name.clone()))).child(words("p", "", text.clone())),
            Some(Err(text)) => div("sheet").child(div("mark bad").child(icon(CROSS))).child(words("h2", "", ltr(q.name.clone()))).child(words("p", "", text.clone())),
        };
        done.child(words("p", "path", q.place.clone()))
            .child(div("actions").child(button(app, s.t("Close"), "primary", |_| host::close())))
    };
    div("quick").child(title_bar(s, false)).child(body)
}

fn head(title: String, lead: String) -> El {
    div("head").child(words("h1", "", title)).child(words("p", "", lead))
}

fn card(paths: &str, title: String, note: String, bad: bool) -> El {
    div("card")
        .child(div("badge").child(icon(paths)))
        .child(div("label").child(words("b", "", title)).child(words("span", "", note).class_if("bad", bad)))
}

fn toggle(app: &Rc<App>, on: bool, f: impl Fn(&Rc<App>, bool) + 'static) -> El {
    let a = app.clone();
    div("toggle").key("toggle").class_if("on", on).attr("tabindex", "0").child(h("i")).on_click(move || f(&a, !on))
}

fn settings_view(app: &Rc<App>, s: &State) -> El {
    let newer = s.update.as_ref().filter(|u| u.update_available);
    let (note, bad) = if s.checking {
        (l(s, "Checking...", "جارٍ البحث..."), false)
    } else if let Some(e) = &s.update_error {
        (format!("{}: {e}", s.t("Update failed")), true)
    } else if let Some(u) = newer {
        (trf_os(s.lang, "New version: {}", &[&u.latest_version]), false)
    } else {
        (format!("{} {VERSION}", l(s, "Version", "الإصدار")), false)
    };
    let mut update = card(BOLT, l(s, "Program version", "نسخة البرنامج"), note, bad);
    if newer.is_some() {
        update = update
            .child(button(app, s.t("What's new"), "", |a| a.show_notes()))
            .child(button(app, s.t("Update now"), "primary", |a| {
                a.act(|s| s.view = View::Files);
                a.update_now()
            }));
    } else {
        update = update.child(button(app, l(s, "Check for updates", "ابحث عن تحديث"), "", |a| a.check_update()));
    }

    let a = app.clone();
    let language = h("select")
        .child(h("div").attr("pseudo", "-internal-menulist-text").text(s.lang.label()))
        .children(Language::ALL.iter().map(|v| h("option").attr("value", v.code()).checked(*v == s.lang).text(v.label())))
        .on_pick(move |code| {
            if let Some(lang) = Language::from_code(code) {
                a.set_language(lang)
            }
        });

    let theme = div("seg").children([(Theme::System, l(s, "System", "النظام")), (Theme::Light, l(s, "Light", "فاتح")), (Theme::Dark, l(s, "Dark", "داكن"))].map(|(v, label)| {
        let a = app.clone();
        words("div", "", label).class_if("on", s.theme == v).attr("tabindex", "0").on_click(move || a.set_theme(v))
    }));

    let tabs = div("seg tabs").children([(Tab::General, l(s, "General", "عام")), (Tab::Windows, l(s, "Integration", "التكامل")), (Tab::Extract, l(s, "Extracting", "الاستخراج")), (Tab::Compress, l(s, "Compressing", "الضغط"))].map(|(v, label)| {
        let a = app.clone();
        words("div", "", label).class_if("on", s.tab == v).attr("tabindex", "0").on_click(move || a.act(|s| s.tab = v))
    }));
    let page = div("page").key(format!("settings:{}", s.tab as u8)).child(head(s.t("Settings"), l(s, "Everything is saved as soon as you change it.", "كل تغيير يُحفظ فورًا."))).child(tabs);
    match s.tab {
        Tab::General => page
            .child(update)
            .child(card(GLOBE, l(s, "Language", "اللغة"), l(s, "Of the window and the right-click menu", "لغة النافذة وقائمة الزر الأيمن"), false).child(language))
            .child(card(SUN, l(s, "Theme", "المظهر"), l(s, "Of this program only", "لهذا البرنامج فقط"), false).child(theme))
            .child(card(CHECK, l(s, "Window when the work is done", "نافذة عند انتهاء العمل"), l(s, "After extracting or compressing from the right-click menu", "بعد الاستخراج أو الضغط من الزر الأيمن"), false).child(toggle(app, s.done_window, |a, on| {
                crate::settings::save("done_window", on.into());
                a.act(|s| s.done_window = on)
            })))
            .child(card(OPEN, l(s, "Start where I left off", "ابدأ من حيث توقفت"), l(s, "FlixRAR opens at the last folder you were in", "يفتح FlixRAR على آخر مجلد كنت فيه"), false).child(toggle(app, s.prefs.last_folder, |a, on| {
                if let (true, Some(dir)) = (on, a.st.borrow().folder.as_ref()) {
                    crate::settings::save("folder", dir.display().to_string().into());
                }
                a.set("last_folder", on, |p| p.last_folder = on)
            })))
            .child(
                card(CLOCK, l(s, "Recent archives", "آخر الأرشيفات"), l(s, "Shown beside the list of This PC", "تظهر بجانب قائمة «هذا الجهاز»"), false)
                    .child_if((!s.prefs.recent.is_empty()).then(|| button(app, l(s, "Clear", "مسح القائمة"), "", |a| a.forget_recent())))
                    .child(toggle(app, s.prefs.recent_on, |a, on| {
                        if !on {
                            a.forget_recent();
                        }
                        a.set("recent_on", on, |p| p.recent_on = on)
                    })),
            ),
        Tab::Windows => integration(app, s, page),
        Tab::Extract => page
            .child(folder_card(app, s, l(s, "Folder for extracted files", "مجلد الملفات المستخرجة"), l(s, "\"Extract To...\" begins here", "يبدأ منه «استخراج إلى...»"), &s.prefs.extract_dir, Folder::Extract))
            .child(card(OPEN, l(s, "Open the folder afterwards", "فتح المجلد بعد الانتهاء"), l(s, "To see the files as soon as they are extracted", "لترى الملفات فور استخراجها"), false).child(toggle(app, s.prefs.open_after, |a, on| a.set("open_after", on, |p| p.open_after = on))))
            .child({
                let a = app.clone();
                let block = field("field long", "text", &s.prefs.block, "exe bat cmd").on_edit(move |v| a.set("block", v, |p| p.block = v.to_owned()));
                fold(card(LOCK, l(s, "Do not extract some types", "عدم استخراج أنواع معينة"), l(s, "For archives you do not trust: programs in them stay inside", "للأرشيفات غير الموثوقة: تبقى البرامج داخلها"), false).child(toggle(app, s.prefs.block_on, |a, on| a.set("block_on", on, |p| p.block_on = on))))
                    .child_if(s.prefs.block_on.then(|| div("row2").child(words("span", "", l(s, "Types", "الأنواع"))).child(block)))
            }),
        Tab::Compress => compress_tab(app, s, page),
    }
}

/// A card with more below it.
fn fold(top: El) -> El {
    div("fold").child(top)
}

fn folder_card(app: &Rc<App>, s: &State, title: String, note: String, now: &str, which: Folder) -> El {
    let gone = !now.is_empty() && !std::path::Path::new(now).is_dir();
    let note = match now {
        "" => note,
        _ if gone => format!("{} {}", l(s, "This folder is not there:", "هذا المجلد غير موجود:"), state::isolate(now)),
        _ => state::isolate(now),
    };
    card(OPEN, title, note, gone)
        .child_if((!now.is_empty()).then(|| button(app, l(s, "Default", "الافتراضي"), "", move |a| a.set_folder(which, String::new()))))
        .child(button(app, l(s, "Browse...", "تصفّح..."), "", move |a| a.pick_folder(which)))
}

/// All that ties FlixRAR to Windows: its file types, the lines of the right-click menu, shortcuts.
fn integration(app: &Rc<App>, s: &State, page: El) -> El {
    let (files_note, files_bad) = match () {
        _ if !s.files_error.is_empty() => (s.files_error.clone(), true),
        _ if !s.files_on || s.files_others.is_empty() => (l(s, "On a double press, and with its icon", "بالضغط مرتين، وتأخذ أيقونته"), false),
        _ => (l(s, "Types with a dot open in another program. To change that, press the button.", "الأنواع ذات النقطة تُفتح ببرنامج آخر. لتغييرها اضغط الزر."), false),
    };
    let choose = (s.files_on && !s.files_others.is_empty()).then(|| button(app, l(s, "Change in Windows", "التغيير من ويندوز"), "", |_| file_types::choose_in_windows()));
    let types = &s.prefs.types;
    let chips = div("chips").children(file_types::GROUPS.iter().map(|(name, exts)| {
        let on = types.iter().any(|t| t == name);
        let other = on && exts.iter().any(|e| s.files_others.iter().any(|o| o == e));
        let a = app.clone();
        div("chip")
            .class_if("on", on)
            .attr("tabindex", "0")
            .attr("title", exts.join("  "))
            .child(pick(on))
            .child(words("b", "", *name))
            .child_if(other.then(|| div("spot")))
            .on_click(move || {
                let mut types = a.st.borrow().prefs.types.clone();
                match types.iter().position(|t| t == name) {
                    Some(n) => drop(types.remove(n)),
                    None => types.push((*name).to_owned()),
                }
                a.set_types(types)
            })
    }));
    let (edit, done) = (app.clone(), app.clone());
    let more = field("field long", "text", &s.prefs.more_types, "cbz cbr epub").on_edit(move |v| edit.set("more_types", v, |p| p.more_types = v.to_owned())).on_commit(move |_| done.types_changed());
    let refused = file_types::refused(&s.prefs.more_types);
    let files = fold(card(BOX, l(s, "Open archives with FlixRAR", "فتح الأرشيفات بـ FlixRAR"), files_note, files_bad).child_if(choose).child(toggle(app, s.files_on, |a, on| a.set_files(on)))).child_if(s.files_on.then(|| {
        div("under")
            .child(chips)
            .child(
                div("row2")
                    .child(button(app, l(s, "All", "الكل"), "small", |a| a.set_types(file_types::GROUPS.iter().map(|g| g.0.to_owned()).collect())))
                    .child(button(app, l(s, "Recommended", "الموصى بها"), "small", |a| a.set_types(file_types::usual())))
                    .child(button(app, l(s, "None", "لا شيء"), "small", |a| a.set_types(Vec::new())))
                    .child(words("span", "beside", l(s, "More types", "أنواع أخرى")))
                    .child(more),
            )
            .child_if((!refused.is_empty()).then(|| words("p", "", trf_os(s.lang, l(s, "Windows needs {}, so it was not added.", "يحتاج ويندوز إلى {}، لذلك لم يُضف.").as_str(), &[&state::isolate(&refused.join(" "))]))))
    }));

    let menu_note = if s.menu_error.is_empty() { l(s, "In File Explorer, without administrator rights", "في مستكشف الملفات، دون صلاحيات المسؤول") } else { s.menu_error.clone() };
    let lines = [
        ("open", l(s, "Open with FlixRAR", "فتح باستخدام FlixRAR")),
        ("add", l(s, "Add to archive...", "إضافة إلى أرشيف...")),
        ("extract-to", l(s, "Extract files...", "استخراج الملفات...")),
        ("quick", l(s, "Add to \"name.zip\"", "إضافة إلى «الاسم.zip»")),
        ("extract-here", l(s, "Extract Here", "استخراج هنا")),
        ("email-add", l(s, "Compress and email...", "ضغط وإرسال بالبريد...")),
        ("extract-folder", l(s, "Extract to \"name\"", "استخراج إلى «الاسم»")),
        ("email-quick", l(s, "Compress to \"name.zip\" and email", "ضغط إلى «الاسم.zip» وإرساله")),
        ("test", l(s, "Test the archive", "فحص الأرشيف")),
    ];
    let tick = |label: String, on: bool, f: Box<dyn Fn(&Rc<App>, bool)>| {
        let a = app.clone();
        div("tick half").class_if("on", on).attr("tabindex", "0").child(pick(on)).child(words("span", "", label)).on_click(move || f(&a, !on))
    };
    let lines = div("ticks").children(lines.map(|(verb, label)| tick(label, !s.prefs.menu_off.iter().any(|v| v == verb), Box::new(move |a, on| a.set_menu_line(verb, on)))));
    let look = div("ticks line")
        .child(tick(l(s, "In one menu called FlixRAR", "داخل قائمة واحدة باسم FlixRAR"), !s.prefs.menu_flat, Box::new(|a, on| {
            a.set("menu_flat", !on, |p| p.menu_flat = !on);
            a.menu_changed()
        })))
        .child(tick(l(s, "With icons", "مع أيقونات"), s.prefs.menu_icons, Box::new(|a, on| {
            a.set("menu_icons", on, |p| p.menu_icons = on);
            a.menu_changed()
        })));
    let menu = fold(card(MENU, l(s, "Right-click menu", "قائمة الزر الأيمن"), menu_note, !s.menu_error.is_empty()).child(toggle(app, s.menu_on, |a, on| a.set_menu(on))))
        .child_if(s.menu_on.then(|| div("under").child(lines).child(look).child(words("p", "", l(s, "Windows 11's own short menu always keeps them in one menu.", "قائمة ويندوز 11 المختصرة تجمعها دائمًا في قائمة واحدة.")))));
    page.child(files)
        .child(menu)
        .child(card(HOME, l(s, "Desktop shortcut", "اختصار على سطح المكتب"), l(s, "FlixRAR's icon on the desktop", "أيقونة FlixRAR على سطح المكتب"), false).child(toggle(app, s.shortcuts[0], |a, on| a.set_shortcut(Where::Desktop, on))))
        .child(card(BOX, l(s, "Start menu shortcut", "اختصار في قائمة ابدأ"), l(s, "To find it by its name", "لتجده عند البحث باسمه"), false).child(toggle(app, s.shortcuts[1], |a, on| a.set_shortcut(Where::StartMenu, on))))
}

fn compress_tab(app: &Rc<App>, s: &State, page: El) -> El {
    let a = app.clone();
    let format = select(s.prefs.format.label().to_owned(), settings::FORMATS.iter().map(|f| (f.label().to_owned(), f.label().to_owned(), *f == s.prefs.format))).on_pick(move |v| {
        if let Some(f) = settings::FORMATS.into_iter().find(|f| f.label() == v) {
            a.set("format", v, |p| p.format = f)
        }
    });
    let a = app.clone();
    let name = settings::LEVELS.iter().find(|x| x.0 == s.prefs.level).map_or("Normal", |x| x.1);
    let level = select(s.t(name), settings::LEVELS.iter().map(|x| (x.1.to_owned(), s.t(x.1), x.0 == s.prefs.level))).on_pick(move |v| {
        if let Some(x) = settings::LEVELS.iter().find(|x| x.1 == v) {
            a.set("level", v, |p| p.level = x.0)
        }
    });
    let most = std::thread::available_parallelism().map_or(1, |n| n.get());
    let shown = |n: usize| if n == 0 { l(s, "All", "الكل") } else { n.to_string() };
    let a = app.clone();
    let threads = select(shown(s.prefs.threads), [0, 1, 2, 4, 8, 12, 16, 24, 32].into_iter().filter(|n| *n < most).map(|n| (n.to_string(), shown(n), n == s.prefs.threads))).on_pick(move |v| a.set_threads(v.parse().unwrap_or(0)));

    let a = app.clone();
    let path = field("field", "text", &s.rar_path, r"C:\Program Files\WinRAR\Rar.exe").on_edit(move |v| {
        a.act(|s| {
            s.rar_path = v.to_owned();
            settings::save("rar_exe_path", v.trim().into());
        })
    });
    let no_rar = !s.rar_path.trim().is_empty() && !std::path::Path::new(s.rar_path.trim()).is_file();
    page.child(card(BOX, l(s, "Default format", "الصيغة الافتراضية"), l(s, "A new archive begins with it", "يبدأ به كل أرشيف جديد"), false).child(format))
        .child(card(SWAP, l(s, "Default compression", "الضغط الافتراضي"), l(s, "Max is smaller and slower", "الأقصى أصغر حجمًا وأبطأ"), false).child(level))
        .child(folder_card(app, s, l(s, "Folder for new archives", "مجلد الأرشيفات الجديدة"), l(s, "Beside the files that are compressed", "بجانب الملفات المضغوطة"), &s.prefs.save_dir, Folder::Save))
        .child(card(BOLT, l(s, "Processor cores used", "أنوية المعالج المستخدمة"), l(s, "Fewer is slower, and leaves more to other programs", "العدد الأقل أبطأ، ويترك مجالًا للبرامج الأخرى"), false).child(threads))
        .child(card(CLOCK, l(s, "Other programs first", "الأولوية للبرامج الأخرى"), l(s, "FlixRAR works quietly while you use the computer", "يعمل FlixRAR بهدوء بينما تستخدم الجهاز"), false).child(toggle(app, s.prefs.calm, |a, on| a.set("calm", on, |p| p.calm = on))))
        .child(card(BOX, l(s, "Making RAR files (optional)", "إنشاء ملفات RAR (اختياري)"), if no_rar { l(s, "There is no such file", "لا يوجد ملف بهذا المسار") } else { l(s, "The path of Rar.exe from WinRAR", "مسار Rar.exe من WinRAR") }, no_rar).child(path).child(button(app, l(s, "Browse...", "تصفّح..."), "", |a| a.pick_rar())))
}

fn link(app: &Rc<App>, label: String, url: String) -> El {
    button(app, label, "", move |_| crate::updater::open_url(&url))
}

fn about_view(app: &Rc<App>, s: &State) -> El {
    let maker = div("maker")
        .child(img("flix"))
        .child(
            div("words")
                .child(words("span", "eyebrow", l(s, "Made by Flix", "من صنع فليكس")))
                .child(words("span", "word", "FLIX"))
                .child(words("p", "", l(s, "FlixRAR opens, extracts and makes compressed files, in Arabic, English and other languages.", "FlixRAR يفتح الملفات المضغوطة ويستخرجها وينشئها، بالعربية والإنجليزية ولغات أخرى.")))
                .child(link(app, l(s, "Flix on GitHub", "فليكس على GitHub"), "https://github.com/Sattout-Flix".into()).class("primary")),
        );
    let thanks = [
        ("UnRAR", "RARLAB"),
        ("Skia", "Google"),
        ("Taffy", "DioxusLabs"),
        ("Archivo", "Omnibus-Type"),
        ("zip · sevenz · tar · zstd · flate2 · delharc", "Rust"),
    ];
    div("page")
        .key("about")
        .child(head(l(s, "About", "حول"), l(s, "Who made it, where its project is, and what it is built on.", "من صنع البرنامج، وأين مشروعه، وعلى ماذا بُني.")))
        .child(maker)
        .child(card(INFO, l(s, "Version", "الإصدار"), VERSION.to_owned(), false)
            .child(button(app, s.t("What's new"), "", |a| a.show_notes()))
            .child(link(app, l(s, "All versions", "كل الإصدارات"), format!("{REPO}/releases"))))
        .child(card(GLOBE, l(s, "Website", "موقع البرنامج"), l(s, "A tour in pictures, the formats, and answers", "جولة بالصور، والصيغ، وإجابات عن الأسئلة"), false).child(link(app, l(s, "Open", "افتح"), SITE.into())))
        .child(card(CODE, l(s, "The project on GitHub", "المشروع على GitHub"), l(s, "The code is open to everyone", "الكود مفتوح للجميع"), false).child(link(app, l(s, "Open", "افتح"), REPO.into())))
        .child(card(PLUS, l(s, "A problem or an idea?", "لديك مشكلة أو فكرة؟"), l(s, "Write it on the project's page", "اكتبها على صفحة المشروع"), false).child(link(app, l(s, "Write it", "اكتبها"), format!("{REPO}/issues"))))
        .child(card(FILE, l(s, "License", "الرخصة"), l(s, "GPL-3.0: free, and it stays open", "GPL-3.0: مجاني، ويبقى مفتوحًا"), false).child(link(app, l(s, "Open", "افتح"), format!("{REPO}/blob/main/LICENSE"))))
        .child(words("div", "thanks-title", l(s, "Thanks to everyone whose work we built on", "شكرًا لكل من اعتمدنا على عملهم")))
        .child(div("thanks").children(thanks.map(|(name, by)| div("").child(words("b", "", name)).child(words("span", "", by)))))
}

fn close(app: &Rc<App>, label: String) -> El {
    button(app, label, "", |a| a.dismiss())
}

/// A field for a password with its eye. `put` keeps what is typed, `done` is Enter.
fn secret(app: &Rc<App>, s: &State, typed: &str, focus: bool, put: impl Fn(&mut State, &str) + 'static, done: impl Fn(&Rc<App>) + 'static) -> El {
    let (edit, enter, eye_app) = (app.clone(), app.clone(), app.clone());
    let hidden = s.hide_password;
    // Hidden, it is built as marks; the password itself stays with the state.
    let shown = if hidden { "•".repeat(typed.encode_utf16().count()) } else { typed.to_owned() };
    let entry = field("field", "text", &shown, "")
        .attr_if("data-hidden", "", hidden)
        .attr_if("autofocus", "", focus)
        .on_edit(move |v| edit.act(|s| put(s, v)))
        .on_key(move |code| {
            if code == 0x0D {
                done(&enter);
            }
            code == 0x0D
        });
    let eye = tool(
        if hidden { EYE_OFF } else { EYE },
        if hidden { l(s, "Show the password", "إظهار كلمة المرور") } else { l(s, "Hide the password", "إخفاء كلمة المرور") },
        true,
        move || eye_app.act(|s| s.hide_password = !s.hide_password),
    );
    div("pass").child(entry).child(eye.attr("data-keep-focus", ""))
}

fn time(ms: u64) -> String {
    let secs = ms.div_ceil(1000);
    match secs {
        0..=3599 => format!("{}:{:02}", secs / 60, secs % 60),
        _ => format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60),
    }
}

fn job_card(app: &Rc<App>, s: &State, job: &Job) -> El {
    let title = match job.doing {
        _ if job.paused() => s.t("Paused"),
        Doing::Testing => l(s, "Testing", "جارٍ الفحص"),
        Doing::Compressing => l(s, "Compressing", "جارٍ الضغط"),
        Doing::Extracting => l(s, "Extracting", "جارٍ الاستخراج"),
        Doing::Opening => l(s, "Preparing the files", "جارٍ تجهيز الملفات"),
        Doing::Changing => l(s, "Changing the archive", "جارٍ تعديل الأرشيف"),
        Doing::Repairing => l(s, "Repairing", "جارٍ الإصلاح"),
        Doing::Scanning => l(s, "Scanning for viruses", "جارٍ فحص الفيروسات"),
    };
    if job.doing == Doing::Scanning {
        return div("sheet")
            .child(words("h2", "", title))
            .child(words("p", "one", ltr(job.name.clone())))
            .child(div("moving").child(h("i")))
            .child(div("actions").child(button(app, s.t("Cancel"), "", |a| a.cancel())));
    }
    let percent = job.at.as_ref().map_or(0.0, |e| e.percent.clamp(0.0, 100.0));
    let file = job.at.as_ref().map(|e| e.current_file.clone()).filter(|f| !f.is_empty()).unwrap_or_else(|| job.name.clone());
    let mut stats = div("stats");
    if let Some(e) = &job.at {
        if e.bytes_total > 0 {
            stats = stats.child(stat(s.t("Processed"), format!("{} / {}", size(e.bytes_done), size(e.bytes_total)))).child(stat(s.t("Speed"), format!("{:.1} MB/s", e.speed_mb_s)));
        }
        if e.files_total > 0 {
            stats = stats.child(stat(s.t("Files"), format!("{} / {}", e.files_done, e.files_total)));
        }
        // Rar.exe tells only how far it is.
        let left = e.eta_ms.or_else(|| (percent >= 3.0 && percent < 100.0).then(|| (e.elapsed_ms as f64 * (100.0 - percent) / percent) as u64));
        stats = stats.child(stat(s.t("Time left"), left.map_or("—".to_owned(), time)));
    }
    let hold = job.can_pause.then(|| button(app, if job.paused() { s.t("Resume") } else { s.t("Pause") }, "", |a| a.pause()));
    div("sheet")
        .child(div("top").child(words("h2", "", title)).child(words("b", "", format!("{percent:.0}%"))))
        .child(words("p", "one", ltr(flixrar_core::visible_name(&file).into_owned())))
        .child(div("meter").child(h("i").var("width", format!("{percent:.1}%"))))
        .child(stats)
        .child(div("actions").child_if(hold).child(button(app, s.t("Cancel"), "", |a| a.cancel())))
}

fn doubt_card(app: &Rc<App>, s: &State, doubt: &Doubt) -> El {
    let ask = |title: String, text: String, buttons: Vec<El>| div("sheet").child(words("h2", "", title)).child(words("p", "", text)).child(div("actions").children(buttons).child(close(app, s.t("Cancel"))));
    let anyway = || vec![button(app, l(s, "Extract anyway", "استخراج على أي حال"), "", |a| a.agree(false, false))];
    match doubt {
        Doubt::Large(bytes) => ask(l(s, "This is a lot of data", "حجم البيانات كبير"), format!("{} {}", l(s, "Extracted, it takes", "بعد الاستخراج سيأخذ"), ltr(size(*bytes))), anyway()),
        Doubt::Bomb(ratio) => ask(
            l(s, "This archive looks dangerous", "هذا الأرشيف يبدو خطيرًا"),
            format!("{} ({})", l(s, "It grows far more than usual when extracted, and could fill the disk. Extract it only if you trust where it is from.", "يتضخم عند الاستخراج أكثر بكثير من المعتاد، وقد يملأ القرص. لا تستخرجه إلا إذا كنت تثق بمصدره."), ltr(format!("{ratio}×"))),
            anyway(),
        ),
        Doubt::Space { needed, free } => ask(
            l(s, "There is not enough room", "المساحة لا تكفي"),
            format!("{} {} · {} {}", l(s, "Needed:", "المطلوب:"), ltr(size(*needed)), l(s, "Free:", "المتاح:"), ltr(size(*free))),
            anyway(),
        ),
        Doubt::Exists { count, names } => ask(
            format!("{} ({count})", l(s, "Some files are already there", "بعض الملفات موجودة مسبقًا")),
            format!("{}{}", names.iter().map(|n| state::isolate(n)).collect::<Vec<_>>().join(if s.rtl() { "، " } else { ", " }), if *count > names.len() { " …" } else { "" }),
            vec![
                button(app, l(s, "Replace", "استبدال"), "primary", |a| a.agree(true, false)),
                button(app, l(s, "Keep both", "الاحتفاظ بالاثنين"), "", |a| a.agree(false, true)),
            ],
        ),
    }
}

/// Changes what the sheet of a new archive holds.
fn put(app: &Rc<App>, f: impl FnOnce(&mut New)) {
    app.act(|s| {
        if let Some(Sheet::New(new)) = &mut s.sheet {
            f(new)
        }
    })
}

fn new_card(app: &Rc<App>, s: &State, new: &New) -> El {
    let part = |label: String, it: El| div("part").child(words("span", "", label)).child(it);
    let list = new.inputs.iter().enumerate().map(|(n, path)| {
        let a = app.clone();
        div("input")
            .child(icon(if path.is_dir() { OPEN } else { FILE }))
            .child(words("b", "", ltr(state::file_name(path))))
            .child(words("span", "", ltr(path.parent().map(|p| p.display().to_string()).unwrap_or_default())))
            .child(tool(CROSS, s.t("Remove"), true, move || put(&a, |new| drop(new.inputs.remove(n)))))
    });
    let inputs = if new.inputs.is_empty() {
        div("inputs").child(words("div", "none", s.t("Drop files or folders here")))
    } else {
        div("inputs").children(list)
    };
    let turning = new.convert.is_some();
    let formats = div("seg").children(FORMATS.into_iter().filter(|f| !turning || f.0 != ArchiveFormat::Rar).map(|(format, label)| {
        let a = app.clone();
        words("div", "", label).class_if("on", new.format == format).attr("tabindex", "0").on_click(move || put(&a, |new| new.format = format))
    }));
    let levels = [(CompressionLevel::Store, "Store"), (CompressionLevel::Fast, "Fast"), (CompressionLevel::Normal, "Normal"), (CompressionLevel::Maximum, "Max")];
    let a = app.clone();
    let level = select(s.t(levels.iter().find(|v| v.0 == new.level).map_or("Normal", |v| v.1)), levels.iter().map(|v| (v.1.to_owned(), s.t(v.1), v.0 == new.level))).on_pick(move |v| {
        if let Some(level) = levels.iter().find(|l| l.1 == v) {
            put(&a, |new| new.level = level.0)
        }
    });
    let shown = |v: &str| match v {
        "" => s.t("Single file"),
        "custom" => s.t("Custom"),
        v => format!("{} {}B", &v[..v.len() - 1], &v[v.len() - 1..]),
    };
    let a = app.clone();
    let split = select(shown(&new.split), SPLITS.iter().copied().chain(["custom"]).map(|v| (v.to_owned(), shown(v), v == new.split))).on_pick(move |v| put(&a, |new| new.split = v.to_owned()));
    let a = app.clone();
    let custom = (new.split == "custom").then(|| part(l(s, "Part size", "حجم الجزء"), field("field", "text", &new.custom, "50M").on_edit(move |v| put(&a, |new| new.custom = v.to_owned()))));

    let no_rar = new.format == ArchiveFormat::Rar && !s.has_rar();
    let ready = !new.inputs.is_empty() && new.volume().is_ok() && !no_rar;
    let note = if no_rar {
        Some(s.t("Creating .rar requires WinRAR's external Rar.exe."))
    } else if new.volume().is_err() && !new.custom.is_empty() {
        Some(l(s, "Write a size such as 50M or 2G.", "اكتب حجمًا مثل 50M أو 2G."))
    } else {
        s.status_bad.then(|| s.status.clone()).filter(|t| !t.is_empty())
    };
    let secret = if new.locks() {
        secret(app, s, &new.password, false, |s, v| if let Some(Sheet::New(new)) = &mut s.sheet { new.password = v.to_owned() }, |a| a.save_new())
    } else {
        words("p", "", l(s, "This kind of file has no password.", "هذا النوع لا يدعم كلمة المرور."))
    };
    let tick = |label: String, on: bool, f: fn(&mut New)| {
        let a = app.clone();
        div("tick").class_if("on", on).attr("tabindex", "0").child(pick(on)).child(words("span", "", label)).on_click(move || put(&a, f))
    };
    let is_rar = new.format == ArchiveFormat::Rar;
    let ticks = div("ticks")
        .child_if((!turning).then(|| tick(l(s, "Then move the files to the Recycle Bin", "ثم نقل الملفات إلى سلة المحذوفات"), new.delete, |new| new.delete = !new.delete)))
        .child_if(is_rar.then(|| tick(l(s, "Recovery record", "سجل استعادة"), new.extra.recovery, |new| new.extra.recovery = !new.extra.recovery)))
        .child_if(is_rar.then(|| tick(l(s, "Extracts itself (EXE)", "يفك نفسه (EXE)"), new.extra.sfx, |new| new.extra.sfx = !new.extra.sfx)));
    let make = div("btn primary").text(if turning { l(s, "Convert", "تحويل") } else { s.t("Create Archive") });
    let a = app.clone();
    let make = if ready { make.attr("tabindex", "0").on_click(move || a.save_new()) } else { make.class("off") };
    div("sheet wide")
        .child(
            div("top")
                .child(words("h2", "", if turning { l(s, "Convert the archive", "تحويل الأرشيف") } else { format!("{} ({})", l(s, "New archive", "أرشيف جديد"), new.inputs.len()) }))
                .child_if((!turning).then(|| button(app, s.t("Add Files"), "small", |a| a.add_files())))
                .child_if((!turning).then(|| button(app, s.t("Add Folder"), "small", |a| a.add_folder()))),
        )
        .child(if turning { words("p", "one", ltr(new.inputs.first().map(|p| state::file_name(p)).unwrap_or_default())) } else { inputs })
        .child(formats)
        .child(div("parts").child(part(l(s, "Compression", "الضغط"), level)).child(part(l(s, "Split", "التقسيم"), split)).child_if(custom))
        .child(part(l(s, "Password (optional)", "كلمة المرور (اختيارية)"), secret))
        .child(ticks)
        .child_if(note.map(|t| words("p", "bad", t)))
        .child(
            div("actions")
                .child(make)
                // WinRAR may not be handed out with another program, so its own page is opened.
                .child_if(no_rar.then(|| link(app, l(s, "Download WinRAR", "تنزيل WinRAR"), "https://www.win-rar.com/download.html".into())))
                .child(close(app, s.t("Cancel"))),
        )
}

fn select(now: String, all: impl Iterator<Item = (String, String, bool)>) -> El {
    h("select")
        .child(h("div").attr("pseudo", "-internal-menulist-text").text(now))
        .children(all.map(|(value, label, on)| h("option").attr("value", value).checked(on).text(label)))
}

/// All about the open archive, and what can be done with it as a whole.
fn info_card(app: &Rc<App>, s: &State, comment: &str, sure: bool, leaving: bool) -> El {
    let Some(open) = &s.listing else { return div("sheet") };
    let d = s.details.clone().unwrap_or_default();
    let is_rar = open.format == ArchiveFormat::Rar;
    let yes = |on: bool| if on { l(s, "Yes", "نعم") } else { l(s, "No", "لا") };
    let saved = saved(open);
    let locked = open.entries.iter().filter(|e| e.encrypted).count();
    let mut stats = div("stats")
        .child(stat(s.t("Type"), open.format_label.clone()))
        .child(stat(l(s, "Archive size", "حجم الأرشيف"), size(open.archive_size)))
        .child(stat(s.t("Files"), open.entry_count.to_string()))
        .child(stat(l(s, "Files' size", "حجم الملفات"), size(open.total_uncompressed)))
        .child(stat(s.t("Folders"), open.folder_count.to_string()))
        .child(stat(l(s, "Files with a password", "ملفات بكلمة مرور"), locked.to_string()));
    if open.volume_count > 1 {
        stats = stats.child(stat(l(s, "Parts", "الأجزاء"), open.volume_count.to_string()));
    }
    if is_rar {
        stats = stats
            .child(stat(l(s, "Solid", "ضغط متصل"), yes(d.solid)))
            .child(stat(l(s, "Recovery record", "سجل استعادة"), yes(d.recovery)))
            .child(stat(l(s, "Locked against changes", "مقفل ضد التعديل"), yes(d.locked)));
    }
    let can = s.can_comment();
    let edit = app.clone();
    // As a browser builds it: a last line without letters needs one more to be seen.
    let inner = if comment.is_empty() { h("div").attr("pseudo", "-webkit-input-placeholder").text(if can { l(s, "No comment yet. Write one here.", "لا يوجد تعليق بعد. اكتبه هنا.") } else { l(s, "No comment", "لا يوجد تعليق") }) } else { flixui::dom::text(comment) };
    let area = h("textarea")
        .class("note")
        .class_if("rtlt", if comment.is_empty() { s.rtl() } else { starts_rtl(comment) })
        .attr_if("readonly", "", !can)
        .attr("maxlength", "15000")
        .child(h("div").attr("pseudo", "-internal-inner-editor").child(inner))
        .on_edit(move |v| edit.act(|s| if let Some(Sheet::Info { comment, .. }) = &mut s.sheet { *comment = v.to_owned() }));
    let changed = s.unsaved();
    let rar = is_rar && can;
    let tools = can.then(|| {
        div("row2")
            .child(button(app, l(s, "Comment from a file...", "تعليق من ملف..."), "small", |a| a.load_comment()))
            .child_if((rar && !d.recovery).then(|| button(app, l(s, "Add a recovery record", "إضافة سجل استعادة"), "small", |a| a.protect())))
            .child_if(rar.then(|| button(app, if sure { l(s, "Lock for good?", "تأكيد القفل نهائيًا؟") } else { l(s, "Lock", "قفل الأرشيف") }, "small", |a| a.lock()).class_if("warn", sure)))
    });
    div("sheet wide")
        .child(div("top").child(words("h2", "one", ltr(state::file_name(&open.archive_path)))).child_if(saved.map(|p| words("b", "", format!("{} {}", l(s, "Saved", "التوفير"), ltr(format!("{p:.1}%")))))))
        .child_if(saved.map(|p| div("meter").child(h("i").var("width", format!("{p:.1}%")))))
        .child(stats.class("three"))
        .child(words("span", "sub", l(s, "Comment", "التعليق")))
        .child(area)
        .child_if(tools)
        .child_if((leaving && changed).then(|| words("p", "bad", l(s, "The comment is not saved. Press Esc again to leave without it.", "التعليق غير محفوظ. اضغط Esc مرة أخرى للإغلاق دون حفظ."))))
        .child_if(sure.then(|| words("p", "bad", l(s, "A locked archive can never be changed again. Press once more to lock it.", "الأرشيف المقفل لا يمكن تعديله أبدًا بعد ذلك. اضغط مرة أخرى لقفله."))))
        .child(div("actions").child_if((can && changed).then(|| button(app, l(s, "Save the comment", "حفظ التعليق"), "primary", |a| a.save_comment()))).child(close(app, if changed { l(s, "Close without saving", "إغلاق دون حفظ") } else { s.t("Close") })))
}

/// What is asked or told over the window.
fn sheet(app: &Rc<App>, s: &State) -> Option<El> {
    if let Some(job) = &s.job {
        return job.shows().then(|| job_card(app, s, job));
    }
    Some(match s.sheet.as_ref()? {
        Sheet::Notes(text) => div("sheet")
            .child(words("h2", "", s.t("What's new")))
            .child(div("scroll").children(text.lines().map(|line| {
                words("div", "", match line.strip_prefix("- ") {
                    Some(item) => format!("• {item}"),
                    None => line.to_owned(),
                })
            })))
            .child(div("actions").child(close(app, s.t("Close")).class("primary"))),
        Sheet::Info { comment, sure, leaving } => info_card(app, s, comment, *sure, *leaving),
        Sheet::Doubt(_, _, doubt) => doubt_card(app, s, doubt),
        Sheet::Replace(_, output) => div("sheet")
            .child(words("h2", "", l(s, "An archive with parts of this name is there", "يوجد أرشيف مقسّم بهذا الاسم")))
            .child(words("p", "one", ltr(state::file_name(output))))
            .child(div("actions").child(button(app, l(s, "Replace", "استبدال"), "primary", |a| a.replace_parts())).child(close(app, s.t("Cancel")))),
        Sheet::New(new) => new_card(app, s, new),
        Sheet::Delete(all) => {
            let names = all.iter().take(3).map(|p| state::isolate(p.rsplit(['/', '\\']).next().unwrap_or(p))).collect::<Vec<_>>().join(if s.rtl() { "، " } else { ", " });
            div("sheet")
                .child(words("h2", "", format!("{} ({})", if s.listing.is_some() { l(s, "Delete from the archive?", "حذف من الأرشيف؟") } else { l(s, "Delete?", "حذف؟") }, all.len())))
                .child(words("p", "", format!("{names}{}", if all.len() > 3 { " …" } else { "" })))
                .child(words("p", "", l(s, "It goes to the Recycle Bin, and can be restored from there.", "ينتقل إلى سلة المحذوفات، ويمكنك استعادته منها.")))
                .child(div("actions").child(button(app, l(s, "Delete", "حذف"), "primary", |a| a.delete(false))).child(button(app, l(s, "Delete permanently", "حذف نهائي"), "", |a| a.delete(true))).child(close(app, s.t("Cancel"))))
        }
        Sheet::Rename { typed, .. } => {
            let (edit, enter) = (app.clone(), app.clone());
            let name = field("field", "text", typed, "").attr("autofocus", "").on_edit(move |v| edit.act(|s| if let Some(Sheet::Rename { typed, .. }) = &mut s.sheet { *typed = v.to_owned() })).on_key(move |code| {
                if code == 0x0D {
                    enter.rename();
                }
                code == 0x0D
            });
            div("sheet")
                .child(words("h2", "", l(s, "New name", "الاسم الجديد")))
                .child(name)
                .child(div("actions").child(button(app, l(s, "Rename", "إعادة تسمية"), "primary", |a| a.rename())).child(close(app, s.t("Cancel"))))
        }
        Sheet::Dropped(paths) => div("sheet")
            .child(words("h2", "", format!("{} ({})", l(s, "Where should these files go?", "أين تضع هذه الملفات؟"), paths.len())))
            .child(words("p", "one", paths.iter().take(3).map(|p| state::isolate(&state::file_name(p))).collect::<Vec<_>>().join(if s.rtl() { "، " } else { ", " })))
            .child(
                div("actions")
                    .child(button(app, l(s, "In this archive", "في هذا الأرشيف"), "primary", |a| a.put_dropped(true)))
                    .child(button(app, l(s, "In a new archive", "في أرشيف جديد"), "", |a| a.put_dropped(false)))
                    .child(close(app, s.t("Cancel"))),
            ),
        Sheet::Repair(path) => div("sheet")
            .child(words("h2", "", l(s, "The archive is damaged", "الأرشيف تالف")))
            .child(words("p", "", format!("{} {}", l(s, "Try to repair it with WinRAR's Rar.exe? The original stays as it is:", "هل تحاول إصلاحه عبر Rar.exe من WinRAR؟ يبقى الأصل كما هو:"), state::isolate(&state::file_name(path)))))
            .child(div("actions").child(button(app, l(s, "Repair", "إصلاح"), "primary", |a| a.repair())).child(close(app, s.t("Cancel")))),
        Sheet::Password { path, typed, wrong, .. } => {
            let note = if *wrong { l(s, "That password is not right.", "كلمة المرور غير صحيحة.") } else { format!("{} {}", l(s, "This archive is protected:", "هذا الأرشيف محمي:"), state::isolate(&state::file_name(path))) };
            let entry = secret(app, s, typed, true, |s, v| if let Some(Sheet::Password { typed, .. }) = &mut s.sheet { *typed = v.to_owned() }, |a| a.password_given());
            div("sheet")
                .child(words("h2", "", l(s, "Password", "كلمة المرور")))
                .child(words("p", "", note).class_if("bad", *wrong))
                .child(entry)
                .child(div("actions").child(button(app, s.t("OK"), "primary", |a| a.password_given())).child(close(app, s.t("Cancel"))))
        }
    })
}
