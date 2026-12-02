use crate::config::storage::user_directory;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::{fs, io};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Keys {
    pub debug_rif_keyset: Keyset,
    pub fake_keyset: Keyset,
    pub pkg_derived_key3_keyset: Keyset,
    pub trophy_key_set: TrophyKeySet,
    pub hmac_key: String,
}

impl Keys {
    pub fn load() -> Self {
        Self::try_load().unwrap_or_else(|error| {
            eprintln!("Failed to load configuration: {error}");
            Self::default()
        })
    }

    pub fn try_load() -> io::Result<Self> {
        let path = user_directory()?.join("keys.json");
        serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
    }

    pub fn save(&self) -> io::Result<()> {
        let directory = user_directory()?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        serde_json::to_writer_pretty(&mut file, self).map_err(io::Error::other)?;
        file.write_all(b"\n")?;
        file.persist(directory.join("keys.json"))?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Keyset {
    pub coefficient: String,
    pub exponent1: String,
    pub exponent2: String,
    pub modulus: String,
    pub prime1: String,
    pub prime2: String,
    pub private_exponent: String,
    pub public_exponent: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TrophyKeySet {
    pub release_trophy_key: String,
}
