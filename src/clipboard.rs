/// Read explicitly requested clipboard text without printing it or passing secrets as CLI args.
pub fn read_text(max_bytes: usize) -> Result<String, String> {
    #[cfg(unix)]
    {
        use std::io::Read;
        use std::process::{Command, Stdio};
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

    #[cfg(windows)]
    {
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, OpenClipboard,
        };
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
        use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

        unsafe {
            if OpenClipboard(0) == 0 {
                return Err("Could not open the Windows clipboard".into());
            }
            struct Guard;
            impl Drop for Guard {
                fn drop(&mut self) {
                    unsafe {
                        CloseClipboard();
                    }
                }
            }
            let _guard = Guard;
            let handle = GetClipboardData(u32::from(CF_UNICODETEXT));
            if handle == 0 {
                return Err("Windows clipboard has no text".into());
            }
            let ptr = GlobalLock(handle as *mut core::ffi::c_void) as *const u16;
            if ptr.is_null() {
                return Err("Could not read text from the Windows clipboard".into());
            }
            let max_units = max_bytes / 2 + 1;
            let mut len = 0usize;
            while len < max_units && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            GlobalUnlock(handle as *mut core::ffi::c_void);
            if text.len() > max_bytes {
                return Err("Clipboard text is too long".into());
            }
            Ok(text)
        }
    }
}
