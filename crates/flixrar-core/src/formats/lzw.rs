//! The data of a .Z file, as the old Unix program "compress" writes it.

use std::io::{self, Read};

const CLEAR: usize = 256;

pub struct Unlzw<R> {
    input: R,
    started: bool,
    most: u32,
    /// Code 256 empties the table.
    clears: bool,
    width: u32,
    prefix: Vec<u16>,
    suffix: Vec<u8>,
    /// The next free place in the table.
    free: usize,
    old: Option<usize>,
    first: u8,
    /// Codes come in groups of eight; a change of their width begins a new group.
    group: [u8; 18],
    group_bits: u32,
    group_at: u32,
    /// Unpacked, the last byte first.
    ready: Vec<u8>,
}

fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "damaged .Z file")
}

impl<R: Read> Unlzw<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            started: false,
            most: 0,
            clears: false,
            width: 9,
            prefix: Vec::new(),
            suffix: Vec::new(),
            free: 0,
            old: None,
            first: 0,
            group: [0; 18],
            group_bits: 0,
            group_at: 0,
            ready: Vec::new(),
        }
    }

    fn start(&mut self) -> io::Result<()> {
        let mut head = [0; 3];
        self.input.read_exact(&mut head)?;
        self.most = u32::from(head[2] & 0x1F);
        self.clears = head[2] & 0x80 != 0;
        if head[..2] != [0x1F, 0x9D] || !(9..=16).contains(&self.most) {
            return Err(bad());
        }
        self.prefix = vec![0; 1 << self.most];
        self.suffix = vec![0; 1 << self.most];
        self.free = CLEAR + usize::from(self.clears);
        self.started = true;
        Ok(())
    }

    fn code(&mut self) -> io::Result<Option<usize>> {
        if self.free >= 1 << self.width && self.width < self.most {
            self.width += 1;
            self.group_bits = 0;
            self.group_at = 0;
        }
        if self.group_at + self.width > self.group_bits {
            let mut have = 0;
            let want = self.width as usize;
            while have < want {
                match self.input.read(&mut self.group[have..want]) {
                    Ok(0) => break,
                    Ok(n) => have += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
            self.group_bits = have as u32 * 8;
            self.group_at = 0;
            if self.group_bits < self.width {
                return Ok(None);
            }
        }
        let at = (self.group_at / 8) as usize;
        let three = u32::from_le_bytes([self.group[at], self.group[at + 1], self.group[at + 2], 0]);
        let code = three >> (self.group_at % 8) & ((1 << self.width) - 1);
        self.group_at += self.width;
        Ok(Some(code as usize))
    }

    /// Unpacks what the next code stands for. False at the end.
    fn step(&mut self) -> io::Result<bool> {
        let Some(code) = self.code()? else { return Ok(false) };
        if code == CLEAR && self.clears {
            // The code after this one adds an entry that is never used.
            self.free = CLEAR;
            self.width = 9;
            self.group_bits = 0;
            self.group_at = 0;
            return Ok(true);
        }
        let Some(old) = self.old else {
            self.first = u8::try_from(code).map_err(|_| bad())?;
            self.old = Some(code);
            self.ready.push(self.first);
            return Ok(true);
        };
        let mut at = code;
        if code >= self.free {
            if code > self.free {
                return Err(bad());
            }
            self.ready.push(self.first);
            at = old;
        }
        while at > 255 {
            // An entry leads to one before it; the length is a guard against a table that is wrong.
            if self.ready.len() > 1 << 17 {
                return Err(bad());
            }
            self.ready.push(self.suffix[at]);
            at = usize::from(self.prefix[at]);
        }
        self.first = at as u8;
        self.ready.push(self.first);
        if self.free < 1 << self.most {
            self.prefix[self.free] = old as u16;
            self.suffix[self.free] = self.first;
            self.free += 1;
        }
        self.old = Some(code);
        Ok(true)
    }
}

impl<R: Read> Read for Unlzw<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.started {
            self.start()?;
        }
        let mut count = 0;
        while count < buf.len() {
            match self.ready.pop() {
                Some(byte) => {
                    buf[count] = byte;
                    count += 1;
                }
                None if self.step()? => {}
                None => break,
            }
        }
        Ok(count)
    }
}
