// SPDX-FileCopyrightText: Copyright 2026 shadLauncher5 Project
// SPDX-License-Identifier: GPL-2.0-or-later
// NAPS supplies the literal mode and stores Kraken chunks without stream headers.
use super::invalid;
use std::io;

fn take<'a>(input: &mut &'a [u8], n: usize) -> io::Result<&'a [u8]> {
    let (head, tail) = input
        .split_at_checked(n)
        .ok_or_else(|| invalid("Truncated Kraken chunk"))?;
    *input = tail;
    Ok(head)
}

// Entropy arrays inside an LZ chunk can use compact or full headers. Present
// a full array header to the entropy decoder in a single standard quantum.
fn array(decoder: &mut oozextract::Extractor, input: &mut &[u8], limit: usize) -> io::Result<Vec<u8>> {
    let first = take(input, 1)?[0];
    let kind = first >> 4 & 7;
    let short = first & 128 != 0;
    let (packed, size) = match (kind, short) {
        (0, true) => {
            let n = usize::from(first & 15) << 8 | usize::from(take(input, 1)?[0]);
            (n, n)
        }
        (0, false) => {
            let n = usize::from(first) << 16
                | usize::from(u16::from_be_bytes(take(input, 2)?.try_into().unwrap()));
            (n, n)
        }
        (_, true) => {
            let bits = usize::from(first) << 16
                | usize::from(u16::from_be_bytes(take(input, 2)?.try_into().unwrap()));
            let n = bits & 1023;
            (n, n + ((bits >> 10) & 1023) + 1)
        }
        (_, false) => {
            let bits = u32::from_be_bytes(take(input, 4)?.try_into().unwrap()) as usize;
            (bits & 0x3ffff, (((usize::from(first) << 14) | (bits >> 18)) & 0x3ffff) + 1)
        }
    };
    if size > limit || kind > 5 {
        return Err(invalid("Invalid Kraken entropy array size or type"));
    }
    let bytes = take(input, packed)?;
    if kind == 0 {
        return Ok(bytes.to_vec());
    }
    if packed >= size {
        return Err(invalid("Invalid compressed array length"));
    }
    let mut stream = vec![0x8c, 6];
    stream.extend_from_slice(&((packed + 4) as u32).to_be_bytes()[1..]);
    stream.push(kind << 4 | ((size - 1) >> 14) as u8);
    stream.extend_from_slice(&((((size - 1) as u32) << 18) | packed as u32).to_be_bytes());
    stream.extend_from_slice(bytes);
    let mut out = vec![0; size];
    if decoder
        .read_from_slice(&stream, &mut out)
        .map_err(|e| invalid(e.to_string()))?
        != size
    {
        return Err(invalid("Incomplete Kraken entropy array"));
    }
    Ok(out)
}

struct Bits<'a> {
    bytes: &'a [u8],
    used: usize,
    reverse: bool,
}
impl Bits<'_> {
    fn read(&mut self, count: u32) -> io::Result<u32> {
        if self.used + count as usize > self.bytes.len() * 8 {
            return Err(invalid("Truncated Kraken bitstream"));
        }
        let mut value = 0;
        let mut left = count;
        while left != 0 {
            let byte = self.used / 8;
            let avail = 8 - (self.used % 8) as u32;
            let n = avail.min(left);
            let index = if self.reverse {
                self.bytes.len() - 1 - byte
            } else {
                byte
            };
            value = (value << n) | ((u32::from(self.bytes[index]) >> (avail - n)) & ((1 << n) - 1));
            self.used += n as usize;
            left -= n;
        }
        Ok(value)
    }
    fn gamma(&mut self, extra: u32, max: u32) -> io::Result<u32> {
        let mut zeros = 0;
        while self.read(1)? == 0 {
            zeros += 1;
            if zeros > max {
                return Err(invalid("Invalid Kraken length prefix"));
            }
        }
        let bits = zeros + extra;
        Ok((1 << bits) + self.read(bits)? - (1 << extra))
    }
}
fn ends(data: &[u8]) -> [Bits<'_>; 2] {
    [false, true].map(|reverse| Bits {
        bytes: data,
        used: 0,
        reverse,
    })
}
fn consumed(bits: &[Bits; 2]) -> usize {
    bits.iter().map(|b| b.used.div_ceil(8)).sum()
}

pub(super) fn decode(
    decoder: &mut oozextract::Extractor,
    mut input: &[u8],
    out: &mut Vec<u8>,
    size: usize,
    lz: bool,
    delta: bool,
) -> io::Result<()> {
    if input.len() == size {
        out.extend_from_slice(input);
        return Ok(());
    }
    if !lz {
        let bytes = array(decoder, &mut input, size)?;
        if bytes.len() != size || !input.is_empty() {
            return Err(invalid("Kraken array length mismatch"));
        }
        out.extend_from_slice(&bytes);
        return Ok(());
    }
    let end = out.len() + size;
    if out.is_empty() {
        if size < 8 {
            return Err(invalid("Truncated Kraken literal prefix"));
        }
        out.extend_from_slice(take(&mut input, 8)?)
    }
    let excess = if input.first().is_some_and(|b| b & 128 != 0) {
        let flag = take(&mut input, 1)?[0];
        if flag & 64 != 0 {
            return Err(invalid("Reserved Kraken excess flag"));
        }
        let mut n = usize::from(flag & 63);
        if n > 31 {
            n += usize::from(take(&mut input, 1)?[0]) * 32
        }
        let main = input
            .len()
            .checked_sub(n)
            .ok_or_else(|| invalid("Truncated excess stream"))?;
        let (data, excess) = input.split_at(main);
        input = data;
        Some(excess)
    } else {
        None
    };
    let literals = array(decoder, &mut input, size)?;
    let commands = array(decoder, &mut input, size)?;
    let scale = if input.first().is_some_and(|b| b & 128 != 0) {
        usize::from(take(&mut input, 1)?[0]) - 127
    } else {
        0
    };
    let codes = array(decoder, &mut input, commands.len())?;
    let low = if scale > 1 {
        let low = array(decoder, &mut input, codes.len())?;
        if low.len() != codes.len() {
            return Err(invalid("Missing offset low bits"));
        }
        low
    } else {
        vec![]
    };
    let length_codes = array(decoder, &mut input, size / 4)?;
    let mut main = ends(input);
    let count = if excess.is_some() {
        length_codes.iter().filter(|&&b| b == 255).count()
    } else {
        main[1].gamma(0, 18)? as usize
    };
    if count > 512 {
        return Err(invalid("Too many long Kraken lengths"));
    }
    let mut distances = Vec::with_capacity(codes.len());
    for (i, c) in codes.into_iter().enumerate() {
        let c = u32::from(c);
        let bits = &mut main[i % 2];
        let distance = if scale == 0 {
            if c < 240 {
                let n = (c >> 4) + 4;
                (((1 << n) | bits.read(n)?) << 4) + (c & 15) - 248
            } else {
                let n = c - 240 + 4;
                8322816 + (((1 << n) | bits.read(n)?) << 12) + bits.read(12)?
            }
        } else {
            let n = c >> 3;
            if n > 26 {
                return Err(invalid("Invalid Kraken distance code"));
            }
            let distance = (((8 + (c & 7)) << n) | bits.read(n)?) - 8;
            distance
                .checked_mul(scale as u32)
                .and_then(|v| v.checked_add(low.get(i).copied().unwrap_or(0) as u32))
                .ok_or_else(|| invalid("Kraken distance overflow"))?
        };
        distances.push(distance as usize);
    }
    let mut separate = ends(excess.unwrap_or_default());
    let length_bits = if excess.is_some() {
        &mut separate
    } else {
        &mut main
    };
    let mut long = Vec::with_capacity(count);
    for i in 0..count {
        long.push(length_bits[i % 2].gamma(6, 12)? as usize)
    }
    if consumed(&main) != input.len() || consumed(&separate) != excess.unwrap_or_default().len() {
        return Err(invalid("Kraken bitstream length mismatch"));
    }
    let mut long = long.into_iter();
    let mut lengths = Vec::with_capacity(length_codes.len());
    for code in length_codes {
        let extra = if code == 255 {
            long.next().ok_or_else(|| invalid("Missing long Kraken length"))?
        } else {
            0
        };
        lengths.push(code as usize + extra + 3);
    }
    let mut lengths = lengths.into_iter();
    let mut distances = distances.into_iter();
    let mut recent = [8usize; 3];
    let mut literals = literals.as_slice();
    let mut append_literals = |out: &mut Vec<u8>, n: usize, distance: usize| -> io::Result<()> {
        if n > end - out.len() {
            return Err(invalid("Literal run exceeds Kraken chunk"));
        }
        let bytes = take(&mut literals, n)?;
        if delta {
            if distance > out.len() {
                return Err(invalid("Invalid delta literal distance"));
            }
            for &b in bytes {
                out.push(b.wrapping_add(out[out.len() - distance]))
            }
        } else {
            out.extend_from_slice(bytes)
        }
        Ok(())
    };
    for c in commands {
        let mut n = usize::from(c & 3);
        if n == 3 {
            n = lengths
                .next()
                .ok_or_else(|| invalid("Missing literal run length"))?
        }
        append_literals(out, n, recent[0])?;
        let slot = usize::from(c >> 6);
        if slot == 3 {
            recent.rotate_right(1);
            recent[0] = distances
                .next()
                .ok_or_else(|| invalid("Missing match distance"))?
        } else {
            recent[..=slot].rotate_right(1)
        }
        let mut n = usize::from((c >> 2) & 15) + 2;
        if n == 17 {
            n = 14 + lengths.next().ok_or_else(|| invalid("Missing match length"))?
        }
        if recent[0] == 0 || recent[0] > out.len() || n > end - out.len() {
            return Err(invalid("Kraken match outside output window"));
        }
        for _ in 0..n {
            out.push(out[out.len() - recent[0]])
        }
    }
    append_literals(out, end - out.len(), recent[0])?;
    if !literals.is_empty() || lengths.next().is_some() || long.next().is_some() || distances.next().is_some()
    {
        return Err(invalid("Unused Kraken symbols"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_lengths_read_from_both_ends_with_previous_half_as_history() {
        let chunk = [
            0x82, // Separate two-byte excess stream.
            0, 0, 0, // No literals.
            0, 0, 2, 0x3c, 0x3c, // Two long matches at the previous distance.
            0, 0, 0, // No new distances.
            0, 0, 2, 255, 255, // Each match uses an excess length.
            0x80, 0x82, // Front contributes zero extra bytes, back contributes one.
        ];
        let history = b"abcdefgh";
        let mut output = history.to_vec();
        let size = 272 + 273;
        decode(&mut oozextract::Extractor::new(), &chunk, &mut output, size, true, false).unwrap();
        assert_eq!(
            output,
            history
                .iter()
                .copied()
                .cycle()
                .take(history.len() + size)
                .collect::<Vec<_>>()
        );
        let truncated = &chunk[..chunk.len() - 1];
        assert!(
            decode(&mut oozextract::Extractor::new(), truncated, &mut history.to_vec(), size, true, false)
                .is_err()
        );
    }
}
