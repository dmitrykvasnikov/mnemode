use clap::{Command, error::ErrorKind};

pub(crate) fn run() {
    let mut command = Command::new("mnemode")
        .version(env!("CARGO_PKG_VERSION"))
        .about(env!("CARGO_PKG_DESCRIPTION"))
        .after_help("Example: mnemode --version");

    command.get_matches_mut();
    command
        .error(ErrorKind::MissingSubcommand, "Specify --help or --version.")
        .exit();
}
