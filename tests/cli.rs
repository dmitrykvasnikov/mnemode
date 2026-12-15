use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("mnemode-cli-{}-{number}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create {}: {err}", path.display()),
            }
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        let output = Command::new(env!("CARGO_BIN_EXE_mnemode"))
            .args(args)
            .current_dir(&self.0)
            .env_clear()
            .env("HOME", self.0.join("home"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_STATE_HOME", self.0.join("state"))
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .env("CLICOLOR_FORCE", "1")
            .stdin(Stdio::null())
            .output()
            .expect("run mnemode");

        assert!(
            fs::read_dir(&self.0).unwrap().next().is_none(),
            "{args:?} created files in the sandbox"
        );
        assert!(!output.stdout.contains(&0x1b), "{args:?} styled stdout");
        assert!(!output.stderr.contains(&0x1b), "{args:?} styled stderr");
        output
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn help_succeeds_on_stdout() {
    let sandbox = Sandbox::new();
    for flag in ["--help", "-h"] {
        let output = sandbox.run(&[flag]);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(help.contains("Usage: mnemode"));
        assert!(help.contains("--help"));
        assert!(help.contains("--version"));
    }
}

#[test]
fn version_matches_the_package_on_stdout() {
    let sandbox = Sandbox::new();
    for flag in ["--version", "-V"] {
        let output = sandbox.run(&[flag]);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        assert_eq!(
            output.stdout,
            concat!("mnemode ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
        );
    }
}

#[test]
fn misuse_exits_two_with_a_plain_diagnostic() {
    let sandbox = Sandbox::new();
    for (args, expected) in [
        (&["--unknown"][..], "--unknown"),
        (&["--неизвестно"][..], "--неизвестно"),
        (&[][..], "--help"),
    ] {
        let output = sandbox.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let diagnostic = String::from_utf8(output.stderr).unwrap();
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
}
