pub(crate) mod keymap;
mod note;
mod views;
mod workspace;

use std::{
    io,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use mnemode::{
    Error, Library,
    external::{EditCopy, Editor},
    settings::Overrides,
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    crossterm::{
        cursor::Show,
        event::{self, DisableBracketedPaste, EnableBracketedPaste},
        execute,
        style::{Attribute, SetAttribute},
        terminal::{
            Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
            enable_raw_mode,
        },
    },
    layout::Size,
};
use workspace::Workspace;

pub(crate) fn run(library: Option<Library>, overrides: Overrides) -> io::Result<()> {
    let mut workspace = Workspace::new(library, overrides);
    let mut modes = TerminalModes::enter()?;
    let result = (|| {
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        loop {
            workspace.tick();
            let area = terminal.draw(|frame| workspace.render(frame))?.area;
            let size = Size::new(area.width, area.height);
            loop {
                let deadline = workspace.deadline();
                let wait = deadline.saturating_duration_since(Instant::now());
                if event::poll(wait.min(Duration::from_millis(150)))? {
                    if workspace.handle(event::read()?) {
                        return Ok(());
                    }
                    if let Some((editor, copy)) = workspace.take_external_edit() {
                        modes.leave()?;
                        let result = run_external_editor(&copy, &editor);
                        modes = TerminalModes::enter()?;
                        terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
                        workspace.finish_external_edit(copy, result);
                    }
                    break;
                }
                // Some terminal sessions update their size without waking the
                // event reader. Redraw if the dimensions have changed.
                if terminal.size()? != size || deadline <= Instant::now() {
                    break;
                }
            }
        }
    })();
    let restored = modes.leave();
    result.and(restored)
}

/// During a foreground edit, let the child receive Ctrl+C without killing
/// Mnemode before it can restore the TUI and report the retained copy.
pub(crate) fn run_external_editor(copy: &EditCopy, editor: &Editor) -> Result<String, Error> {
    static DEFAULT_INTERRUPT: OnceLock<Result<Arc<AtomicBool>, String>> = OnceLock::new();
    let default = DEFAULT_INTERRUPT
        .get_or_init(|| {
            let condition = Arc::new(AtomicBool::new(true));
            signal_hook::flag::register_conditional_default(
                signal_hook::consts::SIGINT,
                condition.clone(),
            )
            .map(|_| condition)
            .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| Error::Invalid {
            path: None,
            detail: format!("Handle editor interrupt. {error}"),
        })?;
    default.store(false, Ordering::Relaxed);
    let result = copy.run(editor);
    default.store(true, Ordering::Relaxed);
    result
}

struct TerminalModes {
    active: bool,
}

impl TerminalModes {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let modes = Self { active: true };
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            Clear(ClearType::All),
            EnableBracketedPaste
        )?;
        Ok(modes)
    }

    fn leave(&mut self) -> io::Result<()> {
        if !self.active {
            return Ok(());
        }
        let result = Self::reset();
        self.active = result.is_err();
        result
    }

    fn reset() -> io::Result<()> {
        let raw = disable_raw_mode();
        let screen = execute!(
            io::stdout(),
            DisableBracketedPaste,
            SetAttribute(Attribute::Reset),
            LeaveAlternateScreen,
            Show
        );
        raw.and(screen)
    }
}

impl Drop for TerminalModes {
    fn drop(&mut self) {
        if self.active {
            let _ = Self::reset();
        }
    }
}
