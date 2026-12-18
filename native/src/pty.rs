//! One private Linux pseudoterminal per lab window. The master stays here,
//! separate from VTE, so only explicitly authorised writes can reach Bash.
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    process::Child,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Size {
    fn apply(self, master: &File) -> io::Result<()> {
        let size = libc::winsize {
            ws_row: self.rows,
            ws_col: self.cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: the fd is live, and TIOCSWINSZ reads one initialized winsize.
        if unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &size) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

fn pair() -> io::Result<(File, File)> {
    let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
    // SAFETY: these calls create fresh descriptors. Take ownership exactly once
    // after each success. TIOCGPTPEER avoids resolving a user-controlled path.
    unsafe {
        let fd = libc::posix_openpt(flags | libc::O_NONBLOCK);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let master = File::from_raw_fd(fd);
        if libc::grantpt(fd) != 0 || libc::unlockpt(fd) != 0 {
            return Err(io::Error::last_os_error());
        }
        let peer = libc::ioctl(fd, libc::TIOCGPTPEER, flags);
        if peer < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((master, File::from_raw_fd(peer)))
    }
}

pub struct Shell {
    master: File,
    child: Child,
    size: Size,
}

impl Shell {
    pub fn start(size: Size) -> io::Result<Self> {
        let (master, slave) = pair()?;
        size.apply(&master)?;
        let mut command = crate::sandbox::command();
        command
            .current_dir("/")
            .stdin(slave.try_clone()?)
            .stdout(slave.try_clone()?)
            .stderr(slave);
        // SAFETY: only raw session/tty syscalls after fork. Command has already
        // installed the new slave on stdin, stdout and stderr in this child.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        Ok(Self {
            master,
            child,
            size,
        })
    }

    pub fn resize(&mut self, size: Size) -> io::Result<()> {
        if self.size != size {
            size.apply(&self.master)?;
            self.size = size;
        }
        Ok(())
    }

    /// Bound the work done on one main-loop iteration, even for a busy process.
    pub fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self.master.read(bytes) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                if self.child.try_wait()?.is_some() {
                    Err(io::ErrorKind::UnexpectedEof.into())
                } else {
                    Ok(0)
                }
            }
            result => result,
        }
    }

    /// No application input queue. A failed or partial write ends the grant.
    pub fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.child.try_wait()?.is_some() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if self.master.write(bytes)? != bytes.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        // This is only the Bubblewrap child started above. Dropping the last
        // master and killing its supervisor ends the disposable PID namespace.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_lab_has_an_independent_grid() {
        let (a, slave) = pair().unwrap();
        let (b, _) = pair().unwrap();
        Size { cols: 97, rows: 30 }.apply(&a).unwrap();
        Size { cols: 80, rows: 25 }.apply(&b).unwrap();
        let mut result = libc::winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: the slave is open and result provides storage for one winsize.
        assert_eq!(
            unsafe { libc::ioctl(slave.as_raw_fd(), libc::TIOCGWINSZ, &mut result) },
            0
        );
        assert_eq!((result.ws_col, result.ws_row), (97, 30));
    }
}
