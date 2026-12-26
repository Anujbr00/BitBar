//! Cross-platform local IPC stream & listener.
//! Unix uses AF_UNIX domain sockets; Windows uses private loopback endpoints under runtime_dir.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(windows)]
use std::net::{SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};

pub struct Stream {
    #[cfg(unix)]
    inner: UnixStream,
    #[cfg(windows)]
    inner: TcpStream,
}

impl Stream {
    #[cfg(unix)]
    pub fn as_raw_fd(&self) -> std::os::fd::RawFd {
        use std::os::fd::AsRawFd;
        self.inner.as_raw_fd()
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            inner: self.inner.try_clone()?,
        })
    }

    pub fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        self.inner.set_read_timeout(dur)
    }

    pub fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        self.inner.set_write_timeout(dur)
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub fn connect(path: &Path) -> io::Result<Stream> {
    #[cfg(unix)]
    {
        UnixStream::connect(path).map(|inner| Stream { inner })
    }
    #[cfg(windows)]
    {
        let raw = std::fs::read_to_string(path)?;
        let addr: SocketAddr = raw
            .trim()
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid endpoint address"))?;
        TcpStream::connect_timeout(&addr, Duration::from_millis(800)).map(|inner| {
            let _ = inner.set_nodelay(true);
            Stream { inner }
        })
    }
}

pub fn check_stale_socket(path: &Path) -> Result<bool, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if !path.exists() {
            return Ok(false);
        }
        let metadata = std::fs::symlink_metadata(path)
            .map_err(|_| "could not inspect existing BitBar socket".to_owned())?;
        if !metadata.file_type().is_socket() {
            return Err("BitBar socket path exists and is not a socket".into());
        }
        match connect(path) {
            Ok(_) => Err("BitBar daemon is already running".into()),
            Err(_) => {
                std::fs::remove_file(path)
                    .map_err(|_| "could not remove stale BitBar socket".to_owned())?;
                Ok(true)
            }
        }
    }
    #[cfg(windows)]
    {
        if !path.exists() {
            return Ok(false);
        }
        match connect(path) {
            Ok(_) => Err("BitBar daemon is already running".into()),
            Err(_) => {
                let _ = std::fs::remove_file(path);
                Ok(true)
            }
        }
    }
}

pub struct Listener {
    #[cfg(unix)]
    inner: UnixListener,
    #[cfg(windows)]
    inner: TcpListener,
    path: PathBuf,
}

impl Listener {
    pub fn bind(path: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let inner = UnixListener::bind(path)?;
            crate::platform::set_private_file_permissions(path)?;
            inner.set_nonblocking(true)?;
            Ok(Self {
                inner,
                path: path.to_path_buf(),
            })
        }
        #[cfg(windows)]
        {
            let inner = TcpListener::bind("127.0.0.1:0")?;
            let addr = inner.local_addr()?;
            inner.set_nonblocking(true)?;
            crate::private_file::replace(path, addr.to_string().as_bytes())?;
            Ok(Self {
                inner,
                path: path.to_path_buf(),
            })
        }
    }

    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.inner.set_nonblocking(nonblocking)
    }

    #[cfg(unix)]
    pub fn as_raw_fd(&self) -> std::os::fd::RawFd {
        use std::os::fd::AsRawFd;
        self.inner.as_raw_fd()
    }

    pub fn accept(&self) -> io::Result<Stream> {
        let (inner, _) = self.inner.accept()?;
        #[cfg(windows)]
        let _ = inner.set_nodelay(true);
        Ok(Stream { inner })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
