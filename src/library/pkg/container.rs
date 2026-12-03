// SPDX-FileCopyrightText: Copyright 2026 shadLauncher5 Project
// SPDX-License-Identifier: GPL-2.0-or-later
// Package format based on shadLauncher5, GPL-2.0-or-later.
use super::{encoding, image, invalid, le, safe_name};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

fn entry_name(id: u32) -> Option<&'static str> {
    Some(match id {
        0x0001 => "digests",
        0x0010 => "entry_keys",
        0x0020 => "image_key",
        0x0080 => "general_digests",
        0x0100 => "metas",
        0x0200 => "entry_names",
        0x0400 => "license.dat",
        0x0401 => "license.info",
        0x0402 => "nptitle.dat",
        0x0403 => "npbind.dat",
        0x0404 => "selfinfo.dat",
        0x0407 => "target-deltainfo.dat",
        0x0408 => "origin-deltainfo.dat",
        0x040A => "imagedigs.dat",
        0x1000 => "param.sfo",
        0x1001 => "playgo-chunk.dat",
        0x1004 => "pronunciation.xml",
        0x1006 => "pic1.png",
        0x1005 => "pronunciation.sig",
        0x1007 => "pubtoolinfo.dat",
        0x1200 => "icon0.png",
        0x1220 => "pic0.png",
        0x1240 => "snd0.at9",
        0x1280 => "icon0.dds",
        0x12A0 => "pic0.dds",
        0x12C0 => "pic1.dds",
        0x2000 => "param.json",
        0x2010 => "playgo-hash-table.dat",
        0x2011 => "playgo-ficm.dat",
        0x2060 => "pic2.dds",
        _ => return None,
    })
}

pub(super) fn read_at(file: &mut File, offset: u64, size: usize) -> io::Result<Vec<u8>> {
    let file_size = file.metadata()?.len();
    if offset.checked_add(size as u64).is_none_or(|end| end > file_size) {
        return Err(invalid("Package data lies outside the file"));
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0; size];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn be(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes.try_into().expect("four-byte field"))
}
pub(super) struct Package {
    file: File,
    header: Vec<u8>,
    cnt: u64,
    metadata: Vec<u8>,
    pub title: String,
}
impl Package {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let header = read_at(&mut file, 0, 256)?;
        let cnt = match &header[..4] {
            b"\x7fFIH" => le(&header[0x58..0x60]),
            b"\x7fLIH" => le(&header[0x30..0x38]),
            b"\x7fCNT" => 0,
            _ => return Err(invalid("Unrecognized PS5 package")),
        };
        let metadata = read_at(&mut file, cnt, 0x80)?;
        if &metadata[..4] != b"\x7fCNT" {
            return Err(invalid("Missing package metadata"));
        }
        let title = std::str::from_utf8(&metadata[0x47..0x50])
            .map_err(invalid_utf8)?
            .to_owned();
        if metadata[0x46] != b'-'
            || !title
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(invalid("Invalid package title ID"));
        }
        Ok(Self {
            file,
            header,
            cnt,
            metadata,
            title,
        })
    }
    pub fn extract(&mut self, root: &Path, progress: &mut impl FnMut(u64, u64)) -> io::Result<()> {
        if &self.header[..4] != b"\x7fFIH" || be(&self.metadata[0x78..0x7c]) & 0x40100000 != 0 {
            return Err(invalid("Only finalized base game packages can be installed"));
        }
        if matches!(be(&self.metadata[0x74..0x78]), 0x21 | 0x22) {
            return Err(invalid("This package contains add-on content"));
        }
        let cid = &self.metadata[0x40..0x64];
        let count = be(&self.metadata[16..20]) as usize;
        if count > 65536 {
            return Err(invalid("Invalid metadata entry count"));
        }
        let table = read_at(&mut self.file, self.cnt + u64::from(be(&self.metadata[24..28])), count * 32)?;
        let mut names = Vec::new();
        if let Some(record) = table.chunks_exact(32).find(|r| be(&r[..4]) == 0x200) {
            names = read_entry(&mut self.file, self.cnt, record, cid)?;
        }
        let mut entries = Vec::new();
        for r in table.chunks_exact(32) {
            let id = be(&r[..4]);
            let name_offset = be(&r[4..8]) as usize;
            if id < 0x400 || id == 0x40a || be(&r[20..24]) == 0 {
                continue;
            }
            let name = if name_offset != 0 && name_offset < names.len() {
                std::str::from_utf8(names[name_offset..].split(|b| *b == 0).next().unwrap_or_default())
                    .map_err(invalid_utf8)?
            } else if let Some(name) = entry_name(id) {
                name
            } else {
                continue;
            };
            for part in name.split('/') {
                safe_name(part)?
            }
            entries.push((name, r));
        }
        let metadata_size = entries
            .iter()
            .map(|(_, r)| u64::from(be(&r[20..24])))
            .sum::<u64>();
        let (mut done, total) =
            image::extract(&mut self.file, &self.header, cid, root, metadata_size, progress)?;
        for (name, r) in entries {
            let bytes = read_entry(&mut self.file, self.cnt, r, cid)?;
            let path = root.join("sce_sys").join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, &bytes)?;
            done += bytes.len() as u64;
            progress(done, total);
        }
        Ok(())
    }
}
fn invalid_utf8(e: std::str::Utf8Error) -> io::Error {
    invalid(e.to_string())
}
fn read_entry(file: &mut File, cnt: u64, r: &[u8], cid: &[u8]) -> io::Result<Vec<u8>> {
    let size = be(&r[20..24]) as usize;
    if size > 64 << 20 {
        return Err(invalid("Metadata entry too large"));
    }
    let encrypted = r[8] & 0x80 != 0;
    let mut bytes = read_at(
        file,
        cnt + u64::from(be(&r[16..20])),
        if encrypted {
            size.next_multiple_of(16)
        } else {
            size
        },
    )?;
    if encrypted {
        encoding::decode_entry(&mut bytes, cid, r, be(&r[12..16]) >> 12 & 15);
        bytes.truncate(size)
    }
    Ok(bytes)
}
