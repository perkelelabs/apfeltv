//! OPACK, Apple's compact binary serialization used by the Companion protocol.

use crate::{Error, Result};

const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(u64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    Uuid([u8; 16]),
    List(Vec<Value>),
    Dict(Vec<(Value, Value)>),
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Self::Str(s.to_owned())
    }
}

impl From<u64> for Value {
    fn from(n: u64) -> Self {
        Self::Int(n)
    }
}

impl Value {
    pub fn dict<const N: usize>(items: [(&str, Value); N]) -> Self {
        Self::Dict(items.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Dict(items) => items
                .iter()
                .find(|(k, _)| matches!(k, Self::Str(s) if s == key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write(&mut out);
        out
    }

    // Back references are optional for writers, so this always writes values in full.
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Null => out.push(0x04),
            Self::Bool(b) => out.push(if *b { 1 } else { 2 }),
            Self::Int(n) => match *n {
                0..0x28 => out.push(*n as u8 + 8),
                0x28..=0xff => out.extend_from_slice(&[0x30, *n as u8]),
                0x100..=0xffff => {
                    out.push(0x31);
                    out.extend_from_slice(&(*n as u16).to_le_bytes());
                }
                0x1_0000..=0xffff_ffff => {
                    out.push(0x32);
                    out.extend_from_slice(&(*n as u32).to_le_bytes());
                }
                _ => {
                    out.push(0x33);
                    out.extend_from_slice(&n.to_le_bytes());
                }
            },
            Self::Float(f) => {
                out.push(0x36);
                out.extend_from_slice(&f.to_le_bytes());
            }
            Self::Str(s) => {
                let len = s.len();
                match len {
                    0..=0x20 => out.push(0x40 + len as u8),
                    0x21..=0xff => out.extend_from_slice(&[0x61, len as u8]),
                    0x100..=0xffff => {
                        out.push(0x62);
                        out.extend_from_slice(&(len as u16).to_le_bytes());
                    }
                    _ => {
                        out.push(0x64);
                        out.extend_from_slice(&(len as u32).to_le_bytes());
                    }
                }
                out.extend_from_slice(s.as_bytes());
            }
            Self::Bytes(b) => {
                let len = b.len();
                match len {
                    0..=0x20 => out.push(0x70 + len as u8),
                    0x21..=0xff => out.extend_from_slice(&[0x91, len as u8]),
                    0x100..=0xffff => {
                        out.push(0x92);
                        out.extend_from_slice(&(len as u16).to_le_bytes());
                    }
                    _ => {
                        out.push(0x93);
                        out.extend_from_slice(&(len as u32).to_le_bytes());
                    }
                }
                out.extend_from_slice(b);
            }
            Self::Uuid(u) => {
                out.push(0x05);
                out.extend_from_slice(u);
            }
            Self::List(items) => {
                out.push(0xd0 + items.len().min(0xf) as u8);
                items.iter().for_each(|v| v.write(out));
                if items.len() >= 0xf {
                    out.push(0x03);
                }
            }
            Self::Dict(items) => {
                out.push(0xe0 + items.len().min(0xf) as u8);
                for (k, v) in items {
                    k.write(out);
                    v.write(out);
                }
                if items.len() >= 0xf {
                    out.push(0x03);
                }
            }
        }
    }

    pub fn decode(data: &[u8]) -> Result<Self> {
        Decoder {
            data,
            seen: Vec::new(),
        }
        .value(0)
    }
}

struct Decoder<'a> {
    data: &'a [u8],
    /// Values that later back references may point to.
    seen: Vec<Value>,
}

impl Decoder<'_> {
    fn take(&mut self, len: usize) -> Result<&[u8]> {
        let (head, tail) = self
            .data
            .split_at_checked(len)
            .ok_or_else(|| Error::new("truncated OPACK data"))?;
        self.data = tail;
        Ok(head)
    }

    fn uint(&mut self, len: usize) -> Result<u64> {
        let mut buf = [0u8; 8];
        buf[..len].copy_from_slice(self.take(len)?);
        Ok(u64::from_le_bytes(buf))
    }

    fn string(&mut self, len: usize) -> Result<Value> {
        let bytes = self.take(len)?.to_vec();
        String::from_utf8(bytes)
            .map(Value::Str)
            .map_err(|_| Error::new("invalid UTF-8 in OPACK string"))
    }

    fn bytes(&mut self, len: usize) -> Result<Value> {
        Ok(Value::Bytes(self.take(len)?.to_vec()))
    }

    fn at_end_marker(&mut self) -> bool {
        let end = self.data.first() == Some(&0x03);
        if end {
            self.data = &self.data[1..];
        }
        end
    }

    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err(Error::new("OPACK data nested too deeply"));
        }
        let tag = self.take(1)?[0];
        let value = match tag {
            0x01 => return Ok(Value::Bool(true)),
            0x02 => return Ok(Value::Bool(false)),
            0x04 => return Ok(Value::Null),
            0x08..=0x2f => return Ok(Value::Int((tag - 8) as u64)),
            0xa0..=0xc0 => return self.reference((tag - 0xa0) as usize),
            0xc1..=0xc4 => {
                let index = self.uint((tag - 0xc0) as usize)?;
                return self.reference(index as usize);
            }
            0xd0..=0xdf => {
                let count = (tag & 0xf) as usize;
                let mut items = Vec::new();
                while if count == 0xf {
                    !self.at_end_marker()
                } else {
                    items.len() < count
                } {
                    items.push(self.value(depth + 1)?);
                }
                return Ok(Value::List(items));
            }
            0xe0..=0xef => {
                let count = (tag & 0xf) as usize;
                let mut items = Vec::new();
                while if count == 0xf {
                    !self.at_end_marker()
                } else {
                    items.len() < count
                } {
                    let key = self.value(depth + 1)?;
                    items.push((key, self.value(depth + 1)?));
                }
                return Ok(Value::Dict(items));
            }
            0x05 => {
                let mut uuid = [0u8; 16];
                uuid.copy_from_slice(self.take(16)?);
                Value::Uuid(uuid)
            }
            0x06 => Value::Int(self.uint(8)?),
            0x30..=0x33 => Value::Int(self.uint(1 << (tag & 0xf))?),
            0x35 => Value::Float(f32::from_bits(self.uint(4)? as u32) as f64),
            0x36 => Value::Float(f64::from_bits(self.uint(8)?)),
            0x40..=0x60 => self.string((tag - 0x40) as usize)?,
            0x61..=0x64 => {
                let len = self.uint((tag & 0xf) as usize)?;
                self.string(len as usize)?
            }
            0x70..=0x90 => self.bytes((tag - 0x70) as usize)?,
            0x91..=0x94 => {
                let len = self.uint(1 << ((tag & 0xf) - 1))?;
                self.bytes(len as usize)?
            }
            _ => return Err(Error::new(format!("unknown OPACK tag {tag:#04x}"))),
        };
        if !self.seen.contains(&value) {
            self.seen.push(value.clone());
        }
        Ok(value)
    }

    fn reference(&self, index: usize) -> Result<Value> {
        self.seen
            .get(index)
            .cloned()
            .ok_or_else(|| Error::new("dangling OPACK reference"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_known_bytes() {
        let v = Value::dict([("_i", "_hidC".into()), ("n", 300u64.into())]);
        assert_eq!(v.encode(), b"\xe2\x42_i\x45_hidC\x41n\x31\x2c\x01");
        assert_eq!(Value::Int(0x27).encode(), [0x2f]);
        assert_eq!(Value::Int(0x28).encode(), [0x30, 0x28]);
    }

    #[test]
    fn round_trips_all_types_and_long_containers() {
        let long = Value::List((0..20).map(Value::Int).collect());
        let v = Value::dict([
            ("null", Value::Null),
            ("bool", Value::Bool(true)),
            ("float", Value::Float(1.5)),
            ("big", Value::Int(u64::MAX)),
            ("text", "x".repeat(300).as_str().into()),
            ("data", Value::Bytes(vec![9; 400])),
            ("uuid", Value::Uuid([3; 16])),
            ("list", long),
        ]);
        assert_eq!(Value::decode(&v.encode()).unwrap(), v);
    }

    #[test]
    fn resolves_back_references() {
        // ["ab", <ref 0>]
        let v = Value::decode(b"\xd2\x42ab\xa0").unwrap();
        assert_eq!(v, Value::List(vec!["ab".into(), "ab".into()]));
    }

    #[test]
    fn malformed_input_is_an_error() {
        for bad in [
            &b""[..],
            b"\x42a",
            b"\xa0",
            b"\xff",
            b"\x94\xff\xff\xff\xff\xff\xff\xff\xff",
            b"\xdf\x09",
        ] {
            assert!(Value::decode(bad).is_err(), "{bad:x?}");
        }
        assert!(Value::decode(&[0xd1; 1000]).is_err());
    }
}
