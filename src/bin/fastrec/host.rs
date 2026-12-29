//! The window itself: opens it, hands what Windows reports to egui, and draws
//! when egui asks for it. What it shows comes from a [`Program`].

mod painter;

use std::time::{Duration, Instant};

use egui::ahash::HashSet;
use egui::{Color32, Event, RawInput, ViewportBuilder, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo};
use egui_winit::{accesskit_winit, ActionRequested};
use windows::Win32::Foundation::HWND;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::windows::EventLoopBuilderExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

use painter::Painter;

/// Under everything the pages draw.
const BEHIND: Color32 = fastrec::ui_kit::theme::color::BG;

/// The time between two frames while a game in full screen hides the window.
const COVERED_WAIT: Duration = Duration::from_millis(500);

/// A minimized window has nothing to wait for on the screen.
const MINIMIZED_WAIT: Duration = Duration::from_millis(10);

pub trait Program {
    /// May change what egui is about to get.
    fn input(&mut self, ctx: &egui::Context, raw: &mut RawInput);
    /// `took` is the time the frame before needed, without waiting. True when
    /// nobody seems to use the window, so that its memory can go.
    fn draw(&mut self, ctx: &egui::Context, took: Duration) -> bool;
    /// The window closes.
    fn leave(&mut self);
}

pub struct Options {
    pub window: ViewportBuilder,
    /// Draw no faster than the screen.
    pub in_step: bool,
    /// Sees each message of Windows before the window does.
    pub message: fn(&windows::Win32::UI::WindowsAndMessaging::MSG),
}

/// Runs until the window closes, and ends the program then.
pub fn run<P: Program>(options: Options, program: impl FnOnce(&egui::Context) -> P) -> Result<(), String> {
    let mut builder = EventLoop::<Wake>::with_user_event();
    let message = options.message;
    builder.with_msg_hook(move |msg| {
        // SAFETY: winit hands over a message that is valid during the call.
        message(unsafe { &*msg.cast() });
        false
    });
    let events = builder.build().map_err(|e| e.to_string())?;
    let mut host = Host { proxy: events.create_proxy(), options, program: Some(program), open: None, due: None, failed: None };
    events.run_app(&mut host).map_err(|e| e.to_string())?;
    match host.failed {
        Some(error) => Err(error),
        None => std::process::exit(0),
    }
}

/// What wakes the window besides Windows.
enum Wake {
    Draw { when: Instant, pass: u64 },
    Access(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for Wake {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

/// What has to happen after an event.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Next {
    Nothing,
    /// Before Windows goes on, or the window would flicker while it is resized.
    DrawNow,
    Draw,
    DrawAt(Instant),
    Close,
}

struct Host<P, F> {
    options: Options,
    program: Option<F>,
    proxy: EventLoopProxy<Wake>,
    open: Option<Open<P>>,
    /// When to draw next.
    due: Option<Instant>,
    failed: Option<String>,
}

struct Open<P> {
    program: P,
    ctx: egui::Context,
    painter: Painter,
    input: egui_winit::State,
    // What draws on it and listens to it goes first.
    window: Window,
    info: ViewportInfo,
    asked: HashSet<ActionRequested>,
    since: Instant,
    took: Duration,
    drawn: Instant,
    in_step: bool,
    shown: bool,
    closing: bool,
}

impl<P: Program, F: FnOnce(&egui::Context) -> P> Host<P, F> {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<Next, String> {
        if self.open.is_some() {
            return Ok(Next::DrawNow);
        }
        let Some(program) = self.program.take() else { return Ok(Next::Nothing) };
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        // Lets a screen ask for a second try when its size was a guess.
        ctx.options_mut(|options| options.max_passes = std::num::NonZeroUsize::MIN.saturating_add(1));

        let builder = fitting(self.options.window.clone(), events).with_visible(false);
        let window = events.create_window(egui_winit::create_winit_window_attributes(&ctx, events, builder.clone())).map_err(|e| e.to_string())?;
        egui_winit::apply_viewport_builder_to_window(&ctx, &window, &builder);
        let painter = Painter::for_window(handle(&window)?, window.inner_size().into()).map_err(|e| format!("Direct3D: {e}"))?;

        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &ctx, &window, true);
        let scale = Some(window.scale_factor() as f32);
        let mut input = egui_winit::State::new(ctx.clone(), ViewportId::ROOT, &window, scale, events.system_theme(), Some(painter.longest_side()));
        input.init_accesskit(&window, self.proxy.clone());

        let proxy = self.proxy.clone();
        ctx.set_request_repaint_callback(move |ask| {
            // Too far away to be a time means never.
            if let Some(when) = Instant::now().checked_add(ask.delay) {
                let _ = proxy.send_event(Wake::Draw { when, pass: ask.current_cumulative_pass_nr });
            }
        });
        self.open = Some(Open {
            program: program(&ctx),
            window,
            ctx,
            input,
            painter,
            info,
            asked: HashSet::default(),
            since: Instant::now(),
            took: Duration::ZERO,
            drawn: Instant::now(),
            in_step: self.options.in_step,
            shown: false,
            closing: false,
        });
        Ok(Next::DrawNow)
    }

    fn follow(&mut self, events: &ActiveEventLoop, next: Next) {
        let next = match (next, &mut self.open) {
            (Next::DrawNow, Some(open)) => open.draw().unwrap_or_else(|error| {
                self.failed = Some(error);
                Next::Close
            }),
            (next, _) => next,
        };
        match next {
            Next::Nothing | Next::DrawNow => {}
            Next::Draw => self.due = Some(Instant::now()),
            Next::DrawAt(when) => self.due = Some(self.due.map_or(when, |due| due.min(when))),
            Next::Close => {
                if let Some(mut open) = self.open.take() {
                    open.program.leave();
                }
                events.exit();
                return;
            }
        }
        self.wait(events);
    }

    /// Asks Windows for a frame once it is time, and sleeps until then.
    fn wait(&mut self, events: &ActiveEventLoop) {
        match self.due {
            Some(due) if due <= Instant::now() => {
                let later = self.open.as_ref().and_then(Open::held_back_until);
                if let Some(later) = later.filter(|later| *later > Instant::now()) {
                    self.due = Some(later);
                    events.set_control_flow(ControlFlow::WaitUntil(later));
                    return;
                }
                self.due = None;
                if let Some(open) = &self.open {
                    open.window.request_redraw();
                }
                events.set_control_flow(ControlFlow::Wait);
            }
            Some(due) => events.set_control_flow(ControlFlow::WaitUntil(due)),
            None => events.set_control_flow(ControlFlow::Wait),
        }
    }
}

impl<P: Program, F: FnOnce(&egui::Context) -> P> ApplicationHandler<Wake> for Host<P, F> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let next = self.open(events).unwrap_or_else(|error| {
            self.failed = Some(error);
            Next::Close
        });
        self.follow(events, next);
    }

    fn new_events(&mut self, events: &ActiveEventLoop, _: StartCause) {
        self.wait(events);
    }

    fn user_event(&mut self, events: &ActiveEventLoop, wake: Wake) {
        let Some(open) = &mut self.open else { return };
        let next = match wake {
            // A frame since then has shown it already.
            Wake::Draw { when, pass } if is_current(pass, open.ctx.cumulative_pass_nr()) => Next::DrawAt(when),
            Wake::Draw { .. } => Next::Nothing,
            Wake::Access(event) => open.access(event.window_event),
        };
        self.follow(events, next);
    }

    fn device_event(&mut self, events: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(open) = &mut self.open else { return };
        if let (DeviceEvent::MouseMotion { delta }, Some(true)) = (event, open.info.focused) {
            open.input.on_mouse_motion(delta);
            self.follow(events, Next::Draw);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else { return };
        let next = open.window_event(&event);
        self.follow(events, next);
    }
}

impl<P: Program> Open<P> {
    fn is_covered(&self) -> bool {
        self.info.focused != Some(true) && fastrec::win_ffi::own_window_is_covered()
    }

    /// Nobody sees more frames behind a game, which needs the PC for itself.
    fn held_back_until(&self) -> Option<Instant> {
        self.is_covered().then(|| self.drawn + COVERED_WAIT)
    }

    fn window_event(&mut self, event: &WindowEvent) -> Next {
        match event {
            WindowEvent::RedrawRequested => return Next::DrawNow,
            WindowEvent::Focused(focused) => self.info.focused = Some(*focused),
            WindowEvent::CloseRequested => {
                self.info.events.push(ViewportEvent::Close);
                self.ctx.request_repaint();
            }
            WindowEvent::Destroyed => return Next::Close,
            _ => {}
        }
        // Without a size it was minimized.
        let resized = matches!(event, WindowEvent::Resized(size) if size.width > 0 && size.height > 0);
        match self.input.on_window_event(&self.window, event).repaint {
            true if resized => Next::DrawNow,
            true => Next::Draw,
            false => Next::Nothing,
        }
    }

    /// From a screen reader.
    fn access(&mut self, event: accesskit_winit::WindowEvent) -> Next {
        match event {
            accesskit_winit::WindowEvent::InitialTreeRequested => {
                self.ctx.enable_accesskit();
                Next::DrawNow
            }
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                self.input.on_accesskit_action_request(request);
                Next::Draw
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                self.ctx.disable_accesskit();
                Next::Nothing
            }
        }
    }

    fn draw(&mut self) -> Result<Next, String> {
        if self.closing {
            return Ok(Next::Close);
        }
        let begun = Instant::now();
        self.drawn = begun;
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, &self.window, false);
        let mut raw = self.input.take_egui_input(&self.window);
        raw.time = Some(self.since.elapsed().as_secs_f64());
        raw.viewports.insert(ViewportId::ROOT, self.info.clone());
        let close = raw.viewport().close_requested();
        if self.is_covered() {
            // The pointer is in the game. A preview under it would play on.
            raw.events.push(Event::PointerGone);
        }

        let waited = Instant::now();
        self.program.input(&self.ctx, &mut raw);
        let waited = waited.elapsed();
        let (program, took) = (&mut self.program, self.took);
        let mut rests = false;
        let output = self.ctx.run(raw, |ctx| rests |= program.draw(ctx, took));

        self.info.events.clear();
        self.input.handle_platform_output(&self.window, output.platform_output);
        let commands: Vec<ViewportCommand> = output.viewport_output.into_values().flat_map(|viewport| viewport.commands).collect();
        self.closing = close && !commands.contains(&ViewportCommand::CancelClose);

        let size: [u32; 2] = self.window.inner_size().into();
        // Minimized, it has no size.
        let seen = size[0] > 0 && size[1] > 0;
        if seen {
            let shapes = self.ctx.tessellate(output.shapes, output.pixels_per_point);
            self.painter.paint(size, output.pixels_per_point, BEHIND, &shapes, &output.textures_delta).map_err(lost)?;
        } else {
            self.painter.skip(&output.textures_delta).map_err(lost)?;
        }
        self.answer_what_was_asked()?;
        self.took = begun.elapsed().saturating_sub(waited);

        if seen {
            self.painter.show(self.in_step).map_err(lost)?;
        } else {
            std::thread::sleep(MINIMIZED_WAIT);
        }
        if !std::mem::replace(&mut self.shown, true) {
            // Not before there is something to see.
            self.window.set_visible(true);
        }
        egui_winit::process_viewport_commands(&self.ctx, &mut self.info, commands, &self.window, &mut self.asked);
        if rests {
            self.painter.rest();
            fastrec::win_ffi::give_memory_back();
        }
        Ok(if self.closing { Next::Close } else { Next::Nothing })
    }

    /// What the frame before asked for. The picture has to be taken while the
    /// frame is drawn but not shown.
    fn answer_what_was_asked(&mut self) -> Result<(), String> {
        for ask in self.asked.drain() {
            let event = match ask {
                ActionRequested::Screenshot => {
                    let image = self.painter.read().map_err(lost)?.into();
                    Some(Event::Screenshot { viewport_id: ViewportId::ROOT, image })
                }
                ActionRequested::Cut => Some(Event::Cut),
                ActionRequested::Copy => Some(Event::Copy),
                ActionRequested::Paste => {
                    let text = self.input.clipboard_text().map(|text| text.replace("\r\n", "\n"));
                    text.filter(|text| !text.is_empty()).map(Event::Paste)
                }
            };
            self.input.egui_input_mut().events.extend(event);
        }
        Ok(())
    }
}

fn lost(error: windows::core::Error) -> String {
    format!("drawing the window failed: {error}")
}

/// Whether a wish for a frame, made in this pass, is still open.
fn is_current(asked_in: u64, now: u64) -> bool {
    now == asked_in || now == asked_in + 1
}

fn handle(window: &Window) -> Result<HWND, String> {
    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(raw)) => Ok(HWND(raw.hwnd.get() as *mut _)),
        other => Err(format!("no window handle: {other:?}")),
    }
}

/// Windows does not show a window that is larger than every screen.
fn fitting(mut window: ViewportBuilder, events: &ActiveEventLoop) -> ViewportBuilder {
    let largest = events.available_monitors().fold(egui::Vec2::ZERO, |largest, monitor| {
        let size = monitor.size().to_logical::<f32>(monitor.scale_factor());
        largest.max(egui::vec2(size.width, size.height))
    });
    if let Some(size) = window.inner_size.filter(|_| largest != egui::Vec2::ZERO) {
        window = window.with_inner_size(size.min(largest));
    }
    window
}
