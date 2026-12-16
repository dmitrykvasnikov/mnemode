mod note;
mod views;
mod workspace;

use std::{
    io,
    num::NonZeroUsize,
    time::{Duration, Instant},
};

use mnemode::Library;
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    crossterm::{
        cursor::Show,
        event::{self, DisableBracketedPaste, EnableBracketedPaste},
        execute,
        style::{Attribute, SetAttribute},
        terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
    },
    layout::Size,
};
use workspace::Workspace;

pub(crate) fn run(
    library: Option<Library>,
    revision_limit: Option<NonZeroUsize>,
) -> io::Result<()> {
    let mut workspace = Workspace::new(library, revision_limit);
    let modes = TerminalModes::enter()?;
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
    let restored = modes.restore();
    result.and(restored)
}

struct TerminalModes {
    active: bool,
}

impl TerminalModes {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let modes = Self { active: true };
        execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(modes)
    }

    fn restore(mut self) -> io::Result<()> {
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
