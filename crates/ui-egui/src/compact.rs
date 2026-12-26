//! The phone layout: on a touch screen too small for side-by-side panels, the document fills the
//! window, the rail becomes a bar at the bottom and one panel at a time opens as a sheet.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use egui::{Align, Layout, Stroke, vec2};

use crate::canvas::{self, Fit};
use crate::theme::{self, Tokens};
use crate::{Mode, PdfCraftApp, RightPanel, docking, home, icons, panels};

/// Narrower (a phone held upright) or lower (on its side) than this has no room for the desktop
/// layout.
const MIN_WIDTH: f32 = 640.0;
const MIN_HEIGHT: f32 = 480.0;
const BAR: f32 = 52.0;
/// Text stays readable at this scale; `MAX_ZOOMED_WIDTH` keeps a scaled phone below [`MIN_WIDTH`].
const MIN_DIALOG_ZOOM: f32 = 0.7;
const MAX_ZOOMED_WIDTH: f32 = MIN_WIDTH * MIN_DIALOG_ZOOM;

impl PdfCraftApp {
    /// Whether the phone layout is in use.
    pub fn compact(&self, ctx: &egui::Context) -> bool {
        let size = ctx.content_rect().size();
        self.touch_ui && (size.x < MIN_WIDTH || size.y < MIN_HEIGHT)
    }

    /// Scales the interface down while a dialog wider than a phone held upright is open, so its
    /// buttons aren't off the screen. What still doesn't fit scrolls.
    pub(crate) fn dialog_zoom(&mut self, ctx: &egui::Context) -> f32 {
        let needs = egui::Id::new("dialog").with("needs");
        let measured = ctx.data_mut(|d| d.remove_temp::<f32>(needs));
        let zoom = self.dialog_zoom.unwrap_or(1.0);
        let width = ctx.content_rect().width() * zoom;
        if self.dialog.is_none() || !self.compact(ctx) || width >= MAX_ZOOMED_WIDTH {
            self.dialog_zoom = None;
        } else if let Some(needs) = measured {
            // Only ever smaller while the dialog is open: some of its rows take the width they
            // gain, and following them back up would never settle.
            self.dialog_zoom = Some((width / needs.max(1.0)).clamp(MIN_DIALOG_ZOOM, zoom));
        }
        self.dialog_zoom.unwrap_or(1.0)
    }

    /// Whether dragging a finger over the page scrolls it instead of selecting text.
    pub(crate) fn touch_pan(&self) -> bool {
        self.touch_ui && self.quick_tool == crate::QuickTool::Select && !self.touch_select
    }
}

/// Keep one press per touch. In a browser eframe reports each touch twice, from `pointerdown` and
/// from `touchstart`, and the second press made a tap count as a double click.
pub(crate) fn drop_repeated_presses(events: &mut Vec<egui::Event>, mut down: bool) {
    events.retain(|e| {
        let egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed, .. } = e else { return true };
        let repeated = *pressed && down;
        down = *pressed;
        !repeated
    });
}

/// The bar at the bottom: side panels, then page and zoom controls. It scrolls sideways.
pub(crate) fn bottom_bar(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    let t = Tokens::get(ui.ctx());
    let Some((index, id)) = app.active_ids() else { return };
    let Some(doc) = app.session.get(id) else { return };
    let pages = doc.info.pages.len();
    let has = |panel: RightPanel| match panel {
        RightPanel::Comments => !doc.info.annotations.is_empty(),
        RightPanel::Bookmarks => !doc.info.outline.is_empty(),
        RightPanel::Fields => !doc.info.fields.is_empty(),
        RightPanel::Layers => !doc.info.layers.is_empty(),
        RightPanel::Attachments => !doc.info.attachments.is_empty(),
        RightPanel::Signatures => doc.is_signed(),
        _ => false,
    };
    let panel_buttons: Vec<(RightPanel, &str, &str, bool)> = [
        (RightPanel::Pages, "files", "Page thumbnails"),
        (RightPanel::Comments, "message-square-text", "Comments"),
        (RightPanel::Bookmarks, "bookmark", "Bookmarks"),
        (RightPanel::Fields, "text-cursor-input", "Form fields"),
        (RightPanel::Layers, "layers", "Layers"),
        (RightPanel::Attachments, "paperclip", "Attachments"),
        (RightPanel::Signatures, "signature", "Signatures"),
    ]
    .into_iter()
    .map(|(p, icon, tip)| (p, icon, tip, has(p)))
    // What the document doesn't have stays reachable from Menu ▸ View ▸ Side panels.
    .filter(|(p, .., has)| *has || matches!(p, RightPanel::Pages | RightPanel::Comments | RightPanel::Bookmarks))
    .collect();
    egui::Panel::bottom("compact_bar")
        .resizable(false)
        .exact_size(BAR)
        .frame(egui::Frame::NONE.fill(t.chrome).inner_margin(egui::Margin::symmetric(8, 0)).stroke(Stroke::new(1.0, t.divider)))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("compact_bar_scroll").show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (panel, icon, tip, has) in panel_buttons {
                        let selected = app.right == Some(panel);
                        let r = icons::button(ui, icon, 40.0, selected, tl!(tip));
                        if has && !selected {
                            ui.painter().circle_filled(r.rect.right_top() + vec2(-9.0, 9.0), 3.0, t.accent);
                        }
                        if r.clicked() {
                            app.choose_right_panel(if selected { None } else { Some(panel) });
                        }
                    }
                    if icons::button(ui, "search", 40.0, false, tl!("Find text")).clicked() {
                        app.execute("edit.find");
                    }
                    ui.separator();
                    let Some(view) = app.views.get_mut(index) else { return };
                    if icons::button(ui, "chevron-up", 40.0, false, tl!("Previous page")).clicked() {
                        view.step_page(false);
                    }
                    ui.label(egui::RichText::new(format!("{} / {pages}", view.current + 1)).font(theme::medium(12.0)).color(t.text_muted));
                    if icons::button(ui, "chevron-down", 40.0, false, tl!("Next page")).clicked() {
                        view.step_page(true);
                    }
                    let fit_icon = if view.fit == Fit::Width { "maximize" } else { "maximize-2" };
                    if icons::button(ui, fit_icon, 40.0, false, tl!("Toggle fit page / fit width")).clicked() {
                        view.fit = if view.fit == Fit::Width { Fit::Page } else { Fit::Width };
                        view.goto = Some((view.current, 0.0));
                    }
                    if icons::button(ui, "zoom-out", 40.0, false, tl!("Zoom out")).clicked() {
                        view.zoom_step(false);
                    }
                    if icons::button(ui, "zoom-in", 40.0, false, tl!("Zoom in")).clicked() {
                        view.zoom_step(true);
                    }
                    if icons::button(ui, "rotate-cw", 40.0, false, tl!("Rotate view clockwise")).clicked() {
                        view.rotate_view(true);
                    }
                });
            });
        });
}

/// The document (or Home) with at most one panel open over its lower or right part.
pub(crate) fn workspace(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    let t = Tokens::get(ui.ctx());
    // The panel asked for last wins; the desktop layout would show both side by side.
    match std::mem::take(&mut app.pending_panel_reveals).last() {
        Some(docking::Panel::Tools) => app.right = None,
        Some(docking::Panel::Inspector) => app.left_open = false,
        _ => {}
    }
    let inspector = app.right.is_some() && app.active.is_some();
    let tools = !inspector && app.left_open && app.mode != Mode::Read;
    if inspector || tools {
        let size = ui.available_size();
        let content = |ui: &mut egui::Ui| if inspector { panels::right_panel(app, ui) } else { panels::left_panel(app, ui) };
        if size.x > size.y {
            let width = (size.x * 0.45).clamp(1.0, 360.0);
            egui::Panel::right("compact_side_sheet").resizable(false).exact_size(width).frame(egui::Frame::NONE.fill(t.panel)).show(ui, content);
        } else {
            egui::Panel::bottom("compact_sheet")
                .resizable(true)
                .default_size(size.y * 0.5)
                .size_range((size.y * 0.25)..=(size.y * 0.85))
                .frame(egui::Frame::NONE.fill(t.panel))
                .show(ui, |ui| ui.with_layout(Layout::top_down(Align::Min), content));
        }
    }
    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(t.pasteboard)).show(ui, |ui| match app.active {
        None if app.combine_showing() => crate::combine_ui::page(app, ui),
        None => home::show(app, ui),
        Some(index) => canvas::document_area(app, index, ui),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_touch_reported_twice_is_one_press() {
        let event = |pressed| egui::Event::PointerButton {
            pos: egui::Pos2::ZERO,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut same_frame = vec![event(true), event(true), event(false), event(true)];
        drop_repeated_presses(&mut same_frame, false);
        assert_eq!(same_frame, [event(true), event(false), event(true)]);
        let mut next_frame = vec![event(true), event(false)];
        drop_repeated_presses(&mut next_frame, true);
        assert_eq!(next_frame, [event(false)]);
    }
}
