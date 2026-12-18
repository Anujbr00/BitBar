//! Read-only daemon inspection and an opt-in, idle-only stop/restart.
use crate::daemon::{self, Request};
use crate::ipc::{self, Stream};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(4);

fn connect() -> Result<Option<Stream>, String> {
    match ipc::connect(&daemon::socket_path()?) {
        Ok(stream) => Ok(Some(stream)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::TimedOut
            ) =>
        {
            Ok(None)
        }
        Err(_) => Err("could not contact the BitBar daemon socket".into()),
    }
}

#[cfg(unix)]
mod os {
    use super::*;
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::fs::MetadataExt;

    pub(super) fn peer_pid(stream: &Stream) -> Option<libc::pid_t> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // Linux supplies the socket peer's credentials, independent of the daemon protocol.
        let result = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        };
        (result == 0
            && len as usize == std::mem::size_of::<libc::ucred>()
            && cred.pid > 0
            && cred.uid == unsafe { libc::geteuid() })
        .then_some(cred.pid)
    }

    fn same_build(left: &Path, right: &Path) -> io::Result<bool> {
        let (mut left, mut right) = (File::open(left)?, File::open(right)?);
        let (a, b) = (left.metadata()?, right.metadata()?);
        if a.dev() == b.dev() && a.ino() == b.ino() {
            return Ok(true);
        }
        if a.len() != b.len() {
            return Ok(false);
        }
        let (mut buf_a, mut buf_b) = ([0; 32 * 1024], [0; 32 * 1024]);
        let mut remaining = a.len();
        while remaining > 0 {
            let count = remaining.min(buf_a.len() as u64) as usize;
            left.read_exact(&mut buf_a[..count])?;
            right.read_exact(&mut buf_b[..count])?;
            if buf_a[..count] != buf_b[..count] {
                return Ok(false);
            }
            remaining -= count as u64;
        }
        Ok(true)
    }

    pub(super) fn summary_with_stream(stream: &Stream) -> String {
        let Some(pid) = peer_pid(stream) else {
            return "reachable (build not verified)".into();
        };
        let peer = format!("/proc/{pid}/exe");
        let matched = same_build(Path::new(&peer), Path::new("/proc/self/exe"));
        match matched {
            Ok(true) => format!("running this build (PID {pid})"),
            Ok(false) => {
                format!("running a different build (PID {pid}); use `daemon restart` when idle")
            }
            Err(_) => format!("reachable (PID {pid}; build not verified)"),
        }
    }

    fn pid_handle(pid: libc::pid_t) -> Option<OwnedFd> {
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
        if fd < 0 {
            return None;
        }
        Some(unsafe { OwnedFd::from_raw_fd(fd as i32) })
    }

    pub(super) fn wait_for_shutdown(
        stream: &Stream,
        send_shutdown: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let pid = peer_pid(stream)
            .ok_or_else(|| "could not verify the BitBar daemon process".to_owned())?;
        let handle = pid_handle(pid);
        send_shutdown()?;
        let until = Instant::now() + DEADLINE;
        loop {
            let remaining = until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("the old BitBar daemon did not exit before the deadline".into());
            }
            if let Some(handle) = &handle {
                let mut fd = libc::pollfd {
                    fd: handle.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ready = unsafe { libc::poll(&mut fd, 1, remaining.as_millis().max(1) as i32) };
                if ready > 0 && fd.revents & libc::POLLIN != 0 {
                    return Ok(());
                }
                if ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    return Err("could not wait for the BitBar daemon".into());
                }
            } else {
                match super::connect()? {
                    None => return Ok(()),
                    Some(stream) if peer_pid(&stream).is_some_and(|peer| peer != pid) => {
                        return Ok(())
                    }
                    _ => std::thread::sleep(Duration::from_millis(30)),
                }
            }
        }
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::fs::{self, File};
    use std::io::Read;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    fn read_pid() -> Option<u32> {
        let dir = daemon::runtime_dir().ok()?;
        let raw = fs::read_to_string(dir.join("daemon.pid")).ok()?;
        raw.trim().parse::<u32>().ok().filter(|p| *p > 0)
    }

    fn process_exe(pid: u32) -> Option<PathBuf> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h == 0 {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
            CloseHandle(h);
            if ok == 0 || size == 0 {
                return None;
            }
            Some(PathBuf::from(String::from_utf16_lossy(
                &buf[..size as usize],
            )))
        }
    }

    fn same_build(left: &Path, right: &Path) -> io::Result<bool> {
        let (mut left, mut right) = (File::open(left)?, File::open(right)?);
        let (a, b) = (left.metadata()?, right.metadata()?);
        if a.len() != b.len() {
            return Ok(false);
        }
        let (mut buf_a, mut buf_b) = ([0; 32 * 1024], [0; 32 * 1024]);
        let mut remaining = a.len();
        while remaining > 0 {
            let count = remaining.min(buf_a.len() as u64) as usize;
            left.read_exact(&mut buf_a[..count])?;
            right.read_exact(&mut buf_b[..count])?;
            if buf_a[..count] != buf_b[..count] {
                return Ok(false);
            }
            remaining -= count as u64;
        }
        Ok(true)
    }

    pub(super) fn summary_with_stream(_stream: &Stream) -> String {
        let Some(pid) = read_pid() else {
            return "reachable (build not verified)".into();
        };
        let Some(peer) = process_exe(pid) else {
            return format!("reachable (PID {pid}; build not verified)");
        };
        let self_exe = std::env::current_exe().ok();
        match self_exe.as_deref().map(|me| same_build(&peer, me)) {
            Some(Ok(true)) => format!("running this build (PID {pid})"),
            Some(Ok(false)) => {
                format!("running a different build (PID {pid}); use `daemon restart` when idle")
            }
            _ => format!("reachable (PID {pid}; build not verified)"),
        }
    }

    pub(super) fn wait_for_shutdown(
        _stream: &Stream,
        send_shutdown: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        send_shutdown()?;
        let until = Instant::now() + DEADLINE;
        while Instant::now() < until {
            if super::connect()?.is_none() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(35));
        }
        Err("the old BitBar daemon did not exit before the deadline".into())
    }
}

pub fn summary() -> Result<String, String> {
    let Some(stream) = connect()? else {
        return Ok("not running".into());
    };
    Ok(os::summary_with_stream(&stream))
}

pub fn stop_idle() -> Result<bool, String> {
    let Some(stream) = connect()? else {
        return Ok(false);
    };
    stream
        .set_read_timeout(Some(DEADLINE))
        .and_then(|()| stream.set_write_timeout(Some(DEADLINE)))
        .map_err(|_| "could not configure the daemon shutdown request".to_owned())?;
    let probe = stream
        .try_clone()
        .map_err(|_| "could not clone daemon connection".to_owned())?;
    os::wait_for_shutdown(&probe, || {
        let reply = daemon::exchange(
            stream,
            &Request {
                cmd: "shutdown-idle".into(),
                query: String::new(),
                value: None,
                tracks: Vec::new(),
                index: 0,
            },
        )?;
        if !reply.ok {
            let error = reply
                .error
                .unwrap_or_else(|| "daemon did not accept shutdown".to_owned());
            if error.starts_with("unknown command:") {
                return Err("the running daemon is too old for a safe restart; stop it manually, then run `daemon start`".into());
            }
            return Err(error);
        }
        Ok(())
    })?;
    Ok(true)
}

pub fn stop_for_update() -> Result<bool, String> {
    if connect()?.is_none() {
        return Ok(false);
    }
    if let Ok(stopped) = stop_idle() {
        return Ok(stopped);
    }
    if let Some(stream) = connect()? {
        let _ = stream.set_read_timeout(Some(DEADLINE));
        let _ = stream.set_write_timeout(Some(DEADLINE));
        let _ = daemon::exchange(
            stream,
            &Request {
                cmd: "stop".into(),
                query: String::new(),
                value: None,
                tracks: Vec::new(),
                index: 0,
            },
        );
    }
    stop_idle()
}

/// Starts a detached daemon and unblocks only once it answers a status request, so a restart
/// never reports success while a half-started process still holds the runtime lock.
pub fn start_ready() -> Result<(), String> {
    daemon::start_if_needed()?;
    wait_ready()
}

pub fn start_ready_exe(exe: &Path) -> Result<(), String> {
    daemon::start_exe_if_needed(exe)?;
    wait_ready()
}

fn wait_ready() -> Result<(), String> {
    let deadline = Instant::now() + DEADLINE;
    loop {
        if let Some(stream) = connect()? {
            let _ = stream.set_read_timeout(Some(DEADLINE));
            let _ = stream.set_write_timeout(Some(DEADLINE));
            if let Ok(reply) = daemon::exchange(
                stream,
                &Request {
                    cmd: "status".into(),
                    query: String::new(),
                    value: None,
                    tracks: Vec::new(),
                    index: 0,
                },
            ) {
                if reply.ok {
                    return Ok(());
                }
            }
        }
        if Instant::now() >= deadline {
            return Err("the restarted BitBar daemon did not become ready".into());
        }
        std::thread::sleep(Duration::from_millis(35));
    }
}
