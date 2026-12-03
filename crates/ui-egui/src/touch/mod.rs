//! DeckCraft's touch layout for air/OS Mobile (the Mobile Kit's phone and tablet presentations),
//! after Keynote on the early iPad: a document list to start from; a metal bar with Documents,
//! the title, Undo, Redo, Play and ⋯ (a native action sheet with the File menu's commands); the
//! slide navigator (a filmstrip down the left on a tablet, a strip under the slide on a phone);
//! the slide fitted to the space left; and tool sheets (Slides, Insert, Format, Notes) that rise
//! from the bottom on a phone and stand in a column on the right on a tablet. Play starts the
//! slide show; a tap or a swipe turns the page.
//!
//! The host turns it on and off ([`SlideApp::set_touch`]), hands over the kit's touch target
//! size and skin, and shows the native sheets and toasts this layout asks for
//! ([`SlideApp::touch_requests`], [`SlideApp::touch_sheet_answer`]). The desktop layout's own
//! state (zoom, view, panes) is put back as it was when the touch layout ends.
//!
//! Kept apart from the desktop interface so merges from upstream stay easy.

pub mod chrome;

use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::theme::{self, Tokens};
use crate::{SlideApp, ViewMode};
use chrome::{Accessory, BarItem, Button, Edge, Glyph, Metrics, Row, Segment, Skin};

/// What the host knows of the touch layout: the kit's touch target in points, and its skin.
#[derive(Clone, Debug)]
pub struct TouchEnv {
    pub target: f32,
    pub skin: Skin,
}

/// A native action sheet the layout wants shown: its id (the answer names it), title and items
/// (label, destructive).
#[derive(Clone, Debug, PartialEq)]
pub struct SheetRequest {
    pub id: u32,
    pub title: String,
    pub items: Vec<(String, bool)>,
}

/// The tool sheets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Slides,
    Insert,
    Format,
    Notes,
}

const PHONE_TOOLS: [Tool; 4] = [Tool::Slides, Tool::Insert, Tool::Format, Tool::Notes];
const TABLET_TOOLS: [Tool; 3] = [Tool::Insert, Tool::Format, Tool::Notes];

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Tool::Slides => "Slides",
            Tool::Insert => "Insert",
            Tool::Format => "Format",
            Tool::Notes => "Notes",
        }
    }
    fn glyph(self) -> Glyph {
        match self {
            Tool::Slides => Glyph::Grid,
            Tool::Insert => Glyph::Add,
            Tool::Format => Glyph::Brush,
            Tool::Notes => Glyph::Pen,
        }
    }
    fn id(self) -> &'static str {
        match self {
            Tool::Slides => "tool-slides",
            Tool::Insert => "tool-insert",
            Tool::Format => "tool-format",
            Tool::Notes => "tool-notes",
        }
    }
}

/// The Format sheet's pages: the selection's style (Format Shape, or the background), the
/// ribbon's text tools, the theme, transitions and animations.
const FORMAT_PAGES: [&str; 5] = ["Style", "Text", "Design", "Transition", "Animate"];

/// What a native sheet's item does.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    Run(&'static str, Value),
    Save,
    Close,
    StartShow(usize),
}

/// The desktop layout's state the touch layout changes, put back when it ends.
#[derive(Clone, Debug)]
struct Desktop {
    zoom: Option<f32>,
    view: ViewMode,
    pane: Option<String>,
    notes: bool,
}

pub struct Touch {
    m: Metrics,
    skin: Skin,
    /// The document list is shown over the open presentations (Documents).
    home: bool,
    tool: Option<Tool>,
    format_page: usize,
    sheets: Vec<SheetRequest>,
    toasts: Vec<String>,
    /// The sheet waiting for its answer, and what its items do.
    asked: Option<(u32, Vec<Act>)>,
    next_sheet: u32,
    desktop: Desktop,
    /// The status message last turned into a toast (its time).
    status_seen: f64,
    /// The finger's scroll so far in this gesture, and whether it already turned a page.
    swipe: egui::Vec2,
    swiped: bool,
    /// A finger moving the selection: where it went down and how far it has moved.
    drag: Option<(egui::Pos2, egui::Vec2)>,
}

impl SlideApp {
    /// Turns the touch layout on (air/OS Mobile; the kit's target size and skin) or off (`None`,
    /// the desktop layout as it was). Calling it again while on updates the target and skin.
    pub fn set_touch(&mut self, env: Option<TouchEnv>) {
        match (env, self.touch.as_mut()) {
            (Some(env), Some(t)) => {
                t.m = Metrics::new(env.target, theme::bold(12.0).family);
                t.skin = env.skin;
            }
            (Some(env), None) => {
                let desktop = Desktop { zoom: self.ui.zoom, view: self.ui.view, pane: self.ui.pane.clone(), notes: self.ui.notes };
                self.ui.zoom = None;
                self.ui.view = ViewMode::Normal;
                self.ui.pane = None;
                self.ui.notes = false;
                self.backstage = None;
                self.touch = Some(Touch {
                    m: Metrics::new(env.target, theme::bold(12.0).family),
                    skin: env.skin,
                    home: false,
                    tool: None,
                    format_page: 0,
                    sheets: Vec::new(),
                    toasts: Vec::new(),
                    asked: None,
                    next_sheet: 1,
                    desktop,
                    status_seen: self.status.as_ref().map_or(0.0, |s| s.1),
                    swipe: egui::Vec2::ZERO,
                    swiped: false,
                    drag: None,
                });
            }
            (None, Some(_)) => {
                if let Some(t) = self.touch.take() {
                    self.ui.zoom = t.desktop.zoom;
                    self.ui.view = t.desktop.view;
                    self.ui.pane = t.desktop.pane;
                    self.ui.notes = t.desktop.notes;
                }
            }
            (None, None) => {}
        }
    }

    /// The touch layout is on.
    pub fn is_touch(&self) -> bool {
        self.touch.is_some()
    }

    /// A finger on the slide show or the slide. The shell sends a finger's movement as a
    /// touchpad's scroll gesture: a swipe across the show, or across the slide in the editor,
    /// turns one page; a drag that starts on the selected shapes becomes a press, moves and a
    /// release instead, so it moves them (or, on a handle, sizes them). Call this with each
    /// frame's input before the frame.
    pub fn touch_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(t) = self.touch.as_ref() else { return };
        // The shell's finger scroll comes as wheel lines of about 100 pixels, which the host turns
        // into points at egui's 40 a line: put the finger's own distance back, so lists, swipes
        // and a dragged selection follow it.
        let finger = 100.0 / ctx.options(|o| o.input_options.line_scroll_speed).max(1.0);
        for e in &mut raw.events {
            if let egui::Event::MouseWheel { source: egui::MouseWheelSource::Trackpad, delta, .. } = e {
                *delta *= finger;
            }
        }
        let in_show = self.show.is_some();
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let on_canvas = !in_show && !t.home && pointer.is_some_and(|p| self.canvas_rect.is_some_and(|r| r.contains(p)));
        if !in_show && !on_canvas {
            if let Some(t) = self.touch.as_mut() {
                t.swipe = egui::Vec2::ZERO;
                t.swiped = false;
                t.drag = None;
            }
            return;
        }
        // The selected shapes' box on the screen, a little larger (their handles).
        let grab = t.m.text;
        let selected = (!in_show).then(|| self.selection_on_screen()).flatten().map(|r| r.expand(grab));
        let fits = self.ui.zoom.is_none();
        let Some(t) = self.touch.as_mut() else { return };
        let threshold = t.m.target * 1.2;
        let mut turn: Option<bool> = None;
        let mut out = Vec::with_capacity(raw.events.len());
        for e in std::mem::take(&mut raw.events) {
            let egui::Event::MouseWheel { source: egui::MouseWheelSource::Trackpad, phase, delta, modifiers, .. } = e else {
                out.push(e);
                continue;
            };
            if phase == egui::TouchPhase::Start {
                t.swipe = egui::Vec2::ZERO;
                t.swiped = false;
                t.drag = pointer.filter(|p| selected.is_some_and(|r| r.contains(*p))).map(|p| (p, egui::Vec2::ZERO));
                if let Some((at, _)) = t.drag {
                    out.push(egui::Event::PointerMoved(at));
                    out.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers });
                    continue;
                }
            }
            if let Some((at, moved)) = t.drag.as_mut() {
                *moved += delta;
                out.push(egui::Event::PointerMoved(*at + *moved));
                if matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel) {
                    out.push(egui::Event::PointerButton { pos: *at + *moved, button: egui::PointerButton::Primary, pressed: false, modifiers });
                    t.drag = None;
                }
                continue;
            }
            if phase == egui::TouchPhase::Move {
                t.swipe += delta;
            }
            if !t.swiped {
                let horizontal = t.swipe.x.abs() > t.swipe.y.abs();
                let along = if horizontal { t.swipe.x } else { t.swipe.y };
                // In the editor only sideways swipes turn pages, while the slide fits.
                if along.abs() > threshold && (in_show || (horizontal && fits)) {
                    t.swiped = true;
                    turn = Some(along < 0.0);
                }
            }
            // A zoomed slide scrolls; otherwise the show's and the canvas's own flicks would turn
            // a second page, and there is nothing to scroll.
            if !in_show && !fits {
                out.push(e);
            }
        }
        raw.events = out;
        match turn {
            Some(next) if in_show => {
                let key = if next { egui::Key::ArrowRight } else { egui::Key::ArrowLeft };
                for pressed in [true, false] {
                    raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE });
                }
            }
            Some(next) => {
                let _ = self.run(if next { "slide.next" } else { "slide.previous" }, json!({}));
            }
            None => {}
        }
    }

    /// The selected shapes' box on the screen (as last drawn), unless text is being edited.
    fn selection_on_screen(&self) -> Option<Rect> {
        let st = self.session.active()?;
        if st.selection.text.is_some() {
            return None;
        }
        let slide = self.slide_rect?;
        let page = deckcraft_engine::page_size(st);
        let scale = slide.width() / (page.width as f32).max(1.0);
        st.selected_shapes()
            .into_iter()
            .map(|shape| {
                let x = deckcraft_engine::cmd::xfrm_of(&st.doc, &st.selection, shape);
                Rect::from_min_size(slide.min + vec2(x.x as f32, x.y as f32) * scale, vec2(x.w as f32, x.h as f32) * scale)
            })
            .reduce(|a, b| a.union(b))
    }

    /// The native sheets and toasts the touch layout asked for since the last call.
    pub fn touch_requests(&mut self) -> (Vec<SheetRequest>, Vec<String>) {
        match self.touch.as_mut() {
            Some(t) => (std::mem::take(&mut t.sheets), std::mem::take(&mut t.toasts)),
            None => (Vec::new(), Vec::new()),
        }
    }

    /// A native sheet's answer: the item chosen, or `None` when it was dismissed.
    pub fn touch_sheet_answer(&mut self, id: u32, index: Option<usize>) {
        let Some(t) = self.touch.as_mut() else { return };
        let Some((asked, acts)) = t.asked.take() else { return };
        if asked != id {
            t.asked = Some((asked, acts));
            return;
        }
        let Some(act) = index.and_then(|i| acts.get(i).cloned()) else { return };
        match act {
            Act::Run(cmd, p) => {
                let _ = self.run(cmd, p);
            }
            Act::Save => self.save(),
            Act::Close => {
                self.close_presentation();
                if let Some(t) = self.touch.as_mut() {
                    t.home = self.session.active().is_none();
                }
            }
            Act::StartShow(i) => start_show(self, i),
        }
    }
}

impl Touch {
    fn ask(&mut self, title: &str, items: Vec<(&str, bool, Act)>) {
        let id = self.next_sheet;
        self.next_sheet = self.next_sheet.wrapping_add(1).max(1);
        self.sheets.push(SheetRequest { id, title: title.to_owned(), items: items.iter().map(|(l, d, _)| ((*l).to_owned(), *d)).collect() });
        self.asked = Some((id, items.into_iter().map(|(_, _, a)| a).collect()));
    }
}

/// The slide show, without the presenter's window (one screen in air/OS Mobile).
fn start_show(app: &mut SlideApp, from: usize) {
    let presenter = app.ui.presenter_view;
    app.ui.presenter_view = false;
    app.start_show(from, false);
    app.ui.presenter_view = presenter;
}

/// Over the slide show: a close button in the corner (a tap elsewhere goes on, a swipe turns the
/// page, as the show does by itself).
pub(crate) fn show_overlay(app: &mut SlideApp, ui: &mut Ui) {
    let Some(t) = app.touch.as_ref() else { return };
    let (m, skin) = (t.m.clone(), t.skin);
    let full = ui.ctx().content_rect();
    let centre = full.min + vec2(m.target * 0.8, m.target * 0.8);
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("touch-show-overlay"));
    let mut c = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(full));
    if chrome::round_button(&mut c, egui::Id::unique("touch-show-close"), centre, &m, &skin, Glyph::Close).clicked() {
        let _ = app.run("show.end", json!({}));
    }
}

fn child(ui: &mut Ui, rect: Rect, salt: &str) -> Ui {
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(salt).layout(egui::Layout::top_down(egui::Align::Min)));
    c.set_clip_rect(rect.intersect(ui.clip_rect()));
    c
}

/// The whole window in the touch layout (the slide show draws itself instead).
pub(crate) fn ui(app: &mut SlideApp, ui: &mut Ui) {
    let Some(t) = app.touch.as_mut() else { return };
    // Status messages ("Saved", errors) have no status bar here: the kit's toast shows them.
    if let Some((msg, at)) = app.status.clone()
        && at > t.status_seen
    {
        t.status_seen = at;
        t.toasts.push(msg);
    }
    let (m, skin, home) = (t.m.clone(), t.skin, t.home);
    let full = ui.max_rect();
    let phone = m.is_phone(full.width());
    ui.painter().rect_filled(full, 0.0, Tokens::get(ui.ctx()).chrome);
    if app.session.active().is_none() || home {
        start_screen(app, ui, full, &m, &skin);
    } else {
        editor(app, ui, full, &m, &skin, phone);
    }
}

// ---------------------------------------------------------------- the document list

fn start_screen(app: &mut SlideApp, ui: &mut Ui, full: Rect, m: &Metrics, skin: &Skin) {
    let bar = Rect::from_min_size(full.min, vec2(full.width(), m.bar()));
    let open = app.session.documents().len();
    let left: Vec<BarItem<'_>> = if open > 0 { vec![BarItem::new("editor", Button::Back("Editor"))] } else { vec![] };
    let right = [BarItem::new("new", Button::Plain(Glyph::Add, false)), BarItem::new("open", Button::Plain(Glyph::Folder, false))];
    match chrome::title_bar(ui, bar, Edge::Top, m, skin, "Presentations", &left, &right) {
        Some("editor") => set_home(app, false),
        Some("new") => new_presentation(app),
        Some("open") => {
            let _ = app.run("app.openDialog", json!({}));
        }
        _ => {}
    }
    let body = Rect::from_min_max(pos2(full.min.x, bar.max.y), full.max);
    let dark = ui.visuals().dark_mode;
    chrome::table_background(ui.painter(), body, dark);
    let mut c = child(ui, body, "touch-start");
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut c, |ui| {
        let w = ui.available_width();
        let col = (m.target * 14.0).min(w - m.text * 2.0);
        let side = ((w - col) / 2.0).max(m.text);
        ui.add_space(m.text);
        centred(ui, side, |ui| {
            ui.set_max_width(col);
            if let Some(msg) = app.fresh_status() {
                ui.label(egui::RichText::new(msg).font(m.font(0.9)));
            }
            let docs: Vec<(String, String, bool)> = app
                .session
                .documents()
                .iter()
                .map(|d| (d.title(), d.path.clone().unwrap_or_else(|| format!("{} slides, not saved", d.doc.slides.len())), d.is_dirty()))
                .collect();
            if !docs.is_empty() {
                chrome::table_header(ui, m, "Open");
                let details: Vec<String> = docs.iter().map(|(_, p, dirty)| if *dirty { format!("Edited · {p}") } else { p.clone() }).collect();
                let rows: Vec<Row<'_>> = docs.iter().zip(&details).map(|((t, ..), d)| Row::new(t).detail(d).glyph(Glyph::Play)).collect();
                if let Some(i) = chrome::table_group(ui, ui.scope_id().with("open-docs"), m, &rows) {
                    app.session.set_active(i);
                    set_home(app, false);
                }
                ui.add_space(m.text);
            }
            chrome::table_header(ui, m, "Create");
            let rows = [
                Row::new("New Presentation").glyph(Glyph::Add),
                Row::new("Open…").glyph(Glyph::Folder),
                Row::new("Sample Presentation").glyph(Glyph::Grid),
            ];
            match chrome::table_group(ui, ui.scope_id().with("create"), m, &rows) {
                Some(0) => new_presentation(app),
                Some(1) => {
                    let _ = app.run("app.openDialog", json!({}));
                }
                Some(2) => {
                    if let Err(e) = deckcraft_engine::sample::open_sample(&mut app.session) {
                        app.set_status(e.to_string());
                    } else {
                        set_home(app, false);
                    }
                }
                _ => {}
            }
            let recent: Vec<String> = app.ui.recent.iter().take(12).cloned().collect();
            if !recent.is_empty() {
                ui.add_space(m.text);
                chrome::table_header(ui, m, "Recent");
                let names: Vec<(String, String)> = recent
                    .iter()
                    .map(|p| {
                        let path = std::path::Path::new(p);
                        let name = path.file_name().map_or_else(|| p.clone(), |n| n.to_string_lossy().into_owned());
                        let dir = path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                        (name, dir)
                    })
                    .collect();
                let rows: Vec<Row<'_>> = names.iter().map(|(n, d)| Row::new(n).detail(d)).collect();
                if let Some(i) = chrome::table_group(ui, ui.scope_id().with("recent"), m, &rows)
                    && let Some(path) = recent.get(i)
                {
                    app.open_path_in_background(path);
                    set_home(app, false);
                }
            }
            ui.add_space(m.target);
        });
    });
}

fn set_home(app: &mut SlideApp, home: bool) {
    if let Some(t) = app.touch.as_mut() {
        t.home = home;
        if home {
            t.tool = None;
        }
    }
}

fn new_presentation(app: &mut SlideApp) {
    let _ = app.run("file.new", json!({}));
    set_home(app, false);
}

// ---------------------------------------------------------------- the editor

fn editor(app: &mut SlideApp, ui: &mut Ui, full: Rect, m: &Metrics, skin: &Skin, phone: bool) {
    let Some(st) = app.session.active() else { return };
    let title = st.title();
    let current = st.selection.slide;
    let tool = app.touch.as_ref().and_then(|t| t.tool);
    // The top bar.
    let bar = Rect::from_min_size(full.min, vec2(full.width(), m.bar()));
    let left = [BarItem::new("documents", Button::Back("Documents"))];
    let mut right = vec![BarItem::new("more", Button::Plain(Glyph::More, false)), BarItem::new("play", Button::Plain(Glyph::Play, false))];
    if !phone {
        for t in TABLET_TOOLS.iter().rev() {
            right.push(BarItem::new(t.id(), Button::Plain(t.glyph(), tool == Some(*t))));
        }
    }
    right.push(BarItem::new("redo", Button::Plain(Glyph::Redo, false)));
    right.push(BarItem::new("undo", Button::Plain(Glyph::Undo, false)));
    let tapped = chrome::title_bar(ui, bar, Edge::Top, m, skin, &title, &left, &right);
    match tapped {
        Some("documents") => set_home(app, true),
        Some("more") => more_sheet(app),
        Some("play") => start_show(app, current),
        Some("undo") => {
            let _ = app.run("edit.undo", json!({}));
        }
        Some("redo") => {
            let _ = app.run("edit.redo", json!({}));
        }
        Some(id) => {
            if let Some(t) = TABLET_TOOLS.iter().find(|t| t.id() == id) {
                toggle_tool(app, *t);
            }
        }
        None => {}
    }
    // The bottom bar (phone): the tools as segments.
    let mut content = Rect::from_min_max(pos2(full.min.x, bar.max.y), full.max);
    if phone {
        let bottom = Rect::from_min_max(pos2(full.min.x, full.max.y - m.bar()), full.max);
        content.max.y = bottom.min.y;
        chrome::bar(ui.painter(), bottom, Edge::Bottom, skin);
        let segs: Vec<Segment<'_>> = PHONE_TOOLS.iter().map(|t| Segment::glyph(t.label(), t.glyph())).collect();
        let sel = tool.and_then(|t| PHONE_TOOLS.iter().position(|x| *x == t));
        let seg_rect = bottom.shrink2(vec2(m.text * 0.6, 0.0));
        if let Some(i) = chrome::segmented(ui, ui.scope_id().with("tools"), seg_rect, m, skin, &segs, sel) {
            toggle_tool(app, PHONE_TOOLS[i]);
        }
    }
    let tool = app.touch.as_ref().and_then(|t| t.tool);
    if phone {
        // The slide on top, the strip of slides under it; a tool's sheet covers the lower part.
        // Upright, the slide fills the width and the rest is a grid of slides; sideways, a strip.
        let aspect = app.session.active().map_or(0.5625, |d| (d.doc.slide_size.height / d.doc.slide_size.width.max(1.0)) as f32);
        let upright = content.height() > content.width() * 1.2;
        let fitted = (content.width() * aspect + m.text * 3.0).round();
        let sheet_h = (content.height() * 0.58).round();
        let canvas_bottom = if tool.is_some() {
            content.max.y - sheet_h
        } else if upright {
            (content.min.y + fitted).min(content.max.y - m.target * 2.5)
        } else {
            content.max.y - (m.target * 1.9).round()
        };
        let canvas = Rect::from_min_max(content.min, pos2(content.max.x, canvas_bottom));
        slide_canvas(app, ui, canvas);
        let below = Rect::from_min_max(pos2(content.min.x, canvas_bottom), content.max);
        if let Some(tool) = tool {
            tool_sheet(app, ui, below, m, skin, tool, true);
        } else {
            navigator(app, ui, below, m, if upright { Nav::Grid } else { Nav::Strip });
        }
    } else {
        // Filmstrip | slide | tool column.
        let strip_w = (full.width() * 0.15).clamp(m.target * 2.6, m.target * 4.2).round();
        let strip = Rect::from_min_max(content.min, pos2(content.min.x + strip_w, content.max.y));
        navigator(app, ui, strip, m, Nav::Column);
        let mut canvas = Rect::from_min_max(pos2(strip.max.x, content.min.y), content.max);
        if let Some(tool) = tool {
            let col_w = (full.width() * 0.32).clamp(m.target * 7.0, m.target * 10.0).round();
            let col = Rect::from_min_max(pos2(content.max.x - col_w, content.min.y), content.max);
            canvas.max.x = col.min.x;
            slide_canvas(app, ui, canvas);
            tool_sheet(app, ui, col, m, skin, tool, false);
        } else {
            slide_canvas(app, ui, canvas);
        }
    }
}

fn toggle_tool(app: &mut SlideApp, tool: Tool) {
    if let Some(t) = app.touch.as_mut() {
        t.tool = if t.tool == Some(tool) { None } else { Some(tool) };
    }
}

/// ⋯: the File menu's commands in a native sheet.
fn more_sheet(app: &mut SlideApp) {
    let has_path = app.session.active().is_some_and(|d| d.path.is_some());
    let Some(t) = app.touch.as_mut() else { return };
    let mut items = vec![
        ("New Presentation", false, Act::Run("file.new", json!({}))),
        ("Open…", false, Act::Run("app.openDialog", json!({}))),
        (if has_path { "Save" } else { "Save…" }, false, Act::Save),
        ("Save As…", false, Act::Run("app.saveAsDialog", json!({}))),
        ("Export…", false, Act::Run("app.exportDialog", json!({}))),
        ("Print…", false, Act::Run("app.print", json!({}))),
        ("Find…", false, Act::Run("app.find", json!({}))),
        ("Settings…", false, Act::Run("app.preferences", json!({}))),
    ];
    items.push(("Close Presentation", true, Act::Close));
    t.ask("Presentation", items);
}

/// The slide, fitted to `rect`: taps select, a long press edits text (it is a double click), a
/// swipe turns to the next or previous slide.
fn slide_canvas(app: &mut SlideApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::get(ui.ctx());
    ui.painter().rect_filled(rect, 0.0, t.canvas);
    app.ui.zoom = None;
    let mut c = child(ui, rect, "touch-canvas");
    crate::canvas::show(app, &mut c);
}

/// How the slide navigator lays out its thumbnails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nav {
    /// Down the left edge (tablet).
    Column,
    /// Along a strip (a phone held sideways).
    Strip,
    /// Rows of thumbnails under the slide (a phone held upright).
    Grid,
}

/// The slide navigator. A tap goes to a slide; a tap on the slide shown, or a long press, opens
/// the slide's actions; + adds a slide (choosing its layout).
fn navigator(app: &mut SlideApp, ui: &mut Ui, rect: Rect, m: &Metrics, nav: Nav) {
    let t = Tokens::get(ui.ctx());
    let p = ui.painter().clone();
    p.rect_filled(rect, 0.0, t.chrome);
    match nav {
        Nav::Column => {
            p.vline(rect.max.x - 0.5, rect.y_range(), Stroke::new(1.0, t.separator));
        }
        _ => {
            p.hline(rect.x_range(), rect.min.y + 0.5, Stroke::new(1.0, t.separator));
        }
    }
    let Some(st) = app.session.active() else { return };
    let doc = st.doc.clone();
    let cur = st.selection.slide;
    let n = doc.slides.len();
    let aspect = (doc.slide_size.height / doc.slide_size.width.max(1.0)) as f32;
    let pad = (m.text * 0.7).round();
    let number_w = if nav == Nav::Column { m.text * 1.4 } else { 0.0 };
    // Thumbnail size, and each cell's place (index n is the + cell).
    let (tw, cols) = match nav {
        Nav::Column => (rect.width() - pad * 2.0 - number_w, 1),
        Nav::Strip => ((rect.height() - pad * 2.0) / aspect, usize::MAX),
        Nav::Grid => {
            let cols = ((rect.width() / (m.target * 3.3)).floor() as usize).clamp(2, 5);
            ((rect.width() - pad * (cols as f32 + 1.0)) / cols as f32, cols)
        }
    };
    let th = tw * aspect;
    let cell = vec2(tw + pad + number_w, th + pad + if nav == Nav::Grid { m.text } else { 0.0 });
    let place = |i: usize| -> Rect {
        let (col, row) = match nav {
            Nav::Column => (0, i),
            Nav::Strip => (i, 0),
            Nav::Grid => (i % cols, i / cols),
        };
        Rect::from_min_size(pos2(pad + number_w + col as f32 * cell.x, pad + row as f32 * cell.y), vec2(tw, th))
    };
    let last = place(n);
    let content = vec2(
        if nav == Nav::Strip { last.min.x + m.target * 1.3 + pad } else { rect.width() },
        if nav == Nav::Strip { rect.height() } else { last.min.y + m.target * 1.3 + pad },
    );
    let mut c = child(ui, rect, "touch-nav");
    let ppp = c.ctx().pixels_per_point();
    let mut budget = 3u32;
    let mut need_more = false;
    let scroll_key = c.scope_id().with("scrolled-to");
    let changed = c.data_mut(|d| {
        let last: Option<usize> = d.get_temp(scroll_key);
        d.insert_temp(scroll_key, cur);
        last != Some(cur)
    });
    let mut action: Option<(usize, bool)> = None;
    let mut add = false;
    let area = if nav == Nav::Strip { egui::ScrollArea::horizontal() } else { egui::ScrollArea::vertical() };
    area.auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut c, |ui| {
        let (all, _) = ui.allocate_exact_size(content, Sense::hover());
        let origin = all.min.to_vec2();
        for i in 0..n {
            let img = crate::textures::device_pixel_rect(place(i).translate(origin), ppp);
            let resp = ui.interact(img.expand(pad * 0.45), ui.scope_id().with(("slide", i)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == cur, format!("Slide {}", i + 1)));
            let p = ui.painter();
            let near = ui.clip_rect().expand(th * 2.0).intersects(img);
            let hidden = doc.slides.get(i).is_some_and(|s| s.hidden);
            match if near { app.textures.thumb(ui.ctx(), &doc, i, (img.width() * ppp).round() as u32, &mut budget) } else { None } {
                Some(tex) => {
                    let tint = if hidden { Color32::from_white_alpha(140) } else { Color32::WHITE };
                    p.image(tex.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
                }
                None => {
                    p.rect_filled(img, CornerRadius::ZERO, Color32::WHITE);
                    need_more |= near;
                }
            }
            if i == cur {
                p.rect_stroke(img.expand(2.0), CornerRadius::same(3), Stroke::new(3.0, Color32::from_rgb(242, 180, 40)), egui::StrokeKind::Outside);
            } else {
                p.rect_stroke(img, CornerRadius::ZERO, Stroke::new(1.0, t.border), egui::StrokeKind::Outside);
            }
            let num = format!("{}", i + 1);
            let ink = if i == cur { t.text } else { t.text_dim };
            match nav {
                Nav::Column => {
                    p.text(pos2(img.min.x - number_w * 0.55, img.min.y), Align2::CENTER_TOP, num, m.font(0.85), ink);
                }
                Nav::Grid => {
                    p.text(pos2(img.center().x, img.max.y + 2.0), Align2::CENTER_TOP, num, m.font(0.8), ink);
                }
                Nav::Strip => {
                    p.text(img.left_bottom() + vec2(3.0, -2.0), Align2::LEFT_BOTTOM, num, m.font(0.75), Color32::from_gray(90));
                }
            }
            if changed && i == cur {
                ui.scroll_to_rect(img, None);
            }
            if resp.clicked() {
                action = Some((i, i == cur));
            }
            if resp.double_clicked() {
                action = Some((i, true));
            }
        }
        // + New Slide.
        let plus = Rect::from_min_size(last.min, vec2(m.target * 1.1, m.target * 1.1)).translate(origin);
        let plus = if nav == Nav::Strip {
            plus.translate(vec2(0.0, (th - plus.height()) / 2.0))
        } else {
            plus.translate(vec2((tw - plus.width()) / 2.0, 0.0))
        };
        let resp = ui.interact(plus, ui.scope_id().with("new-slide"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "New Slide"));
        ui.painter().rect_stroke(plus.shrink(2.0), 6.0, Stroke::new(1.5, t.text_dim), egui::StrokeKind::Inside);
        chrome::glyph(ui.painter(), plus.shrink(m.text * 0.5), Glyph::Add, t.text_dim);
        if resp.clicked() {
            add = true;
        }
    });
    if need_more {
        ui.ctx().request_repaint();
    }
    if add {
        new_slide_sheet(app);
    }
    if let Some((i, menu)) = action {
        if i != cur {
            let _ = app.run("slide.go", json!({"index": i}));
        } else if menu {
            slide_sheet(app, i);
        }
    }
}

/// The layouts of the presentation's first master, for New Slide.
fn layouts(app: &SlideApp) -> Vec<String> {
    app.session.active().and_then(|d| d.doc.masters.first().map(|m| m.layouts.iter().map(|l| l.name.clone()).collect())).unwrap_or_default()
}

fn new_slide_sheet(app: &mut SlideApp) {
    let names = layouts(app);
    let at = app.session.active().map_or(0, |d| d.selection.slide + 1);
    let Some(t) = app.touch.as_mut() else { return };
    if names.is_empty() {
        let _ = app.run("slide.new", json!({}));
        return;
    }
    let items: Vec<(&str, bool, Act)> = names.iter().map(|n| (n.as_str(), false, Act::Run("slide.new", json!({"layout": n, "at": at})))).collect();
    t.ask("New Slide", items);
}

fn slide_sheet(app: &mut SlideApp, i: usize) {
    let hidden = app.session.active().and_then(|d| d.doc.slides.get(i)).is_some_and(|s| s.hidden);
    let Some(t) = app.touch.as_mut() else { return };
    t.ask(
        &format!("Slide {}", i + 1),
        vec![
            ("Play from Here", false, Act::StartShow(i)),
            ("Duplicate", false, Act::Run("slide.duplicate", json!({"index": i}))),
            (if hidden { "Show Slide" } else { "Skip Slide" }, false, Act::Run("slide.hide", json!({"index": i, "hidden": !hidden}))),
            ("Cut", false, Act::Run("edit.cut", json!({"scope": "slides"}))),
            ("Copy", false, Act::Run("edit.copy", json!({"scope": "slides"}))),
            ("Paste", false, Act::Run("edit.paste", json!({"scope": "slides"}))),
            ("Delete", true, Act::Run("slide.delete", json!({"index": i}))),
        ],
    );
}

// ---------------------------------------------------------------- tool sheets

fn tool_sheet(app: &mut SlideApp, ui: &mut Ui, rect: Rect, m: &Metrics, skin: &Skin, tool: Tool, phone: bool) {
    let (body, done) = chrome::sheet(ui, rect, phone, m, skin, tool.label());
    if done {
        if let Some(t) = app.touch.as_mut() {
            t.tool = None;
        }
        return;
    }
    let mut c = child(ui, body, "touch-sheet");
    chrome::touch_spacing(&mut c, m);
    match tool {
        Tool::Slides => slides_sheet(app, &mut c, m),
        Tool::Insert => insert_sheet(app, &mut c, m),
        Tool::Format => format_sheet(app, &mut c, m, skin),
        Tool::Notes => notes_sheet(app, &mut c, m),
    }
}

/// Phone: every slide in a grid, with the slide actions above it.
fn slides_sheet(app: &mut SlideApp, ui: &mut Ui, m: &Metrics) {
    let Some(st) = app.session.active() else { return };
    let doc = st.doc.clone();
    let cur = st.selection.slide;
    let t = Tokens::get(ui.ctx());
    let w = ui.available_width();
    let pad = m.text;
    let row = Rect::from_min_size(ui.cursor().min + vec2(pad, pad * 0.5), vec2(w - pad * 2.0, m.target));
    ui.allocate_rect(Rect::from_min_size(ui.cursor().min, vec2(w, m.target + pad)), Sense::hover());
    let skin = app.touch.as_ref().map(|t| t.skin).unwrap_or_else(|| Skin::for_dark(t.dark));
    let segs = [Segment::glyph("New", Glyph::Add), Segment::text("Duplicate"), Segment::text("Skip"), Segment::text("Delete")];
    match chrome::segmented(ui, ui.scope_id().with("slide-actions"), row, m, &skin, &segs, None) {
        Some(0) => new_slide_sheet(app),
        Some(1) => {
            let _ = app.run("slide.duplicate", json!({}));
        }
        Some(2) => {
            let hidden = doc.slides.get(cur).is_some_and(|s| s.hidden);
            let _ = app.run("slide.hide", json!({"index": cur, "hidden": !hidden}));
        }
        Some(3) => {
            let _ = app.run("slide.delete", json!({}));
        }
        _ => {}
    }
    let cols = ((w / (m.target * 3.4)).floor() as usize).clamp(2, 6);
    let cell_w = (w - pad) / cols as f32;
    let aspect = (doc.slide_size.height / doc.slide_size.width.max(1.0)) as f32;
    let tw = cell_w - pad;
    let th = tw * aspect;
    let ppp = ui.ctx().pixels_per_point();
    let mut budget = 4u32;
    let mut need_more = false;
    let mut go = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let rows = doc.slides.len().div_ceil(cols);
        let origin = ui.cursor().min;
        let (all, _) = ui.allocate_exact_size(vec2(w, rows as f32 * (th + pad * 2.2) + pad), Sense::hover());
        let _ = all;
        for i in 0..doc.slides.len() {
            let (r, c) = (i / cols, i % cols);
            let img = Rect::from_min_size(origin + vec2(pad + c as f32 * cell_w, pad + r as f32 * (th + pad * 2.2)), vec2(tw, th));
            let img = crate::textures::device_pixel_rect(img, ppp);
            let resp = ui.interact(img.expand(pad * 0.4), ui.scope_id().with(("grid", i)), Sense::click());
            let near = ui.clip_rect().expand(th * 2.0).intersects(img);
            let p = ui.painter();
            match if near { app.textures.thumb(ui.ctx(), &doc, i, (img.width() * ppp).round() as u32, &mut budget) } else { None } {
                Some(tex) => {
                    p.image(tex.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    p.rect_filled(img, 0.0, Color32::WHITE);
                    need_more |= near;
                }
            }
            if i == cur {
                p.rect_stroke(img.expand(2.0), 3.0, Stroke::new(3.0, Color32::from_rgb(242, 180, 40)), egui::StrokeKind::Outside);
            } else {
                p.rect_stroke(img, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Outside);
            }
            p.text(pos2(img.center().x, img.max.y + 3.0), Align2::CENTER_TOP, format!("{}", i + 1), m.font(0.8), t.text_dim);
            if resp.clicked() {
                go = Some(i);
            }
        }
    });
    if need_more {
        ui.ctx().request_repaint();
    }
    if let Some(i) = go {
        let _ = app.run("slide.go", json!({"index": i}));
        if let Some(t) = app.touch.as_mut() {
            t.tool = None;
        }
    }
}

fn insert_sheet(app: &mut SlideApp, ui: &mut Ui, m: &Metrics) {
    let Some(st) = app.session.active() else { return };
    let size = st.doc.slide_size;
    let (sw, sh) = (size.width, size.height);
    let names = layouts(app);
    let at = st.selection.slide + 1;
    let dark = ui.visuals().dark_mode;
    chrome::table_background(ui.painter(), ui.max_rect(), dark);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric((m.text * 0.8) as i8, 0)).show(ui, |ui| {
            chrome::table_header(ui, m, "Content");
            let rows = [
                Row::new("Text Box").accessory(Accessory::None),
                Row::new("Picture…").accessory(Accessory::None),
                Row::new("Table").accessory(Accessory::None),
                Row::new("Chart").accessory(Accessory::None),
                Row::new("Video…").accessory(Accessory::None),
                Row::new("Audio…").accessory(Accessory::None),
            ];
            let box_rect = json!([sw * 0.15, sh * 0.42, sw * 0.7, sh * 0.16]);
            let done = match chrome::table_group(ui, ui.scope_id().with("ins-content"), m, &rows) {
                Some(0) => app.run("insert.textBox", json!({"rect": box_rect, "text": "Text"})).is_ok(),
                Some(1) => app.run("app.insertPictureDialog", json!({})).is_ok(),
                Some(2) => app.run("insert.table", json!({"rows": 3, "cols": 3})).is_ok(),
                Some(3) => app.run("insert.chart", json!({"type": "Column"})).is_ok(),
                Some(4) => app.run("app.insertVideoDialog", json!({})).is_ok(),
                Some(5) => app.run("app.insertAudioDialog", json!({})).is_ok(),
                _ => false,
            };
            ui.add_space(m.text);
            chrome::table_header(ui, m, "Shapes");
            const SHAPES: [(&str, &str); 6] = [
                ("Rectangle", "rect"),
                ("Rounded Rectangle", "roundRect"),
                ("Oval", "ellipse"),
                ("Triangle", "triangle"),
                ("Arrow", "rightArrow"),
                ("Star", "star5"),
            ];
            let rows: Vec<Row<'_>> = SHAPES.iter().map(|(n, _)| Row::new(n).accessory(Accessory::None)).collect();
            let shape = chrome::table_group(ui, ui.scope_id().with("ins-shapes"), m, &rows).and_then(|i| SHAPES.get(i)).map(|(_, preset)| {
                let side = sw.min(sh) * 0.36;
                app.run("shape.insert", json!({"preset": preset, "rect": [(sw - side) / 2.0, (sh - side) / 2.0, side, side]})).is_ok()
            });
            ui.add_space(m.text);
            chrome::table_header(ui, m, "New Slide");
            let rows: Vec<Row<'_>> = names.iter().map(|n| Row::new(n).accessory(Accessory::None).glyph(Glyph::Add)).collect();
            let slide = chrome::table_group(ui, ui.scope_id().with("ins-slide"), m, &rows)
                .and_then(|i| names.get(i))
                .map(|n| app.run("slide.new", json!({"layout": n, "at": at})).is_ok());
            ui.add_space(m.target);
            if done || shape == Some(true) || slide == Some(true) {
                // On a phone the sheet covers the slide: show what was added.
                if let Some(t) = app.touch.as_mut()
                    && m.is_phone(ui.ctx().content_rect().width())
                {
                    t.tool = None;
                }
            }
        });
    });
}

/// Style (Format Shape, or the slide's background with nothing selected) and the ribbon's text,
/// design, transition and animation tools, which scroll sideways.
fn format_sheet(app: &mut SlideApp, ui: &mut Ui, m: &Metrics, skin: &Skin) {
    let page = app.touch.as_ref().map_or(0, |t| t.format_page);
    let w = ui.available_width();
    let pad = (m.text * 0.6).round();
    let row = Rect::from_min_size(ui.cursor().min + vec2(pad, pad * 0.5), vec2(w - pad * 2.0, m.target));
    ui.allocate_rect(Rect::from_min_size(ui.cursor().min, vec2(w, m.target + pad)), Sense::hover());
    let segs: Vec<Segment<'_>> = FORMAT_PAGES.iter().map(|s| Segment::text(s)).collect();
    if let Some(i) = chrome::segmented(ui, ui.scope_id().with("format-pages"), row, m, skin, &segs, Some(page))
        && let Some(t) = app.touch.as_mut()
    {
        t.format_page = i;
    }
    let selected = app.session.active().is_some_and(|d| !d.selection.shapes.is_empty());
    let ribbon = |app: &mut SlideApp, ui: &mut Ui, tab: &str| {
        let h = crate::widgets::RIBBON_H + 12.0;
        egui::ScrollArea::horizontal().id_salt(("touch-ribbon", tab.to_owned())).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_min_height(h);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                crate::ribbon::tab_body(app, ui, tab);
            });
        });
    };
    let pane = |app: &mut SlideApp, ui: &mut Ui, pane: &str| {
        egui::ScrollArea::vertical().id_salt(("touch-pane", pane.to_owned())).auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(pad as i8, 0)).show(ui, |ui| crate::panels::pane_body(app, ui, pane));
        });
    };
    match FORMAT_PAGES.get(page).copied().unwrap_or("Style") {
        "Style" => {
            // A picture, table, chart… also has its ribbon tab.
            if let Some(tab) = crate::ribbon::contextual(app).first().copied() {
                ribbon(app, ui, tab);
            }
            pane(app, ui, if selected { "format" } else { "background" });
        }
        "Text" => {
            ribbon(app, ui, "Home");
            if !selected {
                hint(ui, m, "Select a text box or shape on the slide (tap it) to format its text.");
            }
        }
        "Design" => {
            ribbon(app, ui, "Design");
            pane(app, ui, "designer");
        }
        "Transition" => ribbon(app, ui, "Transitions"),
        _ => {
            ribbon(app, ui, "Animations");
            pane(app, ui, "animation");
        }
    }
}

fn hint(ui: &mut Ui, m: &Metrics, text: &str) {
    ui.add_space(m.text);
    let t = Tokens::get(ui.ctx());
    ui.add(egui::Label::new(egui::RichText::new(text).font(m.font(0.9)).color(t.text_dim)).wrap());
}

/// The speaker notes of the slide shown, saved when the field loses the keyboard (as the
/// desktop's notes pane does).
fn notes_sheet(app: &mut SlideApp, ui: &mut Ui, m: &Metrics) {
    let Some(st) = app.session.active() else { return };
    if st.selection.target != deckcraft_engine::Target::Slides {
        return;
    }
    let (idx, uid) = (st.selection.slide, st.uid);
    let id = egui::Id::unique("touch_notes_edit");
    let focused = ui.ctx().memory(|mem| mem.has_focus(id));
    if app.notes_buf.2.edited && (!focused || app.notes_buf.0 != uid || app.notes_buf.1 != idx) {
        app.notes_buf.2.edited = false;
        if app.notes_buf.0 == uid {
            let _ = app.run("slide.notes", json!({"body": app.notes_buf.2.body, "index": app.notes_buf.1}));
        }
    }
    let notes = app.session.active().and_then(|st| st.current_slide()).map(|s| s.notes.clone()).unwrap_or_default();
    if app.notes_buf.0 != uid || app.notes_buf.1 != idx || (!focused && app.notes_buf.2.body != notes) {
        app.notes_buf = (uid, idx, crate::notes::Draft::new(&notes));
    }
    let mut draft = app.notes_buf.2.clone();
    let look = crate::notes::Look { size: (m.text * 1.05).round(), color: None };
    ui.add_space(m.text * 0.5);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric((m.text * 0.8) as i8, 0)).show(ui, |ui| {
            ui.label(egui::RichText::new(format!("Slide {}", idx + 1)).font(m.bold_font(0.9)));
            let out = crate::notes::editor(ui, &mut draft, &look, |e| {
                e.id(id).hint_text("Tap to add speaker notes").desired_width(f32::INFINITY).desired_rows(6)
            });
            if out.response.lost_focus() && draft.edited {
                draft.edited = false;
                let _ = app.run("slide.notes", json!({"body": draft.body, "index": idx}));
            }
        });
    });
    app.notes_buf.2 = draft;
}

/// Lays `add` out `side` points in from the left (a margin wider than `egui::Margin`'s 127).
fn centred<R>(ui: &mut Ui, side: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        ui.add_space(side);
        ui.vertical(add).inner
    })
    .inner
}
