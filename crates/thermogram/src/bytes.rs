//! Bounds-checked reads from byte slices.

use crate::{Error, Result};

/// Byte order of a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    Little,
    Big,
}

/// A byte slice with checked, order-aware reads. Every read past the end is an error.
#[derive(Clone, Copy)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    order: Order,
    what: &'static str,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8], order: Order, what: &'static str) -> Self {
        Self { data, order, what }
    }

    pub(crate) fn len(&self) -> usize {
        self.data.len()
    }

    pub(crate) fn bytes(&self, at: usize, len: usize) -> Result<&'a [u8]> {
        let end = at.checked_add(len).ok_or_else(|| self.short(at))?;
        self.data.get(at..end).ok_or_else(|| self.short(at))
    }

    fn array<const N: usize>(&self, at: usize) -> Result<[u8; N]> {
        let b = self.bytes(at, N)?;
        <[u8; N]>::try_from(b).map_err(|_| self.short(at))
    }

    pub(crate) fn u16(&self, at: usize) -> Result<u16> {
        let a = self.array::<2>(at)?;
        Ok(match self.order {
            Order::Little => u16::from_le_bytes(a),
            Order::Big => u16::from_be_bytes(a),
        })
    }

    pub(crate) fn i16(&self, at: usize) -> Result<i16> {
        let a = self.array::<2>(at)?;
        Ok(match self.order {
            Order::Little => i16::from_le_bytes(a),
            Order::Big => i16::from_be_bytes(a),
        })
    }

    pub(crate) fn u32(&self, at: usize) -> Result<u32> {
        let a = self.array::<4>(at)?;
        Ok(match self.order {
            Order::Little => u32::from_le_bytes(a),
            Order::Big => u32::from_be_bytes(a),
        })
    }

    pub(crate) fn i32(&self, at: usize) -> Result<i32> {
        let a = self.array::<4>(at)?;
        Ok(match self.order {
            Order::Little => i32::from_le_bytes(a),
            Order::Big => i32::from_be_bytes(a),
        })
    }

    pub(crate) fn f32(&self, at: usize) -> Result<f32> {
        Ok(f32::from_bits(self.u32(at)?))
    }

    /// A NUL-terminated ASCII field of fixed length, other bytes as `?`; `None` when empty.
    pub(crate) fn text(&self, at: usize, len: usize) -> Option<String> {
        self.ascii(at, len, false)
    }

    /// As [`Reader::text`], but control bytes (tabs, line breaks, DEL, …) read as spaces instead of `?`: for names,
    /// where `?` would hide what the name is. Spaces keep the parts apart ("1\t2" is not the number 12) and are
    /// trimmed at the ends.
    pub(crate) fn name(&self, at: usize, len: usize) -> Option<String> {
        self.ascii(at, len, true)
    }

    fn ascii(&self, at: usize, len: usize, controls_as_spaces: bool) -> Option<String> {
        let b = self.bytes(at, len).ok()?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        let s: String = b
            .get(..end)?
            .iter()
            .map(|&c| {
                if c.is_ascii_graphic() || c == b' ' {
                    char::from(c)
                } else if controls_as_spaces && c.is_ascii_control() {
                    ' '
                } else {
                    '?'
                }
            })
            .collect();
        let s = s.trim().to_owned();
        (!s.is_empty()).then_some(s)
    }

    fn short(&self, at: usize) -> Error {
        Error::Malformed(format!("{} is truncated (read at {at} of {} bytes)", self.what, self.data.len()))
    }
}

/// `usize` from a `u32` read from a file (always fits on supported targets; saturates otherwise).
pub(crate) fn us(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}
