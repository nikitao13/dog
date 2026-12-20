use std::cell::Cell;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, BeginSynchronizedUpdate, EndSynchronizedUpdate,
    EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::{execute, queue};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::palette::PALETTES;
use crate::pool::{FrameParams, RenderPool};
use crate::render::RenderMode;

const TARGET_FRAME_TIME: Duration = Duration::from_nanos(16_666_667); // ~60 fps

/// Buffers all ANSI output during a frame and emits BeginSynchronizedUpdate +
/// diff payload + EndSynchronizedUpdate in a single `write_all` syscall.
struct SyncBufWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
    buffering: Rc<Cell<bool>>,
}

impl<W: Write> SyncBufWriter<W> {
    fn new(inner: W, buffering: Rc<Cell<bool>>) -> Self {
        Self {
            inner,
            buf: Vec::with_capacity(256 * 1024),
            buffering,
        }
    }
}

impl<W: Write> Write for SyncBufWriter<W> {
    #[inline]
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.buffering.get() {
            self.buf.extend_from_slice(data);
            Ok(data.len())
        } else {
            self.inner.write(data)
        }
    }

    #[inline]
    fn flush(&mut self) -> io::Result<()> {
        if self.buffering.get() {
            Ok(())
        } else {
            if !self.buf.is_empty() {
                // Skip empty frames that only contain BeginSynchronizedUpdate + EndSynchronizedUpdate
                if self.buf.as_slice() != b"\x1b[?2026h\x1b[?2026l" {
                    self.inner.write_all(&self.buf)?;
                }
                self.buf.clear();
            }
            self.inner.flush()
        }
    }
}

enum EventOutcome {
    Continue,
    RedrawNow,
    Quit,
}

fn handle_event(
    ev: Event,
    yaw: &mut f32,
    speed: &mut f32,
    paused: &mut bool,
    mode: &mut RenderMode,
    palette_idx: &mut usize,
) -> EventOutcome {
    match ev {
        Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
            KeyCode::Char('q') | KeyCode::Esc => EventOutcome::Quit,
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                EventOutcome::Quit
            }
            KeyCode::Char(' ') => {
                *paused = !*paused;
                EventOutcome::RedrawNow
            }
            KeyCode::Char('d') | KeyCode::Char('m') => {
                *mode = mode.next();
                EventOutcome::RedrawNow
            }
            KeyCode::Left => {
                *speed = (*speed - 0.35).max(-3.5);
                EventOutcome::Continue
            }
            KeyCode::Right => {
                *speed = (*speed + 0.35).min(3.5);
                EventOutcome::Continue
            }
            KeyCode::Up => {
                *palette_idx = (*palette_idx + 1) % PALETTES.len();
                EventOutcome::RedrawNow
            }
            KeyCode::Down => {
                *palette_idx = (*palette_idx + PALETTES.len() - 1) % PALETTES.len();
                EventOutcome::RedrawNow
            }
            KeyCode::Char('r') => {
                *yaw = 0.55;
                *speed = 1.0;
                *paused = false;
                EventOutcome::RedrawNow
            }
            _ => EventOutcome::Continue,
        },
        Event::Resize(_, _) => EventOutcome::RedrawNow,
        _ => EventOutcome::Continue,
    }
}

fn run_app<W: Write>(
    terminal: &mut Terminal<CrosstermBackend<SyncBufWriter<W>>>,
    buffering: &Rc<Cell<bool>>,
) -> io::Result<()> {
    let mut pool = RenderPool::new();
    let mut yaw = 0.55_f32;
    let mut anim_t = 0.0_f32;
    let mut speed = 1.0_f32;
    let mut paused = false;
    let mut mode = RenderMode::Braille;
    let mut palette_idx: usize = 0;
    let mut last = Instant::now();
    let mut next_frame = last;
    let mut needs_redraw = true;

    loop {
        if paused && !needs_redraw {
            // Zero-CPU idle when paused: block until an input or resize event arrives
            let ev = event::read()?;
            let mut outcome = handle_event(
                ev,
                &mut yaw,
                &mut speed,
                &mut paused,
                &mut mode,
                &mut palette_idx,
            );
            if matches!(outcome, EventOutcome::Quit) {
                break;
            }
            // Coalesce any additional queued events
            while event::poll(Duration::ZERO)? {
                match handle_event(
                    event::read()?,
                    &mut yaw,
                    &mut speed,
                    &mut paused,
                    &mut mode,
                    &mut palette_idx,
                ) {
                    EventOutcome::Quit => return Ok(()),
                    EventOutcome::RedrawNow => outcome = EventOutcome::RedrawNow,
                    EventOutcome::Continue => {}
                }
            }
            if matches!(outcome, EventOutcome::RedrawNow) {
                needs_redraw = true;
                if !paused {
                    last = Instant::now();
                    next_frame = last;
                }
            }
            continue;
        }

        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        last = now;

        if !paused {
            yaw += dt * speed;
            anim_t += dt;
        }

        // Single-syscall synchronized frame draw
        buffering.set(true);
        queue!(terminal.backend_mut(), BeginSynchronizedUpdate)?;
        terminal.draw(|f| {
            let area = f.area();
            pool.render_frame(
                area,
                f.buffer_mut(),
                FrameParams {
                    yaw,
                    anim_t,
                    paused,
                    mode,
                    palette: PALETTES[palette_idx],
                },
            );
        })?;
        queue!(terminal.backend_mut(), EndSynchronizedUpdate)?;
        buffering.set(false);
        terminal.backend_mut().flush()?;
        needs_redraw = false;

        if paused {
            continue;
        }

        // Fixed-deadline frame pacing without catch-up spirals on slow terminals
        next_frame += TARGET_FRAME_TIME;
        let after_draw = Instant::now();
        if next_frame < after_draw {
            next_frame = after_draw + TARGET_FRAME_TIME;
        }

        // Wait until next_frame while draining & coalescing events
        while let Some(rem) = next_frame.checked_duration_since(Instant::now()) {
            if !event::poll(rem)? {
                break;
            }
            let mut redraw_early = false;
            loop {
                match handle_event(
                    event::read()?,
                    &mut yaw,
                    &mut speed,
                    &mut paused,
                    &mut mode,
                    &mut palette_idx,
                ) {
                    EventOutcome::Quit => return Ok(()),
                    EventOutcome::RedrawNow => redraw_early = true,
                    EventOutcome::Continue => {}
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
            if redraw_early {
                needs_redraw = true;
                next_frame = Instant::now();
                break;
            }
        }
    }

    Ok(())
}

pub(crate) fn main() -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;

    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), EndSynchronizedUpdate, LeaveAlternateScreen);
        prev_hook(info);
    }));

    let buffering = Rc::new(Cell::new(false));
    let sync_writer = SyncBufWriter::new(stdout.lock(), Rc::clone(&buffering));
    let backend = CrosstermBackend::new(sync_writer);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let res = run_app(&mut terminal, &buffering);

    buffering.set(false);
    let _ = disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        EndSynchronizedUpdate,
        LeaveAlternateScreen
    );
    let _ = terminal.show_cursor();
    let _ = terminal.backend_mut().flush();

    res
}
