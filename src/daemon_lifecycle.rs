//! Read-only daemon inspection and an opt-in, idle-only stop/restart.
use crate::daemon::{self, Request};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::{fs::MetadataExt, net::UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(4);

fn connect() -> Result<Option<UnixStream>, String> {
    match UnixStream::connect(daemon::socket_path()?) {
        Ok(stream) => Ok(Some(stream)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(None)
        }
        Err(_) => Err("could not contact the BitBar daemon socket".into()),
    }
}

fn peer_pid(stream: &UnixStream) -> Option<libc::pid_t> {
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
    // A staged install copies the executable, so inode identity alone is not a build check.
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

pub fn summary() -> Result<String, String> {
    let Some(stream) = connect()? else {
        return Ok("not running".into());
    };
    let pid = peer_pid(&stream);
    drop(stream);
    let Some(pid) = pid else {
        return Ok("reachable (build not verified)".into());
    };
    let peer = format!("/proc/{pid}/exe");
    let matched = same_build(Path::new(&peer), Path::new("/proc/self/exe"));
    Ok(match matched {
        Ok(true) => format!("running this build (PID {pid})"),
        Ok(false) => {
            format!("running a different build (PID {pid}); use `daemon restart` when idle")
        }
        Err(_) => format!("reachable (PID {pid}; build not verified)"),
    })
}

fn pid_handle(pid: libc::pid_t) -> Option<OwnedFd> {
    // A pidfd lets us wait for process exit without ever signalling a potentially reused PID.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
    if fd < 0 {
        return None;
    }
    Some(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

fn wait_for_exit(pid: libc::pid_t, handle: Option<&OwnedFd>) -> Result<(), String> {
    let until = Instant::now() + DEADLINE;
    loop {
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("the old BitBar daemon did not exit before the deadline".into());
        }
        if let Some(handle) = handle {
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
            match connect()? {
                None => return Ok(()),
                Some(stream) if peer_pid(&stream).is_some_and(|peer| peer != pid) => return Ok(()),
                _ => std::thread::sleep(Duration::from_millis(30)),
            }
        }
    }
}

pub fn stop_idle() -> Result<bool, String> {
    let Some(stream) = connect()? else {
        return Ok(false);
    };
    let pid = peer_pid(&stream)
        .ok_or_else(|| "could not verify the BitBar daemon process".to_owned())?;
    let handle = pid_handle(pid);
    stream
        .set_read_timeout(Some(DEADLINE))
        .and_then(|()| stream.set_write_timeout(Some(DEADLINE)))
        .map_err(|_| "could not configure the daemon shutdown request".to_owned())?;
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
            return Err("the running daemon is too old for a safe restart; stop it from its original terminal or user service, then run `daemon start`".into());
        }
        return Err(error);
    }
    wait_for_exit(pid, handle.as_ref())?;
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
        let Some(stream) = connect()? else {
            return Err("the BitBar daemon did not stay running; run `bitbar daemon run` to see the error".into());
        };
        stream
            .set_read_timeout(Some(Duration::from_millis(500)))
            .and_then(|()| stream.set_write_timeout(Some(Duration::from_millis(500))))
            .map_err(|_| "could not configure the daemon start check".to_owned())?;
        if let Ok(reply) = daemon::exchange(
            stream,
            &Request { cmd: "status".into(), query: String::new(), value: None, tracks: Vec::new(), index: 0 },
        ) {
            if reply.ok { return Ok(()); }
        }
        if Instant::now() >= deadline { return Err("the BitBar daemon is not responding; run `bitbar daemon run` to see the error".into()); }
        std::thread::sleep(Duration::from_millis(50));
    }
}
