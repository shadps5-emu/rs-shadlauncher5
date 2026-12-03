// SPDX-FileCopyrightText: Copyright 2026 shadLauncher5 Project
// SPDX-License-Identifier: GPL-2.0-or-later
// Default-passcode finalized images, as supported by shadLauncher5 (GPL-2.0-or-later).
use super::invalid;
use aes::{
    Aes128,
    cipher::{Block, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit},
};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use sha3::{Digest, Sha3_256};
use std::io;

fn hash(data: &[u8], use_sha3: bool) -> [u8; 32] {
    if use_sha3 {
        Sha3_256::digest(data).into()
    } else {
        Sha256::digest(data).into()
    }
}
fn mac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}
fn default_passcode(cid: &[u8], slot: u32, sha3: bool) -> [u8; 32] {
    let mut padded = [0; 48];
    padded[..cid.len()].copy_from_slice(cid);
    let mut input = [b'0'; 96];
    input[..32].copy_from_slice(&hash(&slot.to_be_bytes(), sha3));
    input[32..64].copy_from_slice(&hash(&padded, sha3));
    hash(&input, sha3)
}
pub(super) fn decode_entry(bytes: &mut [u8], cid: &[u8], record: &[u8], slot: u32) {
    let mut input = [0; 64];
    input[..24].copy_from_slice(&record[..24]);
    input[32..].copy_from_slice(&default_passcode(cid, slot, true));
    let digest = hash(&input, true);
    let cipher = Aes128::new_from_slice(&digest[16..]).unwrap();
    let mut previous: [u8; 16] = digest[..16].try_into().unwrap();
    for block in bytes.chunks_exact_mut(16) {
        let ciphertext: [u8; 16] = (&*block).try_into().unwrap();
        let mut plain = Block::<Aes128>::from(ciphertext);
        cipher.decrypt_block(&mut plain);
        for ((out, x), y) in block.iter_mut().zip(plain).zip(previous) {
            *out = x ^ y
        }
        previous = ciphertext;
    }
}
pub(super) struct BlockEncoding(Option<(Aes128, Aes128, [u8; 32])>);
impl BlockEncoding {
    pub fn detect(raw: &[u8], sector: u64, expected: &[u8], cid: &[u8], seed: &[u8]) -> io::Result<Self> {
        if hash(raw, true) == expected {
            return Ok(Self(None));
        }
        for sha3 in [true, false] {
            let derived = default_passcode(cid, 1, sha3);
            for base in [mac(&derived, seed), derived] {
                let mut msg = [0; 20];
                msg[0] = 1;
                msg[4..].copy_from_slice(seed);
                let keys = mac(&base, &msg);
                msg[0] = 2;
                let candidate = Self(Some((
                    Aes128::new_from_slice(&keys[16..]).unwrap(),
                    Aes128::new_from_slice(&keys[..16]).unwrap(),
                    mac(&base, &msg),
                )));
                if candidate.decode(raw.to_vec(), sector, expected).is_ok() {
                    return Ok(candidate);
                }
            }
        }
        Err(invalid("The package uses an unsupported encryption scheme or its inode table is damaged"))
    }
    pub fn decode(&self, raw: Vec<u8>, sector: u64, expected: &[u8]) -> io::Result<Vec<u8>> {
        if let Some((data, tweak, sign)) = &self.0 {
            for number in [sector, sector | 1 << 47] {
                let mut bytes = raw.clone();
                let mut iv = Block::<Aes128>::from((number as u128).to_le_bytes());
                tweak.encrypt_block(&mut iv);
                let mut mask = u128::from_le_bytes(iv.into());
                for b in bytes.chunks_exact_mut(16) {
                    let mut x = Block::<Aes128>::from(
                        (u128::from_le_bytes((&*b).try_into().unwrap()) ^ mask).to_le_bytes(),
                    );
                    data.decrypt_block(&mut x);
                    b.copy_from_slice(&(u128::from_le_bytes(x.into()) ^ mask).to_le_bytes());
                    mask = (mask << 1) ^ ((mask >> 127) * 0x87);
                }
                if hash(&bytes, true) == expected || mac(sign, &bytes) == expected {
                    return Ok(bytes);
                }
            }
        } else if hash(&raw, true) == expected {
            return Ok(raw);
        }
        Err(invalid(format!("Filesystem block {sector} failed verification")))
    }
}
