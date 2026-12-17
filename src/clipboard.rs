use std::{
    env,
    io::Read,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// Read the desktop clipboard only at the request of a client action.
pub(crate) fn read() -> Result<String, &'static str> {
    let (program, args): (&str, &[&str]) = if env::var_os("WAYLAND_DISPLAY").is_some() {
        ("wl-paste", &["--no-newline", "--type", "text"])
    } else if env::var_os("DISPLAY").is_some() {
        ("xclip", &["-selection", "clipboard", "-out"])
    } else {
        return Err("Desktop clipboard unavailable. Paste or supply UTF-8 text instead.");
    };
    let unavailable = "Clipboard is empty or unavailable. Paste or supply UTF-8 text instead.";
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| unavailable)?;
    let mut stdout = child.stdout.take().expect("piped clipboard stdout");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let result = stdout.read_to_string(&mut text);
        let _ = sender.send(result.map(|_| text));
    });

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(unavailable),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(unavailable);
            }
        }
    }
    let text = receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| unavailable)?
        .map_err(|_| "Clipboard text must be UTF-8.")?;
    if text.trim().is_empty() {
        return Err("Clipboard is empty.");
    }
    Ok(text)
}
