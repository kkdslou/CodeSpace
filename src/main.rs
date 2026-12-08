mod codex;

use iced::{widget::{button, column, container, row, scrollable, slider, text, text_input}, Color, Element, Length, Subscription, Task, Theme};
use std::{sync::mpsc, time::Duration};

fn main() -> iced::Result {
    iced::application("CodeSpace", Space::update, Space::view)
        .theme(|_| Theme::Dark)
        .subscription(Space::subscription)
        .window_size((1120.0, 740.0))
        .run()
}

struct Space {
    binary: String,
    project: String,
    prompt: String,
    transcript: String,
    status: String,
    opacity: f32,
    busy: bool,
    session: Option<codex::Session>,
}

impl Default for Space {
    fn default() -> Self {
        Self {
            binary: "codex".into(), project: String::new(), prompt: String::new(),
            transcript: String::new(), status: "Choose a project and connect to Codex.".into(),
            opacity: 0.92, busy: false, session: None,
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    Binary(String), Project(String), Prompt(String), Connect, Send, Disconnect, Tick, Opacity(f32),
}

impl Space {
    fn subscription(&self) -> Subscription<Message> {
        if self.session.is_some() {
            iced::time::every(Duration::from_millis(100)).map(|_| Message::Tick)
        } else { Subscription::none() }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Binary(v) => self.binary = v,
            Message::Project(v) => self.project = v,
            Message::Prompt(v) => self.prompt = v,
            Message::Opacity(v) => self.opacity = v,
            Message::Connect if self.session.is_none() => {
                match std::fs::canonicalize(&self.project) {
                    Ok(path) if path.is_dir() => {
                        self.session = Some(codex::Session::start(self.binary.clone(), path));
                        self.busy = true;
                        self.status = "Connecting…".into();
                        self.transcript.clear();
                    }
                    _ => self.status = "Enter an existing project directory.".into(),
                }
            }
            Message::Send if !self.busy && !self.prompt.trim().is_empty() => {
                if let Some(session) = &self.session {
                    let prompt = self.prompt.trim().to_owned();
                    if session.send(prompt.clone()).is_ok() {
                        self.transcript.push_str(&format!("\nYou\n{prompt}\n\nCodex\n"));
                        self.prompt.clear();
                        self.busy = true;
                        self.status = "Working…".into();
                    }
                }
            }
            Message::Disconnect => {
                self.session = None;
                self.busy = false;
                self.status = "Disconnected.".into();
            }
            Message::Tick => {
                let mut disconnected = false;
                if let Some(session) = &self.session {
                    for _ in 0..256 {
                        match session.events.try_recv() {
                            Ok(codex::Event::Ready) => { self.busy = false; self.status = "Connected · read-only".into(); }
                            Ok(codex::Event::Delta(delta)) => self.transcript.push_str(&delta),
                            Ok(codex::Event::Done(status)) => { self.busy = false; self.status = status; self.transcript.push('\n'); }
                            Ok(codex::Event::Error(error)) => { self.status = error; disconnected = true; break; }
                            Err(mpsc::TryRecvError::Empty) => break,
                            Err(mpsc::TryRecvError::Disconnected) => { disconnected = true; break; }
                        }
                    }
                }
                if disconnected {
                    self.session = None;
                    self.busy = false;
                    if self.status == "Working…" || self.status == "Connecting…" {
                        self.status = "Codex process ended.".into();
                    }
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let connected = self.session.is_some();
        let mut binary = text_input("Codex executable", &self.binary).padding(10);
        let mut project = text_input("/home/user/project", &self.project).padding(10);
        if !connected {
            binary = binary.on_input(Message::Binary);
            project = project.on_input(Message::Project);
        }
        let connect = if connected {
            button("Disconnect").on_press(Message::Disconnect)
        } else { button("Connect").on_press(Message::Connect) };
        let side = container(column![
            text("CodeSpace").size(28),
            text("CARBON GLASS").size(12),
            text("PROJECT").size(12), project,
            text("CODEX ENGINE").size(12), binary,
            connect,
            text("Appearance").size(16),
            text(format!("Panel opacity: {:.0}%", self.opacity * 100.0)).size(12),
            slider(0.45..=1.0, self.opacity, Message::Opacity).step(0.01),
            text("0.1.0 · Foundation").size(12),
            text("Unofficial Codex client").size(12)
        ].spacing(14)).padding(22).width(Length::Fixed(275.0)).height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Color::from_rgba(0.10, 0.11, 0.13, self.opacity).into()),
            border: iced::Border { radius: 15.0.into(), width: 1.0, color: Color::from_rgb(0.25, 0.27, 0.30) },
            ..Default::default()
        });

        let send = if connected && !self.busy && !self.prompt.trim().is_empty() {
            button("Send").on_press(Message::Send)
        } else { button("Send") };
        let input = text_input("Describe your task…", &self.prompt).on_input(Message::Prompt)
            .on_submit(Message::Send).padding(15).width(Length::Fill);
        let body = if self.transcript.is_empty() {
            "What shall we build?\n\nSelect a local project and connect to the Codex engine."
        } else { &self.transcript };
        let center = column![
            text("Workspace").size(23),
            text(&self.status).size(13),
            container(scrollable(text(body).size(16)).height(Length::Fill)).padding(18).height(Length::Fill).width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Color::from_rgba(0.07, 0.08, 0.10, self.opacity).into()),
                    border: iced::Border { radius: 15.0.into(), width: 1.0, color: Color::from_rgb(0.22, 0.24, 0.27) },
                    ..Default::default()
                }),
            row![input, send].spacing(10),
        ].spacing(12).width(Length::Fill).height(Length::Fill);
        container(row![side, center].spacing(16)).padding(18).width(Length::Fill).height(Length::Fill).into()
    }
}
