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
    let unavailable = "Clipboard is empty or unavailable. Paste or supply UTF-8 text instead.";
    let bytes = payload(None, u64::MAX, unavailable)?;
    let text = String::from_utf8(bytes).map_err(|_| "Clipboard text must be UTF-8.")?;
    if text.trim().is_empty() {
        return Err("Clipboard is empty.");
    }
    Ok(text)
}

pub(crate) fn read_image() -> Result<Vec<u8>, &'static str> {
    const LIMIT: u64 = 32 * 1024 * 1024;
    let unavailable = "Image clipboard unavailable or has no PNG. Import an image file instead.";
    let bytes = payload(Some("image/png"), LIMIT + 1, unavailable)?;
    if bytes.len() as u64 > LIMIT {
        return Err("Clipboard image exceeds 32 MiB. Import an image file instead.");
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.len() <= 8 {
        return Err(unavailable);
    }
    Ok(bytes)
}

fn payload(
    mime: Option<&str>,
    limit: u64,
    unavailable: &'static str,
) -> Result<Vec<u8>, &'static str> {
    let mut command = if env::var_os("WAYLAND_DISPLAY").is_some() {
        let mut command = Command::new("wl-paste");
        command.args(["--no-newline", "--type", mime.unwrap_or("text")]);
        command
    } else if env::var_os("DISPLAY").is_some() {
        let mut command = Command::new("xclip");
        command.args(["-selection", "clipboard", "-out"]);
        if let Some(mime) = mime {
            command.args(["-target", mime]);
        }
        command
    } else {
        return Err(unavailable);
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| unavailable)?;
    let stdout = child.stdout.take().expect("piped clipboard stdout");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut data = Vec::new();
        let result = stdout.take(limit).read_to_end(&mut data);
        let _ = sender.send(result.map(|_| data));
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
    receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| unavailable)?
        .map_err(|_| unavailable)
}
