use std::{env, io, path::Path};

use ffmpeg_next as ffmpeg;

use iced::{
    Color, Element, Event, Length, Size, Subscription, Task, Theme, Widget,
    alignment::{Horizontal, Vertical},
    clipboard, color, event,
    keyboard::{self, Key, key},
    task, theme, widget, window,
};

use rfd::{AsyncFileDialog, FileHandle};

mod utils;
use utils::{PathExt, SizeRatioExt};

mod media;
use media::*;
use player::Player;
use preview::Preview;

#[derive(Debug, Clone)]
enum Message {
    InputChange(String),
    OutputChange(String),

    PickInput,
    PickOutput,
    InputPicked(Option<FileHandle>),
    OutputPicked(Option<FileHandle>),

    StartChange(String),
    EndChange(String),
    CheckedStartChange(f64),
    CheckedEndChange(f64),
    StartChangeBy(f64),
    EndChangeBy(f64),

    ToggleVideo,
    ToggleAudio,
    ToggleSubs,
    ToggleExtraStreams,

    Update,

    LoadedStartPreview(Result<preview::Output, preview::Error>),
    LoadedEndPreview(Result<preview::Output, preview::Error>),

    AllocatedStartPreview(Result<widget::image::Allocation, widget::image::Error>),
    AllocatedEndPreview(Result<widget::image::Allocation, widget::image::Error>),

    CopyStartPreview,
    CopyEndPreview,
    CopiedStartPreview(Result<(), clipboard::Error>),
    CopiedEndPreview(Result<(), clipboard::Error>),

    PlayPreview,

    WindowResized(Size),
    FocusNext,
    FocusPrevious,
    Quit,

    Instantiate,
    InstantiateFinished(Result<(), ffmpeg::Error>),
}

#[derive(Debug, Default)]
struct PreviewState {
    size: Size,

    last_start: Preview,
    last_end: Preview,

    last_start_hash: u64,
    last_end_hash: u64,

    start: Option<widget::image::Allocation>,
    end: Option<widget::image::Allocation>,

    start_task_handle: Option<task::Handle>,
    end_task_handle: Option<task::Handle>,

    player: Player,
}

#[derive(Debug, Default)]
struct State {
    size: Size,
    is_vertical: bool,

    media: Media,

    start: String,
    end: String,

    input_exists: bool,

    input_length: f64,

    /// this is true when the start/end have changed by user input,
    /// but weren't immediately clamped because it may interrupt the user
    number_changed: bool,

    previews: PreviewState,

    output_is_generated: bool,
    output_folder_exists: bool,
    output_file_exists: bool,

    error: String,
    status: &'static str,
}

impl State {
    fn new() -> (Self, Task<Message>) {
        ffmpeg::init().unwrap();

        let state = Self {
            media: Media {
                end: 1.,
                ..Default::default()
            },
            ..Default::default()
        };

        // Uses the first argument as the input file path,
        // and creates the output file path from it
        let mut args = env::args();
        if let Some(str) = args.nth(1) {
            (state, Task::done(Message::InputChange(str)))
        } else {
            (state, Task::none())
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.status = "";
        self.error.clear();
        macro_rules! write_error {
            ($($arg:tt)*) => {
                std::fmt::Write::write_fmt(&mut self.error, std::format_args!($($arg)*)).unwrap()
            };
        }
        macro_rules! write_status {
            ($text:expr) => {
                self.status = $text
            };
        }

        match message {
            Message::InputChange(str) => {
                self.media.input = str.into();
                return self.check_input();
            }
            Message::OutputChange(str) => {
                self.media.output = str.into();
                self.output_is_generated = false;
                self.check_output();
            }
            Message::StartChange(val) => {
                self.start = val;
                if let Ok(float) = self.start.parse() {
                    self.media.start = float;
                    self.number_changed = true;
                    return self.create_preview_images();
                }
            }
            Message::EndChange(val) => {
                self.end = val;
                if let Ok(float) = self.end.parse() {
                    self.media.end = float;
                    self.number_changed = true;
                    return self.create_preview_images();
                }
            }

            Message::CheckedStartChange(val) => return self.set_start(val),
            Message::CheckedEndChange(val) => return self.set_end(val),

            Message::StartChangeBy(delta) => {
                self.check_numbers();
                let new_start = (self.media.start + delta).clamp(0., self.media.end - 1.);
                if new_start != self.media.start {
                    return self.set_start(new_start);
                }
            }
            Message::EndChangeBy(delta) => {
                self.check_numbers();
                let new_end =
                    (self.media.end + delta).clamp(self.media.start + 1., self.input_length);
                if new_end != self.media.end {
                    return self.set_end(new_end);
                }
            }

            Message::PickInput => {
                let dialog = AsyncFileDialog::new().set_directory(&self.media.input);
                return Task::perform(dialog.pick_file(), Message::InputPicked);
            }
            Message::PickOutput => {
                let dialog = AsyncFileDialog::new();
                return Task::perform(dialog.pick_folder(), Message::OutputPicked);
            }
            Message::InputPicked(Some(file)) => {
                self.media.input = file.path().to_string_lossy().into_owned().into();
                return self.check_input();
            }
            Message::OutputPicked(Some(file)) => {
                self.media.input = file
                    .path()
                    // join instead of setting filename
                    // since picked folder is interpreted as the filename here
                    .join(
                        Path::new(&self.media.output)
                            .file_name()
                            .unwrap_or_default(),
                    )
                    .to_string_lossy()
                    .into_owned()
                    .into();
                self.check_output();
            }
            Message::InputPicked(None) | Message::OutputPicked(None) => {
                eprintln!("no path received from picker");
            }

            Message::Update => self.check_inputs(),

            Message::ToggleVideo => self.media.use_video.toggle(),
            Message::ToggleAudio => self.media.use_audio.toggle(),
            Message::ToggleSubs => self.media.use_subs.toggle(),
            Message::ToggleExtraStreams => self.media.use_extra_streams.toggle(),

            Message::LoadedStartPreview(Ok(image)) => {
                self.previews.last_start_hash = image.hash;

                self.previews.size = image.size.into();
                self.check_if_vertical();

                return widget::image::allocate(image).map(Message::AllocatedStartPreview);
            }
            Message::LoadedEndPreview(Ok(image)) => {
                self.previews.last_end_hash = image.hash;

                self.previews.size = image.size.into();
                self.check_if_vertical();

                return widget::image::allocate(image).map(Message::AllocatedEndPreview);
            }
            Message::LoadedStartPreview(Err(e)) | Message::LoadedEndPreview(Err(e)) => {
                if e != preview::Error::SameHash {
                    eprintln!("failed to load preview: {e}");
                }
            }

            Message::AllocatedStartPreview(Ok(allocation)) => {
                self.previews.start = Some(allocation);
            }
            Message::AllocatedEndPreview(Ok(allocation)) => self.previews.end = Some(allocation),
            Message::AllocatedStartPreview(Err(e)) | Message::AllocatedEndPreview(Err(e)) => {
                eprintln!("failed to allocate preview: {e}");
            }

            Message::CopyStartPreview => {
                if let Some(allocation) = self.previews.start.as_ref()
                    && let widget::image::Handle::Rgba {
                        id: _,
                        width,
                        height,
                        pixels,
                    } = allocation.handle()
                {
                    return clipboard::write(clipboard::Content::Image(clipboard::Image {
                        rgba: pixels.clone(),
                        size: Size::new(*width, *height),
                    }))
                    .map(Message::CopiedStartPreview);
                }
            }
            Message::CopyEndPreview => {
                if let Some(allocation) = self.previews.end.as_ref()
                    && let widget::image::Handle::Rgba {
                        id: _,
                        width,
                        height,
                        pixels,
                    } = allocation.handle()
                {
                    return clipboard::write(clipboard::Content::Image(clipboard::Image {
                        rgba: pixels.clone(),
                        size: Size::new(*width, *height),
                    }))
                    .map(Message::CopiedEndPreview);
                }
            }
            Message::CopiedStartPreview(r) => match r {
                Ok(()) => write_status!("copied start preview"),
                Err(e) => write_error!("failed to copy start preview: {e:?}"),
            },
            Message::CopiedEndPreview(r) => match r {
                Ok(()) => write_status!("copied end preview"),
                Err(e) => write_error!("failed to copy end preview: {e:?}"),
            },

            Message::PlayPreview => {
                self.previews.player.toggle_preview_of(&self.media);
            }

            Message::WindowResized(new_size) => {
                self.size = new_size;
                self.check_if_vertical();
            }

            Message::Instantiate => {
                write_status!("instantiating...");
                return self.instantiate();
            }
            Message::InstantiateFinished(result) => match result {
                Ok(()) => write_status!("finished instantiating"),
                Err(e) => write_error!("failed to instantiate: {e} (check stderr)"),
            },

            Message::FocusNext => return widget::operation::focus_next(),
            Message::FocusPrevious => return widget::operation::focus_previous(),
            Message::Quit => return window::latest().and_then(window::close),
        }

        Task::none()
    }

    fn view(&self) -> impl Widget<Message> {
        let input_field = widget::text_input("input file", self.media.input.as_str())
            .on_input(Message::InputChange)
            .on_submit(Message::Update);
        let input_picker = widget::button("pick file")
            .on_press(Message::PickInput)
            .style(if self.input_exists {
                widget::button::primary
            } else {
                widget::button::warning
            });

        let start_slider = widget::slider(
            0_f64..=self.media.end - 1.0,
            self.media.start,
            Message::CheckedStartChange,
        )
        .default(0);
        let start_field = widget::text_input("start", &self.start)
            .on_input(Message::StartChange)
            .width(200)
            .on_submit(Message::Update);

        let end_slider = widget::slider(
            self.media.start + 1.0..=self.input_length,
            self.media.end,
            Message::CheckedEndChange,
        )
        .default(self.input_length);
        let end_field = widget::text_input("end", &self.end)
            .on_input(Message::EndChange)
            .width(200)
            .on_submit(Message::Update);

        let output_field = widget::text_input("output file", self.media.output.as_str())
            .on_input(Message::OutputChange)
            .on_submit(Message::Update);
        let output_picker = widget::button("pick folder")
            .on_press(Message::PickOutput)
            .style(if self.output_file_exists {
                widget::button::danger
            } else if self.output_folder_exists {
                widget::button::primary
            } else {
                widget::button::warning
            });

        let video_checkbox = widget::checkbox(self.media.use_video)
            .on_toggle(|_| Message::ToggleVideo)
            .label("video");
        let audio_checkbox = widget::checkbox(self.media.use_audio)
            .on_toggle(|_| Message::ToggleAudio)
            .label("audio");
        let subs_checkbox = widget::checkbox(self.media.use_subs)
            .on_toggle(|_| Message::ToggleSubs)
            .label("subtitles");
        let extra_streams_checkbox = widget::checkbox(self.media.use_extra_streams)
            .on_toggle(|_| Message::ToggleExtraStreams)
            .label("extra streams");

        let preview_field: Element<_> = if self.media.use_video
            && let Some(start) = &self.previews.start
            && let Some(end) = &self.previews.end
        {
            let start = widget::button(
                widget::image(start.handle())
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .style(widget::button::subtle)
            .on_press(Message::CopyStartPreview);
            let end = widget::button(
                widget::image(end.handle())
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .style(widget::button::subtle)
            .on_press(Message::CopyEndPreview);

            if self.is_vertical {
                widget::row![start, end].spacing(5).boxed()
            } else {
                widget::column![start, end].spacing(5).boxed()
            }
        } else {
            widget::space().boxed()
        };

        let status_display = if !self.error.is_empty() {
            widget::row![widget::text(&self.error).style(widget::text::danger)]
        } else if !self.status.is_empty() {
            widget::row![widget::text(self.status).style(widget::text::primary)]
        } else {
            widget::row![]
        };

        let instantiate_button = widget::button("Instantiate!").on_press(Message::Instantiate);
        let duration_text = widget::text(format!(
            "Duration: {} seconds",
            self.media.end - self.media.start
        ));

        let play_button = widget::button("play preview").on_press(Message::PlayPreview);

        #[rustfmt::skip]
        return widget::column![
            widget::row![input_field, input_picker],

            widget::row![
                widget::column![
                    widget::text("Start time (seconds):").height(Length::Fill).align_y(Vertical::Center),
                    widget::text("End time (seconds):").height(Length::Fill).align_y(Vertical::Center),
                ].spacing(20),
                widget::column![
                    start_field,
                    end_field,
                ].spacing(20),
                widget::column![
                    widget::container(start_slider).height(Length::Fill).align_y(Vertical::Center),
                    widget::container(end_slider).height(Length::Fill).align_y(Vertical::Center),
                ].spacing(20),
                ]
                .height(Length::Shrink)
                .spacing(10),

            widget::row![video_checkbox, audio_checkbox, subs_checkbox, extra_streams_checkbox]
                .spacing(100)
                .align_y(Vertical::Center),

            widget::row![output_field, output_picker],

            preview_field,

            status_display,

            widget::row![
                play_button,
                widget::text("Press Shift-Enter, or:"), instantiate_button, duration_text,
                ]
                .spacing(10)
                .align_y(Vertical::Center)
        ]
        .spacing(20)
        .padding(20)
        .align_x(Horizontal::Center);
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen().filter_map(|event| match event {
            Event::Window(window::Event::Resized(new_size)) => {
                Some(Message::WindowResized(new_size))
            }
            Event::Window(window::Event::FileDropped(f)) => {
                Some(Message::InputChange(f.to_string_lossy().into_owned()))
            }

            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                match key.as_ref() {
                    // input field cycling
                    Key::Named(key::Named::Tab) => Some(if modifiers.shift() {
                        Message::FocusPrevious
                    } else {
                        Message::FocusNext
                    }),

                    Key::Named(key::Named::ArrowRight) | Key::Character("l") => {
                        Some(if modifiers.shift() {
                            Message::EndChangeBy(1.0)
                        } else {
                            Message::StartChangeBy(1.0)
                        })
                    }
                    Key::Named(key::Named::ArrowLeft) | Key::Character("h") => {
                        Some(if modifiers.shift() {
                            Message::EndChangeBy(-1.0)
                        } else {
                            Message::StartChangeBy(-1.0)
                        })
                    }

                    Key::Named(key::Named::ArrowUp) | Key::Character("k") => {
                        Some(if modifiers.shift() {
                            Message::EndChangeBy(10.0)
                        } else {
                            Message::StartChangeBy(10.0)
                        })
                    }
                    Key::Named(key::Named::ArrowDown) | Key::Character("j") => {
                        Some(if modifiers.shift() {
                            Message::EndChangeBy(-10.0)
                        } else {
                            Message::StartChangeBy(-10.0)
                        })
                    }

                    Key::Character("v") => Some(Message::ToggleVideo),
                    Key::Character("a") => Some(Message::ToggleAudio),
                    Key::Character("s") => Some(Message::ToggleSubs),
                    Key::Character("e") => Some(Message::ToggleExtraStreams),

                    Key::Character("i" | "f") => Some(Message::PickInput),
                    Key::Character("o" | "d") => Some(Message::PickOutput),

                    Key::Character("c" | "y") => Some(if modifiers.shift() {
                        Message::CopyEndPreview
                    } else {
                        Message::CopyStartPreview
                    }),

                    Key::Character("p") => Some(Message::PlayPreview),

                    Key::Character("q") => Some(Message::Quit),

                    Key::Named(key::Named::Enter) if modifiers.shift() => {
                        Some(Message::Instantiate)
                    }

                    // ignore unbound keys
                    _ => None,
                }
            }

            // ignore unused events
            _ => None,
        })
    }

    fn check_numbers(&mut self) {
        if self.number_changed {
            self.media.clamp_numbers(self.input_length);
            self.number_changed = false;
            self.start = self.media.start.to_string();
            self.end = self.media.end.to_string();
        }
    }
    fn check_inputs(&mut self) {
        self.check_numbers();

        if self.media.output.is_empty() && !self.output_is_generated && !self.media.input.is_empty()
        {
            self.generate_output_path();
        }
    }

    fn check_input(&mut self) -> Task<Message> {
        match self.media.input.metadata() {
            Ok(metadata) => self.input_exists = metadata.is_file(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => self.input_exists = false,
            Err(e) => eprintln!(
                "failed to check if input '{}' exists: {e}",
                self.media.input
            ),
        }

        if self.input_exists {
            match self.update_from_input() {
                Err(e) => {
                    eprintln!("failed to inspect input media '{}': {e}", self.media.input);
                }

                Ok(task) => return task,
            }
        }

        Task::none()
    }
    fn check_output(&mut self) {
        if let Some(parent) = self.media.output.parent()
            && let Ok(exists) = parent
                .try_exists()
                .inspect_err(|e| eprintln!("failed to check if output folder exists: {e}"))
        {
            self.output_folder_exists = exists;

            // also check the child
            if let Ok(exists) = self
                .media
                .output
                .try_exists()
                .inspect_err(|e| eprintln!("failed to check if output file exists: {e}"))
            {
                self.output_file_exists = exists;
            }
        }
    }

    fn set_start(&mut self, new_start: f64) -> Task<Message> {
        self.media.start = new_start;
        self.start = new_start.to_string();
        self.create_preview_images()
    }
    fn set_end(&mut self, new_end: f64) -> Task<Message> {
        self.media.end = new_end;
        self.end = new_end.to_string();
        self.create_preview_images()
    }

    /// updates `self.media` by calling ffmpeg on `self.media.input`.
    /// importantly, previews should be updated by the task it returns
    fn update_from_input(&mut self) -> Result<Task<Message>, ffmpeg::Error> {
        self.input_length = self.media.update_video_params()?;
        self.media.end = self.input_length;

        self.start = self.media.start.to_string();
        self.end = self.media.end.to_string();

        if self.media.output.is_empty() || self.output_is_generated {
            self.generate_output_path()
        }

        Ok(self.create_preview_images())
    }

    fn generate_output_path(&mut self) {
        self.media.output = self.media.input.clone().edited();
        self.output_is_generated = true;
        self.check_output();
    }

    fn instantiate(&self) -> Task<Message> {
        Task::perform(self.media.clone().create(), Message::InstantiateFinished)
    }

    /// makes a batch of `Task`s to create start and end preview images
    /// no effect if `use_video` is false
    ///
    /// NOTE: determining `Preview`s is done in sync,
    /// so be very careful chaining this after tasks that change `self.media`
    /// as it will cause unintuitive behavior
    fn create_preview_images(&mut self) -> Task<Message> {
        if !self.media.use_video {
            return Task::none();
        }

        let start = Preview {
            seek: self.media.start,
            input: self.media.input.clone(),
        };
        let end = Preview {
            seek: // seek slightly before the end of the video to get a frame
                if self.media.end > self.input_length - 0.1 {
                    self.media.end - 0.5
                } else {
                    self.media.end
                },
            input: self.media.input.clone(),
        };

        Task::batch([
            if start == self.previews.last_start {
                // No need to reload the same image
                Task::none()
            } else {
                self.previews.last_start = start.clone();
                let (task, handle) = Task::perform(
                    start.decode_image(self.previews.last_start_hash),
                    Message::LoadedStartPreview,
                )
                .abortable();

                self.previews.start_task_handle = Some(handle.abort_on_drop());

                task
            },
            if end == self.previews.last_end {
                // No need to reload the same image
                Task::none()
            } else {
                self.previews.last_end = end.clone();
                let (task, handle) = Task::perform(
                    end.decode_image(self.previews.last_end_hash),
                    Message::LoadedEndPreview,
                )
                .abortable();

                self.previews.end_task_handle = Some(handle.abort_on_drop());

                task
            },
        ])
    }

    fn check_if_vertical(&mut self) {
        self.is_vertical =
            self.previews.size.get_aspect_ratio() < self.size.get_aspect_ratio() * 1.5;
    }
}

fn main() -> Result<(), iced::Error> {
    iced::application(State::new, State::update, State::view)
        .subscription(State::subscription)
        .theme(Theme::custom_with_fn(
            "high contrast dark",
            theme::palette::Seed {
                background: Color::BLACK,
                text: Color::WHITE,
                primary: color!(0xff00ff),
                success: color!(0x00ff00),
                warning: color!(0x880000),
                danger: color!(0xff0000),
            },
            |seed| theme::Palette {
                background: theme::palette::Background {
                    strong: theme::palette::Pair::new(color!(0x303030), Color::WHITE),
                    ..theme::palette::Background::new(seed.background, seed.text)
                },
                ..theme::Palette::generate(seed)
            },
        ))
        .window_size((1000, 650))
        .run()?;

    Ok(())
}
