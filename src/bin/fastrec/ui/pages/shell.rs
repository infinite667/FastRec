//! The window around every page: a column at the left with the names of the
//! pages and a ruler along it, whose orange hand slides to the page that is
//! open, and the bar with the recorder above the page.

use egui::{Align, Color32, CursorIcon, Id, Layout, Margin, Pos2, Rect, Sense, Ui, Vec2, ViewportCommand};
use fastrec::ui_kit::theme::{color, space, text};
use fastrec::ui_kit::{dial, icons};

use super::{folders, library, topbar, widgets, LibraryView};
use crate::state::{NavTab, FastRecUiState, SettingsCategory};
use crate::ui::tr_ui;

/// The column in a narrow window: only icons. The logo of the editors has this
/// much room as well.
pub(super) const RAIL_W: f32 = 64.0;
const COLUMN_W: f32 = 212.0;
/// A window narrower than this has no room for the names.
const NAMES_FROM: f32 = 1180.0;

fn has_names(ctx: &egui::Context) -> bool {
    ctx.screen_rect().width() >= NAMES_FROM
}

fn column_width(ctx: &egui::Context) -> f32 {
    if has_names(ctx) { COLUMN_W } else { RAIL_W }
}

/// Draws the whole window except shared overlays (clip viewer,
/// dialogs, toasts), which `render_app` draws on top.
pub(in crate::ui) fn render_shell(
    ctx: &egui::Context,
    state: &mut FastRecUiState,
    now_secs: f64,
    modal_blocking: bool,
) {
    // Scroll bars, applied once (marked by the 12 px strip they reserve).
    if ctx.style().spacing.scroll.floating_allocated_width != 12.0 {
        ctx.style_mut(|s| {
            // Thin and always faintly visible; on hover it widens a little, in
            // grey (never white), inside its own reserved strip on the right,
            // so it never covers the content.
            let mut sc = egui::style::ScrollStyle::floating();
            sc.bar_width = 8.0;
            sc.floating_width = 4.0;
            sc.floating_allocated_width = 12.0;
            sc.bar_inner_margin = 2.0;
            sc.bar_outer_margin = 2.0;
            sc.handle_min_length = 40.0;
            sc.foreground_color = false;
            sc.dormant_background_opacity = 0.0;
            sc.active_background_opacity = 0.0;
            sc.interact_background_opacity = 0.3;
            sc.dormant_handle_opacity = 0.7;
            sc.active_handle_opacity = 0.9;
            sc.interact_handle_opacity = 1.0;
            s.spacing.scroll = sc;
            // Track and handle colours (the handle uses the widget fills).
            s.visuals.extreme_bg_color = color::RAISED;
            s.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(58, 86, 91);
            s.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(84, 114, 118);
            s.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(110, 140, 143);
        });
    }
    let has_some = matches!(state.pages.view, LibraryView::Trash | LibraryView::Favorites);
    let shows_them = state.browsing.page == NavTab::Screenshots || state.browsing.page == NavTab::AllClips && has_some;
    if !shows_them {
        state.pages.screenshots.rest();
    }
    if state.browsing.page == NavTab::Favorites {
        state.pages.view = LibraryView::Favorites;
        state.browsing.page = NavTab::AllClips;
    }

    render_column(ctx, state);

    egui::TopBottomPanel::top("page_top_nav")
        .exact_height(topbar::BAR_H)
        .show_separator_line(false)
        .frame(egui::Frame::none().fill(color::BG))
        .show(ctx, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                topbar::render(ui, ctx, state, now_secs);
            });
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(color::BG))
        .show(ctx, |ui| {
            let frame = ui.max_rect();
            let content = Rect::from_min_max(
                Pos2::new(frame.left() + space::XXL + 4.0, frame.top() + space::MD),
                // The scroll bar sits in the right margin, near the window edge,
                // not over the content (headers use `widgets::above_scroll`).
                Pos2::new(frame.right() - 14.0, frame.bottom()),
            );
            let mut c = ui.new_child(
                egui::UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Min)),
            );
            c.set_clip_rect(frame);
            if modal_blocking {
                c.disable();
            }
            match state.browsing.page {
                NavTab::Home => super::home::render(&mut c, state, now_secs),
                NavTab::Projects => super::projects::render(&mut c, state),
                NavTab::Screenshots => super::screenshots::render(&mut c, state, now_secs),
                NavTab::Settings => super::settings::render(&mut c, state, now_secs),
                _ => library::render_page(&mut c, state, now_secs),
            }
        });

    super::hover_play::end_frame(state);
    // Warm the GPU video decoder once, so the first hover preview or clip
    // opened starts instantly (a no-op after the first call).
    if let Some(c) = state.snapshot.library.clips.last() {
        fastrec::player::prewarm_video(std::path::Path::new(&c.file));
    }
    // The viewer shows its own.
    if state.viewer.clip.is_none() {
        library::render_clip_menu(ctx, state, now_secs);
    }
    folders::render_dialogs(ctx, state, now_secs);
    library::render_details(ctx, state, now_secs);
}

/// The middle of the strip every page keeps free at its top, beside the title.
pub(in crate::ui) fn title_line(ctx: &egui::Context) -> Pos2 {
    let screen = ctx.screen_rect();
    let x = (screen.left() + column_width(ctx) + screen.right()) / 2.0;
    Pos2::new(x, screen.top() + topbar::BAR_H + space::MD + super::home::TITLE_H / 2.0)
}

/// One name in the column. The page that is open is told apart by the hand.
struct Entry<'a> {
    icon: &'a str,
    name: &'a str,
    /// At the right end, if there are names.
    note: &'a str,
    open: bool,
}

const ENTRY_H: f32 = 40.0;
const RULER_W: f32 = 10.0;

/// The column as it is drawn: where the hand has to go is known at the end.
struct Column {
    names: bool,
    hand: Option<f32>,
}

impl Column {
    fn entry(&mut self, ui: &mut Ui, e: Entry) -> bool {
        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ENTRY_H), Sense::click());
        if e.open {
            self.hand = Some(r.center().y);
        }
        let lit = ui.ctx().animate_bool_with_time(resp.id, e.open || resp.hovered(), 0.12);
        let ink = |rest: Color32| dial::blend(rest, if e.open { color::TEXT_BRIGHT } else { color::TEXT }, lit);
        let p = ui.painter();
        icons::paint(p, Pos2::new(ui.max_rect().left() + RAIL_W / 2.0, r.center().y), e.icon, 19.0, ink(color::TEXT_DIM));
        if self.names {
            let left = ui.max_rect().left() + RAIL_W - space::XS;
            let note = p.layout_no_wrap(e.note.to_owned(), text::caption(), color::TEXT_DIM);
            let end = r.right() - RULER_W - space::MD;
            let room = end - left - note.size().x - space::XS;
            p.text(Pos2::new(left, r.center().y), egui::Align2::LEFT_CENTER, widgets::fit(ui, tr_ui(e.name), text::nav(), room), text::nav(), ink(color::TEXT_MUTED));
            // The hand lies here on the page that is open.
            if !e.open {
                p.galley(Pos2::new(end - note.size().x, r.center().y - note.size().y / 2.0), note, color::TEXT_DIM);
            }
        }
        let mut resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if !self.names {
            let tip = if e.note.is_empty() { tr_ui(e.name).to_owned() } else { format!("{}  \u{b7}  {}", tr_ui(e.name), e.note) };
            resp = resp.on_hover_text(tip);
        }
        resp.clicked()
    }
}

fn render_column(ctx: &egui::Context, state: &mut FastRecUiState) {
    let names = has_names(ctx);
    egui::SidePanel::left("page_rail")
        .exact_width(column_width(ctx))
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::none().fill(color::SIDE).inner_margin(Margin { bottom: space::MD, ..Margin::ZERO }))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let whole = ui.max_rect();
            let marks = Rect::from_min_max(Pos2::new(whole.right() - RULER_W, whole.top() + topbar::BAR_H), Pos2::new(whole.right(), whole.bottom()));
            dial::ruler(ui.painter(), marks.right_top(), marks.right_bottom(), Vec2::new(-RULER_W, 0.0), 0.0, color::LINE);
            title(ui, state, names);
            ui.add_space(space::SM);
            let mut column = Column { names, hand: None };
            pages(ui, state, &mut column);
            if let Some(y) = column.hand {
                let y = ui.ctx().animate_value_with_time(Id::new("page_hand"), y, 0.22);
                let len = if names { 26.0 } else { 15.0 };
                let from = Pos2::new(whole.right(), y);
                dial::hand(ui.painter(), from, from - Vec2::new(len, 0.0), 6.0, color::ACCENT_DEFAULT);
            }
        });
}

/// The logo and the name. Also a handle to drag the window.
fn title(ui: &mut Ui, state: &mut FastRecUiState, names: bool) {
    let (place, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), topbar::BAR_H), Sense::click_and_drag());
    if let Some(tex) = &state.pictures.app_icon {
        let r = Rect::from_center_size(Pos2::new(place.left() + RAIL_W / 2.0, place.center().y), Vec2::splat(30.0));
        ui.painter().image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
    if names {
        ui.painter().text(Pos2::new(place.left() + RAIL_W - space::XS, place.center().y), egui::Align2::LEFT_CENTER, "FastRec", text::reading(20.0), color::TEXT);
    }
    if resp.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if resp.clicked() {
        state.navigate(NavTab::Home);
    }
}

fn pages(ui: &mut Ui, state: &mut FastRecUiState, column: &mut Column) {
    let tab = state.browsing.page;
    let on_lib = tab == NavTab::AllClips;
    let view = state.pages.view.clone();
    let storage_page = tab == NavTab::Settings && state.settings.category == SettingsCategory::Storage;
    let plain = |icon, name, open| Entry { icon, name, note: "", open };

    if column.entry(ui, plain(icons::HOME, "Home", tab == NavTab::Home)) {
        state.navigate(NavTab::Home);
    }
    let lib_active = on_lib && matches!(view, LibraryView::All | LibraryView::Folder(_));
    if column.entry(ui, plain(icons::CLIPS, "Library", lib_active)) {
        open(state, LibraryView::All);
    }
    if column.entry(ui, plain(icons::SCREENSHOTS, "Screenshots", tab == NavTab::Screenshots)) {
        state.navigate(NavTab::Screenshots);
    }
    if column.entry(ui, plain(icons::PROJECTS, "Projects", tab == NavTab::Projects)) {
        state.pages.projects.forget();
        state.navigate(NavTab::Projects);
    }
    if column.entry(ui, plain(icons::FAVORITE, "Favorites", on_lib && view == LibraryView::Favorites)) {
        open(state, LibraryView::Favorites);
    }
    if column.entry(ui, plain(icons::TRASH, "Trash", on_lib && view == LibraryView::Trash)) {
        open(state, LibraryView::Trash);
    }

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if column.entry(ui, plain(icons::SETTINGS, "Settings", tab == NavTab::Settings && !storage_page)) {
            if storage_page {
                state.open_settings(SettingsCategory::Capture, 0);
            }
            state.navigate(NavTab::Settings);
        }
        // With a limit set, a ring shows how full it is.
        let cap = state.snapshot.config.library.limit_gb as f32;
        let used = state.used_storage_gb();
        let note = widgets::short_gb(used);
        let icon = if cap > 0.0 { "" } else { icons::STORAGE };
        let top = ui.cursor().bottom() - ENTRY_H;
        if column.entry(ui, Entry { icon, name: "Storage", note: &note, open: storage_page }) {
            state.open_settings(SettingsCategory::Storage, 0);
        }
        if cap > 0.0 {
            let center = Pos2::new(ui.max_rect().left() + RAIL_W / 2.0, top + ENTRY_H / 2.0);
            let full = (used / cap).clamp(0.0, 1.0);
            let hand = if full > 0.95 { color::WARNING } else { color::ACCENT_DEFAULT };
            dial::Dial { center, radius: 10.0, at: full, lit: full.max(0.05), hand, running: false }.paint(ui.painter());
        }
        // A few words about what went wrong, for the people who make FastRec.
        let open = state.pages.send_logs.is_some();
        if column.entry(ui, plain(icons::CHAT, "Report a problem", false)) && !open {
            state.pages.send_logs = Some(super::send_logs::SendLogs::asked());
        }
    });
}

fn open(state: &mut FastRecUiState, view: LibraryView) {
    if state.pages.view != view {
        state.marked.clear();
    }
    state.pages.view = view;
    state.navigate(NavTab::AllClips);
}
