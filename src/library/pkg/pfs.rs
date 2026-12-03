// SPDX-FileCopyrightText: Copyright 2026 shadLauncher5 Project
// SPDX-License-Identifier: GPL-2.0-or-later
// Signed outer filesystem layout from shadLauncher5, GPL-2.0-or-later.
use super::{container::read_at, encoding::BlockEncoding, invalid, le, safe_name};
use std::{fs::File, io};

#[derive(Clone, PartialEq)]
struct Pointer {
    block: u64,
    digest: [u8; 32],
}
impl Pointer {
    fn parse(bytes: &[u8]) -> Self {
        Self {
            block: le(&bytes[32..]),
            digest: bytes[..32].try_into().unwrap(),
        }
    }
}
pub(super) struct OuterFile {
    pub size: u64,
    blocks: Vec<Pointer>,
}
pub(super) struct Pfs<'a> {
    file: &'a mut File,
    base: u64,
    block_size: usize,
    encoding: BlockEncoding,
    pointer_size: usize,
    inode_count: usize,
    table: Vec<u8>,
    cached: Option<(Pointer, Vec<u8>)>,
}
pub(super) fn directory(data: &[u8], block_size: usize) -> io::Result<Vec<(usize, u64, String)>> {
    let mut entries = Vec::new();
    let mut pos = 0;
    while let Some(header) = data.get(pos..pos + 16) {
        let size = le(&header[12..16]) as usize;
        if size == 0 {
            pos = (pos / block_size + 1) * block_size;
            continue;
        }
        let len = le(&header[8..12]) as usize;
        if size < 16 || size > data.len() - pos || len > size - 16 {
            return Err(invalid("Malformed directory record"));
        }
        let kind = le(&header[4..8]);
        if matches!(kind, 2 | 3) {
            let name = std::str::from_utf8(&data[pos + 16..pos + 16 + len])
                .map_err(|_| invalid("Invalid filename"))?;
            if !matches!(name, "." | "..") {
                safe_name(name)?;
                entries.push((le(&header[..4]) as usize, kind, name.to_owned()))
            }
        }
        pos += size;
    }
    Ok(entries)
}
impl<'a> Pfs<'a> {
    pub fn open(file: &'a mut File, header: &[u8], cid: &[u8]) -> io::Result<Self> {
        let base = le(&header[16..24]);
        let sb = read_at(file, le(&header[32..40]), 1024)?;
        if le(&sb[8..16]) != 20130315 || sb[28] & 1 == 0 {
            return Err(invalid("Missing signed outer filesystem"));
        }
        let block_size = le(&sb[32..36]) as usize;
        let blocks = le(&sb[64..72]);
        let inode_count = le(&sb[48..56]);
        if !(4096..=1 << 20).contains(&block_size)
            || block_size % 4096 != 0
            || !(1..=12).contains(&blocks)
            || !(1..=1 << 20).contains(&inode_count)
        {
            return Err(invalid("Invalid filesystem geometry"));
        }
        let pointers: Vec<_> = sb[0xb8..]
            .chunks_exact(40)
            .take(blocks as usize)
            .map(Pointer::parse)
            .collect();
        let first = &pointers[0];
        let offset = |n: u64| {
            n.checked_mul(block_size as u64)
                .and_then(|n| base.checked_add(n))
                .ok_or_else(|| invalid("Invalid block offset"))
        };
        let raw = read_at(file, offset(first.block)?, block_size)?;
        let encoding = BlockEncoding::detect(&raw, first.block, &first.digest, cid, &sb[0x370..0x380])?;
        let mut table = encoding.decode(raw, first.block, &first.digest)?;
        for p in &pointers[1..] {
            let raw = read_at(file, offset(p.block)?, block_size)?;
            table.extend(encoding.decode(raw, p.block, &p.digest)?)
        }
        Ok(Self {
            file,
            base,
            block_size,
            encoding,
            pointer_size: if sb[28] & 2 == 0 { 36 } else { 40 },
            inode_count: inode_count as usize,
            table,
            cached: None,
        })
    }
    fn block(&mut self, p: &Pointer) -> io::Result<&[u8]> {
        if self.cached.as_ref().is_none_or(|(last, _)| last != p) {
            let offset = p
                .block
                .checked_mul(self.block_size as u64)
                .and_then(|v| self.base.checked_add(v))
                .ok_or_else(|| invalid("Invalid block offset"))?;
            let raw = read_at(self.file, offset, self.block_size)?;
            self.cached = Some((p.clone(), self.encoding.decode(raw, p.block, &p.digest)?))
        }
        Ok(&self.cached.as_ref().unwrap().1)
    }
    fn indirect(
        &mut self,
        p: &Pointer,
        depth: usize,
        want: usize,
        blocks: &mut Vec<Pointer>,
    ) -> io::Result<()> {
        let width = self.pointer_size;
        let pointers: Vec<_> = self.block(p)?.chunks_exact(width).map(Pointer::parse).collect();
        for p in pointers {
            if blocks.len() == want {
                break;
            }
            if depth == 0 {
                blocks.push(p)
            } else {
                self.indirect(&p, depth - 1, want, blocks)?
            }
        }
        Ok(())
    }
    fn inode(&mut self, index: usize) -> io::Result<OuterFile> {
        let wide = self.pointer_size == 40;
        let size = if wide { 0x310 } else { 0x2c8 };
        let per = self.block_size / size;
        if index >= self.inode_count {
            return Err(invalid("Invalid inode number"));
        }
        let pos = (index / per) * self.block_size + (index % per) * size;
        let inode = self
            .table
            .get(pos..pos + size)
            .ok_or_else(|| invalid("Truncated inode table"))?;
        let start = if wide { 0x68 } else { 0x64 };
        let count = le(&inode[0x60..start]);
        let bytes = le(&inode[8..16]);
        if bytes.div_ceil(self.block_size as u64) > count
            || count > self.file.metadata()?.len() / self.block_size as u64
            || count > 1 << 24
        {
            return Err(invalid("Invalid file block count"));
        }
        let mut pointers = inode[start..].chunks_exact(self.pointer_size).map(Pointer::parse);
        let mut blocks: Vec<_> = pointers.by_ref().take(12).take(count as usize).collect();
        let indirect: Vec<_> = pointers.take(5).collect();
        for (level, p) in indirect.iter().enumerate() {
            if blocks.len() == count as usize {
                break;
            }
            self.indirect(p, level, count as usize, &mut blocks)?
        }
        if blocks.len() != count as usize {
            return Err(invalid("Incomplete block list"));
        }
        Ok(OuterFile { size: bytes, blocks })
    }
    pub fn read(&mut self, node: &OuterFile, offset: u64, mut out: &mut [u8]) -> io::Result<()> {
        if offset
            .checked_add(out.len() as u64)
            .is_none_or(|end| end > node.size)
        {
            return Err(invalid("Read outside outer file"));
        }
        let mut pos = offset;
        while !out.is_empty() {
            let index = (pos / self.block_size as u64) as usize;
            let start = (pos % self.block_size as u64) as usize;
            let block = &self.block(&node.blocks[index])?[start..];
            let n = block.len().min(out.len());
            out[..n].copy_from_slice(&block[..n]);
            out = &mut out[n..];
            pos += n as u64;
        }
        Ok(())
    }
    fn lookup(&mut self, dir: usize, name: &str, kind: u64) -> io::Result<usize> {
        let node = self.inode(dir)?;
        if node.size > 64 << 20 {
            return Err(invalid("Oversized directory"));
        }
        let mut bytes = vec![0; node.size as usize];
        self.read(&node, 0, &mut bytes)?;
        directory(&bytes, self.block_size)?
            .into_iter()
            .find(|(_, k, n)| *k == kind && n == name)
            .map(|(i, _, _)| i)
            .ok_or_else(|| invalid(format!("Missing {name}")))
    }
    pub fn image_files(&mut self) -> io::Result<(Vec<u8>, OuterFile)> {
        let root = self.lookup(0, "uroot", 3)?;
        let layout = self.lookup(root, "naps_pkg_layout.dat", 2)?;
        let node = self.inode(layout)?;
        if node.size > 256 << 20 {
            return Err(invalid("Oversized package layout"));
        }
        let mut data = vec![0; node.size as usize];
        self.read(&node, 0, &mut data)?;
        let image = self.lookup(root, "pfs_image.dat", 2)?;
        Ok((data, self.inode(image)?))
    }
}
