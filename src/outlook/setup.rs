//! Step-by-step help with the one-time Microsoft app registration.
//! Menu names follow Microsoft's registration guide (checked December 2026).
use super::*;

/// Microsoft's own short link to the App registrations page.
const PORTAL: &str = "https://go.microsoft.com/fwlink/?linkid=2083908";

enum Line {
    /// An instruction. Text between asterisks is bold.
    Do(&'static str),
    /// A value to paste into Microsoft's page.
    Copy(&'static str),
    /// A button that opens the registration page.
    Open,
    /// Extra help in smaller text.
    Hint(&'static str),
}
use Line::{Copy, Do, Hint, Open};

const STEPS: [(&str, &[Line]); 4] = [
    (
        "Create the registration",
        &[
            Do("Open Microsoft’s *App registrations* page and sign in."),
            Open,
            Do("Select *New registration* and enter this name:"),
            Copy("Checkmarkdown"),
            Do("Under *Supported account types*, choose *Any Entra ID Tenant + Personal Microsoft accounts*."),
            Do("Select *Register*. Keep that page open for the next steps."),
            Hint(
                "You need an Azure account, or permission from your organization to register apps. If New registration is unavailable, ask your Microsoft 365 administrator.",
            ),
        ],
    ),
    (
        "Add the sign-in address",
        &[
            Do("On your new registration, open *Manage → Authentication*."),
            Do("Select *Add Redirect URI*, then *Mobile and desktop applications*."),
            Do("Under *Custom redirect URIs*, paste this address:"),
            Copy("http://localhost"),
            Do("Select *Configure*."),
            Hint(
                "Choose Mobile and desktop applications, not Web. This address sends you back to this Mac after you sign in.",
            ),
        ],
    ),
    (
        "Allow access to flags",
        &[
            Do("Open *Manage → API permissions* and select *Add a permission*."),
            Do("Select *Microsoft Graph*, then *Delegated permissions*."),
            Do("Search for this permission and check its box:"),
            Copy("Mail.ReadBasic"),
            Do("Select *Add permissions*."),
            Hint(
                "Pick the one named exactly Mail.ReadBasic. It can’t read message bodies or attachments, or change your mail.",
            ),
        ],
    ),
    (
        "Connect",
        &[
            Do("Open *Overview* and copy the *Application (client) ID*."),
            Do("Paste it here, then connect and sign in:"),
        ],
    ),
];

const PROBLEMS: [(&str, &str); 4] = [
    (
        "AADSTS50011",
        "The sign-in address is missing or different. Repeat step 2.",
    ),
    (
        "AADSTS700016",
        "Microsoft couldn’t find the app. Copy the Application (client) ID again. The Object ID and Directory ID look similar.",
    ),
    (
        "AADSTS50194",
        "The registration only allows one organization. Create it again with the account type in step 1.",
    ),
    (
        "Need admin approval",
        "Your organization has to approve the app. Ask your administrator, or try a personal Outlook.com account.",
    ),
];

#[derive(Default)]
pub(super) struct Setup {
    /// The step being shown, or None before setup starts.
    step: Option<usize>,
    /// The value copied last, to confirm it on its button.
    copied: Option<&'static str>,
}

/// Lays out text, with the parts between asterisks in bold.
fn rich(s: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (i, part) in s.split('*').enumerate() {
        job.append(part, 0., text_format(13.5, text(), i % 2 == 1));
    }
    job
}

impl Outlook {
    pub(super) fn setup(&mut self, ui: &mut egui::Ui) {
        // A build with the ID included needs no registration.
        if option_env!("VAULT_TASKS_MICROSOFT_CLIENT_ID").is_some() {
            self.connect_button(ui);
            return;
        }
        let Some(step) = self.setup.step else {
            ui.label("Connecting takes a one-time registration with Microsoft. Checkmarkdown walks you through it in four steps.");
            ui.add_space(4.);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Set up Outlook…").clicked() {
                    self.setup.step = Some(0);
                }
                if ui.button("I already have an app ID").clicked() {
                    self.setup.step = Some(STEPS.len() - 1);
                }
            });
            return;
        };
        let (title, lines) = STEPS[step];
        Frame::new()
            .fill(field_bg())
            .inner_margin(14)
            .corner_radius(8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width().min(560.));
                ui.label(
                    RichText::new(format!("Step {} of {}", step + 1, STEPS.len()))
                        .size(12.)
                        .color(subtle()),
                );
                ui.label(
                    RichText::new(title)
                        .size(15.)
                        .family(fonts::bold())
                        .color(text()),
                );
                ui.add_space(4.);
                let mut number = 0;
                for line in lines {
                    match line {
                        Do(s) => {
                            number += 1;
                            ui.horizontal_top(|ui| {
                                // A fixed width keeps every instruction aligned.
                                ui.scope(|ui| {
                                    ui.set_width(14.);
                                    ui.label(
                                        RichText::new(format!("{number}."))
                                            .size(13.5)
                                            .color(subtle()),
                                    );
                                });
                                ui.add(egui::Label::new(rich(s)).wrap());
                            });
                        }
                        Copy(value) => {
                            ui.horizontal(|ui| {
                                ui.add_space(22.);
                                ui.label(RichText::new(*value).monospace().color(text()));
                                let done = self.setup.copied == Some(*value);
                                if ui
                                    .small_button(if done { "Copied" } else { "Copy" })
                                    .clicked()
                                {
                                    ui.ctx().copy_text((*value).into());
                                    self.setup.copied = Some(value);
                                }
                            });
                        }
                        Open => {
                            ui.horizontal(|ui| {
                                ui.add_space(22.);
                                if ui.button("Open App registrations").clicked() {
                                    self.error =
                                        graph::open(PORTAL).err().map(|e| e.message.into());
                                }
                            });
                        }
                        Hint(s) => {
                            ui.add_space(4.);
                            ui.label(RichText::new(*s).size(12.).color(subtle()));
                        }
                    }
                }
                let last = step + 1 == STEPS.len();
                if last {
                    self.client_field(ui);
                }
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    let idle = self.job.is_none();
                    let back = if step == 0 { "Close" } else { "Back" };
                    if ui.add_enabled(idle, egui::Button::new(back)).clicked() {
                        self.setup.step = step.checked_sub(1);
                        self.error = None;
                    }
                    if last {
                        self.connect_button(ui);
                    } else if ui.button("Next").clicked() {
                        self.setup.step = Some(step + 1);
                        self.error = None;
                    }
                });
                if last {
                    ui.add_space(4.);
                    egui::CollapsingHeader::new("Microsoft shows an error?")
                        .id_salt("outlook_problems")
                        .show(ui, |ui| {
                            for (code, fix) in PROBLEMS {
                                ui.label(RichText::new(code).size(12.5).strong());
                                ui.label(RichText::new(fix).size(12.5).color(subtle()));
                                ui.add_space(4.);
                            }
                        });
                }
            });
    }
    fn client_field(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(22.);
            ui.add_enabled(
                self.job.is_none(),
                egui::TextEdit::singleline(&mut self.client)
                    .desired_width(310.)
                    .hint_text("Application (client) ID"),
            );
        });
        let id = self.client.trim();
        if !id.is_empty() && !graph::valid_id(id) {
            ui.horizontal(|ui| {
                ui.add_space(22.);
                ui.label(
                    RichText::new("Not a complete ID. It looks like 12345678-1234-1234-1234-123456789abc.")
                        .size(12.)
                        .color(red()),
                );
            });
        }
    }
    fn connect_button(&mut self, ui: &mut egui::Ui) {
        let ready = self.job.is_none() && graph::valid_id(self.client.trim());
        if ui
            .add_enabled(ready, egui::Button::new("Connect Outlook…"))
            .clicked()
        {
            self.start()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, Shape};

    fn frame(ctx: &egui::Context, app: &mut Outlook, events: Vec<Event>) -> egui::FullOutput {
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(700., 700.))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.settings(ui));
        });
        out.textures_delta.clear();
        out
    }
    fn find(out: &egui::FullOutput, needle: &str) -> Option<egui::Pos2> {
        out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == needle => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    }
    fn click(ctx: &egui::Context, app: &mut Outlook, label: &str) -> egui::FullOutput {
        frame(ctx, app, vec![]);
        let out = frame(ctx, app, vec![]);
        let pos = find(&out, label).unwrap_or_else(|| panic!("Missing {label}"));
        let mut last = out;
        for pressed in [true, false] {
            last = frame(
                ctx,
                app,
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
        last
    }
    #[test]
    fn guides_registration_and_checks_the_id() {
        let ctx = egui::Context::default();
        setup_style(&ctx);
        fonts::apply(&ctx, Default::default());
        let mut app = Outlook::default();
        click(&ctx, &mut app, "Set up Outlook…");
        for (i, (title, _)) in STEPS.iter().enumerate() {
            frame(&ctx, &mut app, vec![]);
            let out = frame(&ctx, &mut app, vec![]);
            assert!(find(&out, title).is_some(), "Missing {title}");
            assert!(find(&out, &format!("Step {} of 4", i + 1)).is_some());
            if i == 1 {
                let out = click(&ctx, &mut app, "Copy");
                assert!(out.platform_output.commands.iter().any(
                    |c| matches!(c, egui::OutputCommand::CopyText(s) if s == "http://localhost")
                ));
            }
            if i + 1 < STEPS.len() {
                click(&ctx, &mut app, "Next");
            }
        }
        // An incomplete ID is explained and never starts a sign-in.
        app.client = "12345678-1234".into();
        click(&ctx, &mut app, "Connect Outlook…");
        assert!(app.job.is_none());
        let out = frame(&ctx, &mut app, vec![]);
        assert!(out.shapes.iter().any(
            |s| matches!(&s.shape, Shape::Text(t) if t.galley.text().starts_with("Not a complete ID"))
        ));
        click(&ctx, &mut app, "Back");
        assert_eq!(app.setup.step, Some(2));
        assert_eq!(app.client, "12345678-1234");
    }
}
