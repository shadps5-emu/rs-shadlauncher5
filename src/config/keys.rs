use crate::config::storage::user_directory;
use serde::{Deserialize, Serialize};
use std::{fs, io};

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Keys {
    #[serde(rename = "DebugRifKeyset")]
    pub debug_rif_keyset: Keyset,
    #[serde(rename = "FakeKeyset")]
    pub fake_keyset: Keyset,
    #[serde(rename = "PkgDerivedKey3Keyset")]
    pub pkg_derived_key3_keyset: Keyset,
    #[serde(rename = "TrophyKeySet")]
    pub trophy_key_set: TrophyKeySet,
    #[serde(default, rename = "hmac")]
    pub hmac_key: String,
}

impl Keys {
    pub fn load() -> Self {
        let result = (|| -> io::Result<Self> {
            let path = user_directory()?.join("keys.json");
            serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
        })();

        result.unwrap_or_else(|error| {
            eprintln!("Failed to load configuration: {error}");
            Self::default()
        })
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Keyset {
    coefficient: String,
    exponent1: String,
    exponent2: String,
    modulus: String,
    prime1: String,
    prime2: String,
    private_exponent: String,
    public_exponent: String,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct TrophyKeySet {
    release_trophy_key: String,
}
