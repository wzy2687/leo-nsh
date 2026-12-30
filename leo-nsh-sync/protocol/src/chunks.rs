//! Version 1: content-defined Gear boundaries, SHA-256 over raw bytes,
//! independent Zstd frames. The same bytes always yield the same layout.
use super::hash;
use serde::{Deserialize, Serialize};

pub const VERSION: u8 = 1;
pub const MIN: usize = 16 * 1024;
const TARGET: usize = 64 * 1024;
pub const MAX: usize = 256 * 1024;
pub const QUERY: usize = 4096;
pub const PACK: usize = 8;
const HEADER: usize = 64 + 1 + 4;
pub const MAX_PACKET: usize = PACK * (MAX + HEADER);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub digest: String,
    pub size: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub ids: Vec<String>,
    pub bases: Vec<i64>,
}

pub fn valid_id(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

// Freeze the pseudo-random Gear table independently of platform and RNG versions.
const GEAR: [u64; 256] = {
    let mut table = [0; 256];
    let mut seed = 0u64;
    let mut n = 0;
    while n < 256 {
        seed = seed.wrapping_add(0x9e3779b97f4a7c15);
        let mut v = seed;
        v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
        table[n] = v ^ (v >> 31);
        n += 1;
    }
    table
};

pub fn layout(mut data: &[u8]) -> Vec<Block> {
    let mut blocks = Vec::new();
    while !data.is_empty() {
        let mut size = data.len().min(MAX);
        let mut gear = 0u64;
        for (i, &b) in data[..size].iter().enumerate().skip(MIN - 1) {
            gear = (gear << 1).wrapping_add(GEAR[b as usize]);
            let mask = if i < TARGET { 0x1ffff } else { 0x7fff };
            if gear & mask == 0 {
                size = i + 1;
                break;
            }
        }
        blocks.push(Block { digest: hash(&data[..size]), size });
        data = &data[size..];
    }
    blocks
}

/// Bound both the number of references and the expanded size before allocating.
pub fn size(blocks: &[Block], limit: usize) -> Result<usize, &'static str> {
    let mut total = 0;
    for (i, b) in blocks.iter().enumerate() {
        if !valid_id(&b.digest) || !(1..=MAX).contains(&b.size) || (i + 1 < blocks.len() && b.size < MIN) {
            return Err("invalid chunk descriptor");
        }
        if b.size > limit - total {
            return Err("file too large");
        }
        total += b.size;
    }
    Ok(total)
}

/// Binary packet of up to PACK blocks. A raw frame avoids expanding compressed attachments.
pub fn encode(items: &[(String, Vec<u8>)]) -> Result<Vec<u8>, &'static str> {
    if !(1..=PACK).contains(&items.len()) {
        return Err("invalid chunk count");
    }
    let mut packet = Vec::new();
    for (id, data) in items {
        if !valid_id(id) || !(1..=MAX).contains(&data.len()) {
            return Err("invalid chunk");
        }
        let compressed = zstd::bulk::compress(data, 3).map_err(|_| "zstd compression failed")?;
        let use_zstd = compressed.len() < data.len();
        let bytes = if use_zstd { &compressed } else { data };
        packet.extend_from_slice(id.as_bytes());
        packet.push(u8::from(use_zstd));
        packet.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        packet.extend_from_slice(bytes);
    }
    Ok(packet)
}

pub fn decode(mut packet: &[u8]) -> Result<Vec<(String, Vec<u8>)>, &'static str> {
    if packet.is_empty() || packet.len() > MAX_PACKET {
        return Err("invalid chunk packet");
    }
    let mut items = Vec::new();
    while !packet.is_empty() {
        if packet.len() < HEADER || items.len() >= PACK {
            return Err("invalid chunk header");
        }
        let id = std::str::from_utf8(&packet[..64]).map_err(|_| "invalid chunk digest")?;
        let len = u32::from_be_bytes(packet[65..HEADER].try_into().unwrap()) as usize;
        if !valid_id(id) || !(1..=MAX).contains(&len) || packet.len() < HEADER + len {
            return Err("invalid chunk header");
        }
        let bytes = &packet[HEADER..HEADER + len];
        let data = match packet[64] {
            0 => bytes.to_vec(),
            1 if zstd::zstd_safe::find_frame_compressed_size(bytes) == Ok(len) => {
                zstd::bulk::decompress(bytes, MAX).map_err(|_| "invalid zstd frame")?
            }
            _ => return Err("invalid chunk encoding"),
        };
        if data.is_empty() || hash(&data) != id {
            return Err("chunk hash mismatch");
        }
        items.push((id.to_owned(), data));
        packet = &packet[HEADER + len..];
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_boundaries_resynchronize_after_insertion() {
        let mut seed = 17u64;
        let data: Vec<_> = (0..4 * 1024 * 1024)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        let before = layout(&data);
        let mut changed = data.clone();
        changed.splice(1000..1000, b"inserted text".iter().copied());
        let after = layout(&changed);
        assert_eq!(size(&before, data.len()), Ok(data.len()));
        assert_eq!(size(&after, changed.len()), Ok(changed.len()));
        assert!(after.iter().filter(|b| !before.contains(b)).map(|b| b.size).sum::<usize>() < data.len() / 5);
        assert_eq!(layout(&[]), Vec::new());
        assert_eq!(size(&after, data.len()), Err("file too large"));
        assert!(size(&[Block { digest: hash(b""), size: 0 }], MAX).is_err());
        assert!(size(&[Block { digest: hash(b""), size: usize::MAX }], MAX).is_err());
    }

    #[test]
    fn raw_and_zstd_roundtrip_and_bounded_decode() {
        let small = b"abc".to_vec();
        let text = vec![b'a'; MAX];
        let frames = vec![(hash(&small), small), (hash(&text), text)];
        let packet = encode(&frames).unwrap();
        assert_eq!(packet[64], 0);
        assert_eq!(packet[HEADER + 3 + 64], 1);
        assert!(packet.len() < 1024);
        assert_eq!(decode(&packet).unwrap(), frames);
        for n in [0, 1, HEADER, packet.len() - 1] {
            assert!(decode(&packet[..n]).is_err());
        }
        let mut corrupt = packet;
        corrupt[HEADER] ^= 1;
        assert!(decode(&corrupt).is_err());
        let oversize = vec![0; MAX + 1];
        let frame = zstd::bulk::compress(&oversize, 3).unwrap();
        let mut packet = hash(&oversize).into_bytes();
        packet.push(1);
        packet.extend_from_slice(&(frame.len() as u32).to_be_bytes());
        packet.extend(frame);
        assert!(decode(&packet).is_err());
    }
}
