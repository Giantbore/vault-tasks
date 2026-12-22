//! Calendar view for a sidebar filter: a month or a week of tasks on their due dates.
//! Both share one grid, so the week is the same cells drawn taller, with more detail per task.
use super::*;
use chrono::{Days, Months};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Span {
    Week,
    #[default]
    Month,
}

impl Span {
    /// The first day shown (a Sunday) and the number of weeks.
    fn weeks(self, anchor: NaiveDate) -> (NaiveDate, usize) {
        let sunday = |d: NaiveDate| d - Days::new(d.weekday().num_days_from_sunday() as u64);
        match self {
            Span::Week => (sunday(anchor), 1),
            Span::Month => {
                let first = month_start(anchor);
                let start = sunday(first);
                let days = (first + Months::new(1) - start).num_days() as usize;
                (start, days.div_ceil(7))
            }
        }
    }

    fn step(self, anchor: NaiveDate, forward: bool) -> NaiveDate {
        match (self, forward) {
            (Span::Week, true) => anchor + Days::new(7),
            (Span::Week, false) => anchor - Days::new(7),
            (Span::Month, true) => month_start(anchor) + Months::new(1),
            (Span::Month, false) => month_start(anchor) - Months::new(1),
        }
    }

    /// Whether `d` falls in the month or week around `anchor`.
    fn covers(self, anchor: NaiveDate, d: NaiveDate) -> bool {
        match self {
            Span::Week => self.weeks(anchor).0 == self.weeks(d).0,
            Span::Month => month_start(anchor) == month_start(d),
        }
    }

    /// The heading, as its bold and regular parts: "December" and "2026".
    /// `short` is for narrow windows: abbreviated, and only the first month of a split week.
    fn title(self, anchor: NaiveDate, short: bool) -> (String, String) {
        let month = if short { "%b" } else { "%B" };
        if self == Span::Week {
            let a = self.weeks(anchor).0;
            let b = a + Days::new(6);
            if short {
                return (a.format("%b").to_string(), a.year().to_string());
            }
            if a.year() != b.year() {
                return (a.format("%b %Y –").to_string(), b.format("%b %Y").to_string());
            }
            if a.month() != b.month() {
                return (format!("{} – {}", a.format("%b"), b.format("%b")), b.year().to_string());
            }
            return (a.format(month).to_string(), a.year().to_string());
        }
        (anchor.format(month).to_string(), anchor.year().to_string())
    }
}

fn month_start(d: NaiveDate) -> NaiveDate {
    d - Days::new(d.day0() as u64)
}

/// The day a task sits on. Done tasks stay on their due date, or on the day they were done.
fn day_of(t: &Task) -> Option<NaiveDate> {
    if t.completed { t.due.or(t.done) } else { t.due }
}

/// How many items fit in `room`, leaving space for the "more" line when some don't.
fn fit(heights: &[f32], room: f32) -> usize {
    if heights.iter().sum::<f32>() <= room {
        return heights.len();
    }
    let mut used = MORE_H;
    heights
        .iter()
        .take_while(|h| {
            used += **h;
            used <= room
        })
        .count()
}

/// What the task list popover shows.
#[derive(Clone, Copy, PartialEq)]
enum Listed {
    Day(NaiveDate),
    Undated,
}

#[derive(Default)]
pub(super) struct State {
    /// A day in the month or week shown. None follows today.
    pub(super) anchor: Option<NaiveDate>,
    /// The task whose popover is open, and where it was clicked.
    detail: Option<(TaskKey, egui::Rect)>,
    /// The open "more" or "No date" popover, and the text it belongs to.
    list: Option<(Listed, egui::Rect)>,
}

impl State {
    pub(super) fn close(&mut self) {
        self.detail = None;
        self.list = None;
    }
}

/// The main panel's side margins. The grid runs through them to the window's edges.
const BLEED: f32 = 40.0;
const PAD: f32 = 6.0;
const DAY_H: f32 = 28.0;
const LINE_H: f32 = 19.0;
const MORE_H: f32 = 17.0;
/// Shorter windows scroll instead of squeezing the weeks further.
const MIN_WEEK_H: f32 = 68.0;

/// A task's text, laid out for its cell.
struct Item {
    title: std::sync::Arc<egui::Galley>,
    source: Option<std::sync::Arc<egui::Galley>>,
    height: f32,
}

fn accent(t: &Task, today: NaiveDate) -> Color32 {
    if t.completed {
        subtle()
    } else if t.due.is_some_and(|d| d < today) {
        red()
    } else {
        blue()
    }
}

fn clipped(ui: &egui::Ui, s: &str, size: f32, color: Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(s.to_string(), text_format(size, color, false));
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    ui.fonts_mut(|f| f.layout_job(job))
}

/// The round checkbox: empty when open, half full in progress, a filled dot when done.
fn paint_ring(p: &egui::Painter, c: egui::Pos2, t: &Task, color: Color32) {
    p.circle_stroke(c, 5.0, Stroke::new(1.4, color));
    if t.completed {
        p.circle_filled(c, 3.0, color);
    } else if t.in_progress {
        let half = (0..=12).map(|i| {
            let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 12.0;
            c + vec2(a.cos(), a.sin()) * 3.2
        });
        p.add(egui::Shape::convex_polygon(half.collect(), color, Stroke::NONE));
    }
}

/// A small text button for the toolbar.
fn tool_button(ui: &mut egui::Ui, label: &str, name: &str, width: f32, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    if on || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), if on { selected() } else { hover() });
    }
    let size = if label.chars().count() == 1 { 18.0 } else { 12.5 };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(size), text());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    resp
}

impl App {
    /// Arrow keys page through the calendar and T returns to today.
    pub(super) fn calendar_keys(&mut self, ctx: &egui::Context, today: NaiveDate) {
        if self.view_mode() != board::ViewMode::Calendar
            || ctx.egui_wants_keyboard_input()
            || self.confirm_delete.is_some()
            || self.cal.detail.is_some()
            || self.cal.list.is_some()
        {
            return;
        }
        use egui::{Key, Modifiers};
        let pressed = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if pressed(Key::ArrowLeft) {
            self.page(false, today);
        } else if pressed(Key::ArrowRight) {
            self.page(true, today);
        } else if pressed(Key::T) {
            self.cal.anchor = None;
        }
    }

    fn page(&mut self, forward: bool, today: NaiveDate) {
        let span = self.cfg.calendar_span;
        let next = span.step(self.cal.anchor.unwrap_or(today), forward);
        self.cal.anchor = (!span.covers(next, today)).then_some(next);
        self.cal.close();
    }

    /// Tasks for the current filter on the days from `from` up to `to`, in display order:
    /// open before done, starred first, then the order set by dragging in the list.
    fn calendar_days(&self, from: NaiveDate, to: NaiveDate, today: NaiveDate) -> HashMap<NaiveDate, Vec<Task>> {
        let mut days: HashMap<NaiveDate, Vec<Task>> = HashMap::new();
        for t in &self.tasks {
            if let Some(d) = day_of(t).filter(|d| (from..to).contains(d))
                && self.base_filter(t, today)
                && self.in_view(t, &self.view, today)
            {
                days.entry(d).or_default().push(t.clone());
            }
        }
        for items in days.values_mut() {
            items.sort_by_key(|t| {
                (t.completed, !t.starred(today), self.meta.get(t).and_then(|m| m.rank).unwrap_or(i64::MAX))
            });
        }
        days
    }

    pub(super) fn calendar_view(&mut self, ui: &mut egui::Ui, today: NaiveDate) -> Option<Action> {
        // The list's keyboard order doesn't apply here.
        self.order.clear();
        self.calendar_toolbar(ui, today);

        let span = self.cfg.calendar_span;
        let anchor = self.cal.anchor.unwrap_or(today);
        let (first, weeks) = span.weeks(anchor);
        let days = self.calendar_days(first, first + Days::new(weeks as u64 * 7), today);
        let mut action = None;

        let mut area = ui.available_rect_before_wrap();
        area.min.x -= BLEED;
        area.max.x += BLEED;
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (head, _) = ui.allocate_exact_size(vec2(area.width(), 22.0), Sense::hover());
            let col_w = area.width() / 7.0;
            for i in 0..7 {
                let day = first + Days::new(i);
                let color = if is_weekend(day) { subtle() } else { text() };
                let at = egui::pos2(head.left() + col_w * (i + 1) as f32 - PAD - 3.0, head.center().y - 1.0);
                ui.painter().text(at, Align2::RIGHT_CENTER, day.format("%a").to_string(), FontId::proportional(12.5), color);
            }
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let height = ui.available_height().floor().max(weeks as f32 * MIN_WEEK_H);
                let (grid, _) = ui.allocate_exact_size(vec2(area.width(), height), Sense::hover());
                let row_h = height / weeks as f32;
                for n in 0..weeks * 7 {
                    let day = first + Days::new(n as u64);
                    let min = grid.min + vec2((n % 7) as f32 * col_w, (n / 7) as f32 * row_h);
                    let cell = egui::Rect::from_min_size(min, vec2(col_w, row_h));
                    let items = days.get(&day).map_or(&[][..], Vec::as_slice);
                    let faded = span == Span::Month && !span.covers(anchor, day);
                    if let Some(a) = self.day_cell(ui, cell, day, items, faded, today) {
                        action = Some(a);
                    }
                }
                let line = Stroke::new(1.0, rule());
                for r in 0..weeks {
                    ui.painter().hline(grid.x_range(), grid.top() + r as f32 * row_h, line);
                }
                for c in 1..7 {
                    ui.painter().vline(grid.left() + c as f32 * col_w, grid.y_range(), line);
                }
            });
        });
        if let Some(a) = self.list_popover(ui, today) {
            action = Some(a);
        }
        if let Some(a) = self.task_popover(ui, today) {
            action = Some(a);
        }
        action
    }

    fn calendar_toolbar(&mut self, ui: &mut egui::Ui, today: NaiveDate) {
        let width = ui.available_width();
        ui.allocate_ui_with_layout(vec2(width, 32.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let anchor = self.cal.anchor.unwrap_or(today);
            let (strong, rest) = self.cfg.calendar_span.title(anchor, width < 480.0);
            let mut job = egui::text::LayoutJob::default();
            job.append(&strong, 0.0, text_format(21.0, text(), true));
            job.append(&rest, 6.0, text_format(21.0, text(), false));
            ui.label(job);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if tool_button(ui, "›", "Next", 24.0, false).clicked() {
                    self.page(true, today);
                }
                if tool_button(ui, "Today", "Today", 50.0, false).clicked() {
                    self.cal.anchor = None;
                }
                if tool_button(ui, "‹", "Previous", 24.0, false).clicked() {
                    self.page(false, today);
                }
                ui.add_space(10.0);
                for (span, label) in [(Span::Month, "Month"), (Span::Week, "Week")] {
                    let on = self.cfg.calendar_span == span;
                    if tool_button(ui, label, label, 54.0, on).clicked() && !on {
                        self.cfg.calendar_span = span;
                        self.cal.close();
                        self.persist();
                    }
                }
                let undated = self.tasks_for(&self.view, today).iter().filter(|t| t.due.is_none()).count();
                if undated > 0 && width >= 480.0 {
                    ui.add_space(10.0);
                    let label = format!("No date · {undated}");
                    let resp = tool_button(ui, &label, &label, 84.0, false).on_hover_text("Drag a task onto a day to schedule it");
                    if resp.clicked() {
                        self.cal.detail = None;
                        self.cal.list = Some((Listed::Undated, resp.rect));
                    }
                }
            });
        });
        ui.add_space(4.0);
    }

    fn day_cell(
        &mut self,
        ui: &mut egui::Ui,
        cell: egui::Rect,
        day: NaiveDate,
        items: &[Task],
        faded: bool,
        today: NaiveDate,
    ) -> Option<Action> {
        let mut action = None;
        let week = self.cfg.calendar_span == Span::Week;
        // Registered before the tasks, so they keep their own clicks.
        let bg = ui.interact(cell, ui.scope_id().with(("day", day)), Sense::click());
        if is_weekend(day) {
            ui.painter().rect_filled(cell, CornerRadius::ZERO, sidebar_bg());
        }

        // Day number at the top right, in a red circle for today.
        let label = if day.day() == 1 { day.format("%b %-d").to_string() } else { day.day().to_string() };
        let mid = egui::pos2(cell.right() - PAD - 10.0, cell.top() + DAY_H / 2.0);
        if day == today {
            ui.painter().circle_filled(mid, 11.0, red());
            ui.painter().text(mid, Align2::CENTER_CENTER, day.day().to_string(), FontId::new(13.0, fonts::bold()), Color32::WHITE);
        } else {
            let color = if faded {
                faint()
            } else if is_weekend(day) {
                subtle()
            } else {
                text()
            };
            let at = egui::pos2(cell.right() - PAD - 3.0, mid.y);
            ui.painter().text(at, Align2::RIGHT_CENTER, label, FontId::proportional(13.0), color);
        }

        // A plus on the day under the pointer. Double-clicking empty space does the same.
        let plus = egui::Rect::from_min_size(cell.min + vec2(3.0, 3.0), vec2(22.0, 22.0));
        let add = ui.interact(plus, ui.scope_id().with(("add", day)), Sense::click());
        let dragging = egui::DragAndDrop::has_any_payload(ui.ctx());
        if ui.rect_contains_pointer(cell) && !dragging {
            let color = if add.hovered() { blue() } else { subtle() };
            for d in [vec2(4.0, 0.0), vec2(0.0, 4.0)] {
                ui.painter().line_segment([plus.center() - d, plus.center() + d], Stroke::new(1.4, color));
            }
        }
        add.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("New task on {}", day.format("%B %-d"))));
        if add.on_hover_text("New task on this day").clicked() || bg.double_clicked() {
            self.draft.due = Some(day);
            // Counts as picked by hand, and glows so it's clear where the date went.
            self.draft.due_manual = true;
            self.draft.flash_at = Some(Instant::now());
            self.focus_new = true;
            ui.ctx().request_repaint();
        }

        let width = cell.width() - 6.0;
        let laid: Vec<Item> = items.iter().map(|t| self.lay_item(ui, t, width, week, faded, today)).collect();
        let heights: Vec<f32> = laid.iter().map(|i| i.height).collect();
        let shown = fit(&heights, cell.height() - DAY_H - 2.0);
        let mut y = cell.top() + DAY_H;
        for (t, item) in items.iter().zip(&laid).take(shown) {
            let rect = egui::Rect::from_min_size(egui::pos2(cell.left() + 3.0, y), vec2(width, item.height));
            if let Some(a) = self.paint_item(ui, rect, t, item, week, today) {
                action = Some(a);
            }
            y += item.height;
        }
        if shown < items.len() {
            let rect = egui::Rect::from_min_size(egui::pos2(cell.left() + 3.0, y), vec2(width, MORE_H));
            let resp = ui.interact(rect, ui.scope_id().with(("more", day)), Sense::click());
            let color = if resp.hovered() { blue() } else { subtle() };
            let label = format!("{} more…", items.len() - shown);
            ui.painter().text(rect.left_center() + vec2(19.0, 0.0), Align2::LEFT_CENTER, &label, FontId::proportional(11.5), color);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            if resp.clicked() {
                self.cal.detail = None;
                self.cal.list = Some((Listed::Day(day), cell));
            }
        }

        // Dropping tasks on a day moves their due date there.
        let zone = ui.interact(cell, ui.scope_id().with(("drop", day)), Sense::hover());
        if zone.dnd_hover_payload::<DraggedTasks>().is_some() {
            ui.painter().rect_stroke(cell.shrink(1.0), CornerRadius::same(4), Stroke::new(2.0, blue()), egui::StrokeKind::Inside);
        }
        if let Some(d) = zone.dnd_release_payload::<DraggedTasks>() {
            let moved: Vec<Task> = self
                .tasks
                .iter()
                .filter(|t| !t.completed && t.due != Some(day) && d.0.contains(&task_key(t)))
                .cloned()
                .collect();
            if !moved.is_empty() {
                action = Some(Action::Bulk(BulkOp::Due(Some(day)), moved));
            }
        }
        action
    }

    fn lay_item(&self, ui: &egui::Ui, t: &Task, width: f32, week: bool, faded: bool, today: NaiveDate) -> Item {
        let color = if t.completed || faded { subtle() } else { text() };
        let star = if t.starred(today) && !t.completed { 14.0 } else { 0.0 };
        let room = width - 22.0 - star;
        if !week {
            return Item { title: clipped(ui, &t.description, 12.0, color, room, 1), source: None, height: LINE_H };
        }
        let title = clipped(ui, &t.description, 12.5, color, room, 3);
        let note = t.rel_path();
        let source = clipped(ui, note.trim_end_matches(".md"), 11.0, subtle(), room, 1);
        let height = title.size().y + source.size().y + 12.0;
        Item { title, source: Some(source), height }
    }

    /// One task: its round checkbox and name. In the week it sits on a tinted block.
    fn paint_item(&mut self, ui: &mut egui::Ui, rect: egui::Rect, t: &Task, item: &Item, week: bool, today: NaiveDate) -> Option<Action> {
        let key = task_key(t);
        let id = ui.scope_id().with(("cal_task", &key));
        let resp = ui.interact(rect, id, if t.completed { Sense::click() } else { Sense::click_and_drag() });
        let hit = egui::Rect::from_min_size(rect.min, vec2(19.0, if week { 24.0 } else { rect.height() }));
        let ring = ui.interact(hit, id.with("ring"), Sense::click());

        let color = accent(t, today);
        let block = rect.shrink2(vec2(0.0, if week { 1.5 } else { 0.5 }));
        let open = self.cal.detail.as_ref().is_some_and(|(k, _)| *k == key);
        if week {
            ui.painter().rect_filled(block, CornerRadius::same(5), color.gamma_multiply(if is_dark() { 0.18 } else { 0.09 }));
        }
        if open || resp.hovered() || ring.hovered() || resp.has_focus() {
            let fill = if week { color.gamma_multiply(0.12) } else if open { selected() } else { hover() };
            ui.painter().rect_filled(block, CornerRadius::same(5), fill);
        }

        let top = if week { block.top() + 4.0 } else { rect.center().y - item.title.size().y / 2.0 };
        let first_row = if week { top + 8.0 } else { rect.center().y };
        paint_ring(ui.painter(), egui::pos2(rect.left() + 10.0, first_row), t, color);
        let left = rect.left() + 19.0;
        ui.painter().galley(egui::pos2(left, top), item.title.clone(), text());
        if let Some(source) = &item.source {
            ui.painter().galley(egui::pos2(left, top + item.title.size().y), source.clone(), subtle());
        }
        if t.starred(today) && !t.completed {
            let at = egui::pos2(rect.right() - 3.0, first_row);
            ui.painter().text(at, Align2::RIGHT_CENTER, "★", FontId::proportional(10.5), star());
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &t.description));
        ring.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, t.completed, &t.description));

        if !t.completed && resp.drag_started() {
            resp.dnd_set_drag_payload(DraggedTasks(vec![key.clone()]));
            self.cal.close();
        }
        if resp.clicked() || resp.secondary_clicked() {
            self.cal.list = None;
            self.cal.detail = Some((key, rect));
        }
        ring.on_hover_text(if t.completed { "Reopen" } else { "Complete" }).clicked().then(|| finish_or_reopen(t))
    }

    /// Every task on a crowded day, or the open tasks with no due date.
    fn list_popover(&mut self, ui: &egui::Ui, today: NaiveDate) -> Option<Action> {
        let (what, anchor) = self.cal.list?;
        let (title, items) = match what {
            Listed::Day(d) => {
                let items = self.calendar_days(d, d + Days::new(1), today).remove(&d).unwrap_or_default();
                (d.format("%A, %B %-d").to_string(), items)
            }
            Listed::Undated => {
                let open = self.tasks_for(&self.view, today);
                ("No due date".to_string(), open.into_iter().filter(|t| t.due.is_none()).cloned().collect())
            }
        };
        let mut action = None;
        let mut open = !items.is_empty();
        popover(ui, "cal_list", anchor, &mut open, |ui| {
            ui.label(RichText::new(title).size(13.5).family(fonts::bold()).color(text()));
            ui.add_space(2.0);
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for t in &items {
                    let (rect, _) = ui.allocate_exact_size(vec2(MENU_W, 23.0), Sense::hover());
                    let item = self.lay_item(ui, t, MENU_W, false, false, today);
                    if let Some(a) = self.paint_item(ui, rect, t, &item, false, today) {
                        action = Some(a);
                    }
                }
            });
        });
        if !open {
            self.cal.list = None;
        }
        action
    }

    /// Details for one task, beside it: where it lives, its notes, and what can be changed.
    fn task_popover(&mut self, ui: &egui::Ui, today: NaiveDate) -> Option<Action> {
        let (key, anchor) = self.cal.detail.clone()?;
        let Some(t) = self.tasks.iter().find(|t| task_key(t) == key).cloned() else {
            self.cal.detail = None;
            return None;
        };
        let source = format!("{} · {}", self.cfg.label(&t.vault_root), t.rel_path().trim_end_matches(".md"));
        let notes = self.meta.get(&t).map(|m| m.notes.trim().to_string()).unwrap_or_default();
        let mut action = None;
        let mut open = true;
        popover(ui, "cal_task", anchor, &mut open, |ui| {
            ui.add(egui::Label::new(RichText::new(&t.description).size(14.5).family(fonts::bold()).color(text())).wrap());
            ui.add(egui::Label::new(RichText::new(source).size(12.0).color(subtle())).truncate());
            if !notes.is_empty() {
                let galley = clipped(ui, &notes, 12.5, text(), MENU_W, 4);
                ui.add_space(4.0);
                ui.label(galley);
            }
            menu_divider(ui);
            let check = if t.completed { "Reopen" } else { "Complete" };
            if menu_row(ui, check, "", text()).clicked() {
                action = Some(finish_or_reopen(&t));
            }
            if !t.completed {
                let on = t.starred(today);
                if menu_row(ui, if on { "Remove star" } else { "Star" }, if on { "★" } else { "" }, text()).clicked() {
                    action = Some(Action::Star(t.clone(), !on));
                }
            }
            if menu_row(ui, "Open note", "", text()).clicked() {
                action = Some(Action::Open(t.clone()));
            }
            if t.completed {
                return;
            }
            menu_divider(ui);
            if let Some(d) = calendar(ui, ui.scope_id().with(("due", &key, t.due)), t.due, today) {
                action = Some(Action::SetDue(t.clone(), Some(d)));
            }
            menu_divider(ui);
            if t.due.is_some() && menu_row(ui, "Remove due date", "", text()).clicked() {
                action = Some(Action::SetDue(t.clone(), None));
            }
            if menu_row(ui, "Delete task…", "", red()).clicked() {
                action = Some(Action::AskDelete(vec![t.clone()]));
            }
        });
        if !open || action.is_some() {
            self.cal.detail = None;
        }
        action
    }
}

fn finish_or_reopen(t: &Task) -> Action {
    if t.completed { Action::Reopen(t.clone()) } else { Action::Complete(t.clone()) }
}

fn is_weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun)
}

/// A popover beside `anchor` that closes on Esc or a click outside it.
fn popover(ui: &egui::Ui, id: &str, anchor: egui::Rect, open: &mut bool, add: impl FnOnce(&mut egui::Ui)) {
    egui::Popup::new(ui.scope_id().with(id), ui.ctx().clone(), anchor, ui.layer_id())
        .align(egui::RectAlign::RIGHT_START)
        .gap(6.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .frame(Frame::popup(ui.style()).inner_margin(Margin::same(12)).corner_radius(CornerRadius::same(10)))
        .open_bool(open)
        .show(|ui| {
            ui.set_width(MENU_W);
            ui.spacing_mut().item_spacing.y = 1.0;
            add(ui);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn task(line: &str) -> Task {
        tasks::build_task("V", Path::new("/v"), Path::new("/v/a.md"), 0, line).unwrap()
    }

    #[test]
    fn months_and_weeks_start_on_sunday() {
        assert_eq!(Span::Month.weeks(d("2026-12-21")), (d("2026-11-29"), 5));
        assert_eq!(Span::Month.weeks(d("2026-02-10")), (d("2026-02-01"), 4), "February 2026 is exactly four weeks");
        assert_eq!(Span::Month.weeks(d("2026-08-31")), (d("2026-07-26"), 6));
        assert_eq!(Span::Week.weeks(d("2026-12-21")), (d("2026-12-20"), 1));
        assert_eq!(Span::Week.weeks(d("2026-12-20")), (d("2026-12-20"), 1));
    }

    #[test]
    fn paging_crosses_years_and_short_months() {
        assert_eq!(Span::Month.step(d("2026-12-31"), true), d("2027-01-01"));
        assert_eq!(Span::Month.step(d("2027-01-31"), true), d("2027-02-01"));
        assert_eq!(Span::Month.step(d("2027-01-15"), false), d("2026-12-01"));
        assert_eq!(Span::Week.step(d("2026-12-28"), true), d("2027-01-04"));
        assert!(Span::Month.covers(d("2026-12-01"), d("2026-12-21")));
        assert!(!Span::Week.covers(d("2026-12-19"), d("2026-12-20")));
    }

    #[test]
    fn titles_name_both_months_of_a_split_week() {
        let title = |s: Span, day| {
            let (a, b) = s.title(d(day), false);
            format!("{a} {b}")
        };
        assert_eq!(title(Span::Month, "2026-12-21"), "December 2026");
        assert_eq!(title(Span::Week, "2026-12-21"), "December 2026");
        assert_eq!(title(Span::Week, "2026-12-01"), "Nov – Dec 2026");
        assert_eq!(title(Span::Week, "2026-12-31"), "Dec 2026 – Jan 2027");
        assert_eq!(Span::Week.title(d("2026-12-31"), true), ("Dec".into(), "2026".into()));
    }

    #[test]
    fn tasks_sit_on_their_due_date() {
        assert_eq!(day_of(&task("- [ ] A 📅 2026-12-24")), Some(d("2026-12-24")));
        assert_eq!(day_of(&task("- [ ] A ⏳ 2026-12-24")), None);
        assert_eq!(day_of(&task("- [x] A 📅 2026-12-24 ✅ 2026-12-20")), Some(d("2026-12-24")));
        assert_eq!(day_of(&task("- [x] A ✅ 2026-12-20")), Some(d("2026-12-20")));
    }

    #[test]
    fn crowded_days_leave_room_for_the_more_line() {
        assert_eq!(fit(&[19.0; 3], 57.0), 3, "all fit, so no more line");
        assert_eq!(fit(&[19.0; 4], 57.0), 2);
        assert_eq!(fit(&[19.0; 4], 10.0), 0);
        assert_eq!(fit(&[], 10.0), 0);
    }
}
