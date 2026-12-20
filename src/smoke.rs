//! Drive the real egui views without creating windows or installing a global shortcut.
use super::*;
use egui::{Event, FullOutput, Modifiers, PointerButton, RawInput};
fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) -> FullOutput {
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            vec2(1000., 680.),
        )),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| app.render(ui));
    output.textures_delta.clear();
    output
}
fn shows(output: &FullOutput, needle: &str) -> bool {
    output
        .shapes
        .iter()
        .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains(needle)))
}
fn find(output: &FullOutput, needle: &str) -> egui::Pos2 {
    output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing {needle}"))
}
#[test]
fn first_launch_add_task_settings_and_relaunch() {
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx);
    assert!(app.cfg.vaults.is_empty());
    frame(&ctx, &mut app, vec![]);
    let first = frame(&ctx, &mut app, vec![]);
    let pos = find(&first, "On My Mac");
    find(&first, "Add a folder");
    assert!(!shows(&first, "Use iCloud Drive"));
    for pressed in [true, false] {
        frame(
            &ctx,
            &mut app,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(app.cfg.vaults.len(), 1, "{:?}", app.error);
    let path = app.cfg.vaults[0].clone();
    assert_eq!(app.capture_root(), Some(path.clone()));
    frame(&ctx, &mut app, vec![]);
    frame(
        &ctx,
        &mut app,
        vec![Event::Text("Call Pat tomorrow".into())],
    );
    assert_eq!(app.draft.text, "Call Pat tomorrow");
    frame(
        &ctx,
        &mut app,
        vec![Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    let t = tasks::scan_vault(&path, &[]).pop().unwrap();
    assert_eq!(t.description, "Call Pat");
    assert_eq!(t.due, Local::now().date_naive().succ_opt());
    assert!(!path.join(".obsidian").exists());
    app.view = View::Settings;
    let settings = frame(&ctx, &mut app, vec![]);
    find(&settings, "Backup & recovery");
    assert_eq!(shows(&settings, "Outlook"), outlook::ENABLED);
    let mut reopened = App::new(&ctx);
    assert_eq!(reopened.capture_root(), Some(path));
    for _ in 0..100 {
        let output = frame(&ctx, &mut reopened, vec![]);
        if !reopened.tasks.is_empty() {
            find(&output, "Call Pat");
            if !outlook::ENABLED {
                return;
            }
            reopened.outlook.fixture();
            let all = frame(&ctx, &mut reopened, vec![]);
            find(&all, "Sample follow-up");
            find(&all, "Call Pat");
            reopened.view = View::Outlook;
            let flags = frame(&ctx, &mut reopened, vec![]);
            find(&flags, "Sample follow-up");
            find(&flags, "Open in Outlook");
            let folder = reopened.capture_root().unwrap();
            assert_eq!(tasks::scan_vault(&folder, &[]).len(), 1);
            assert!(
                !std::fs::read_to_string(folder.join(tasks::INBOX_FILE))
                    .unwrap()
                    .contains("Sample follow-up")
            );
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("Saved task did not load");
}
