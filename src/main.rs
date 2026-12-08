use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use ffmpeg_next as ffmpeg;

use iced::{
    Color, Element, Event, Length, Size, Subscription, Task, Theme,
    alignment::{Horizontal, Vertical},
    color, event,
    keyboard::{self, Key, key},
    task, theme, widget, window,
};

use iced_runtime::core;
use rfd::{AsyncFileDialog, FileHandle};

mod utils;
use utils::{BoolToggleExt, PathBufExt, SizeRatioExt};

mod media;
use media::*;
use player::Player;
use preview::Preview;

#[derive(Debug, Clone)]
enum Message {
    InputChange(String),
    OutputChange(String, bool),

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

    AllocatedStartPreview(Result<core::image::Allocation, core::image::Error>),
    AllocatedEndPreview(Result<core::image::Allocation, core::image::Error>),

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

    start: Option<core::image::Allocation>,
    end: Option<core::image::Allocation>,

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

        let state = Self::default();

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
        match message {
            Message::InputChange(str) => {
                self.media.input = str;

                match fs::metadata(&self.media.input) {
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
            }
            Message::OutputChange(str, is_generated) => {
                self.media.output = str;
                self.output_is_generated = is_generated;
                if let Some(path) = Path::new(&self.media.output).parent()
                    && let Ok(exists) = path
                        .try_exists()
                        .inspect_err(|e| eprintln!("failed to check if output folder exists: {e}"))
                {
                    self.output_folder_exists = exists;

                    // also check the child
                    if let Ok(exists) = fs::exists(&self.media.output)
                        .inspect_err(|e| eprintln!("failed to check if output file exists: {e}"))
                    {
                        self.output_file_exists = exists;
                    }
                }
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
                return Task::done(Message::InputChange(
                    file.path().to_string_lossy().to_string(),
                ))
                .chain(Task::done(Message::Update));
            }
            Message::OutputPicked(Some(file)) => {
                return Task::done(Message::OutputChange(
                    file.path()
                        // join instead of setting filename
                        // since picked folder is interpreted as the filename here
                        .join(
                            Path::new(&self.media.output)
                                .file_name()
                                .unwrap_or_default(),
                        )
                        .to_string_lossy()
                        .to_string(),
                    false,
                ));
            }
            Message::InputPicked(None) | Message::OutputPicked(None) => {
                eprintln!("no path received from picker");
            }

            Message::Update => return self.check_inputs(),

            Message::ToggleVideo => self.media.use_video.toggle(),
            Message::ToggleAudio => self.media.use_audio.toggle(),
            Message::ToggleSubs => self.media.use_subs.toggle(),
            Message::ToggleExtraStreams => self.media.use_extra_streams.toggle(),

            Message::LoadedStartPreview(Ok(image)) => {
                self.previews.last_start_hash = image.hash;

                self.previews.size = image.size.into();
                self.check_if_vertical();

                return iced_runtime::image::allocate(image).map(Message::AllocatedStartPreview);
            }
            Message::LoadedEndPreview(Ok(image)) => {
                self.previews.last_end_hash = image.hash;

                self.previews.size = image.size.into();
                self.check_if_vertical();

                return iced_runtime::image::allocate(image).map(Message::AllocatedEndPreview);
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

            Message::PlayPreview => {
                self.previews.player.toggle_preview_of(&self.media);
            }

            Message::WindowResized(new_size) => {
                self.size = new_size;
                self.check_if_vertical();
            }

            Message::Instantiate => {
                self.error.clear();
                self.status = "Loading...";
                return self.instantiate();
            }
            Message::InstantiateFinished(result) => match result {
                Ok(()) => self.status = "Finished",
                Err(e) => self.error = format!("failed to instantiate: {e} (check stderr)"),
            },

            Message::FocusNext => return widget::operation::focus_next(),
            Message::FocusPrevious => return widget::operation::focus_previous(),
            Message::Quit => return window::latest().and_then(window::close),
        }

        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let input_field = widget::text_input("input file", &self.media.input)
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

        let output_field = widget::text_input("output file", &self.media.output)
            .on_input(|str| Message::OutputChange(str, false))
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
            let start = widget::image(start.handle())
                .width(Length::Fill)
                .height(Length::Fill);
            let end = widget::image(end.handle())
                .width(Length::Fill)
                .height(Length::Fill);

            if self.is_vertical {
                widget::row![start, end].spacing(5).into()
            } else {
                widget::column![start, end].spacing(5).into()
            }
        } else {
            widget::space().into()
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
        .align_x(Horizontal::Center)
        .into();
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen().filter_map(|event| match event {
            Event::Window(window::Event::Resized(new_size)) => {
                Some(Message::WindowResized(new_size))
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
    fn check_inputs(&mut self) -> Task<Message> {
        self.check_numbers();

        if self.media.output.is_empty() && !self.output_is_generated && !self.media.input.is_empty()
        {
            return self.generate_output_path();
        }

        Task::none()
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

        Ok(Task::batch([
            self.create_preview_images(),
            if self.media.output.is_empty() || self.output_is_generated {
                // generate a output path if there is none from user input
                self.generate_output_path()
            } else {
                Task::none()
            },
        ]))
    }

    fn generate_output_path(&self) -> Task<Message> {
        let input_path = PathBuf::from(&self.media.input);

        Task::done(Message::OutputChange(
            input_path.edited().to_string_lossy().into_owned(),
            true,
        ))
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

                if let Some(handle) = &self.previews.start_task_handle {
                    handle.abort();
                }

                self.previews.start_task_handle = Some(handle);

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

                if let Some(handle) = &self.previews.end_task_handle {
                    handle.abort();
                }

                self.previews.end_task_handle = Some(handle);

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
        .theme(Theme::custom(
            "custom",
            theme::Palette {
                background: color!(0x080808),
                text: Color::WHITE,
                primary: color!(0xff00ff),
                success: color!(0x00ff00),
                warning: color!(0x880000),
                danger: color!(0xff0000),
            },
        ))
        .window_size((1000, 650))
        .run()?;

    Ok(())
}
