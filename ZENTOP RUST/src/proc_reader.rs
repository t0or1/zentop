use rustix::process::{Resource, getrlimit, setrlimit};
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;

pub fn raise_fd_limit() {
    let mut limit = getrlimit(Resource::Nofile);
    let target = limit.maximum.unwrap_or(u64::MAX).min(65_536);
    if limit.current.is_some_and(|current| current < target) {
        limit.current = Some(target);
        let _ = setrlimit(Resource::Nofile, limit);
    }
}

pub struct ProcReader {
    path: PathBuf,
    file: Option<File>,
    buffer: Vec<u8>,
    len: usize,
}

impl ProcReader {
    pub fn new(path: impl Into<PathBuf>, size: usize) -> Self {
        Self {
            path: path.into(),
            file: None,
            buffer: vec![0; size.max(1)],
            len: 0,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buffer[..self.len]
    }

    /// Read again at offset zero. PID files can opt out of reopening so a
    /// reused PID cannot silently change which process this reader samples.
    pub fn read(&mut self, reopen: bool) -> bool {
        self.read_with(reopen, Self::read_open_file)
    }

    /// Read a variable-length file to EOF, retaining the descriptor and buffer.
    pub fn read_all(&mut self, reopen: bool) -> bool {
        self.read_with(reopen, |reader| reader.read_until(|_| false))
    }

    /// The interrupt counters in /proc/stat can dwarf the CPU lines.
    /// Keep reading short chunks until the CPU section is complete or EOF.
    pub(crate) fn read_cpu_stats(&mut self) -> bool {
        self.read_with(true, |reader| {
            reader.read_until(|bytes| memchr::memmem::find(bytes, b"\nintr ").is_some())
        })
    }

    fn read_with(&mut self, reopen: bool, read: impl Fn(&mut Self) -> io::Result<usize>) -> bool {
        self.len = 0;
        if self.file.is_none() && !self.open() {
            return false;
        }

        let mut result = read(self);
        if result.is_err() && reopen && self.open() {
            result = read(self);
        }
        if let Ok(len) = result {
            self.len = len;
            self.buffer[len] = 0;
            return true;
        }
        false
    }

    fn open(&mut self) -> bool {
        self.file = File::open(&self.path).ok();
        self.file.is_some()
    }

    fn read_open_file(&mut self) -> io::Result<usize> {
        let file = self.file.as_ref().expect("file opened before reading");
        let capacity = self.buffer.len() - 1;
        file.read_at(&mut self.buffer[..capacity], 0)
    }

    fn read_until(&mut self, done: impl Fn(&[u8]) -> bool) -> io::Result<usize> {
        let file = self.file.as_ref().expect("file opened before reading");
        let mut len = 0;
        loop {
            if len == self.buffer.len() - 1 {
                let extra = self.buffer.len().max(4096);
                self.buffer
                    .try_reserve(extra)
                    .map_err(|error| io::Error::new(io::ErrorKind::OutOfMemory, error))?;
                self.buffer.resize(self.buffer.len() + extra, 0);
            }
            let capacity = self.buffer.len() - 1;
            match file.read_at(&mut self.buffer[len..capacity], len as u64) {
                Ok(0) => return Ok(len),
                Ok(read) => {
                    len += read;
                    if done(&self.buffer[..len]) {
                        return Ok(len);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

// Match byte-slice split, including empty lines and a final line without
// a newline. procfs names can contain bytes that are not valid UTF-8.
pub(crate) fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut start = 0;
    memchr::memchr_iter(b'\n', bytes)
        .chain(std::iter::once(bytes.len()))
        .map(move |end| {
            let line = &bytes[start..end];
            start = end + 1;
            line
        })
}

pub struct Scan<'a> {
    pub bytes: &'a [u8],
    pub pos: usize,
}

impl<'a> Scan<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub fn at_end(&self) -> bool {
        self.pos == self.bytes.len()
    }

    pub fn starts_with(&self, prefix: &[u8]) -> bool {
        self.bytes[self.pos..].starts_with(prefix)
    }

    pub fn skip(&mut self, count: usize) {
        self.pos = self.pos.saturating_add(count).min(self.bytes.len());
    }

    pub fn next_uint(&mut self) -> Option<u64> {
        while self.bytes.get(self.pos) == Some(&b' ') {
            self.pos += 1;
        }
        let start = self.pos;
        let mut value = 0_u64;
        while let Some(&digit @ b'0'..=b'9') = self.bytes.get(self.pos) {
            value = value
                .saturating_mul(10)
                .saturating_add(u64::from(digit - b'0'));
            self.pos += 1;
        }
        (self.pos != start).then_some(value)
    }

    pub fn next_line(&mut self) {
        let Some(rest) = self.bytes.get(self.pos..) else {
            return;
        };
        self.pos =
            memchr::memchr(b'\n', rest).map_or(self.bytes.len(), |offset| self.pos + offset + 1);
    }

    pub fn skip_past(&mut self, needle: u8) -> bool {
        while let Some(&byte) = self.bytes.get(self.pos) {
            if byte == needle {
                self.pos += 1;
                return true;
            }
            if byte == b'\n' {
                break;
            }
            self.pos += 1;
        }
        false
    }
}
