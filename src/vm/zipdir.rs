use super::*;
#[derive(Debug, Clone)]
pub struct ZipEntryMeta {
    pub(crate) local_offset: u64,
    pub(crate) method: u16,
    pub(crate) comp_size: u64,
    pub(crate) size: u64,
    pub(crate) mod_time_ms: i64,
}
#[derive(Debug, Clone, Default)]
pub struct ZipDir {
    pub(crate) order: Vec<String>,
    pub(crate) entries: InternalMap<String, ZipEntryMeta>,
}
impl ZipEntryMeta {
    pub fn size(&self) -> u64 {
        self.size
    }
    pub fn comp_size(&self) -> u64 {
        self.comp_size
    }

    pub fn method(&self) -> u16 {
        self.method
    }

    pub fn local_offset(&self) -> u64 {
        self.local_offset
    }

    pub fn mod_time_ms(&self) -> i64 {
        self.mod_time_ms
    }
}

impl ZipDir {
    pub fn order(&self) -> &[String] {
        &self.order
    }

    pub fn entries(&self) -> &InternalMap<String, ZipEntryMeta> {
        &self.entries
    }
}

// ZIP stores entry timestamps as DOS date/time in local time with
// two-second resolution. Convert through the local timezone the way
// java.util.zip.ZipEntry.getTime does; an unset or invalid DOS stamp
// is -1, matching the Java unset value.
pub(super) fn dos_datetime_to_epoch_ms(dos_date: u16, dos_time: u16) -> i64 {
    use chrono::TimeZone as _;

    let day = (dos_date & 0x1f) as u32;
    let month = ((dos_date >> 5) & 0x0f) as u32;
    let year = ((dos_date >> 9) & 0x7f) as i32 + 1980;
    let second = ((dos_time & 0x1f) as u32) * 2;
    let minute = ((dos_time >> 5) & 0x3f) as u32;
    let hour = ((dos_time >> 11) & 0x1f) as u32;
    let Some(naive) = chrono::NaiveDate::from_ymd_opt(year, month, day).and_then(|date| date.and_hms_opt(hour, minute, second)) else {
        return -1;
    };

    chrono::Local.from_local_datetime(&naive).earliest().map(|dt| dt.timestamp_millis()).unwrap_or(-1)
}

pub fn parse_zip_dir(bytes: &[u8]) -> Option<ZipDir> {
    let len = bytes.len();
    if len < 22 {
        return None;
    }

    let rd16 = |b: &[u8], o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    let rd32 = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let rd64 = |b: &[u8], o: usize| -> Option<u64> {
        let end = o.checked_add(8)?;
        Some(u64::from_le_bytes(b.get(o..end)?.try_into().unwrap()))
    };
    let tail_start = len.saturating_sub(65557);
    let mut eocd = None;
    let mut i = len - 22;

    loop {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd = Some(i);
            break;
        }
        if i <= tail_start {
            break;
        }

        i -= 1;
    }

    let eocd = eocd?;
    let mut total = rd16(bytes, eocd + 10) as u64;
    let mut cd_offset = rd32(bytes, eocd + 16) as u64;
    if total == 0xFFFF || cd_offset == 0xFFFF_FFFF {
        if eocd < 20 {
            return None;
        }

        let loc = eocd - 20;
        if bytes[loc..loc + 4] != [0x50, 0x4b, 0x06, 0x07] {
            return None;
        }

        let z64 = usize::try_from(rd64(bytes, loc + 8)?).ok()?;
        if z64.checked_add(56).is_none_or(|end| end > len) || bytes[z64..z64 + 4] != [0x50, 0x4b, 0x06, 0x06] {
            return None;
        }

        total = rd64(bytes, z64 + 32)?;
        cd_offset = rd64(bytes, z64 + 48)?;
    }

    let mut dir = ZipDir::default();
    let mut p = usize::try_from(cd_offset).ok()?;
    for _ in 0..total {
        if p.checked_add(46).is_none_or(|end| end > len) || bytes[p..p + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return None;
        }

        let flags = rd16(bytes, p + 8);
        if flags & 0x1 != 0 {
            return None;
        }

        let method = rd16(bytes, p + 10);
        let mod_time_ms = dos_datetime_to_epoch_ms(rd16(bytes, p + 14), rd16(bytes, p + 12));
        let mut comp_size = rd32(bytes, p + 20) as u64;
        let mut size = rd32(bytes, p + 24) as u64;
        let name_len = rd16(bytes, p + 28) as usize;
        let extra_len = rd16(bytes, p + 30) as usize;
        let comment_len = rd16(bytes, p + 32) as usize;
        let mut local_offset = rd32(bytes, p + 42) as u64;
        let name_start = p + 46;
        let entry_end = name_start.checked_add(name_len)?.checked_add(extra_len)?.checked_add(comment_len)?;
        if entry_end > len {
            return None;
        }

        let name = String::from_utf8_lossy(&bytes[name_start..name_start + name_len]).into_owned();
        if comp_size == 0xFFFF_FFFF || size == 0xFFFF_FFFF || local_offset == 0xFFFF_FFFF {
            let extra_start = name_start + name_len;
            let extra_end = extra_start + extra_len;
            let mut q = extra_start;
            let mut ok = false;

            while q + 4 <= extra_end {
                let tag = rd16(bytes, q);
                let sz = rd16(bytes, q + 2) as usize;
                let field_end = q + 4 + sz;
                if field_end > extra_end {
                    return None;
                }

                if tag == 0x0001 {
                    let mut r = q + 4;
                    if size == 0xFFFF_FFFF {
                        if r + 8 > field_end {
                            return None;
                        }
                        size = rd64(bytes, r)?;
                        r += 8;
                    }
                    if comp_size == 0xFFFF_FFFF {
                        if r + 8 > field_end {
                            return None;
                        }
                        comp_size = rd64(bytes, r)?;
                        r += 8;
                    }
                    if local_offset == 0xFFFF_FFFF {
                        if r + 8 > field_end {
                            return None;
                        }
                        local_offset = rd64(bytes, r)?;
                    }
                    ok = true;
                    break;
                }

                q = field_end;
            }

            if !ok {
                return None;
            }
        }

        dir.order.push(name.clone());
        dir.entries.insert(name, ZipEntryMeta { local_offset, method, comp_size, size, mod_time_ms });
        p = entry_end;
    }

    Some(dir)
}
