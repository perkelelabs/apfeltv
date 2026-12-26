//! TLV8, the tag/length/value encoding of HomeKit pairing messages.

use crate::{Error, Result};

pub const METHOD: u8 = 0x00;
pub const IDENTIFIER: u8 = 0x01;
pub const SALT: u8 = 0x02;
pub const PUBLIC_KEY: u8 = 0x03;
pub const PROOF: u8 = 0x04;
pub const ENCRYPTED_DATA: u8 = 0x05;
pub const STATE: u8 = 0x06;
pub const ERROR: u8 = 0x07;
pub const SIGNATURE: u8 = 0x0a;
pub const NAME: u8 = 0x11;

pub fn encode(items: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (tag, value) in items {
        // Values over 255 bytes are split into consecutive items with the same tag.
        for chunk in value.chunks(255) {
            out.push(*tag);
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
        }
    }
    out
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tlv(Vec<(u8, Vec<u8>)>);

impl Tlv {
    pub fn decode(mut data: &[u8]) -> Result<Self> {
        let mut items: Vec<(u8, Vec<u8>)> = Vec::new();
        while let [tag, len, rest @ ..] = data {
            let (value, tail) = rest
                .split_at_checked(*len as usize)
                .ok_or_else(|| Error::new("truncated TLV8 value"))?;
            match items.iter_mut().find(|(t, _)| t == tag) {
                Some((_, existing)) => existing.extend_from_slice(value),
                None => items.push((*tag, value.to_vec())),
            }
            data = tail;
        }
        if data.is_empty() {
            Ok(Self(items))
        } else {
            Err(Error::new("truncated TLV8 header"))
        }
    }

    pub fn get(&self, tag: u8) -> Option<&[u8]> {
        self.0.iter().find(|(t, _)| *t == tag).map(|(_, v)| &v[..])
    }

    pub fn require(&self, tag: u8) -> Result<&[u8]> {
        self.get(tag)
            .ok_or_else(|| Error::new(format!("pairing reply lacks field {tag:#04x}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_values_round_trip_in_chunks() {
        let long = vec![7u8; 384];
        let data = encode(&[(STATE, &[3]), (PUBLIC_KEY, &long)]);
        assert_eq!(data.len(), 3 + 2 + 255 + 2 + 129);
        let tlv = Tlv::decode(&data).unwrap();
        assert_eq!(tlv.get(STATE), Some(&[3u8][..]));
        assert_eq!(tlv.get(PUBLIC_KEY), Some(&long[..]));
        assert_eq!(tlv.get(PROOF), None);
    }

    #[test]
    fn truncated_input_is_an_error() {
        assert!(Tlv::decode(&[1]).is_err());
        assert!(Tlv::decode(&[1, 5, 0]).is_err());
    }
}
