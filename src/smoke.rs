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
fn button(pos: egui::Pos2, pressed: bool) -> Vec<Event> {
    let button = PointerButton::Primary;
    vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]
}
fn settle(ctx: &egui::Context, app: &mut App) {
    frame(ctx, app, vec![]);
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(5));
        frame(ctx, app, vec![]);
    }
}
/// Picks a longer range from the Done column's menu, and checks what each range includes.
fn done_days(ctx: &egui::Context, app: &mut App) {
    let today = Local::now().date_naive();
    let root = app.capture_root().unwrap();
    for ago in [6, 7, 13, 14] {
        let line = format!("- [x] Done {ago} ago ✅ {}", today - chrono::Days::new(ago));
        app.tasks.push(tasks::build_task("V", &root, &root.join("old.md"), ago as usize, &line).unwrap());
    }
    assert_eq!(app.board_columns(today)[2].len(), 1, "7 days by default");
    for label in ["Past 7 days", "Past 14 days"] {
        let at = find(&frame(ctx, app, vec![]), label);
        frame(ctx, app, button(at, true));
        frame(ctx, app, button(at, false));
        frame(ctx, app, vec![]);
    }
    assert_eq!(app.cfg.board_done_days, 14);
    assert_eq!(app.board_columns(today)[2].len(), 3);
    assert_eq!(Config::load().unwrap().board_done_days, 14, "the choice is saved");
    app.cfg.board_done_days = 0;
    assert_eq!(app.board_columns(today)[2].len(), 0, "a bad saved value means today only");
    app.tasks.retain(|t| !t.file.ends_with("old.md"));
}
/// A note iCloud hasn't downloaded is mentioned, and the folder still counts as loaded.
fn undownloaded_note(ctx: &egui::Context, app: &mut App) {
    let root = app.cfg.vaults[0].clone();
    let stand_in = root.join(".Later.md.icloud");
    std::fs::write(&stand_in, "").unwrap();
    let before = app.tasks.len();
    app.rescan();
    settle(ctx, app);
    find(&frame(ctx, app, vec![]), "iCloud hasn't downloaded 1 note yet.");
    assert!(app.scanner.ready(&root) && app.tasks.len() == before);
    std::fs::remove_file(stand_in).unwrap();
    app.rescan();
    settle(ctx, app);
}
/// Reopening shows the last scan's tasks and lists at once, and a fresh scan replaces them.
fn opens_with_last_scan(ctx: &egui::Context, app: &App) {
    let names = |app: &App| {
        let mut v: Vec<_> = app.tasks.iter().map(|t| t.raw_line.clone()).collect();
        v.sort();
        v
    };
    let mut again = App::new(ctx);
    assert_eq!((names(&again), again.meta.list_names()), (names(app), app.meta.list_names()));
    assert!(!again.tasks.is_empty() && again.scanner.loading());
    let root = again.cfg.vaults[0].clone();
    assert!(again.scanner.progress(&root).is_some_and(|(part, _)| part.is_some()));
    // Changed while the app was closed.
    let note = root.join("Changed.md");
    std::fs::write(&note, "- [ ] Added elsewhere").unwrap();
    again.rescan();
    settle(ctx, &mut again);
    assert_eq!(again.tasks.len(), app.tasks.len() + 1);
    assert!(again.scanner.progress(&root).is_none());
    std::fs::remove_file(note).unwrap();
    again.rescan();
    settle(ctx, &mut again);
    assert_eq!(names(&again), names(app));
    // Removing the folder removes what was saved about it.
    let saved = || std::fs::read_dir(scanner::saved_dir()).unwrap().count();
    assert_eq!(saved(), 1);
    again.cfg.vaults.clear();
    again.rescan();
    assert_eq!(saved(), 0);
}
/// A flagged message on the board: placed, moved to In progress, finished, undone, and in Completed.
fn mail_tasks(ctx: &egui::Context, app: &mut App) {
    let today = Local::now().date_naive();
    let names = |app: &App| {
        app.board_columns(today).map(|c| c.iter().map(|t| t.description.clone()).collect::<Vec<_>>().join(", "))
    };
    app.view = View::All;
    app.cfg.view_modes.insert("All".into(), board::ViewMode::Kanban);
    find(&frame(ctx, app, vec![]), "Sample flagged mail");
    assert_eq!(names(app)[0], "Sample flagged mail, Call Pat");

    // Below a note's task: both get a place, and only the note's own line changes.
    let [todo, ..] = app.board_columns(today);
    app.run(Action::Place { column: board::Column::Todo, order: vec![todo[1].clone(), todo[0].clone()], at: 1 });
    assert_eq!(names(app)[0], "Call Pat, Sample flagged mail", "{:?}", app.error);
    let [todo, ..] = app.board_columns(today);
    app.run(Action::Place { column: board::Column::Doing, order: vec![todo[1].clone()], at: 0 });
    assert_eq!(names(app)[..2], ["Call Pat", "Sample flagged mail"]);

    let mail = app.board_columns(today)[1][0].clone();
    app.run(Action::Complete(mail.clone()));
    assert!(names(app)[2].contains("Sample flagged mail"));
    assert_eq!(app.mail.count(""), 0);
    app.view = View::Completed;
    let done = frame(ctx, app, vec![]);
    find(&done, "Sample flagged mail");
    find(&done, "Mail · Pat Lee");
    app.undo_last();
    assert_eq!((app.mail.count(""), app.error.clone()), (1, None));
    app.cfg.view_modes.clear();
    settle(ctx, app);
}
/// Drags cards within and between Kanban columns, and checks the order survives a relaunch.
fn card_drags(ctx: &egui::Context, app: &mut App) {
    let today = Local::now().date_naive();
    let root = app.capture_root().unwrap();
    let note = root.join("Board.md");
    let days = |n: i64| today + chrono::Duration::days(n);
    let text = format!("- [ ] One 📅 {}\n- [ ] Two 📅 {}\n- [ ] Three 📅 {}\n- [/] Four\n", days(-3), days(-2), days(-1));
    std::fs::write(&note, &text).unwrap();
    app.rescan();
    settle(ctx, app);
    let names = |app: &App| {
        app.board_columns(today).map(|c| c.iter().map(|t| t.description.clone()).collect::<Vec<_>>().join(" "))
    };
    let rect = |app: &App, name: &str| {
        let t = app.tasks.iter().find(|t| t.description == name).unwrap();
        app.board_rects[&task_key(t)]
    };
    // Picks a card up near its left edge and moves its top left corner to `to`.
    let drag = |app: &mut App, name: &str, to: egui::Pos2, release: bool| {
        let grab = vec2(60.0, 8.0);
        let from = rect(app, name).min + grab;
        frame(ctx, app, button(from, true));
        frame(ctx, app, vec![Event::PointerMoved(from + vec2(0.0, 10.0))]);
        frame(ctx, app, vec![Event::PointerMoved(to + grab)]);
        let held = frame(ctx, app, vec![]);
        if release {
            frame(ctx, app, button(to + grab, false));
        }
        held
    };
    assert_eq!(names(app)[..2], ["One Two Three Call Pat", "Four"]);

    // The whole card moves with the pointer, keeping the spot it was picked up by.
    let to = rect(app, "One").min - vec2(0.0, 5.0);
    let held = drag(app, "Three", to, false);
    let mut drawn = held.shapes.iter().rev().filter_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.text() == "Three" => Some(t.pos.y),
        _ => None,
    });
    assert!(drawn.next().unwrap() < rect(app, "One").top(), "drawn at the pointer, above the first card");
    frame(ctx, app, button(to + vec2(60.0, 8.0), false));
    assert_eq!(names(app)[0], "Three One Two Call Pat", "shown before the next scan");
    let saved = std::fs::read_to_string(&note).unwrap();
    assert_eq!(saved.matches(" ^vt-").count(), 1, "only the dragged card's line changes: {saved}");
    settle(ctx, app);
    assert!(app.board_float.is_none());

    // Esc puts it back.
    drag(app, "Two", to, false);
    let esc = Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    frame(ctx, app, vec![esc]);
    frame(ctx, app, button(to, false));
    settle(ctx, app);
    assert_eq!(names(app)[0], "Three One Two Call Pat");

    // Into another column, below its only card.
    let to = rect(app, "Four").left_bottom();
    drag(app, "One", to, true);
    assert_eq!(names(app)[..2], ["Three Two Call Pat", "Four One"]);
    assert!(std::fs::read_to_string(&note).unwrap().contains("- [/] One"));
    settle(ctx, app);
    let again = MetaStore::read(&root).unwrap();
    app.meta.merge(again);
    assert_eq!(names(app)[..2], ["Three Two Call Pat", "Four One"], "{:?}", app.error);

    // Reordering in the list moves placed cards on the board to match.
    drag(app, "Two", rect(app, "Three").min - vec2(0.0, 5.0), true);
    settle(ctx, app);
    assert_eq!(names(app)[0], "Two Three Call Pat");
    let by_name = |app: &App, n: &str| app.tasks.iter().find(|t| t.description == n).cloned().unwrap();
    app.run(Action::Reorder(vec![by_name(app, "Three"), by_name(app, "Two")]));
    settle(ctx, app);
    assert_eq!(names(app)[0], "Three Two Call Pat", "{:?}", app.error);

    // Into Done.
    let to = egui::pos2(rect(app, "Four").right() + 30.0, rect(app, "Four").top());
    drag(app, "Three", to, true);
    assert_eq!(names(app)[0], "Two Call Pat");
    assert!(names(app)[2].contains("Three"));
    std::fs::remove_file(note).unwrap();
    settle(ctx, app);
}
/// Shows "Call Pat" on its day, then opens it, drags it to another day and adds a task to a day.
fn calendar(ctx: &egui::Context, app: &mut App) {
    // Mid-month, so every day used here is on screen whatever today is.
    let month = Local::now().date_naive().with_day(1).unwrap() + chrono::Months::new(1);
    let from = month.with_day(14).unwrap();
    let call = |app: &App| app.tasks.iter().find(|t| t.description == "Call Pat").cloned().unwrap();
    app.run(Action::SetDue(call(app), Some(from)));
    settle(ctx, app);
    app.cal.anchor = Some(from);
    let month_view = frame(ctx, app, vec![]);
    find(&month_view, &month.format("%Y").to_string());
    let at = find(&month_view, "Call Pat");
    assert!(!shows(&month_view, "In progress"));

    frame(ctx, app, button(at, true));
    frame(ctx, app, button(at, false));
    find(&frame(ctx, app, vec![]), "Remove due date");
    let esc = Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    frame(ctx, app, vec![esc]);
    assert!(!shows(&frame(ctx, app, vec![]), "Remove due date"));

    // One row down is one week later.
    let first = find(&frame(ctx, app, vec![]), "Call Pat");
    let row = 680.0 / 8.0;
    frame(ctx, app, button(first, true));
    frame(ctx, app, vec![Event::PointerMoved(first + vec2(0.0, 20.0))]);
    frame(ctx, app, vec![Event::PointerMoved(first + vec2(0.0, row))]);
    find(&frame(ctx, app, vec![]), "drop on a day or a list");
    frame(ctx, app, button(first + vec2(0.0, row), false));
    settle(ctx, app);
    assert_eq!(call(app).due, Some(from + chrono::Days::new(7)), "{:?}", app.error);

    app.cfg.calendar_span = cal_view::Span::Week;
    app.cal.anchor = Some(from);
    assert!(!shows(&frame(ctx, app, vec![]), "Call Pat"));
    app.cal.anchor = Some(from + chrono::Days::new(7));
    let week = frame(ctx, app, vec![]);
    let empty = find(&week, "Call Pat") + vec2(0.0, 200.0);
    for pressed in [true, false, true, false] {
        frame(ctx, app, button(empty, pressed));
    }
    assert_eq!(app.draft.due, Some(from + chrono::Days::new(7)));
    app.draft.reset(None);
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
    find(&settings, "Show flagged Mail messages");
    let mut reopened = App::new(&ctx);
    assert_eq!(reopened.capture_root(), Some(path));
    for _ in 0..100 {
        let output = frame(&ctx, &mut reopened, vec![]);
        if !reopened.tasks.is_empty() {
            find(&output, "Call Pat");
            assert!(!shows(&output, "Mail · Flagged"), "Mail stays off until turned on");
            reopened.cfg.view_modes.insert("All".into(), board::ViewMode::Kanban);
            let board = frame(&ctx, &mut reopened, vec![]);
            find(&board, "In progress");
            find(&board, "Call Pat");
            done_days(&ctx, &mut reopened);
            card_drags(&ctx, &mut reopened);
            reopened.cfg.view_modes.insert("All".into(), board::ViewMode::Calendar);
            calendar(&ctx, &mut reopened);
            reopened.cfg.view_modes.clear();
            reopened.cfg.apple_mail = true;
            reopened.mail.fixture();
            let all = frame(&ctx, &mut reopened, vec![]);
            find(&all, "Sample flagged mail");
            find(&all, "Call Pat");
            reopened.view = View::Mail;
            let flagged = frame(&ctx, &mut reopened, vec![]);
            find(&flagged, "Open in Mail");
            find(&flagged, "Pat Lee");
            mail_tasks(&ctx, &mut reopened);
            undownloaded_note(&ctx, &mut reopened);
            opens_with_last_scan(&ctx, &reopened);
            reopened.view = View::All;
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
