//! View modes for a sidebar filter, and the Kanban board: To do, In progress (`[/]`) and Done.
use super::*;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum ViewMode {
    #[default]
    List,
    Calendar,
    Kanban,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Column {
    Todo,
    Doing,
    Done,
}
impl Column {
    const ALL: [Column; 3] = [Column::Todo, Column::Doing, Column::Done];
    fn title(self) -> &'static str {
        match self {
            Column::Todo => "To do",
            Column::Doing => "In progress",
            Column::Done => "Done",
        }
    }
    pub(super) fn of(t: &Task) -> Column {
        if t.completed {
            Column::Done
        } else if t.in_progress {
            Column::Doing
        } else {
            Column::Todo
        }
    }
    /// What moving a task into this column does, or None if it is already there.
    pub(super) fn move_here(self, t: &Task) -> Option<Action> {
        if Column::of(t) == self {
            return None;
        }
        Some(match self {
            Column::Done => Action::Complete(t.clone()),
            Column::Doing => Action::Progress(t.clone(), true),
            Column::Todo => Action::Progress(t.clone(), false),
        })
    }
}

/// Choices for how far back Done goes, in days counting today. Any other number can be typed.
const DONE_DAYS: [u32; 5] = [1, 7, 14, 30, 90];
const MAX_DONE_DAYS: u32 = 365;

fn done_label(days: u32) -> String {
    if days == 1 { "Today".into() } else { format!("Past {days} days") }
}

/// Space between saved positions, so a card can go between two others without renumbering them.
const RANK_GAP: i64 = 1 << 32;

/// The positions to save so the card at `at` stays there. `ranks` are the column's saved positions
/// after the drop. Cards with one always come first, so any card above it needs one too.
fn rank_writes(ranks: &[Option<i64>], at: usize) -> Vec<(usize, i64)> {
    let from = ranks[..at].iter().position(|r| r.is_none()).unwrap_or(at);
    let above = from.checked_sub(1).and_then(|i| ranks[i]);
    let below = if from == at { ranks.get(at + 1).copied().flatten() } else { None };
    let first = match (above, below) {
        (None, None) => 0,
        (Some(a), None) => a.saturating_add(RANK_GAP),
        (None, Some(b)) => b.saturating_sub(RANK_GAP),
        (Some(a), Some(b)) if b.saturating_sub(a) > 1 => a + b.saturating_sub(a) / 2,
        // No room left between them: number the column's placed cards afresh.
        _ => {
            let placed = (0..ranks.len()).filter(|i| *i == at || ranks[*i].is_some());
            return placed.enumerate().map(|(n, i)| (i, n as i64 * RANK_GAP)).collect();
        }
    };
    (from..=at).map(|i| (i, first.saturating_add((i - from) as i64 * RANK_GAP))).collect()
}

/// A card off its place: following the pointer, or sliding to where it was dropped.
pub(super) struct Float {
    key: TaskKey,
    size: egui::Vec2,
    /// Where on the card it was picked up.
    grab: egui::Vec2,
    /// Top left corner, from the last frame.
    pos: egui::Pos2,
    /// Set on release: where the slide starts, and when.
    dropped: Option<(egui::Pos2, f64)>,
}

/// How long a dropped card takes to slide into place, and others to make room.
const SLIDE: f32 = 0.15;
const CARD_GAP: f32 = 6.0;

/// The slot for a card whose top edge is at `y`: below every card it has passed the middle of.
fn slot_at(top: f32, heights: impl Iterator<Item = f32>, y: f32) -> usize {
    let mut next = top;
    heights
        .take_while(|h| {
            let middle = next + h / 2.0;
            next += h + CARD_GAP;
            y > middle
        })
        .count()
}

/// The settings key for a sidebar filter that offers view modes.
pub(super) fn mode_key(view: &View) -> Option<String> {
    match view {
        View::All => Some("All".into()),
        View::Today => Some("Starred".into()),
        View::List(l) => Some(format!("list:{l}")),
        View::Vault(v) => Some(format!("folder:{}", v.display())),
        _ => None,
    }
}

/// Small line icons for the switcher, drawn to match the app's other painted glyphs.
fn paint_mode_icon(p: &egui::Painter, c: egui::Pos2, mode: ViewMode, color: Color32) {
    let s = Stroke::new(1.4, color);
    match mode {
        ViewMode::List => {
            for dy in [-4.0, 0.0, 4.0] {
                p.circle_filled(c + vec2(-5.0, dy), 1.1, color);
                p.line_segment([c + vec2(-2.0, dy), c + vec2(6.0, dy)], s);
            }
        }
        ViewMode::Calendar => {
            let r = egui::Rect::from_center_size(c + vec2(0.0, 0.5), vec2(13.0, 12.0));
            p.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            p.line_segment([egui::pos2(r.left(), r.top() + 3.5), egui::pos2(r.right(), r.top() + 3.5)], s);
            for dx in [-3.0, 3.0] {
                p.line_segment([c + vec2(dx, -7.0), c + vec2(dx, -4.0)], s);
            }
        }
        ViewMode::Kanban => {
            for (dx, h) in [(-5.0, 12.0), (0.0, 8.0), (5.0, 10.0)] {
                let r = egui::Rect::from_min_size(c + vec2(dx - 1.5, -6.0), vec2(3.0, h));
                p.rect_stroke(r, CornerRadius::same(1), Stroke::new(1.2, color), egui::StrokeKind::Middle);
            }
        }
    }
}

impl App {
    /// The mode for the current sidebar filter.
    pub(super) fn view_mode(&self) -> ViewMode {
        mode_key(&self.view)
            .and_then(|k| self.cfg.view_modes.get(&k).copied())
            .unwrap_or_default()
    }

    /// Three icon buttons beside the title: List, Calendar and Kanban.
    pub(super) fn mode_switcher(&mut self, ui: &mut egui::Ui) {
        let Some(key) = mode_key(&self.view) else { return };
        let current = self.view_mode();
        let size = vec2(30.0, 24.0);
        let (outer, _) = ui.allocate_exact_size(vec2(size.x * 3.0 + 6.0, size.y + 4.0), Sense::hover());
        ui.painter().rect_stroke(outer, CornerRadius::same(7), Stroke::new(1.0, field_stroke()), egui::StrokeKind::Inside);
        // Laid out left to right inside the outline, whatever the parent layout is.
        for (i, (mode, tip)) in [
            (ViewMode::List, "List View"),
            (ViewMode::Calendar, "Calendar View"),
            (ViewMode::Kanban, "Kanban View"),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = egui::Rect::from_min_size(outer.min + vec2(2.0 + i as f32 * (size.x + 1.0), 2.0), size);
            let resp = ui.interact(rect, ui.scope_id().with(("view_mode", i)), Sense::click());
            let on = mode == current;
            if on {
                ui.painter().rect_filled(rect, CornerRadius::same(5), selected());
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(5), hover());
            }
            paint_mode_icon(ui.painter(), rect.center(), mode, if on { text() } else { subtle() });
            let resp = resp.on_hover_text(tip);
            if resp.clicked() && !on {
                if mode == ViewMode::List {
                    self.cfg.view_modes.remove(&key);
                } else {
                    self.cfg.view_modes.insert(key.clone(), mode);
                }
                self.selection.clear();
                self.cursor = None;
                self.cal.close();
                self.persist();
            }
        }
    }

    fn done_days(&self) -> u32 {
        self.cfg.board_done_days.clamp(1, MAX_DONE_DAYS)
    }

    /// "Past 7 days" in the Done heading: a menu for how far back it goes.
    fn done_days_menu(&mut self, ui: &mut egui::Ui) {
        let mut days = self.done_days();
        // Painted, so it's no taller than the other headings. Narrow columns get "7d".
        let mut label = done_label(days);
        if ui.available_width() < 110.0 {
            label = format!("{days}d");
        }
        let galley = ui.painter().layout_no_wrap(label.clone(), FontId::proportional(12.0), subtle());
        let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(20.0, 2.0), Sense::click());
        if resp.hovered() || resp.has_focus() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp)) {
            ui.painter().rect_filled(rect, CornerRadius::same(4), hover());
        }
        ui.painter().galley(rect.min + vec2(4.0, 1.0), galley, subtle());
        let tip = rect.right_center() + vec2(-8.0, 1.5);
        for dx in [-3.0, 3.0] {
            ui.painter().line_segment([tip + vec2(dx, -3.0), tip], Stroke::new(1.3, subtle()));
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let resp = resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Choose how far back to show completed tasks");
        let mut save = false;
        egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            for n in DONE_DAYS {
                if ui.selectable_label(days == n, done_label(n)).clicked() {
                    days = n;
                    save = true;
                    ui.close();
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Past");
                let field = ui.add(egui::DragValue::new(&mut days).range(1..=MAX_DONE_DAYS).update_while_editing(false));
                ui.label("days");
                // Saved once the number is settled, not on every step of a drag.
                save |= field.drag_stopped() || (field.changed() && !field.dragged());
            });
        });
        self.cfg.board_done_days = days;
        if save {
            self.persist();
        }
    }

    /// The tasks in each column for the current filter, in display order.
    pub(super) fn board_columns(&self, today: NaiveDate) -> [Vec<Task>; 3] {
        let view = self.view.clone();
        // Mail shows with All, as it does in the list.
        let mail = if view == View::All { self.mail.tasks(&self.search) } else { Vec::new() };
        let mut open: Vec<&Task> = self.tasks_for(&view, today);
        open.extend(mail.iter().filter(|t| !t.completed));
        open.sort_by_key(|t| self.card_order(t, today));
        let since = today - chrono::Days::new(self.done_days() as u64 - 1);
        let mut done: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|t| t.completed && t.done.is_some_and(|d| d >= since))
            .filter(|t| self.base_filter(t, today) && self.in_view(t, &view, today))
            .collect();
        done.extend(mail.iter().filter(|t| t.done.is_some_and(|d| d >= since)));
        done.sort_by(|a, b| (b.done, &a.file, a.line).cmp(&(a.done, &b.file, b.line)));
        let pick = |c: Column, from: &[&Task]| from.iter().filter(|t| Column::of(t) == c).map(|t| (*t).clone()).collect();
        [pick(Column::Todo, &open), pick(Column::Doing, &open), done.into_iter().cloned().collect()]
    }

    /// To do and In progress: cards placed by hand first, then the list's order (mail, due date,
    /// starred, and the order set by dragging in the list).
    fn card_order(&self, t: &Task, today: NaiveDate) -> impl Ord + use<> {
        let m = self.meta.get(t);
        let placed = self.board_rank(t);
        let listed = m.and_then(|m| m.rank).unwrap_or(i64::MAX);
        (placed.is_none(), placed, !apple_mail::is_mail(t), t.due.is_none(), t.due, !t.starred(today), listed)
    }

    fn board_rank(&self, t: &Task) -> Option<i64> {
        if apple_mail::is_mail(t) { self.mail.board_rank(t) } else { self.meta.get(t).and_then(|m| m.board_rank) }
    }

    /// Shows a saved edit right away instead of after the next scan.
    pub(super) fn show_edited(&mut self, t: Task) {
        let key = task_key(&t);
        if let Some(old) = self.tasks.iter_mut().find(|o| task_key(o) == key) {
            *old = t;
        }
    }

    /// Saves a dropped card's position, and its new checkbox if it changed columns.
    pub(super) fn place_card(&mut self, col: Column, order: &[Task], at: usize) -> Result<(), String> {
        let today = Local::now().date_naive();
        let mut card = order[at].clone();
        // Nothing to save when the usual order already puts it there.
        let mail = self.mail.tasks("");
        let mut usual: Vec<&Task> = self.tasks.iter().chain(&mail).filter(|t| order.iter().any(|o| task_key(o) == task_key(t))).collect();
        usual.sort_by_key(|t| self.card_order(t, today));
        if usual.iter().position(|t| task_key(t) == task_key(&card)) != Some(at) {
            let ranks: Vec<_> = order.iter().map(|t| self.board_rank(t)).collect();
            let mut saves: HashMap<PathBuf, Vec<(String, i64)>> = HashMap::new();
            for (i, rank) in rank_writes(&ranks, at) {
                if apple_mail::is_mail(&order[i]) {
                    self.mail.set_board_rank(&order[i], rank);
                    continue;
                }
                let t = tasks::with_block_id(&order[i])?;
                saves.entry(t.vault_root.clone()).or_default().extend(t.block_id.clone().map(|id| (id, rank)));
                if i == at {
                    card = t.clone();
                }
                self.show_edited(t);
            }
            for (root, ranks) in &saves {
                self.meta.set_board_ranks(root, ranks)?;
            }
        }
        if Column::of(&card) != col && apple_mail::is_mail(&card) {
            self.mail.set(&card, None, col == Column::Doing);
        } else if Column::of(&card) != col {
            tasks::set_progress(&card, col == Column::Doing)?;
            if let Some(t) = tasks::reread(&card) {
                self.show_edited(t);
            }
        }
        Ok(())
    }

    /// After tasks are reordered in the list, cards already placed on the board swap places
    /// to match, within each column.
    pub(super) fn board_follows_list(&mut self, items: &[Task]) -> Result<(), String> {
        for col in [Column::Todo, Column::Doing] {
            let placed: Vec<(&Task, i64)> =
                items.iter().filter(|t| Column::of(t) == col).filter_map(|t| Some((t, self.board_rank(t)?))).collect();
            let mut ranks: Vec<i64> = placed.iter().map(|(_, r)| *r).collect();
            ranks.sort();
            let mut saves: HashMap<PathBuf, Vec<(String, i64)>> = HashMap::new();
            for ((t, old), new) in placed.iter().zip(ranks) {
                if *old != new && let Some(id) = &t.block_id {
                    saves.entry(t.vault_root.clone()).or_default().push((id.clone(), new));
                }
            }
            for (root, ranks) in &saves {
                self.meta.set_board_ranks(root, ranks)?;
            }
        }
        Ok(())
    }

    pub(super) fn board(&mut self, ui: &mut egui::Ui, today: NaiveDate) -> Option<Action> {
        let columns = self.board_columns(today);
        // The list's keyboard order doesn't apply here.
        self.order.clear();
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let mut action = None;

        // Follow the pointer. The drag ends early if Esc cancels it or a sidebar list takes the card.
        let carrying = egui::DragAndDrop::has_payload_of_type::<DraggedTasks>(&ctx);
        let pointer = ctx.pointer_latest_pos();
        if let Some(f) = &mut self.board_float {
            match (f.dropped, pointer) {
                (None, Some(p)) if carrying => {
                    f.pos = p - f.grab;
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                (None, _) => f.dropped = Some((f.pos, now)),
                (Some((_, at)), _) if now - at > SLIDE as f64 => self.board_float = None,
                _ => {}
            }
        }
        let lifted = self.board_float.as_ref().filter(|f| f.dropped.is_none()).map(|f| (f.key.clone(), f.pos, f.size));
        let mut slot: Option<(Column, usize)> = None;

        list_scroll(ui, |ui| {
            let view = ui.clip_rect();
            let over = pointer.filter(|p| lifted.is_some() && view.contains(*p));
            if let Some(p) = over {
                // Scroll while a card is held near the top or bottom.
                let edge = 32.0;
                let push = (view.top() + edge - p.y).max(0.0) - (p.y - view.bottom() + edge).max(0.0);
                if push != 0.0 {
                    ui.scroll_with_delta_animation(vec2(0.0, push * 0.3), egui::style::ScrollAnimation::none());
                    ctx.request_repaint();
                }
            }
            ui.add_space(6.0);
            ui.columns(3, |cols| {
                for ((ui, col), items) in cols.iter_mut().zip(Column::ALL).zip(&columns) {
                    let over = over.is_some_and(|p| ui.max_rect().x_range().contains(p.x));
                    let frame = Frame::new()
                        .fill(sidebar_bg())
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_min_height(120.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(col.title()).size(14.0).family(fonts::bold()).color(text()));
                                ui.label(RichText::new(items.len().to_string()).size(12.5).color(subtle()));
                                if col == Column::Done {
                                    self.done_days_menu(ui);
                                }
                            });
                            ui.add_space(4.0);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let held = lifted.as_ref().map(|(k, _, _)| k);
                            // Done keeps its own order, so its cards stay put until they leave.
                            let stays = col == Column::Done && over;
                            let rest: Vec<&Task> = items.iter().filter(|t| stays || Some(&task_key(t)) != held).collect();
                            if let Some((_, pos, _)) = &lifted
                                && over
                            {
                                let heights = rest.iter().map(|t| self.board_rects.get(&task_key(t)).map_or(60.0, |r| r.height()));
                                let at = if col == Column::Done { 0 } else { slot_at(ui.cursor().top(), heights, pos.y) };
                                slot = Some((col, at));
                            }
                            let gap = slot.filter(|(c, _)| *c == col && col != Column::Done).map(|(_, at)| at);
                            if rest.is_empty() && gap.is_none() {
                                ui.add_space(12.0);
                                ui.label(RichText::new("Drag tasks here").size(12.5).color(faint()));
                            }
                            let top = ui.cursor().top();
                            for i in 0..=rest.len() {
                                if gap == Some(i)
                                    && let Some((_, _, size)) = &lifted
                                {
                                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
                                    ui.painter().rect_filled(r, CornerRadius::same(8), hover());
                                    ui.add_space(CARD_GAP);
                                }
                                if let Some(t) = rest.get(i)
                                    && let Some(a) = self.card(ui, t, col, top, today)
                                {
                                    action = Some(a);
                                }
                            }
                        });
                    if over && col == Column::Done {
                        let outline = Stroke::new(2.0, blue());
                        ui.painter().rect_stroke(frame.response.rect, CornerRadius::same(10), outline, egui::StrokeKind::Inside);
                    }
                }
            });
            ui.add_space(20.0);
        });

        if let Some((key, pos, _)) = &lifted
            && ctx.input(|i| i.pointer.any_released())
        {
            egui::DragAndDrop::clear_payload(&ctx);
            if let Some(f) = &mut self.board_float {
                f.dropped = Some((*pos, now));
            }
            if let Some((col, at)) = slot
                && let Some(t) = columns.iter().flatten().find(|t| &task_key(t) == key)
            {
                action = if col == Column::Done {
                    col.move_here(t)
                } else {
                    let mut order: Vec<Task> = columns[col as usize].iter().filter(|o| &task_key(o) != key).cloned().collect();
                    order.insert(at, t.clone());
                    Some(Action::Place { column: col, order, at })
                };
            }
        }
        self.floating_card(&ctx, &columns, now, today);
        action
    }

    /// Draws the held card under the pointer, or a dropped one on its way to its place.
    fn floating_card(&mut self, ctx: &egui::Context, columns: &[Vec<Task>; 3], now: f64, today: NaiveDate) {
        let Some(f) = &self.board_float else { return };
        let found = Column::ALL.into_iter().zip(columns).find_map(|(c, items)| Some((c, items.iter().find(|t| task_key(t) == f.key)?)));
        let Some((col, t)) = found else {
            self.board_float = None;
            return;
        };
        let mut pos = f.pos;
        if let Some((from, at)) = f.dropped
            && now > at
        {
            let part = (((now - at) as f32) / SLIDE).clamp(0.0, 1.0);
            let to = self.board_rects.get(&f.key).map_or(from, |r| r.min);
            pos = from + (to - from) * (1.0 - (1.0 - part).powi(3));
        }
        if f.dropped.is_some() {
            ctx.request_repaint();
        }
        egui::Area::new(egui::Id::unique("floating_card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos)
            .constrain(false)
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_width(f.size.x);
                self.card_face(ui, t, col, today, false, true);
            });
    }

    fn card(&mut self, ui: &mut egui::Ui, t: &Task, col: Column, top: f32, today: NaiveDate) -> Option<Action> {
        let key = task_key(t);
        let mut action = None;
        // As in the list: the card's area from last frame takes drags and right-clicks,
        // registered first so the checkbox keeps its own clicks.
        let mut hovered = false;
        if let Some(rect) = self.board_rects.get(&key).copied() {
            let bg = ui.interact(rect, ui.scope_id().with(("card", &key)), Sense::click_and_drag());
            bg.dnd_set_drag_payload(DraggedTasks(vec![key.clone()]));
            if bg.drag_started()
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
            {
                self.board_float = Some(Float { key: key.clone(), size: rect.size(), grab: p - rect.min, pos: rect.min, dropped: None });
                ui.ctx().request_repaint();
            }
            hovered = bg.hovered() && self.board_float.is_none();
            if bg.double_clicked() {
                action = Some(Action::Open(t.clone()));
            }
            bg.context_menu(|ui| {
                for c in Column::ALL {
                    if c != col && ui.button(format!("Move to {}", c.title())).clicked() {
                        action = c.move_here(t);
                    }
                }
                ui.separator();
                if ui.button(if apple_mail::is_mail(t) { "Open in Mail" } else { "Open note" }).clicked() {
                    action = Some(Action::Open(t.clone()));
                }
            });
        }
        // Cards slide to a new place instead of jumping. Only the drawing moves: clicks use the real place.
        let y = ui.cursor().top() - top;
        let id = ui.scope_id().with(("slide", mode_key(&self.view), &key));
        let offset = ui.ctx().animate_value_with_time(id, y, SLIDE) - y;
        let shift = egui::emath::TSTransform::from_translation(vec2(0.0, offset));
        let floating = self.board_float.as_ref().is_some_and(|f| f.key == key);
        let (rect, clicked) = ui
            .with_visual_transform(shift, |ui| {
                ui.scope(|ui| {
                    if floating {
                        ui.set_opacity(0.0);
                    }
                    self.card_face(ui, t, col, today, hovered, false)
                })
                .inner
            })
            .inner;
        self.board_rects.insert(key, rect);
        ui.add_space(CARD_GAP);
        clicked.or(action)
    }

    /// What a card looks like. Returns its area and a click on its checkbox.
    fn card_face(&self, ui: &mut egui::Ui, t: &Task, col: Column, today: NaiveDate, hovered: bool, raised: bool) -> (egui::Rect, Option<Action>) {
        let mut action = None;
        let done = col == Column::Done;
        let mut frame = Frame::new()
            .fill(if hovered { hover() } else { main_bg() })
            .stroke(Stroke::new(1.0, field_stroke()))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 7));
        if raised {
            frame = frame.shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(70) });
        }
        let inner = frame.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            // Pressing on the text picks up the card instead of selecting the words.
            ui.style_mut().interaction.selectable_labels = false;
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let mut checked = done;
                let hint = if done { "Reopen" } else { "Complete" };
                if task_checkbox(ui, &mut checked).on_hover_text(hint).clicked() {
                    action = if checked { Some(Action::Complete(t.clone())) } else { Some(Action::Progress(t.clone(), false)) };
                }
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width());
                    let title = RichText::new(&t.description).size(13.5);
                    ui.add(egui::Label::new(if done { title.strikethrough().color(subtle()) } else { title.color(text()) }).wrap());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if !done && let Some(d) = t.due {
                            due_badge(ui, d, today);
                        }
                        if t.starred(today) && !done {
                            ui.label(RichText::new("★").size(12.0).color(star()));
                        }
                        let file = if apple_mail::is_mail(t) {
                            t.raw_line.clone()
                        } else {
                            format!("{} · {}", self.cfg.label(&t.vault_root), t.rel_path().trim_end_matches(".md"))
                        };
                        ui.add(egui::Label::new(RichText::new(file).size(11.5).color(subtle())).truncate());
                    });
                });
            });
        });
        (inner.response.rect, action)
    }
}

/// A due date chip that only shows the date (the list's chip opens the date menu).
fn due_badge(ui: &mut egui::Ui, d: NaiveDate, today: NaiveDate) {
    let (label, fg, bg) = due_style(d, today);
    let galley = ui.painter().layout_no_wrap(label, FontId::proportional(11.0), fg);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(10.0, 3.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    fn task(line: &str) -> Task {
        tasks::build_task("V", Path::new("/v"), Path::new("/v/a.md"), 0, line).unwrap()
    }
    #[test]
    fn columns_follow_the_checkbox() {
        let todo = task("- [ ] A");
        let doing = task("- [/] B");
        let done = task("- [x] C ✅ 2026-12-20");
        assert_eq!(Column::of(&todo), Column::Todo);
        assert_eq!(Column::of(&doing), Column::Doing);
        assert_eq!(Column::of(&done), Column::Done);
        assert!(Column::Todo.move_here(&todo).is_none());
        assert!(matches!(Column::Doing.move_here(&todo), Some(Action::Progress(_, true))));
        assert!(matches!(Column::Todo.move_here(&doing), Some(Action::Progress(_, false))));
        assert!(matches!(Column::Done.move_here(&doing), Some(Action::Complete(_))));
        assert!(matches!(Column::Doing.move_here(&done), Some(Action::Progress(_, true))));
    }
    #[test]
    fn positions_save_as_little_as_possible() {
        const G: i64 = RANK_GAP;
        // `None` at the dropped card's own index is ignored either way.
        assert_eq!(rank_writes(&[None, None, None], 0), [(0, 0)], "to the top: only that card");
        assert_eq!(rank_writes(&[None, None, None], 1), [(0, 0), (1, G)], "the card above needs a place too");
        assert_eq!(rank_writes(&[Some(9), Some(0), None], 0), [(0, -G)]);
        assert_eq!(rank_writes(&[Some(0), None, Some(G)], 1), [(1, G / 2)], "between two: no renumbering");
        assert_eq!(rank_writes(&[Some(5), None, None, None], 2), [(1, 5 + G), (2, 5 + 2 * G)]);
        assert_eq!(rank_writes(&[Some(4), None, Some(5), None], 1), [(0, 0), (1, G), (2, 2 * G)], "no room left");
    }
    #[test]
    fn slots_change_at_the_middle_of_a_card() {
        let slot = |y| slot_at(100.0, [40.0, 60.0].into_iter(), y);
        assert_eq!([slot(0.0), slot(120.0), slot(121.0), slot(176.0), slot(177.0), slot(900.0)], [0, 0, 1, 1, 2, 2]);
    }
    #[test]
    fn modes_are_kept_per_filter() {
        assert_eq!(mode_key(&View::All).as_deref(), Some("All"));
        assert_eq!(mode_key(&View::List("Home".into())).as_deref(), Some("list:Home"));
        assert_eq!(mode_key(&View::Completed), None);
        assert_eq!(mode_key(&View::Settings), None);
    }
}
