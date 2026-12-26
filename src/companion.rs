//! Companion protocol client: framing, pairing, encrypted session, and remote buttons.

use crate::crypto::{open, random, seal};
use crate::opack::Value;
use crate::pairing::{self, Credentials, PairSetup, PairVerify, SessionKeys};
use crate::tlv8::Tlv;
use crate::{Error, Result};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const HOLD_TIME: Duration = Duration::from_secs(1);
const MAX_FRAME: usize = 4 << 20;
const TAG_LEN: usize = 16;
const CLIENT_NAME: &str = "ApfelTV";

const PS_START: u8 = 3;
const PS_NEXT: u8 = 4;
const PV_START: u8 = 5;
const PV_NEXT: u8 = 6;
const E_OPACK: u8 = 8;

const EVENT: u64 = 1;
const REQUEST: u64 = 2;
const RESPONSE: u64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up = 1,
    Down = 2,
    Left = 3,
    Right = 4,
    Menu = 5,
    Select = 6,
    Home = 7,
    VolumeUp = 8,
    VolumeDown = 9,
    Sleep = 12,
    Wake = 13,
    PlayPause = 14,
}

impl Key {
    pub const NAMES: [(&str, Key); 12] = [
        ("up", Key::Up),
        ("down", Key::Down),
        ("left", Key::Left),
        ("right", Key::Right),
        ("menu", Key::Menu),
        ("select", Key::Select),
        ("home", Key::Home),
        ("volume_up", Key::VolumeUp),
        ("volume_down", Key::VolumeDown),
        ("sleep", Key::Sleep),
        ("wake", Key::Wake),
        ("play_pause", Key::PlayPause),
    ];

    pub fn parse(name: &str) -> Option<Key> {
        Self::NAMES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, k)| *k)
    }
}

struct Cipher {
    keys: SessionKeys,
    sent: u64,
    received: u64,
}

fn counter_nonce(counter: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[..8].copy_from_slice(&counter.to_le_bytes());
    nonce
}

struct Link {
    stream: TcpStream,
    cipher: Option<Cipher>,
}

impl Link {
    fn connect(addr: SocketAddr) -> Result<Self> {
        let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(REPLY_TIMEOUT))?;
        Ok(Self {
            stream,
            cipher: None,
        })
    }

    fn send(&mut self, kind: u8, body: &Value) -> Result<()> {
        let mut payload = body.encode();
        let tag = if self.cipher.is_some() { TAG_LEN } else { 0 };
        let len = (payload.len() + tag) as u32;
        let mut frame = len.to_be_bytes();
        frame[0] = kind;
        if let Some(c) = &mut self.cipher {
            payload = seal(&c.keys.send, &counter_nonce(c.sent), &frame, &payload);
            c.sent += 1;
        }
        let mut out = frame.to_vec();
        out.extend_from_slice(&payload);
        self.stream.write_all(&out)?;
        Ok(())
    }

    fn receive(&mut self, deadline: Instant) -> Result<(u8, Vec<u8>)> {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| Error::new("the receiver did not answer"))?;
        self.stream.set_read_timeout(Some(left))?;
        let mut header = [0u8; 4];
        self.stream.read_exact(&mut header)?;
        let len = u32::from_be_bytes([0, header[1], header[2], header[3]]) as usize;
        if len > MAX_FRAME {
            return Err(Error::new("oversized frame from the receiver"));
        }
        let mut payload = vec![0u8; len];
        self.stream.read_exact(&mut payload)?;
        if let Some(c) = &mut self.cipher
            && !payload.is_empty()
        {
            payload = open(
                &c.keys.receive,
                &counter_nonce(c.received),
                &header,
                &payload,
            )?;
            c.received += 1;
        }
        Ok((header[0], payload))
    }

    /// Send one pairing message and return the TLV8 of the answer.
    fn exchange_auth(&mut self, kind: u8, tlv: Vec<u8>, extra: (&str, u64)) -> Result<Tlv> {
        let body = Value::dict([("_pd", Value::Bytes(tlv)), (extra.0, extra.1.into())]);
        self.send(kind, &body)?;
        let answer = if kind <= PS_NEXT { PS_NEXT } else { PV_NEXT };
        let deadline = Instant::now() + REPLY_TIMEOUT;
        loop {
            let (kind, payload) = self.receive(deadline)?;
            if kind != answer {
                continue;
            }
            let body = Value::decode(&payload)?;
            let data = body
                .get("_pd")
                .and_then(Value::as_bytes)
                .ok_or_else(|| Error::new("pairing reply has no data"))?;
            return pairing::reply(data);
        }
    }
}

/// A pairing in progress: the receiver is showing its code.
pub struct PendingPairing {
    link: Link,
    m2: Tlv,
}

impl PendingPairing {
    pub fn start(addr: SocketAddr) -> Result<Self> {
        let mut link = Link::connect(addr)?;
        let m2 = link.exchange_auth(PS_START, pairing::setup_m1(), ("_pwTy", 1))?;
        Ok(Self { link, m2 })
    }

    pub fn finish(mut self, pin: &str) -> Result<Credentials> {
        let (setup, m3) = PairSetup::m3(&self.m2, pin)?;
        let m4 = self.link.exchange_auth(PS_NEXT, m3, ("_pwTy", 1))?;
        let m5 = setup.m5(&m4, CLIENT_NAME)?;
        let m6 = self.link.exchange_auth(PS_NEXT, m5, ("_pwTy", 1))?;
        setup.finish(&m6)
    }
}

/// An authenticated remote control session.
pub struct Session {
    link: Link,
    next_id: u64,
}

impl Session {
    pub fn open(addr: SocketAddr, credentials: &Credentials) -> Result<Self> {
        let mut link = Link::connect(addr)?;
        let verify = PairVerify::new()?;
        let m2 = link
            .exchange_auth(PV_START, verify.m1(), ("_auTy", 4))
            .map_err(|_| Error::NeedsPairing)?;
        let (keys, m3) = verify.m3(&m2, credentials)?;
        // An error here means the receiver has forgotten us.
        link.exchange_auth(PV_NEXT, m3, ("_auTy", 4))
            .map_err(|_| Error::NeedsPairing)?;
        link.cipher = Some(Cipher {
            keys,
            sent: 0,
            received: 0,
        });

        let mut session = Self {
            link,
            next_id: u16::from_le_bytes(random()?) as u64,
        };
        session.start(&credentials.client_id)?;
        Ok(session)
    }

    fn start(&mut self, client_id: &str) -> Result<()> {
        // Stable per pairing, and says nothing about this computer.
        let short_id = client_id.replace('-', "")[..12].to_owned();
        self.request(
            "_systemInfo",
            Value::dict([
                ("_bf", 0.into()),
                ("_cf", 512.into()),
                ("_clFl", 128.into()),
                ("_i", short_id.as_str().into()),
                ("_idsID", Value::Bytes(client_id.as_bytes().to_vec())),
                ("_pubID", short_id.as_str().into()),
                ("_sf", 256.into()),
                ("_sv", "170.18".into()),
                ("model", "iPhone14,3".into()),
                ("name", CLIENT_NAME.into()),
            ]),
        )?;
        self.request(
            "_touchStart",
            Value::dict([
                ("_height", Value::Float(1000.0)),
                ("_tFl", 0.into()),
                ("_width", Value::Float(1000.0)),
            ]),
        )?;
        let id = u32::from_le_bytes(random()?) as u64;
        self.request(
            "_sessionStart",
            Value::dict([
                ("_srvT", "com.apple.tvremoteservices".into()),
                ("_sid", id.into()),
            ]),
        )?;
        Ok(())
    }

    fn request(&mut self, name: &str, content: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.link.send(
            E_OPACK,
            &Value::dict([
                ("_i", name.into()),
                ("_t", REQUEST.into()),
                ("_c", content),
                ("_x", id.into()),
            ]),
        )?;
        let deadline = Instant::now() + REPLY_TIMEOUT;
        loop {
            let (kind, payload) = self.link.receive(deadline)?;
            if kind != E_OPACK {
                continue;
            }
            let body = Value::decode(&payload)?;
            let field = |key| body.get(key).and_then(Value::as_u64);
            if field("_t") == Some(EVENT)
                || field("_t") != Some(RESPONSE)
                || field("_x") != Some(id)
            {
                continue;
            }
            if let Some(message) = body.get("_em") {
                let text = message.as_str().unwrap_or("unknown error");
                return Err(Error::new(format!("{name}: {text}")));
            }
            return Ok(body.get("_c").cloned().unwrap_or(Value::Null));
        }
    }

    pub fn press(&mut self, key: Key, hold: bool) -> Result<()> {
        self.button(key, 1)?;
        if hold {
            std::thread::sleep(HOLD_TIME);
        }
        self.button(key, 2)
    }

    fn button(&mut self, key: Key, state: u64) -> Result<()> {
        self.request(
            "_hidC",
            Value::dict([("_hBtS", state.into()), ("_hidC", (key as u64).into())]),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_are_unique_and_parse() {
        for (name, key) in Key::NAMES {
            assert_eq!(Key::parse(name), Some(key));
        }
        assert_eq!(Key::parse("nope"), None);
    }

    #[test]
    fn nonce_is_a_little_endian_counter() {
        assert_eq!(counter_nonce(0x0102), [2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
}
