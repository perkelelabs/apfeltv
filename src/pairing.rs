//! HomeKit pair-setup and pair-verify messages, independent of how they are transported.

use crate::crypto::{SrpClient, hkdf_sha512, label_nonce, open, random, seal};
use crate::opack::Value;
use crate::tlv8::{self, Tlv};
use crate::{Error, Result};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use x25519_dalek::{PublicKey, StaticSecret};

/// Long-term keys from a completed pairing.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub client_id: String,
    pub client_secret: [u8; 32],
    pub device_id: Vec<u8>,
    pub device_public: [u8; 32],
}

fn key32(bytes: &[u8]) -> Result<[u8; 32]> {
    bytes
        .try_into()
        .map_err(|_| Error::new("unexpected key length from the receiver"))
}

/// Decode a pairing reply and turn a receiver-side error into an `Err`.
pub fn reply(data: &[u8]) -> Result<Tlv> {
    let tlv = Tlv::decode(data)?;
    match tlv.get(tlv8::ERROR) {
        None => Ok(tlv),
        Some([2]) => Err(Error::new("wrong code")),
        Some([3]) => Err(Error::new("too many attempts, wait a moment")),
        Some([4]) => Err(Error::new("the receiver has too many paired remotes")),
        Some(code) => Err(Error::new(format!(
            "the receiver refused pairing ({code:x?})"
        ))),
    }
}

fn verify(public: &[u8; 32], message: &[u8], signature: &[u8]) -> Result<()> {
    let bad = |_| Error::new("the receiver's identity could not be verified");
    let signature = Signature::from_slice(signature).map_err(bad)?;
    VerifyingKey::from_bytes(public)
        .and_then(|key| key.verify_strict(message, &signature))
        .map_err(bad)
}

pub fn setup_m1() -> Vec<u8> {
    tlv8::encode(&[(tlv8::METHOD, &[0]), (tlv8::STATE, &[1])])
}

pub struct PairSetup {
    srp: SrpClient,
    signing: SigningKey,
    client_id: String,
}

impl PairSetup {
    /// Process M2 with the code from the screen. Returns M3.
    pub fn m3(m2: &Tlv, pin: &str) -> Result<(Self, Vec<u8>)> {
        let srp = SrpClient::new(
            pin,
            m2.require(tlv8::SALT)?,
            m2.require(tlv8::PUBLIC_KEY)?,
            &random()?,
        )?;
        let m3 = tlv8::encode(&[
            (tlv8::STATE, &[3]),
            (tlv8::PUBLIC_KEY, &srp.public_key),
            (tlv8::PROOF, &srp.proof),
        ]);
        let setup = Self {
            srp,
            signing: SigningKey::from_bytes(&random()?),
            client_id: uuid()?,
        };
        Ok((setup, m3))
    }

    fn session_key(&self) -> [u8; 32] {
        hkdf_sha512(
            "Pair-Setup-Encrypt-Salt",
            "Pair-Setup-Encrypt-Info",
            &self.srp.session_key,
        )
    }

    pub fn m5(&self, m4: &Tlv, name: &str) -> Result<Vec<u8>> {
        self.srp.verify_server(m4.require(tlv8::PROOF)?)?;
        let public = self.signing.verifying_key().to_bytes();
        let binding = hkdf_sha512(
            "Pair-Setup-Controller-Sign-Salt",
            "Pair-Setup-Controller-Sign-Info",
            &self.srp.session_key,
        );
        let signature = self
            .signing
            .sign(&[&binding[..], self.client_id.as_bytes(), &public].concat());
        let inner = tlv8::encode(&[
            (tlv8::IDENTIFIER, self.client_id.as_bytes()),
            (tlv8::PUBLIC_KEY, &public),
            (tlv8::SIGNATURE, &signature.to_bytes()),
            (tlv8::NAME, &Value::dict([("name", name.into())]).encode()),
        ]);
        let sealed = seal(&self.session_key(), &label_nonce(b"PS-Msg05"), b"", &inner);
        Ok(tlv8::encode(&[
            (tlv8::STATE, &[5]),
            (tlv8::ENCRYPTED_DATA, &sealed),
        ]))
    }

    pub fn finish(self, m6: &Tlv) -> Result<Credentials> {
        let inner = Tlv::decode(&open(
            &self.session_key(),
            &label_nonce(b"PS-Msg06"),
            b"",
            m6.require(tlv8::ENCRYPTED_DATA)?,
        )?)?;
        let device_id = inner.require(tlv8::IDENTIFIER)?.to_vec();
        let device_public = key32(inner.require(tlv8::PUBLIC_KEY)?)?;
        let binding = hkdf_sha512(
            "Pair-Setup-Accessory-Sign-Salt",
            "Pair-Setup-Accessory-Sign-Info",
            &self.srp.session_key,
        );
        verify(
            &device_public,
            &[&binding[..], &device_id, &device_public].concat(),
            inner.require(tlv8::SIGNATURE)?,
        )?;
        Ok(Credentials {
            client_id: self.client_id,
            client_secret: self.signing.to_bytes(),
            device_id,
            device_public,
        })
    }
}

pub struct PairVerify {
    secret: StaticSecret,
    public: [u8; 32],
}

/// Session keys, named from our point of view.
pub struct SessionKeys {
    pub send: [u8; 32],
    pub receive: [u8; 32],
}

impl PairVerify {
    pub fn new() -> Result<Self> {
        let secret = StaticSecret::from(random::<32>()?);
        let public = PublicKey::from(&secret).to_bytes();
        Ok(Self { secret, public })
    }

    pub fn m1(&self) -> Vec<u8> {
        tlv8::encode(&[(tlv8::STATE, &[1]), (tlv8::PUBLIC_KEY, &self.public)])
    }

    pub fn m3(self, m2: &Tlv, credentials: &Credentials) -> Result<(SessionKeys, Vec<u8>)> {
        let device_session = key32(m2.require(tlv8::PUBLIC_KEY)?)?;
        let shared = self.secret.diffie_hellman(&PublicKey::from(device_session));
        let key = hkdf_sha512(
            "Pair-Verify-Encrypt-Salt",
            "Pair-Verify-Encrypt-Info",
            shared.as_bytes(),
        );
        let inner = Tlv::decode(&open(
            &key,
            &label_nonce(b"PV-Msg02"),
            b"",
            m2.require(tlv8::ENCRYPTED_DATA)?,
        )?)?;
        let device_id = inner.require(tlv8::IDENTIFIER)?;
        if device_id != credentials.device_id {
            return Err(Error::NeedsPairing);
        }
        verify(
            &credentials.device_public,
            &[&device_session[..], device_id, &self.public].concat(),
            inner.require(tlv8::SIGNATURE)?,
        )?;

        let id = credentials.client_id.as_bytes();
        let signature = SigningKey::from_bytes(&credentials.client_secret)
            .sign(&[&self.public[..], id, &device_session].concat());
        let answer = tlv8::encode(&[
            (tlv8::IDENTIFIER, id),
            (tlv8::SIGNATURE, &signature.to_bytes()),
        ]);
        let m3 = tlv8::encode(&[
            (tlv8::STATE, &[3]),
            (
                tlv8::ENCRYPTED_DATA,
                &seal(&key, &label_nonce(b"PV-Msg03"), b"", &answer),
            ),
        ]);
        let keys = SessionKeys {
            send: hkdf_sha512("", "ClientEncrypt-main", shared.as_bytes()),
            receive: hkdf_sha512("", "ServerEncrypt-main", shared.as_bytes()),
        };
        Ok((keys, m3))
    }
}

fn uuid() -> Result<String> {
    let mut b = random::<16>()?;
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiver_errors_are_reported() {
        let err = reply(&tlv8::encode(&[(tlv8::STATE, &[4]), (tlv8::ERROR, &[2])])).unwrap_err();
        assert_eq!(err, Error::new("wrong code"));
        assert!(reply(&tlv8::encode(&[(tlv8::STATE, &[4])])).is_ok());
    }

    #[test]
    fn uuid_has_version_and_variant() {
        let id = uuid().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert!("89ab".contains(&id[19..20]));
    }
}
