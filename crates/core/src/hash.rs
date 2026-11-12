// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: hash.rs
// Author: Ahmet Kiremitci
// Description: SHA-256 content hashes used for content-addressed storage

use std::fmt;
use std::fmt::Write as _;
use std::io::Read;
use std::str::FromStr;

use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};

/// Number of hexadecimal characters in a SHA-256 digest.
pub const HEX_LENGTH: usize = 64;

/// A lowercase hexadecimal SHA-256 digest.
///
/// The type is the canonical identity of stored content: snapshots are stored
/// once per hash and every reference points at the hash, never at a path.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentHash(String);

impl ContentHash {
    /// Length of a serialized hash in hexadecimal characters.
    pub const HEX_LENGTH: usize = HEX_LENGTH;

    /// Hashes an in-memory buffer.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(encode_hex(&Sha256::digest(bytes)))
    }

    /// Hashes everything readable from `reader` in fixed-size chunks so that
    /// large files never have to be buffered completely.
    pub fn from_reader(mut reader: impl Read) -> CoreResult<Self> {
        let mut hasher = Sha256::new();
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(Self(encode_hex(&hasher.finalize())))
    }

    /// Parses and validates a hexadecimal hash.
    ///
    /// Uppercase input is accepted and normalized to lowercase so that hashes
    /// from external tools compare equal.
    pub fn parse(value: &str) -> CoreResult<Self> {
        if value.len() != HEX_LENGTH {
            return Err(CoreError::invalid_input(format!(
                "content hash must be {HEX_LENGTH} hexadecimal characters, got {}",
                value.len()
            )));
        }
        if !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(CoreError::invalid_input(
                "content hash must contain hexadecimal characters only",
            ));
        }
        Ok(Self(value.to_ascii_lowercase()))
    }

    /// Returns the hash as a lowercase hexadecimal string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the shortest unambiguous prefix of the hash.
    ///
    /// Handy for logs and user interfaces; never use it as an identifier.
    pub fn short(&self, length: usize) -> &str {
        let end = length.min(self.0.len());
        &self.0[..end]
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing into a String cannot fail.
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContentHash({})", self.0)
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ContentHash {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for ContentHash {
    type Err = CoreError;

    fn from_str(value: &str) -> CoreResult<Self> {
        Self::parse(value)
    }
}

impl TryFrom<&str> for ContentHash {
    type Error = CoreError;

    fn try_from(value: &str) -> CoreResult<Self> {
        Self::parse(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn hashes_known_vectors() {
        assert_eq!(ContentHash::from_bytes(b"").as_str(), EMPTY_SHA256);
        assert_eq!(ContentHash::from_bytes(b"abc").as_str(), ABC_SHA256);
    }

    #[test]
    fn reader_hashing_matches_buffer_hashing() {
        let content = vec![7_u8; 300_000];
        let from_reader = ContentHash::from_reader(content.as_slice()).expect("hashable");
        assert_eq!(from_reader, ContentHash::from_bytes(&content));
    }

    #[test]
    fn parsing_accepts_uppercase_and_normalizes() {
        let hash = ContentHash::parse(&ABC_SHA256.to_ascii_uppercase()).expect("valid hash");
        assert_eq!(hash.as_str(), ABC_SHA256);
        assert_eq!(hash.to_string(), ABC_SHA256);
    }

    #[test]
    fn parsing_rejects_wrong_length_and_characters() {
        assert!(ContentHash::parse("abc").is_err());
        let invalid = format!("zz{}", &ABC_SHA256[2..]);
        assert!(ContentHash::parse(&invalid).is_err());
    }

    #[test]
    fn leading_zero_length_prefix_is_safe() {
        let hash = ContentHash::parse(ABC_SHA256).unwrap();
        assert_eq!(hash.short(0), "");
        assert_eq!(hash.short(8), "ba7816bf");
        assert_eq!(hash.short(999), ABC_SHA256);
    }
}
