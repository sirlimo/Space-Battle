//! Bit-level packing. Every read is checked: packets come from other machines.

#[derive(Default)]
pub struct BitWriter {
    buf: Vec<u8>,
    acc: u64,
    n: u32,
}

/// Position in a `BitWriter` that can be returned to.
pub struct Mark {
    len: usize,
    acc: u64,
    n: u32,
}

impl BitWriter {
    pub fn write(&mut self, value: u32, bits: u32) {
        debug_assert!(bits <= 32 && (bits == 32 || value < 1 << bits), "{value} in {bits} bits");
        self.acc |= (value as u64) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.buf.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    pub fn flag(&mut self, b: bool) {
        self.write(b as u32, 1);
    }
    /// Size of the packet if it were finished now.
    pub fn bytes(&self) -> usize {
        self.buf.len() + (self.n > 0) as usize
    }
    pub fn mark(&self) -> Mark {
        Mark { len: self.buf.len(), acc: self.acc, n: self.n }
    }
    pub fn rollback(&mut self, m: Mark) {
        self.buf.truncate(m.len);
        self.acc = m.acc;
        self.n = m.n;
    }
    pub fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.buf.push(self.acc as u8);
        }
        self.buf
    }
}

pub struct BitReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        BitReader { buf, pos: 0 }
    }
    pub fn read(&mut self, bits: u32) -> Option<u32> {
        let end = self.pos + bits as usize;
        if end > self.buf.len() * 8 {
            return None;
        }
        let mut out = 0u64;
        let mut got = 0;
        while got < bits as usize {
            let bit = self.pos + got;
            let take = (8 - bit % 8).min(bits as usize - got);
            let chunk = (self.buf[bit / 8] >> (bit % 8)) as u64 & ((1 << take) - 1);
            out |= chunk << got;
            got += take;
        }
        self.pos = end;
        Some(out as u32)
    }
    pub fn flag(&mut self) -> Option<bool> {
        self.read(1).map(|b| b == 1)
    }
}
