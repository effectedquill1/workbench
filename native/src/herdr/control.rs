//! Explicit control of one pinned terminal. The CLI client owns a single
//! stream. We never address keystrokes to pane IDs, names or the focused pane.
use super::{Problem, Request, Result, Selection, discover, exchange};
use crate::{screen, wire};
use serde_json::json;
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
            net::UnixStream,
        },
    },
    path::Path,
    process::{Child, Command, Stdio},
};

fn terminal_name(target: &Selection) -> Result<&str> {
    target
        .terminal
        .as_deref()
        .filter(|s| {
            s.strip_prefix("term_").is_some_and(|id| {
                !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_hexdigit())
            })
        })
        .ok_or(Problem::Invalid)
}

fn identity(socket: &Path, target: &Selection) -> Result<()> {
    let pane = Request::Identity(&target.id).send(socket)?;
    if pane["pane_id"] != target.id || pane["terminal_id"] != terminal_name(target)? {
        return Err(Problem::Replaced);
    }
    Ok(())
}

// The pane rectangle includes layout space. Asking Herdr for that width can
// resize a real terminal on attach. Measure the selected PTY with TIOCGWINSZ
// only. No reads, writes, resize, or commands through this file descriptor.
fn dimensions(socket: &Path, target: &Selection) -> Result<(u16, u16)> {
    identity(socket, target)?;
    let info = exchange(
        UnixStream::connect(socket)?,
        &json!({"id":"wb","method":"pane.process_info","params":{"pane_id":target.id}}),
    )?;
    let process = &info["process_info"];
    if info["type"] != "pane_process_info" || process["pane_id"] != target.id {
        return Err(Problem::Invalid);
    }
    let pid = process["shell_pid"]
        .as_u64()
        .filter(|pid| *pid > 0 && *pid <= i32::MAX as u64)
        .ok_or(Problem::Invalid)?;
    let path = fs::read_link(format!("/proc/{pid}/fd/0"))?;
    let number = path
        .to_str()
        .and_then(|s| s.strip_prefix("/dev/pts/"))
        .ok_or(Problem::Invalid)?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Problem::Invalid);
    }
    let tty = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_NOFOLLOW)
        .open(path)?;
    let metadata = tty.metadata()?;
    // SAFETY: geteuid has no preconditions.
    if !metadata.file_type().is_char_device() || metadata.uid() != unsafe { libc::geteuid() } {
        return Err(Problem::Invalid);
    }
    let mut size = libc::winsize {
        ws_col: 0,
        ws_row: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: the open slave descriptor and writable winsize live across the ioctl.
    if unsafe { libc::ioctl(tty.as_raw_fd(), libc::TIOCGWINSZ, &mut size) } != 0
        || !(2..=640).contains(&size.ws_col)
        || !(2..=300).contains(&size.ws_row)
    {
        return Err(Problem::Invalid);
    }
    identity(socket, target)?;
    Ok((size.ws_col, size.ws_row))
}

fn nonblocking(pipe: &impl AsRawFd) -> Result<()> {
    let fd = pipe.as_raw_fd();
    // SAFETY: fcntl uses a live child pipe and integer status flags.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(Problem::Disconnected);
        }
    }
    Ok(())
}

pub struct Stream {
    child: Child,
    buffer: Vec<u8>,
    seq: Option<u64>,
    pub size: (u16, u16),
}

/// Discovery can outlive a cancelled request. Do it off the UI thread and
/// wait for the caller to recheck focus and selection before claiming control.
pub struct Prepared {
    session: String,
    terminal: String,
    size: (u16, u16),
}

impl Prepared {
    pub fn verify(session: String, target: &Selection) -> Result<Self> {
        let terminal = terminal_name(target)?.to_owned();
        let socket = discover(&session)?;
        let size = dimensions(&socket, target)?;
        Ok(Self {
            session,
            terminal,
            size,
        })
    }

    pub fn attach(self) -> Result<Stream> {
        let Self {
            session,
            terminal,
            size,
        } = self;
        let child = Command::new("herdr")
            .args([
                "--session",
                &session,
                "terminal",
                "session",
                "control",
                &terminal,
                "--cols",
                &size.0.to_string(),
                "--rows",
                &size.1.to_string(),
            ])
            .env_remove("HERDR_SOCKET_PATH")
            .env_remove("HERDR_CLIENT_SOCKET_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stream = Stream {
            child,
            buffer: vec![],
            seq: None,
            size,
        };
        nonblocking(stream.child.stdin.as_ref().ok_or(Problem::Disconnected)?)?;
        nonblocking(stream.child.stdout.as_ref().ok_or(Problem::Disconnected)?)?;
        Ok(stream)
    }
}

impl Stream {
    fn alive(&mut self) -> Result<()> {
        if self.child.try_wait()?.is_some() {
            return Err(Problem::Disconnected);
        }
        Ok(())
    }

    pub fn receive(&mut self) -> Result<Vec<u8>> {
        self.alive()?;
        let out = self.child.stdout.as_mut().ok_or(Problem::Disconnected)?;
        let mut chunk = [0; 16384];
        let mut result = Vec::new();
        for _ in 0..16 {
            match out.read(&mut chunk) {
                Ok(0) => return Err(Problem::Disconnected),
                Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e.into()),
            }
        }
        let mut processed = 0;
        while let Some(end) = self.buffer[processed..].iter().position(|c| *c == b'\n') {
            let (next, size, bytes) =
                wire::frame(&self.buffer[processed..processed + end], self.seq)
                    .ok_or(Problem::Invalid)?;
            if size != self.size {
                return Err(Problem::Invalid);
            }
            let safe = screen::sanitize(&bytes).ok_or(Problem::Invalid)?;
            if self.seq.is_none() && safe.is_empty() {
                return Err(Problem::Invalid);
            }
            result.extend_from_slice(&safe);
            self.seq = Some(next);
            processed += end + 1;
        }
        self.buffer.drain(..processed);
        if self.buffer.len() > wire::MAX_LINE_BYTES {
            return Err(Problem::Truncated);
        }
        Ok(result)
    }

    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.alive()?;
        self.seq.ok_or(Problem::Invalid)?;
        let line = wire::input(bytes).ok_or(Problem::Invalid)?;
        // Smaller than PIPE_BUF. One nonblocking write, no queue and no replay.
        if self
            .child
            .stdin
            .as_mut()
            .ok_or(Problem::Disconnected)?
            .write(&line)?
            != line.len()
        {
            return Err(Problem::Disconnected);
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Kill only our transient CLI client. Never signal the terminal process.
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_an_explicit_terminal_id_can_be_a_stream_target() {
        let make = |id: Option<&str>| Selection {
            id: "w1:p1".into(),
            terminal: id.map(str::to_owned),
        };
        for bad in [
            None,
            Some(""),
            Some("term_"),
            Some("w1:p1"),
            Some("--takeover"),
            Some("claude"),
            Some("term_a\n"),
        ] {
            assert!(terminal_name(&make(bad)).is_err());
        }
        assert_eq!(
            terminal_name(&make(Some("term_abc123"))).unwrap(),
            "term_abc123"
        );
    }
}
