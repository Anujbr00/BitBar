use std::io::Read;
use std::process::{Command, Stdio};

/// Read explicitly requested Wayland clipboard text without printing it or passing it as an argument.
pub fn read_text(max_bytes: usize) -> Result<String, String> {
    let mut child = Command::new("wl-paste")
        .args(["--no-newline", "--type", "text/plain"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Clipboard paste needs wl-paste (wl-clipboard)".to_owned())?;
    let mut text = String::new();
    let result = child
        .stdout
        .take()
        .expect("piped clipboard output")
        .take(max_bytes as u64 + 1)
        .read_to_string(&mut text);
    let too_long = text.len() > max_bytes;
    if result.is_err() || too_long {
        let _ = child.kill();
    }
    let readable = child.wait().is_ok_and(|status| status.success());
    if too_long {
        return Err("Clipboard text is too long".into());
    }
    if !readable || result.is_err() {
        return Err("Could not read text from the Wayland clipboard".into());
    }
    Ok(text)
}
