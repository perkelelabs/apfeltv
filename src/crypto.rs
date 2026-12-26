//! Primitives shared by pairing and the encrypted session.

use crate::{Error, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use num_bigint::BigUint;
use sha2::{Digest, Sha512};
use std::io::Read;

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0u8; N];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    Ok(buf)
}

pub fn hkdf_sha512(salt: &str, info: &str, secret: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    Hkdf::<Sha512>::new(Some(salt.as_bytes()), secret)
        .expand(info.as_bytes(), &mut key)
        .expect("32 bytes is a valid HKDF-SHA512 length");
    key
}

pub fn seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], msg: &[u8]) -> Vec<u8> {
    ChaCha20Poly1305::new(key.into())
        .encrypt(Nonce::from_slice(nonce), Payload { msg, aad })
        .expect("ChaCha20-Poly1305 only fails on absurdly long input")
}

pub fn open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], msg: &[u8]) -> Result<Vec<u8>> {
    ChaCha20Poly1305::new(key.into())
        .decrypt(Nonce::from_slice(nonce), Payload { msg, aad })
        .map_err(|_| Error::new("could not decrypt data from the receiver"))
}

/// Pairing messages use an eight character label, left padded to the nonce size.
pub fn label_nonce(label: &[u8; 8]) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(label);
    nonce
}

fn sha512(parts: &[&[u8]]) -> [u8; 64] {
    let mut hash = Sha512::new();
    parts.iter().for_each(|p| hash.update(p));
    hash.finalize().into()
}

/// The 3072-bit group of RFC 5054.
const SRP_N: &[u8] = b"FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
    020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437\
    4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
    EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05\
    98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB\
    9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B\
    E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718\
    3995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D04507A33\
    A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7\
    ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864\
    D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E2\
    08E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF";
const SRP_USER: &[u8] = b"Pair-Setup";
const SRP_LEN: usize = 384;

/// Client side of the SRP-6a exchange used by HomeKit pairing.
pub struct SrpClient {
    pub public_key: Vec<u8>,
    pub proof: [u8; 64],
    pub session_key: [u8; 64],
    expected_server_proof: [u8; 64],
}

fn padded(n: &BigUint) -> Vec<u8> {
    let bytes = n.to_bytes_be();
    let mut out = vec![0u8; SRP_LEN.saturating_sub(bytes.len())];
    out.extend_from_slice(&bytes);
    out
}

impl SrpClient {
    pub fn new(pin: &str, salt: &[u8], server_public: &[u8], secret: &[u8; 32]) -> Result<Self> {
        let n = BigUint::parse_bytes(SRP_N, 16).expect("valid constant");
        let g = BigUint::from(5u8);
        let zero = BigUint::ZERO;
        let b_pub = BigUint::from_bytes_be(server_public);
        // A multiple of N would force a known shared secret.
        if b_pub == zero || b_pub >= n {
            return Err(Error::new("invalid public key from the receiver"));
        }
        let int = |hash: [u8; 64]| BigUint::from_bytes_be(&hash);

        let a = BigUint::from_bytes_be(secret);
        let a_pub = g.modpow(&a, &n);
        let x = int(sha512(&[salt, &sha512(&[SRP_USER, b":", pin.as_bytes()])]));
        let k = int(sha512(&[&padded(&n), &padded(&g)]));
        let u = int(sha512(&[&padded(&a_pub), &padded(&b_pub)]));
        // S = (B - k * g^x) ^ (a + u * x)
        let base = (&b_pub + &n - (k * g.modpow(&x, &n)) % &n) % &n;
        let s = base.modpow(&(a + u * x), &n);

        // Proofs hash the minimal big-endian form; only k and u use padded values.
        let session_key = sha512(&[&s.to_bytes_be()]);
        let (hn, hg) = (sha512(&[&n.to_bytes_be()]), sha512(&[&[5]]));
        let mut group = [0u8; 64];
        for (out, (x, y)) in group.iter_mut().zip(hn.iter().zip(hg)) {
            *out = x ^ y;
        }
        let a_bytes = a_pub.to_bytes_be();
        let proof = sha512(&[
            &group,
            &sha512(&[SRP_USER]),
            salt,
            &a_bytes,
            &b_pub.to_bytes_be(),
            &session_key,
        ]);
        Ok(Self {
            public_key: padded(&a_pub),
            expected_server_proof: sha512(&[&a_bytes, &proof, &session_key]),
            proof,
            session_key,
        })
    }

    pub fn verify_server(&self, proof: &[u8]) -> Result<()> {
        if proof == self.expected_server_proof {
            Ok(())
        } else {
            Err(Error::new("the receiver could not prove it knows the code"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open_detect_tampering() {
        let (key, nonce) = ([1; 32], label_nonce(b"PS-Msg05"));
        let mut data = seal(&key, &nonce, b"hdr", b"hello");
        assert_eq!(open(&key, &nonce, b"hdr", &data).unwrap(), b"hello");
        assert!(open(&key, &nonce, b"other", &data).is_err());
        data[0] ^= 1;
        assert!(open(&key, &nonce, b"hdr", &data).is_err());
    }

    #[test]
    fn srp_agrees_with_an_independent_server_computation() {
        let n = BigUint::parse_bytes(SRP_N, 16).unwrap();
        let g = BigUint::from(5u8);
        let (salt, pin) = ([7u8; 16], "0042");
        let x = BigUint::from_bytes_be(&sha512(&[
            &salt,
            &sha512(&[SRP_USER, b":", pin.as_bytes()]),
        ]));
        let v = g.modpow(&x, &n);
        let k = BigUint::from_bytes_be(&sha512(&[&padded(&n), &padded(&g)]));
        let b = BigUint::from_bytes_be(&[0x55; 32]);
        let b_pub = (k * &v + g.modpow(&b, &n)) % &n;

        let client = SrpClient::new(pin, &salt, &padded(&b_pub), &[0x33; 32]).unwrap();
        let a_pub = BigUint::from_bytes_be(&client.public_key);
        let u = BigUint::from_bytes_be(&sha512(&[&padded(&a_pub), &padded(&b_pub)]));
        let s = (&a_pub * v.modpow(&u, &n)).modpow(&b, &n);
        let key = sha512(&[&s.to_bytes_be()]);
        assert_eq!(client.session_key, key);

        let server_proof = sha512(&[&a_pub.to_bytes_be(), &client.proof, &key]);
        assert!(client.verify_server(&server_proof).is_ok());
        assert!(client.verify_server(&[0; 64]).is_err());
    }

    #[test]
    fn srp_rejects_degenerate_server_keys() {
        let n = BigUint::parse_bytes(SRP_N, 16).unwrap();
        assert!(SrpClient::new("1", &[0; 16], &[0], &[1; 32]).is_err());
        assert!(SrpClient::new("1", &[0; 16], &n.to_bytes_be(), &[1; 32]).is_err());
    }
}
