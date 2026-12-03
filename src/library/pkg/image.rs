// SPDX-FileCopyrightText: Copyright 2026 shadLauncher5 Project
// SPDX-License-Identifier: GPL-2.0-or-later
// Finalized-image and NAPS layout based on shadLauncher5, GPL-2.0-or-later.
use super::{
    invalid, le,
    pfs::{OuterFile, Pfs, directory},
};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};
const BLOCK: usize = 0x40000;
const HALF: usize = BLOCK / 2;
struct Region {
    start: u64,
    end: u64,
    first: usize,
    hole: bool,
}
struct PackedBlock {
    disk: u64,
    first: usize,
    total: usize,
    flags: u8,
    alignment: u64,
}
struct Layout {
    regions: Vec<Region>,
    blocks: Vec<PackedBlock>,
}
impl Layout {
    fn parse(data: &[u8]) -> io::Result<Self> {
        let header = data.get(..16).ok_or_else(|| invalid("Truncated layout header"))?;
        let a = le(&header[..8]);
        let b = le(&header[8..]);
        if (a >> 24) & 3 != 2 {
            return Err(invalid("Unsupported NAPS compression format"));
        }
        let mask = 0xffffff;
        let marks = (a & mask) + 1;
        let records = ((b >> 24) & mask) + 2;
        let mark_pos = (16 + 8 * (b & mask) + 8 * ((a >> 28) & 15)) as usize;
        let mark_end = mark_pos + marks as usize * 6;
        let record_pos = (mark_end + 10 * ((((a >> 32) & mask) + 8) >> 3) as usize).next_multiple_of(8);
        let raw = data
            .get(record_pos..record_pos + records as usize * 9)
            .ok_or_else(|| invalid("Truncated layout records"))?;
        let mut blocks = Vec::new();
        let mut base = 0;
        let mut previous = None;
        for (i, r) in raw.chunks_exact(9).enumerate() {
            let word = le(&r[..8]);
            if word & (1 << 18) != 0 {
                base = ((word >> 49) | (u64::from(r[8]) << 15)) << 17;
                previous = None;
                continue;
            }
            let offset = word & 0x3ffff;
            let window = base & !0x3ffff;
            base = if previous.map_or(window + offset < base, |p| offset <= p) {
                window + BLOCK as u64
            } else {
                window
            };
            previous = Some(offset);
            let total = raw.get((i + 1) * 9..(i + 1) * 9 + 3).map_or(0, |next| {
                let end = le(next) & 0x3ffff;
                (if end > offset {
                    end - offset
                } else {
                    end + BLOCK as u64 - offset
                }) as usize
            });
            blocks.push(PackedBlock {
                disk: base + offset,
                first: ((word >> 38) & 0x1ffff) as usize + 1,
                total,
                flags: (word >> 55) as u8,
                alignment: (word >> 20) & 0x3ffff,
            });
        }
        let mut regions = Vec::new();
        let mut first = 0usize;
        for pair in data[mark_pos..mark_end].windows(12).step_by(6) {
            let start = le(&pair[..5]);
            let end = le(&pair[6..11]);
            if end < start {
                return Err(invalid("Unordered layout regions"));
            }
            let hole = pair[5] & 0x40 != 0;
            if start == end {
                continue;
            }
            regions.push(Region {
                start,
                end,
                first,
                hole,
            });
            if !hole {
                let next = first + ((end - start).div_ceil(BLOCK as u64)) as usize;
                if blocks
                    .get(first..next)
                    .is_none_or(|s| s.iter().any(|b| b.alignment != start % BLOCK as u64))
                {
                    return Err(invalid("Layout blocks do not match regions"));
                }
                first = next;
            }
        }
        Ok(Self { regions, blocks })
    }
}
struct Image<'a> {
    pfs: Pfs<'a>,
    packed: OuterFile,
    layout: Layout,
    decoder: oozextract::Extractor,
}
impl Image<'_> {
    fn region(&self, pos: u64) -> io::Result<&Region> {
        let i = self.layout.regions.partition_point(|r| r.end <= pos);
        self.layout
            .regions
            .get(i)
            .filter(|r| r.start <= pos)
            .ok_or_else(|| invalid("Offset outside image layout"))
    }
    fn block(&mut self, pos: u64) -> io::Result<(Vec<u8>, usize)> {
        let r = self.region(pos)?;
        let relative = pos - r.start;
        let index = (relative / BLOCK as u64) as usize;
        let size = (r.end - r.start - index as u64 * BLOCK as u64).min(BLOCK as u64) as usize;
        let offset = (relative % BLOCK as u64) as usize;
        if r.hole {
            return Ok((vec![0; size], offset));
        }
        let b = &self.layout.blocks[r.first + index];
        let stored = if size > HALF { b.total } else { b.first };
        if b.first > stored
            || stored == 0
            || b.first > size.min(HALF)
            || stored - b.first > size.saturating_sub(HALF)
        {
            return Err(invalid("Invalid packed block sizes"));
        }
        let mut input = vec![0; stored];
        self.pfs.read(&self.packed, b.disk, &mut input)?;
        if stored == size {
            return Ok((input, offset));
        }
        let mut output = Vec::with_capacity(size);
        for (part, length, lz, delta) in [
            (&input[..b.first], size.min(HALF), 4, 2),
            (&input[b.first..], size.saturating_sub(HALF), 32, 16),
        ] {
            super::kraken::decode(
                &mut self.decoder,
                part,
                &mut output,
                length,
                b.flags & lz != 0,
                b.flags & delta != 0,
            )
            .map_err(|error| invalid(format!("Kraken block at packed offset {:#x}: {error}", b.disk)))?;
        }
        Ok((output, offset))
    }
    fn read(&mut self, mut pos: u64, mut out: &mut [u8]) -> io::Result<()> {
        while !out.is_empty() {
            let (block, start) = self.block(pos)?;
            let n = out.len().min(block.len() - start);
            out[..n].copy_from_slice(&block[start..start + n]);
            out = &mut out[n..];
            pos += n as u64
        }
        Ok(())
    }
    fn files(&mut self) -> io::Result<Vec<(PathBuf, u64, u64)>> {
        let candidates: Vec<_> = self
            .layout
            .regions
            .iter()
            .rev()
            .filter(|r| !r.hole && (0x10000..=256 << 20).contains(&(r.end - r.start)))
            .map(|r| (r.start, r.end - r.start))
            .collect();
        let mut header = [0; 0x38];
        let mut meta = None;
        for (pos, size) in candidates {
            self.read(pos, &mut header)?;
            if le(&header[..8]) == 2 && le(&header[8..16]) == 20130315 {
                meta = Some((pos, size));
                break;
            }
        }
        let (pos, size) = meta.ok_or_else(|| invalid("Missing inner filesystem metadata"))?;
        let bs = le(&header[32..36]) as usize;
        let count = le(&header[48..56]);
        if !(4096..=1 << 20).contains(&bs) || !(1..=1 << 22).contains(&count) {
            return Err(invalid("Invalid inner filesystem header"));
        }
        let mut table = vec![0; size as usize];
        self.read(pos, &mut table)?;
        let inode = |i: usize| -> io::Result<(u64, u64)> {
            if i >= count as usize {
                return Err(invalid("Invalid inner inode"));
            }
            let per = bs / 0xa8;
            let at = bs + i / per * bs + i % per * 0xa8;
            let node = table
                .get(at..at + 0xa8)
                .ok_or_else(|| invalid("Truncated inner inode table"))?;
            Ok((le(&node[0x60..0x68]), le(&node[8..16])))
        };
        let mut files = Vec::new();
        let mut seen = HashSet::new();
        let mut pending = vec![(0, PathBuf::new(), false)];
        while let Some((i, prefix, inside)) = pending.pop() {
            if !seen.insert(i) {
                return Err(invalid("Repeated directory inode"));
            }
            let (at, len) = inode(i)?;
            if len > 64 << 20 {
                return Err(invalid("Oversized game directory"));
            }
            let mut list = vec![0; len as usize];
            self.read(at, &mut list)?;
            for (child, kind, name) in directory(&list, bs)? {
                if !inside {
                    if kind == 3 && name == "uroot" {
                        pending.push((child, PathBuf::new(), true))
                    }
                    continue;
                }
                let path = prefix.join(name);
                if path.as_os_str().len() > 1024 {
                    return Err(invalid("Package path too long"));
                }
                if kind == 3 {
                    pending.push((child, path, true))
                } else {
                    let (at, len) = inode(child)?;
                    if len != 0 {
                        let r = self.region(at)?;
                        if at != r.start || len > r.end - at {
                            return Err(invalid("Game file does not match image layout"));
                        }
                    }
                    files.push((path, at, len));
                }
            }
        }
        files.sort_by_key(|(_, pos, _)| *pos);
        Ok(files)
    }
}
pub(super) fn extract(
    file: &mut File,
    header: &[u8],
    cid: &[u8],
    root: &Path,
    metadata_size: u64,
    progress: &mut impl FnMut(u64, u64),
) -> io::Result<(u64, u64)> {
    let mut pfs = Pfs::open(file, header, cid)?;
    let (layout, packed) = pfs.image_files()?;
    let mut image = Image {
        pfs,
        packed,
        layout: Layout::parse(&layout)?,
        decoder: oozextract::Extractor::new(),
    };
    let files = image.files()?;
    let total = files
        .iter()
        .try_fold(metadata_size, |n, (_, _, len)| n.checked_add(*len))
        .ok_or_else(|| invalid("Invalid installation size"))?;
    let mut done = 0;
    progress(0, total);
    for (name, mut pos, mut len) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut out = File::create_new(path)?;
        while len != 0 {
            let (data, start) = image.block(pos)?;
            let n = len.min((data.len() - start) as u64);
            out.write_all(&data[start..start + n as usize])?;
            pos += n;
            len -= n;
            done += n;
            progress(done, total)
        }
    }
    Ok((done, total))
}
