//! The phone layout: a small touch screen gets one column with a bar at the bottom.

use egui::{Event, Pos2, TouchDeviceId, TouchId, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::PdfCraftApp;

const PAGES: &[u8] = b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 600 800] >> endobj
3 0 obj << /Type /Page /Parent 2 0 R >> endobj
4 0 obj << /Type /Page /Parent 2 0 R >> endobj
5 0 obj << /Type /Page /Parent 2 0 R >> endobj
trailer << /Root 1 0 R >>
%%EOF";

fn harness(size: egui::Vec2, touch: bool) -> Harness<'static, PdfCraftApp> {
    let mut h = Harness::builder().with_size(size).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.touch_ui = touch;
        app.open_bytes("pages.pdf", None, PAGES.to_vec()).expect("opens");
        app
    });
    h.run_steps(8);
    h
}

fn page(h: &Harness<'static, PdfCraftApp>) -> egui::Rect {
    h.state().views[0].page_screen_rect(0).expect("page 1 is on screen")
}

fn finger(h: &mut Harness<'static, PdfCraftApp>, id: u64, phase: TouchPhase, pos: Pos2) {
    h.input_mut().events.push(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(id), phase, pos, force: None });
}

/// The first finger is the pointer too, as eframe reports it.
fn press(h: &mut Harness<'static, PdfCraftApp>, pos: Pos2, pressed: bool) {
    finger(h, 1, if pressed { TouchPhase::Start } else { TouchPhase::End }, pos);
    h.input_mut().events.push(Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
}

#[test]
fn a_phone_shows_the_page_across_the_screen() {
    let h = harness(vec2(390.0, 700.0), true);
    let page = page(&h);
    assert!(page.left() >= 0.0 && page.right() <= 390.0, "{page:?}");
    assert!(page.width() > 360.0, "no room is kept for a side bar: {page:?}");
    assert!(!h.state().left_open && h.state().right.is_none(), "no panel covers the document");
}

#[test]
fn a_phone_opens_one_panel_at_a_time() {
    let mut h = harness(vec2(390.0, 700.0), true);
    h.get_by_label("Page thumbnails").click();
    h.run_steps(4);
    assert_eq!(h.state().right, Some(pdfcraft_ui_egui::RightPanel::Pages));
    h.get_by_label("Edit").click();
    h.run_steps(4);
    assert!(h.state().left_open && h.state().right.is_none(), "the tools replace the thumbnails");
    h.get_by_label("Bookmarks").click();
    h.run_steps(4);
    assert!(!h.state().left_open, "the bookmarks replace the tools");
    assert_eq!(h.state().right, Some(pdfcraft_ui_egui::RightPanel::Bookmarks));
}

#[test]
fn a_finger_scrolls_the_page_and_two_fingers_zoom() {
    let mut h = harness(vec2(390.0, 700.0), true);
    let before = page(&h);
    press(&mut h, pos2(200.0, 400.0), true);
    h.step();
    for i in 1..=10 {
        let pos = pos2(200.0, 400.0 - 10.0 * i as f32);
        finger(&mut h, 1, TouchPhase::Move, pos);
        h.input_mut().events.push(Event::PointerMoved(pos));
        h.step();
    }
    assert!(page(&h).top() < before.top() - 60.0, "{before:?} → {:?}", page(&h));
    press(&mut h, pos2(200.0, 300.0), false);
    h.run_steps(20);

    let zoom = h.state().views[0].zoom;
    press(&mut h, pos2(180.0, 300.0), true);
    finger(&mut h, 2, TouchPhase::Start, pos2(220.0, 300.0));
    h.step();
    for i in 1..=10 {
        finger(&mut h, 1, TouchPhase::Move, pos2(180.0 - 5.0 * i as f32, 300.0));
        finger(&mut h, 2, TouchPhase::Move, pos2(220.0 + 5.0 * i as f32, 300.0));
        h.step();
    }
    assert!(h.state().views[0].zoom > zoom * 1.5, "{zoom} → {}", h.state().views[0].zoom);
}

#[test]
fn large_screens_and_mice_keep_the_desktop_layout() {
    for (size, touch) in [(vec2(1024.0, 768.0), true), (vec2(600.0, 700.0), false)] {
        let h = harness(size, touch);
        assert!(h.state().left_open, "the docked tools stay open at {size:?}");
    }
}

#[test]
fn dialogs_fit_a_phone() {
    let mut h = harness(vec2(390.0, 700.0), true);
    for command in ["print.dialog", "file.properties"] {
        h.state_mut().run_command(command);
        h.run_steps(4);
        assert!(h.state().dialog.is_some(), "{command}");
        let card = h.ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("dialog").with("card"))).expect("the dialog is drawn");
        assert!(card.left() >= 0.0 && card.right() <= 390.0 && card.top() >= 0.0 && card.bottom() <= 700.0, "{command}: {card:?}");
        h.state_mut().dialog = None;
        h.run_steps(2);
    }
}
