//! Signed owner session tokens.
//!
//! `domain::session` decides whether a session is active; this module
//! makes a session presentable over HTTP without a session table. A
//! token is `v1.<issued_at>.<last_seen_at>.<hmac-sha256 hex>` keyed by
//! the configured owner token, so only someone who already proved
//! ownership can mint one, and any edit to the timestamps breaks the
//! signature. Verification is constant-time and the session rules
//! (lifetime, idle, clock skew) still judge the result — a valid
//! signature on an expired session proves nothing.

use crate::domain::owner::{MIN_TOKEN_LEN, constant_time_eq};
use crate::domain::session::{OwnerSession, proves_owner};

const VERSION: &str = "v1";

/// Mint a session token for a freshly proven owner. Returns `None`
/// when no usable owner token is configured: an unconfigured server
/// must never issue proof of ownership.
pub fn issue(configured_token: Option<&str>, now: i64) -> Option<String> {
    let key = usable_key(configured_token)?;
    Some(sign(key, OwnerSession { issued_at: now, last_seen_at: now }))
}

/// Verify a presented token and return the session it carries, but
/// only while that session is active at `now`.
pub fn verify(
    configured_token: Option<&str>,
    presented: Option<&str>,
    now: i64,
) -> Option<OwnerSession> {
    let key = usable_key(configured_token)?;
    let session = parse_and_check(key, presented?)?;
    proves_owner(Some(session), now).then_some(session)
}

/// Exchange a still-active session for one with a fresh idle clock.
/// The original issue time is kept, so refreshing can never extend
/// the hard lifetime.
pub fn refresh(
    configured_token: Option<&str>,
    presented: Option<&str>,
    now: i64,
) -> Option<String> {
    let key = usable_key(configured_token)?;
    let session = verify(configured_token, presented, now)?;
    Some(sign(
        key,
        OwnerSession { issued_at: session.issued_at, last_seen_at: now },
    ))
}

fn usable_key(configured_token: Option<&str>) -> Option<&[u8]> {
    let token = configured_token?;
    (token.len() >= MIN_TOKEN_LEN).then_some(token.as_bytes())
}

fn sign(key: &[u8], session: OwnerSession) -> String {
    let payload = format!("{VERSION}.{}.{}", session.issued_at, session.last_seen_at);
    let mac = hmac_sha256(key, payload.as_bytes());
    format!("{payload}.{}", hex_encode(&mac))
}

fn parse_and_check(key: &[u8], presented: &str) -> Option<OwnerSession> {
    let mut parts = presented.split('.');
    if parts.next()? != VERSION {
        return None;
    }
    let issued_at: i64 = parts.next()?.parse().ok()?;
    let last_seen_at: i64 = parts.next()?.parse().ok()?;
    let presented_mac = hex_decode(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    let payload = format!("{VERSION}.{issued_at}.{last_seen_at}");
    let expected_mac = hmac_sha256(key, payload.as_bytes());
    constant_time_eq(&expected_mac, &presented_mac)
        .then_some(OwnerSession { issued_at, last_seen_at })
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap());
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap());
    }
    out
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let high = char::from(pair[0]).to_digit(16)?;
        let low = char::from(pair[1]).to_digit(16)?;
        out.push(((high << 4) | low) as u8);
    }
    Some(out)
}

/// HMAC-SHA-256 (RFC 2104) over the hand-written SHA-256 below; the
/// app takes no crypto dependency for one MAC.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&sha256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + message.len());
    inner.extend(block.iter().map(|byte| byte ^ 0x36));
    inner.extend_from_slice(message);
    let inner_hash = sha256(&inner);
    let mut outer = Vec::with_capacity(64 + 32);
    outer.extend(block.iter().map(|byte| byte ^ 0x5c));
    outer.extend_from_slice(&inner_hash);
    sha256(&outer)
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1,
    0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
    0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 (FIPS 180-4).
pub fn sha256(message: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
        0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (message.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(message.len() + 72);
    padded.extend_from_slice(message);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18)
                ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19)
                ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) = (
            state[0], state[1], state[2], state[3], state[4], state[5],
            state[6], state[7],
        );
        for i in 0..64 {
            let sum1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(sum1)
                .wrapping_add(choose)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let sum0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = sum0.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut out = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::session::{IDLE_TIMEOUT_SECS, SESSION_LIFETIME_SECS};

    const TOKEN: &str = "0123456789abcdef-owner";

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            hex_encode(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex_encode(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56-byte message: padding spills into a second block.
        assert_eq!(
            hex_encode(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn hmac_sha256_rfc4231_vector() {
        let key = [0x0bu8; 20];
        assert_eq!(
            hex_encode(&hmac_sha256(&key, b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn issue_and_verify_round_trip() {
        let token = issue(Some(TOKEN), 1_000).unwrap();
        assert!(token.starts_with("v1.1000.1000."));
        let session = verify(Some(TOKEN), Some(&token), 1_500).unwrap();
        assert_eq!(session.issued_at, 1_000);
        assert_eq!(session.last_seen_at, 1_000);
    }

    #[test]
    fn unconfigured_or_short_token_issues_and_verifies_nothing() {
        assert!(issue(None, 1_000).is_none());
        assert!(issue(Some("tiny"), 1_000).is_none());
        let token = issue(Some(TOKEN), 1_000).unwrap();
        assert!(verify(None, Some(&token), 1_000).is_none());
        assert!(verify(Some("tiny"), Some(&token), 1_000).is_none());
        assert!(verify(Some(TOKEN), None, 1_000).is_none());
    }

    #[test]
    fn tampered_or_foreign_tokens_fail() {
        let token = issue(Some(TOKEN), 1_000).unwrap();
        // Editing the idle clock breaks the signature.
        let edited = token.replacen("v1.1000.1000.", "v1.1000.9999.", 1);
        assert!(verify(Some(TOKEN), Some(&edited), 1_000).is_none());
        // A token minted under another owner token proves nothing here.
        let foreign = issue(Some("fedcba9876543210-owner"), 1_000).unwrap();
        assert!(verify(Some(TOKEN), Some(&foreign), 1_000).is_none());
        for junk in ["", "v1", "v2.1000.1000.00", "v1.x.1000.00", "v1.1000.1000.zz"] {
            assert!(verify(Some(TOKEN), Some(junk), 1_000).is_none(), "{junk}");
        }
    }

    #[test]
    fn expiry_and_idle_still_judge_signed_sessions() {
        let token = issue(Some(TOKEN), 1_000).unwrap();
        assert!(verify(Some(TOKEN), Some(&token), 1_000 + IDLE_TIMEOUT_SECS).is_some());
        assert!(verify(Some(TOKEN), Some(&token), 1_001 + IDLE_TIMEOUT_SECS).is_none());
        // Refresh keeps the issue time: the hard lifetime still ends it.
        let refreshed = refresh(Some(TOKEN), Some(&token), 2_000).unwrap();
        assert!(refreshed.starts_with("v1.1000.2000."));
        assert!(verify(Some(TOKEN), Some(&refreshed), 2_500).is_some());
        assert!(
            verify(Some(TOKEN), Some(&refreshed), 1_000 + SESSION_LIFETIME_SECS)
                .is_none()
        );
        assert!(refresh(Some(TOKEN), Some(&token), 1_001 + IDLE_TIMEOUT_SECS).is_none());
    }
}
