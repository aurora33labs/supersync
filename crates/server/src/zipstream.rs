//! ZIP archives streamed straight from stored files: no compression (most uploads are already
//! compressed) and no temporary copy. Every size is known up front, so the response carries an
//! exact Content-Length; CRCs are computed on the way and written after each file. ZIP64 records
//! are added only when a file, an offset or the entry count needs them.
use axum::body::{Body, Bytes};
use std::path::PathBuf;
use tokio::io::AsyncReadExt;

pub enum Source {
    File(PathBuf),
    Text(String),
}
pub struct Entry {
    /// Path inside the archive, with `/` between folders.
    pub name: String,
    pub size: u64,
    pub source: Source,
}

const MAX32: u64 = 0xFFFF_FFFF;
struct Planned {
    name: Vec<u8>,
    size: u64,
    offset: u64,
}
impl Planned {
    fn local_zip64(&self) -> bool {
        self.size >= MAX32
    }
    fn local_len(&self) -> u64 {
        30 + self.name.len() as u64 + if self.local_zip64() { 20 } else { 0 }
    }
    fn descriptor_len(&self) -> u64 {
        if self.local_zip64() { 24 } else { 16 }
    }
    fn central_extra(&self) -> u64 {
        let fields = if self.size >= MAX32 { 2 } else { 0 } + u64::from(self.offset >= MAX32);
        if fields == 0 { 0 } else { 4 + 8 * fields }
    }
    fn central_len(&self) -> u64 {
        46 + self.name.len() as u64 + self.central_extra()
    }
}

/// Lays the archive out: where each file starts, where the directory goes, the total length.
fn plan(entries: &[Entry]) -> (Vec<Planned>, u64, u64, u64) {
    let mut offset = 0;
    let planned: Vec<Planned> = entries
        .iter()
        .map(|e| {
            let p = Planned {
                name: e.name.as_bytes().to_vec(),
                size: e.size,
                offset,
            };
            offset += p.local_len() + p.size + p.descriptor_len();
            p
        })
        .collect();
    let directory_offset = offset;
    let directory_len: u64 = planned.iter().map(Planned::central_len).sum();
    let zip64_end = planned.len() >= 0xFFFF || directory_offset >= MAX32 || directory_len >= MAX32;
    let total = directory_offset + directory_len + if zip64_end { 56 + 20 } else { 0 } + 22;
    (planned, directory_offset, directory_len, total)
}

/// Date and time in the MS-DOS format ZIP uses.
fn dos_time(now: chrono::DateTime<chrono::Utc>) -> (u16, u16) {
    use chrono::{Datelike, Timelike};
    let time =
        ((now.hour() as u16) << 11) | ((now.minute() as u16) << 5) | (now.second() as u16 / 2);
    let date = (((now.year().clamp(1980, 2107) - 1980) as u16) << 9)
        | ((now.month() as u16) << 5)
        | now.day() as u16;
    (time, date)
}

fn local_header(p: &Planned, time: u16, date: u16) -> Vec<u8> {
    let mut h = Vec::with_capacity(p.local_len() as usize);
    let zip64 = p.local_zip64();
    h.extend(0x0403_4b50u32.to_le_bytes());
    h.extend((if zip64 { 45u16 } else { 20 }).to_le_bytes());
    // Bit 3: sizes and CRC follow the data; bit 11: names are UTF-8.
    h.extend(0x0808u16.to_le_bytes());
    h.extend(0u16.to_le_bytes());
    h.extend(time.to_le_bytes());
    h.extend(date.to_le_bytes());
    h.extend(0u32.to_le_bytes());
    let short = if zip64 { MAX32 as u32 } else { 0 };
    h.extend(short.to_le_bytes());
    h.extend(short.to_le_bytes());
    h.extend((p.name.len() as u16).to_le_bytes());
    h.extend((if zip64 { 20u16 } else { 0 }).to_le_bytes());
    h.extend(&p.name);
    if zip64 {
        h.extend(1u16.to_le_bytes());
        h.extend(16u16.to_le_bytes());
        h.extend(0u64.to_le_bytes());
        h.extend(0u64.to_le_bytes());
    }
    h
}
fn descriptor(p: &Planned, crc: u32) -> Vec<u8> {
    let mut d = Vec::with_capacity(24);
    d.extend(0x0807_4b50u32.to_le_bytes());
    d.extend(crc.to_le_bytes());
    if p.local_zip64() {
        d.extend(p.size.to_le_bytes());
        d.extend(p.size.to_le_bytes());
    } else {
        d.extend((p.size as u32).to_le_bytes());
        d.extend((p.size as u32).to_le_bytes());
    }
    d
}
fn central_header(p: &Planned, crc: u32, time: u16, date: u16) -> Vec<u8> {
    let mut h = Vec::with_capacity(p.central_len() as usize);
    let big_size = p.size >= MAX32;
    let big_offset = p.offset >= MAX32;
    let zip64 = big_size || big_offset;
    h.extend(0x0201_4b50u32.to_le_bytes());
    h.extend(45u16.to_le_bytes());
    h.extend((if zip64 || p.local_zip64() { 45u16 } else { 20 }).to_le_bytes());
    h.extend(0x0808u16.to_le_bytes());
    h.extend(0u16.to_le_bytes());
    h.extend(time.to_le_bytes());
    h.extend(date.to_le_bytes());
    h.extend(crc.to_le_bytes());
    let size = if big_size {
        MAX32 as u32
    } else {
        p.size as u32
    };
    h.extend(size.to_le_bytes());
    h.extend(size.to_le_bytes());
    h.extend((p.name.len() as u16).to_le_bytes());
    h.extend((p.central_extra() as u16).to_le_bytes());
    h.extend(0u16.to_le_bytes());
    h.extend(0u16.to_le_bytes());
    h.extend(0u16.to_le_bytes());
    h.extend(0u32.to_le_bytes());
    h.extend(
        (if big_offset {
            MAX32 as u32
        } else {
            p.offset as u32
        })
        .to_le_bytes(),
    );
    h.extend(&p.name);
    if zip64 {
        h.extend(1u16.to_le_bytes());
        h.extend(((p.central_extra() - 4) as u16).to_le_bytes());
        if big_size {
            h.extend(p.size.to_le_bytes());
            h.extend(p.size.to_le_bytes());
        }
        if big_offset {
            h.extend(p.offset.to_le_bytes());
        }
    }
    h
}
fn end_records(count: u64, directory_offset: u64, directory_len: u64) -> Vec<u8> {
    let mut e = Vec::new();
    let zip64 = count >= 0xFFFF || directory_offset >= MAX32 || directory_len >= MAX32;
    if zip64 {
        let record_at = directory_offset + directory_len;
        e.extend(0x0606_4b50u32.to_le_bytes());
        e.extend(44u64.to_le_bytes());
        e.extend(45u16.to_le_bytes());
        e.extend(45u16.to_le_bytes());
        e.extend(0u32.to_le_bytes());
        e.extend(0u32.to_le_bytes());
        e.extend(count.to_le_bytes());
        e.extend(count.to_le_bytes());
        e.extend(directory_len.to_le_bytes());
        e.extend(directory_offset.to_le_bytes());
        e.extend(0x0706_4b50u32.to_le_bytes());
        e.extend(0u32.to_le_bytes());
        e.extend(record_at.to_le_bytes());
        e.extend(1u32.to_le_bytes());
    }
    e.extend(0x0605_4b50u32.to_le_bytes());
    e.extend(0u16.to_le_bytes());
    e.extend(0u16.to_le_bytes());
    let short_count = count.min(0xFFFF) as u16;
    e.extend(short_count.to_le_bytes());
    e.extend(short_count.to_le_bytes());
    e.extend((directory_len.min(MAX32) as u32).to_le_bytes());
    e.extend((directory_offset.min(MAX32) as u32).to_le_bytes());
    e.extend(0u16.to_le_bytes());
    e
}

/// The archive as a response body and its exact length. A file that changed size or vanished
/// mid-way ends the stream with an error, so the client never keeps a silently broken archive.
pub fn stream(entries: Vec<Entry>) -> (Body, u64) {
    let (planned, directory_offset, directory_len, total) = plan(&entries);
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);
    tokio::spawn(async move {
        let (time, date) = dos_time(chrono::Utc::now());
        let mut crcs = Vec::with_capacity(planned.len());
        for (entry, p) in entries.into_iter().zip(&planned) {
            let send = |bytes: Vec<u8>| tx.send(Ok(Bytes::from(bytes)));
            if send(local_header(p, time, date)).await.is_err() {
                return;
            }
            let mut crc = crc32fast::Hasher::new();
            let result: std::io::Result<()> = async {
                match entry.source {
                    Source::Text(text) => {
                        crc.update(text.as_bytes());
                        let _ = tx.send(Ok(Bytes::from(text.into_bytes()))).await;
                    }
                    Source::File(path) => {
                        let mut file = tokio::fs::File::open(path).await?;
                        let mut sent = 0u64;
                        let mut buffer = vec![0; 256 * 1024];
                        loop {
                            let n = file.read(&mut buffer).await?;
                            if n == 0 {
                                break;
                            }
                            sent += n as u64;
                            if sent > p.size {
                                break;
                            }
                            crc.update(&buffer[..n]);
                            if tx
                                .send(Ok(Bytes::copy_from_slice(&buffer[..n])))
                                .await
                                .is_err()
                            {
                                return Ok(());
                            }
                        }
                        if sent != p.size {
                            return Err(std::io::Error::other(
                                "a file changed while it was zipped",
                            ));
                        }
                    }
                }
                Ok(())
            }
            .await;
            if let Err(e) = result {
                let _ = tx.send(Err(e)).await;
                return;
            }
            let crc = crc.finalize();
            crcs.push(crc);
            if send(descriptor(p, crc)).await.is_err() {
                return;
            }
        }
        let mut directory = Vec::with_capacity(directory_len as usize);
        for (p, crc) in planned.iter().zip(crcs) {
            directory.extend(central_header(p, crc, time, date));
        }
        directory.extend(end_records(
            planned.len() as u64,
            directory_offset,
            directory_len,
        ));
        let _ = tx.send(Ok(Bytes::from(directory))).await;
    });
    let body = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    (Body::from_stream(body), total)
}

/// A file or folder name that is safe inside an archive: no separators or control characters.
pub fn clean_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() || c == ':' {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "file".into()
    } else {
        cleaned.chars().take(150).collect()
    }
}
/// Makes `name` unique among `taken` by adding " (2)", " (3)"… before the extension.
pub fn unique(name: String, taken: &mut std::collections::HashSet<String>) -> String {
    if taken.insert(name.to_lowercase()) {
        return name;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (2..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|candidate| taken.insert(candidate.to_lowercase()))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_counts_every_byte() {
        let entries = vec![
            Entry {
                name: "a.txt".into(),
                size: 3,
                source: Source::Text("abc".into()),
            },
            Entry {
                name: "folder/b.bin".into(),
                size: 5,
                source: Source::Text("hello".into()),
            },
        ];
        let (planned, dir_offset, dir_len, total) = plan(&entries);
        assert_eq!(planned[1].offset, 30 + 5 + 3 + 16);
        assert_eq!(dir_offset, planned[1].offset + 30 + 12 + 5 + 16);
        assert_eq!(dir_len, 46 + 5 + 46 + 12);
        assert_eq!(total, dir_offset + dir_len + 22);
    }
    #[test]
    fn names_are_safe_and_unique() {
        let mut taken = Default::default();
        assert_eq!(
            unique(clean_name("../etc/passwd"), &mut taken),
            "_etc_passwd"
        );
        assert_eq!(unique("Report.pdf".into(), &mut taken), "Report.pdf");
        assert_eq!(unique("report.pdf".into(), &mut taken), "report (2).pdf");
        assert_eq!(unique("notes".into(), &mut taken), "notes");
        assert_eq!(unique("notes".into(), &mut taken), "notes (2)");
        assert_eq!(clean_name("  "), "file");
    }
}
