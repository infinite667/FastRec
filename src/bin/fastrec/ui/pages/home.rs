//! Home: a stopwatch with the seconds instant replay holds, laid over the latest
//! clip, the clips before that one in a row, and four gauges at the bottom (the
//! recorder, the most played game, your clips, storage). It is sized to fit the
//! window; only a small window scrolls.

use std::time::Duration;

use egui::{Align, Align2, Color32, CursorIcon, Id, Layout, Pos2, Rect, RichText, Rounding, Sense, Ui, Vec2};
use fastrec::ipc::Request;
use fastrec::library::ClipRecord;
use fastrec::ui_kit::theme::{color, radius, space, text};
use fastrec::ui_kit::{dial, icons, Button, Toggle};

use super::{library, stills, topbar, widgets, LibraryView};
use crate::state::{NavTab, FastRecUiState, SettingsCategory};
use crate::ui::{format_m_ss, paint_game_badge, tr_ui};

/// Between two gauges.
const GAP: f32 = space::XXL;
/// Clips in the row under the latest one.
const ROW: usize = 5;
const GAUGE_H: f32 = 74.0;
const HEAD_H: f32 = 22.0;
/// The least height of the part with the latest clip; a lower window scrolls.
const LATEST_MIN: f32 = 230.0;
/// Room above the latest clip, under the bar.
const TOP: f32 = space::XS;
/// The page shows through between the dial and the picture under it.
const DIAL_EDGE: f32 = 13.0;
/// Height of the page title; the zoom notice sits level with it.
pub(in crate::ui) const TITLE_H: f32 = 28.0;

pub(super) fn render(ui: &mut Ui, state: &mut FastRecUiState, now_secs: f64) {
    let view = ui.clip_rect();
    let left = ui.max_rect().left();
    let right = ui.max_rect().right() - widgets::SCROLL_GUTTER;
    let height = view.height().max(TOP + LATEST_MIN + HEAD_H + space::MD + row_size(right - left, ROW).1 + gauges_height(right - left) + space::XXL * 3.0);
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(view));
    egui::ScrollArea::vertical().id_salt("page_home_scroll").auto_shrink([false, false]).show(&mut c, |ui| {
        let (page, _) = ui.allocate_exact_size(Vec2::new(view.width(), height), Sense::hover());
        content(ui, state, Rect::from_min_max(Pos2::new(left, page.top() + TOP), Pos2::new(right, page.top() + height)), now_secs);
    });
}

/// Places in the row of clips and its height. Four fill the row too, and are
/// all a narrow window shows.
fn row_size(width: f32, clips: usize) -> (usize, f32) {
    let most = if width < 900.0 { ROW - 1 } else { ROW };
    let cols = clips.clamp(ROW - 1, most);
    let w = (width - library::CARD_GAP * (cols - 1) as f32) / cols as f32;
    (cols, (w * 9.0 / 16.0).round() + library::INFO_H)
}

fn content(ui: &mut Ui, state: &mut FastRecUiState, page: Rect, now_secs: f64) {
    let gap = space::XXL;
    let gauges = page.with_min_y(page.bottom() - gap - gauges_height(page.width())).with_max_y(page.bottom() - gap);
    gauge_row(ui, state, gauges, now_secs);

    let recent = library::recent_clips(state);
    let clips: Vec<ClipRecord> = recent.iter().take(1 + ROW).filter_map(|&i| state.snapshot.library.clips.get(i)).cloned().collect();
    let Some((first, rest)) = clips.split_first() else {
        no_clips(ui, state, page.with_max_y(gauges.top() - gap), now_secs);
        return;
    };
    let mut hero = page.with_max_y(gauges.top() - gap);
    if !rest.is_empty() {
        let (cols, h) = row_size(page.width(), rest.len());
        let line = page.with_min_y(gauges.top() - gap - h).with_max_y(gauges.top() - gap);
        let head = page.with_min_y(line.top() - space::MD - HEAD_H).with_max_y(line.top() - space::MD);
        hero.max.y = head.top() - gap + space::XS;
        if heading(ui, head, "Recently clipped") {
            open_library(state, None);
        }
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(line));
        library::clip_grid(&mut c, state, &recent[1..], library::Source::Library, Some(cols), now_secs);
    }
    let r = (hero.height() / 2.0).min(hero.width() * 0.17).min(190.0);
    let center = Pos2::new(hero.left() + r, hero.center().y);
    latest(ui, state, hero.with_min_x(center.x), center, r + DIAL_EDGE, first, now_secs);
    replay_dial(ui, state, center, r, now_secs);
}

/// A section title, with "See all" at the right. True when that is pressed.
fn heading(ui: &Ui, r: Rect, title: &str) -> bool {
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, tr_ui(title), text::title(), color::TEXT);
    let g = ui.painter().layout_no_wrap(tr_ui("See all").to_owned(), text::body(), Color32::PLACEHOLDER);
    let at = Align2::RIGHT_CENTER.anchor_size(r.right_center(), g.size());
    let resp = ui.interact(at.expand(space::SM), Id::new(("page_home_all", title)), Sense::click());
    ui.painter().galley(at.min, g, if resp.hovered() { color::TEXT } else { color::TEXT_MUTED });
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Shows the library, filtered to one game or with everything.
pub(super) fn open_library(state: &mut FastRecUiState, game: Option<String>) {
    state.pages.view = LibraryView::All;
    state.pages.game_filter = game;
    state.navigate(NavTab::AllClips);
}

// ---------------------------------------------------------------------------
// The dial

/// A turn of the dial is the length of a clip. The hand is the moment that is
/// recorded now; the marks behind it are the seconds a clip would have, the
/// oldest ones dimmest. A click does what the key does.
fn replay_dial(ui: &Ui, state: &mut FastRecUiState, center: Pos2, r: f32, now_secs: f64) {
    let snap = &state.snapshot;
    let own = snap.capture.game.as_deref().and_then(|g| snap.config.profile(g)).and_then(|p| p.clip_length);
    let length = own.unwrap_or(snap.config.replay.length).seconds().max(1);
    let held = crate::dev::held_secs().unwrap_or(snap.capture.held_secs).min(length);
    let filming = snap.recording.on;
    let on = snap.capture.wanted && state.link.up;
    let running = filming || on && held > 0;
    let clock = fastrec::win_ffi::unix_now_secs().unsigned_abs();
    let turn = |secs: u64, of: u32| (secs % u64::from(of)) as f32 / of as f32;

    let resp = ui.interact(Rect::from_center_size(center, Vec2::splat(r * 2.0)), Id::new("page_home_dial"), Sense::click());
    let over = resp.hovered();
    let p = ui.painter();
    p.circle_filled(center, r, dial::blend(color::SIDE, color::SURFACE, ui.ctx().animate_bool_with_time(resp.id, over, 0.12)));
    let (at, lit, hand) = if filming {
        let at = turn(snap.recording.secs, 60);
        (at, at.max(1.0 / 60.0), color::DANGER)
    } else if running {
        // One more, so that a full dial has no gap.
        (turn(clock, length), if held + 1 >= length { 1.0 } else { held as f32 / length as f32 }, color::ACCENT_DEFAULT)
    } else {
        (0.0, 0.0, color::ACCENT_DEFAULT)
    };
    dial::Dial { center, radius: r - r * 0.05, at, lit, hand, running }.paint(p);

    let (what, big, below) = if filming {
        ("Recording", format_m_ss(snap.recording.secs as f32), String::new())
    } else if !state.link.up {
        ("Instant replay", "\u{2013}:\u{2013}\u{2013}".to_owned(), tr_ui("Starting…").to_owned())
    } else if !on {
        ("Instant replay", tr_ui("Off").to_owned(), tr_ui("Click to turn on").to_owned())
    } else if held == 0 {
        ("Instant replay", format_m_ss(0.0), tr_ui("Waiting for a picture").to_owned())
    } else {
        ("Ready to save", format_m_ss(held as f32), format!("{} {}", tr_ui("of"), format_m_ss(length as f32)))
    };
    let small = if r > 95.0 { text::label() } else { text::caption() };
    let ink = if filming { color::DANGER } else if running { color::ACCENT_DEFAULT } else { color::TEXT_MUTED };
    let line = |y: f32, words: &str, font: egui::FontId, ink: Color32, w: f32| {
        let words = widgets::fit(ui, words, font.clone(), r * w);
        ui.painter().text(center + Vec2::new(0.0, r * y), Align2::CENTER_CENTER, words, font, ink);
    };
    line(-0.44, tr_ui(what), small.clone(), ink, 1.2);
    // Long times get smaller letters.
    let size = r * if big.len() > 5 { 0.40 } else { 0.52 };
    line(-0.08, &big, text::reading(size), if running { color::TEXT_BRIGHT } else { color::TEXT_DIM }, 1.6);
    line(0.23, &below, small, color::TEXT_MUTED, 1.3);
    let keys = &snap.config.keys;
    let combo = if filming { &keys.record } else { &keys.save_clip };
    if (on || filming) && r > 80.0 && !combo.trim().is_empty() && !combo.eq_ignore_ascii_case("none") {
        let w = widgets::keycap_width(ui, combo);
        if w < r {
            widgets::keycap(ui, center + Vec2::new(-w / 2.0, r * 0.50), combo);
        }
    }
    if running {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }

    let (tip, does) = if filming {
        ("Stop the recording", Request::Record)
    } else if on {
        ("Save a clip now", Request::SaveClip)
    } else {
        ("Turn on instant replay", Request::Replay(true))
    };
    let far = resp.hover_pos().is_some_and(|at| at.distance(center) > r);
    if far || !state.link.up {
        return;
    }
    if resp.on_hover_text(tr_ui(tip)).on_hover_cursor(CursorIcon::PointingHand).clicked() {
        state.dispatch_ipc(does, now_secs);
    }
}

// ---------------------------------------------------------------------------
// Gauges

/// Two and two in a narrow window.
fn gauge_columns(width: f32) -> usize {
    if width < 860.0 { 2 } else { 4 }
}

fn gauges_height(width: f32) -> f32 {
    (GAUGE_H + space::LG) * (4 / gauge_columns(width)) as f32 - space::LG
}

/// Four gauges in one row: the recorder, your most played game, your clips and
/// storage. The ruler of each shows a share: how full it is, or how much of all.
fn gauge_row(ui: &mut Ui, state: &mut FastRecUiState, area: Rect, now_secs: f64) {
    let cols = gauge_columns(area.width());
    let w = (area.width() - GAP * (cols - 1) as f32) / cols as f32;
    let cell = |i: usize| Rect::from_min_size(area.min + Vec2::new((w + GAP) * (i % cols) as f32, (GAUGE_H + space::LG) * (i / cols) as f32), Vec2::new(w, GAUGE_H));
    recorder_gauge(ui, state, cell(0), now_secs);
    most_played_gauge(ui, state, cell(1));
    clips_gauge(ui, state, cell(2));
    storage_gauge(ui, state, cell(3));
}

struct Gauge<'a> {
    /// What is lit of the ruler, from 0 to 1, and in which colour.
    share: f32,
    ink: Color32,
    name: &'a str,
    value: &'a str,
    line: &'a str,
}

impl Gauge<'_> {
    /// Draws it, with `end` left free at the right of the value.
    fn paint(self, ui: &Ui, cell: Rect, start: f32, end: f32) {
        let p = ui.painter();
        dial::ruler(p, cell.left_top(), cell.right_top(), Vec2::new(0.0, 9.0), self.share, self.ink);
        let x = cell.left() + start;
        let room = (cell.right() - end - x).max(40.0);
        let small = text::caption();
        p.text(Pos2::new(x, cell.top() + 23.0), Align2::LEFT_CENTER, widgets::fit(ui, tr_ui(self.name), small.clone(), room), small.clone(), color::TEXT_MUTED);
        let big = text::reading(19.0);
        p.text(Pos2::new(x, cell.top() + 44.0), Align2::LEFT_CENTER, widgets::fit(ui, self.value, big.clone(), room), big, color::TEXT);
        p.text(Pos2::new(x, cell.top() + 65.0), Align2::LEFT_CENTER, widgets::fit(ui, self.line, small.clone(), room), small, color::TEXT_DIM);
    }
}

/// A child UI for a control at the right of a gauge.
fn gauge_control(ui: &mut Ui, cell: Rect, width: f32) -> Ui {
    let r = Rect::from_min_max(Pos2::new(cell.right() - width, cell.top() + 24.0), Pos2::new(cell.right(), cell.top() + 64.0));
    ui.new_child(egui::UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)))
}

/// What is recorded, and the switch for instant replay.
fn recorder_gauge(ui: &mut Ui, state: &mut FastRecUiState, cell: Rect, now_secs: f64) {
    let snap = &state.snapshot;
    let on = snap.capture.wanted;
    let length = snap.config.replay.length;
    let share = crate::dev::held_secs().unwrap_or(snap.capture.held_secs) as f32 / length.seconds().max(1) as f32;
    let keeps = if on { format!("{} {}", tr_ui("Keeping the last"), tr_ui(length.settings_label())) } else { tr_ui("Turn it on to make clips.").to_owned() };
    let line = format!("{keeps}  \u{b7}  {}", snap.config.top_bar_quality_label());
    let value = topbar::recorder_status(state).0;
    Gauge { share: if on { share } else { 0.0 }, ink: color::ACCENT_DEFAULT, name: "Instant replay", value: &value, line: &line }.paint(ui, cell, 0.0, 50.0);
    let mut c = gauge_control(ui, cell, 48.0);
    let mut v = on;
    if c.add(Toggle::new(&mut v, color::ACCENT_DEFAULT)).changed() {
        state.dispatch_ipc(Request::Replay(v), now_secs);
    }
}

/// The game with the most clips: its icon, name and clip count. A click
/// opens the library filtered to it.
fn most_played_gauge(ui: &mut Ui, state: &mut FastRecUiState, cell: Rect) {
    // Desktop recordings are not a game.
    let top = library::game_list(state)
        .into_iter()
        .find(|(g, _)| !library::is_unknown_game(g) && !g.eq_ignore_ascii_case("Desktop"));
    let Some((game, n)) = top else {
        Gauge { share: 0.0, ink: color::TEXT_MUTED, name: "Most played", value: "\u{2013}", line: tr_ui("No games yet") }.paint(ui, cell, 0.0, 0.0);
        return;
    };
    let resp = ui.interact(cell, Id::new("page_home_most_played"), Sense::click());
    let share = n as f32 / state.snapshot.library.clips.len().max(1) as f32;
    let line = format!("{n} {}", tr_ui(if n == 1 { "clip" } else { "clips" }));
    let ink = if resp.hovered() { color::TEXT } else { color::TEXT_MUTED };
    Gauge { share, ink, name: "Most played", value: library::game_label(&game), line: &line }.paint(ui, cell, 50.0, 0.0);
    let tile = Rect::from_min_size(Pos2::new(cell.left(), cell.top() + 26.0), Vec2::splat(38.0));
    paint_game_badge(ui, state, tile, &game, color::TEXT_DIM);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        open_library(state, Some(game));
    }
}

fn storage_gauge(ui: &mut Ui, state: &mut FastRecUiState, cell: Rect) {
    let used = state.used_storage_gb();
    let cap = state.snapshot.config.library.limit_gb as f32;
    let warning = state.snapshot.library.warning;
    let (share, line) = if cap > 0.0 {
        ((used / cap).clamp(0.0, 1.0), format!("{} {}", tr_ui("of"), widgets::short_gb(cap)))
    } else {
        (0.0, tr_ui("used").to_owned())
    };
    let bad = warning.is_some() || share > 0.9;
    let ink = if bad { color::WARNING } else { color::TEXT_MUTED };
    let name = warning.map_or("Storage", |w| w.title());
    Gauge { share, ink, name, value: &widgets::short_gb(used), line: &line }.paint(ui, cell, 0.0, 76.0);
    let mut c = gauge_control(ui, cell, 74.0);
    let r = c.add(egui::Label::new(RichText::new(tr_ui("Manage")).font(text::body()).color(color::TEXT_MUTED)).sense(Sense::click()));
    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        state.open_settings(SettingsCategory::Storage, 0);
    }
}

/// Total clips, with this week's count and time recorded underneath.
fn clips_gauge(ui: &Ui, state: &FastRecUiState, cell: Rect) {
    let now = fastrec::win_ffi::unix_now_secs();
    let clips = &state.snapshot.library.clips;
    let week = clips.iter().filter(|c| now - c.made_at < 7 * 86_400).count();
    let mins = (clips.iter().map(|c| c.secs).sum::<f32>() / 60.0).round() as u32;
    let time = if mins >= 60 { format!("{}h {}m", mins / 60, mins % 60) } else { format!("{mins}m") };
    let n = clips.len();
    let value = format!("{n} {}", tr_ui(if n == 1 { "clip" } else { "clips" }));
    let line = format!("{week} {}  \u{b7}  {time} {}", tr_ui("this week"), tr_ui("recorded"));
    let share = week as f32 / n.max(1) as f32;
    Gauge { share, ink: color::TEXT_MUTED, name: "Your clips", value: &value, line: &line }.paint(ui, cell, 0.0, 0.0);
}

// ---------------------------------------------------------------------------
// Recently clipped

fn clip_name(clip: &ClipRecord) -> (String, bool) {
    let auto = library::is_auto_title(&clip.title, &clip.game);
    (if auto { tr_ui("Untitled").to_owned() } else { clip.title.clone() }, auto)
}

/// Click opens the clip, right click its menu.
fn clip_click(ui: &Ui, state: &mut FastRecUiState, resp: egui::Response, clip: &ClipRecord, now_secs: f64) {
    if state.pages.clip_menu.is_some_and(|(id, _)| id == clip.id) {
        widgets::chosen_edge(ui.painter(), resp.rect);
    }
    if resp.secondary_clicked() {
        if let Some(at) = resp.interact_pointer_pos() {
            library::open_clip_menu(ui.ctx(), state, clip.id, at);
        }
    } else if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        state.open_clip_modal_with_ctx(ui.ctx(), clip, now_secs);
    }
}

/// A sharp picture of the clip filling `rect`; it plays while `over`. Gives
/// how far it has played.
fn clip_picture(ui: &Ui, state: &mut FastRecUiState, rect: Rect, round: Rounding, clip: &ClipRecord, over: bool) -> f32 {
    let ctx = ui.ctx();
    let want_w = ((rect.height() * 16.0 / 9.0).max(rect.width()) * ctx.pixels_per_point()).ceil().clamp(320.0, 1920.0) as u32;
    let mut at = 0.0;
    let mut tex = state.pages.poster.of_clip(ctx, clip, want_w).or_else(|| state.get_or_load_thumbnail(ctx, &clip.picture));
    if over {
        let (frame, pos) = super::hover_play::frame_for(ctx, state, clip, None, want_w);
        (tex, at) = (frame.or(tex), pos);
    }
    ui.painter().rect_filled(rect, round, color::RAISED);
    if let Some(t) = tex {
        crate::art::paint_rounded_image(ui.painter(), t.id(), rect, round, stills::fill_uv(t.size_vec2(), rect), Color32::WHITE);
    }
    at
}

/// The latest clip. The dial lies on its left edge: `cut` around `dial` stays free.
fn latest(ui: &mut Ui, state: &mut FastRecUiState, rect: Rect, dial: Pos2, cut: f32, clip: &ClipRecord, now_secs: f64) {
    let resp = ui.interact(rect, Id::new("page_home_latest"), Sense::click());
    let over = ui.rect_contains_pointer(rect);
    let round = Rounding { nw: 0.0, ne: radius::LG, sw: 0.0, se: radius::LG };
    let played = clip_picture(ui, state, rect, round, clip, over);
    crate::art::paint_rounded_image(ui.painter(), shade(ui.ctx()).id(), rect, round, WHOLE, Color32::WHITE);
    ui.painter().circle_filled(dial, cut, color::BG);

    let left = dial.x + cut + space::XL;
    let foot = rect.bottom() - space::XL;
    let row = Rect::from_min_max(Pos2::new(left, foot - 38.0), Pos2::new(rect.right() - space::XL, foot));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));
    c.spacing_mut().item_spacing.x = space::SM;
    let watch = c.add(Button::accent("Watch").icon(icons::PLAY)).clicked();
    let edit = c.add(Button::secondary("Edit").icon(icons::EDIT)).clicked();
    let copy = c.add(Button::secondary("Copy").icon(icons::COPY)).clicked();
    let used = c.min_rect().right();

    let mut pressed = false;
    if over {
        // How far the preview is and its sound, level with the buttons.
        let sound = Rect::from_center_size(Pos2::new(row.right() - 10.0, row.center().y), Vec2::splat(28.0));
        pressed = library::sound_toggle(ui, state, sound, Id::new("page_home_latest_sound"));
        let end = sound.left() - space::SM;
        let long = 180.0_f32.min(end - used - space::LG);
        if long > 40.0 {
            fastrec::ui_kit::progress_line(ui.painter(), end - long, end, row.center().y, played, 0.0);
        }
    }

    let room = (row.width() * 0.9).min(560.0);
    let font = text::reading(if rect.height() > 330.0 { 32.0 } else { 24.0 });
    let ago = clip.relative_time(fastrec::win_ffi::unix_now_secs());
    let size = crate::ui::format_file_size(clip.bytes);
    let line = format!("{}  \u{b7}  {}  \u{b7}  {}  \u{b7}  {size}", library::game_label(&clip.game), tr_ui(&ago), clip.duration_str());
    let y = row.top() - space::LG - 9.0;
    let mut x = left;
    if !library::is_unknown_game(&clip.game) {
        paint_game_badge(ui, state, Rect::from_center_size(Pos2::new(x + 9.0, y), Vec2::splat(18.0)), &clip.game, color::TEXT_DIM);
        x += 18.0 + space::SM;
    }
    let p = ui.painter();
    p.text(Pos2::new(x, y), Align2::LEFT_CENTER, widgets::fit(ui, &line, text::body(), room), text::body(), color::TEXT);
    let y = y - 12.0 - font.size * 0.6;
    p.text(Pos2::new(left, y), Align2::LEFT_CENTER, widgets::fit(ui, &clip_name(clip).0, font.clone(), room), font.clone(), color::TEXT_BRIGHT);
    let y = y - font.size * 0.6 - 12.0;
    if y > rect.top() + space::LG {
        p.text(Pos2::new(left, y), Align2::LEFT_CENTER, tr_ui("Your latest clip"), text::label(), color::TEXT);
    }

    // Under the dial it is the dial that is clicked.
    let on_dial = resp.interact_pointer_pos().is_some_and(|at| at.distance(dial) < cut);
    if watch {
        state.open_clip_modal_with_ctx(ui.ctx(), clip, now_secs);
    } else if edit {
        crate::ui::editor::open(&ui.ctx().clone(), state, clip);
    } else if copy {
        library::copy_clip(state, clip, now_secs);
    } else if !pressed && !on_dial {
        clip_click(ui, state, resp, clip, now_secs);
    }
}

const WHOLE: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1.0, 1.0) };

/// Darkens the lower left of the big picture, for the text. A picture, so that
/// it can have round corners.
fn shade(ctx: &egui::Context) -> egui::TextureHandle {
    let id = Id::new("page_home_shade");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    const N: usize = 128;
    let smooth = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        v * v * (3.0 - 2.0 * v)
    };
    let mut img = egui::ColorImage::new([N, N], Color32::TRANSPARENT);
    for (i, dot) in img.pixels.iter_mut().enumerate() {
        let (x, y) = ((i % N) as f32 / (N - 1) as f32, (i / N) as f32 / (N - 1) as f32);
        let side = 0.55 * (1.0 - smooth(x / 0.8));
        let foot = 0.88 * smooth((y - 0.2) / 0.75);
        *dot = color::SIDE.gamma_multiply(1.0 - (1.0 - side) * (1.0 - foot));
    }
    let t = ctx.load_texture("home_shade", img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// First run: nothing saved yet. The dial has the page to itself.
fn no_clips(ui: &Ui, state: &mut FastRecUiState, rect: Rect, now_secs: f64) {
    const WORDS_H: f32 = 84.0;
    let r = ((rect.height() - WORDS_H) / 2.0).min(rect.width() * 0.3).min(210.0);
    let center = Pos2::new(rect.center().x, rect.center().y - WORDS_H / 2.0);
    replay_dial(ui, state, center, r, now_secs);
    let p = ui.painter();
    let y = center.y + r + 36.0;
    p.text(Pos2::new(center.x, y), Align2::CENTER_CENTER, tr_ui("Your clips will show up here"), text::heading(), color::TEXT);
    p.text(Pos2::new(center.x, y + 28.0), Align2::CENTER_CENTER, tr_ui("Play a game and press your clip key"), text::body(), color::TEXT_MUTED);
}
