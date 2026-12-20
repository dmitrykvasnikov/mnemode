mod attachment_open;
mod cli;
mod clipboard;
mod tui;

fn main() -> std::process::ExitCode {
    cli::run()
}
