use super::*;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Mutex;

pub const MAX_ZIP_ENTRIES: usize = 1_000_000;
pub const ZIP_ENTRY_BUFFER_BYTES: usize = 64 * 1024;
// Anti-bomb ceiling for one streaming archive session, charged on
// actual expanded bytes as they are read, never on declared sizes.
// Entries are not refused for crossing the materialised RAM cap;
// only a session that actually expands past this total stops.
pub const MAX_ZIP_STREAM_EXPANDED_BYTES: u64 = 16 * 1024 * 1024 * 1024;
// Deflate cannot expand past roughly 1032:1. Output beyond that
// bound for the compressed bytes present is inconsistent data, not
// a policy refusal of a legitimate entry.
const MAX_DEFLATE_RATIO: u64 = 1032;

#[derive(Debug, Clone)]
pub struct ZipEntryMeta {
    pub(crate) local_offset: u64,
    pub(crate) method: u16,
    pub(crate) crc: u32,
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
    pub fn crc(&self) -> u32 {
        self.crc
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
    pub fn get(&self, name: &str) -> Option<&ZipEntryMeta> {
        self.entries.get(name)
    }
}

// Actual-bytes budget shared by every entry reader in one archive
// session. Declared sizes never charge it; bytes actually delivered
// to the caller (read, skipped, or collected) do.
#[derive(Debug, Clone)]
pub struct ZipBudget {
    limit: u64,
    used: u64,
}
pub type SharedZipBudget = Arc<Mutex<ZipBudget>>;

impl ZipBudget {
    pub fn new(limit: u64) -> SharedZipBudget {
        Arc::new(Mutex::new(ZipBudget { limit, used: 0 }))
    }
    pub fn streaming() -> SharedZipBudget {
        Self::new(MAX_ZIP_STREAM_EXPANDED_BYTES)
    }
    pub fn used(&self) -> u64 {
        self.used
    }
    pub fn limit(&self) -> u64 {
        self.limit
    }
    fn charge(&mut self, actual: u64) -> std::io::Result<()> {
        self.used = self.used.saturating_add(actual);
        if self.used > self.limit {
            return Err(zip_error(format!(
                "expanded zip data over the {} byte budget",
                self.limit
            )));
        }
        Ok(())
    }
}

fn zip_error(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

enum ZipEntryInner {
    Stored(std::io::Take<std::fs::File>),
    Deflate(Box<flate2::read::DeflateDecoder<std::io::Take<std::fs::File>>>),
}

impl ZipEntryInner {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            ZipEntryInner::Stored(inner) => inner.read(buf),
            ZipEntryInner::Deflate(inner) => inner.read(buf),
        }
    }
    fn compressed_consumed(&self, comp_size: u64) -> u64 {
        match self {
            ZipEntryInner::Stored(inner) => comp_size - inner.limit(),
            ZipEntryInner::Deflate(inner) => inner.total_in(),
        }
    }
}

// The one zip entry reader. Stored and deflated entries stream
// through a bounded buffer from the archive file; nothing here
// materialises an entry or an archive. Materialising callers pass
// a RAM-sized budget and collect through read_to_end_capped, so
// the cap binds actual bytes in RAM, not declared entry size.
pub struct ZipEntryReader {
    inner: ZipEntryInner,
    method: u16,
    crc: u32,
    comp_size: u64,
    size: u64,
    actual: u64,
    hasher: crc32fast::Hasher,
    budget: SharedZipBudget,
    buffer: Vec<u8>,
    buf_pos: usize,
    buf_len: usize,
    verified: bool,
}

impl std::fmt::Debug for ZipEntryReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZipEntryReader")
            .field("size", &self.size)
            .field("actual", &self.actual)
            .finish()
    }
}

impl ZipEntryReader {
    pub fn open(
        path: &str,
        name: &str,
        meta: &ZipEntryMeta,
        budget: SharedZipBudget,
    ) -> std::io::Result<Self> {
        Self::open_file(std::fs::File::open(path)?, name, meta, budget)
    }

    pub fn open_file(
        mut file: std::fs::File,
        name: &str,
        meta: &ZipEntryMeta,
        budget: SharedZipBudget,
    ) -> std::io::Result<Self> {
        if meta.method != 0 && meta.method != 8 {
            return Err(zip_error(format!(
                "unsupported zip compression method {}",
                meta.method
            )));
        }
        if meta.method == 0 && meta.comp_size != meta.size {
            return Err(zip_error(
                "stored zip entry size differs from compressed size".to_string(),
            ));
        }

        let file_len = file.metadata()?.len();
        file.seek(SeekFrom::Start(meta.local_offset))?;
        let mut header = [0u8; 30];
        file.read_exact(&mut header)?;
        if header[0..4] != [0x50, 0x4b, 0x03, 0x04] {
            return Err(zip_error("bad zip local header".to_string()));
        }
        let flags = u16::from_le_bytes([header[6], header[7]]);
        if flags & 0x1 != 0 {
            return Err(zip_error("encrypted zip entry".to_string()));
        }
        let method = u16::from_le_bytes([header[8], header[9]]);
        let name_len = u16::from_le_bytes([header[26], header[27]]) as usize;
        let extra_len = u16::from_le_bytes([header[28], header[29]]) as usize;
        let mut local_name = vec![0u8; name_len];
        file.read_exact(&mut local_name)?;
        if method != meta.method || String::from_utf8_lossy(&local_name) != name {
            return Err(zip_error(
                "zip local header differs from central directory".to_string(),
            ));
        }
        // Local sizes are zero when a data descriptor follows the
        // entry; when present they must agree with the directory.
        let local_crc = u32::from_le_bytes(header[14..18].try_into().unwrap());
        let local_comp = u32::from_le_bytes(header[18..22].try_into().unwrap()) as u64;
        let local_size = u32::from_le_bytes(header[22..26].try_into().unwrap()) as u64;
        if flags & 0x8 == 0
            && (local_crc != meta.crc
                || (local_comp != 0xffff_ffff && local_comp != meta.comp_size)
                || (local_size != 0xffff_ffff && local_size != meta.size))
        {
            return Err(zip_error(
                "zip local sizes differ from central directory".to_string(),
            ));
        }

        let data_start = meta.local_offset + 30 + name_len as u64 + extra_len as u64;
        if data_start
            .checked_add(meta.comp_size)
            .is_none_or(|end| end > file_len)
        {
            return Err(zip_error("zip entry extends past archive".to_string()));
        }
        file.seek(SeekFrom::Start(data_start))?;
        let take = file.take(meta.comp_size);
        let inner = if meta.method == 0 {
            ZipEntryInner::Stored(take)
        } else {
            ZipEntryInner::Deflate(Box::new(flate2::read::DeflateDecoder::new(take)))
        };

        Ok(ZipEntryReader {
            inner,
            method: meta.method,
            crc: meta.crc,
            comp_size: meta.comp_size,
            size: meta.size,
            actual: 0,
            hasher: crc32fast::Hasher::new(),
            budget,
            buffer: vec![0u8; meta.size.min(ZIP_ENTRY_BUFFER_BYTES as u64).max(1) as usize],
            buf_pos: 0,
            buf_len: 0,
            verified: false,
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }
    pub fn actual(&self) -> u64 {
        self.actual
    }
    pub fn remaining(&self) -> u64 {
        self.size.saturating_sub(self.actual) + (self.buf_len - self.buf_pos) as u64
    }
    pub fn buffer_capacity(&self) -> usize {
        self.buffer.len()
    }
    pub fn budget(&self) -> SharedZipBudget {
        self.budget.clone()
    }

    fn fill(&mut self) -> std::io::Result<()> {
        // One byte past the declared size is enough to prove the
        // decoder overproduces; never decode unbounded output.
        let want =
            (self.size.saturating_sub(self.actual) + 1).min(self.buffer.len() as u64) as usize;
        let n = self.inner.read(&mut self.buffer[..want])?;
        if n == 0 {
            self.verify()?;
            self.buf_pos = 0;
            self.buf_len = 0;
            return Ok(());
        }

        self.actual += n as u64;
        self.hasher.update(&self.buffer[..n]);
        if self.actual > self.size {
            return Err(zip_error(
                "zip entry expands past its declared size".to_string(),
            ));
        }
        if self.method == 8
            && self.actual
                > self.comp_size.saturating_mul(MAX_DEFLATE_RATIO) + ZIP_ENTRY_BUFFER_BYTES as u64
        {
            return Err(zip_error(
                "zip entry expansion ratio is impossible for deflate data".to_string(),
            ));
        }
        self.buf_pos = 0;
        self.buf_len = n;
        Ok(())
    }

    fn verify(&mut self) -> std::io::Result<()> {
        if self.verified {
            return Ok(());
        }
        if self.actual != self.size {
            return Err(zip_error(format!(
                "zip entry size {} differs from declared {}",
                self.actual, self.size
            )));
        }
        if self.hasher.clone().finalize() != self.crc {
            return Err(zip_error("zip entry CRC mismatch".to_string()));
        }
        if self.inner.compressed_consumed(self.comp_size) != self.comp_size {
            return Err(zip_error("zip entry compressed size mismatch".to_string()));
        }
        self.verified = true;
        Ok(())
    }

    pub fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.buf_pos >= self.buf_len {
            self.fill()?;
            if self.buf_len == 0 {
                return Ok(0);
            }
        }
        let n = out.len().min(self.buf_len - self.buf_pos);
        self.budget.lock().unwrap().charge(n as u64)?;
        out[..n].copy_from_slice(&self.buffer[self.buf_pos..self.buf_pos + n]);
        self.buf_pos += n;
        Ok(n)
    }

    pub fn skip(&mut self, mut count: u64) -> std::io::Result<u64> {
        let mut skipped = 0u64;
        while count > 0 {
            if self.buf_pos >= self.buf_len {
                self.fill()?;
                if self.buf_len == 0 {
                    break;
                }
            }
            let n = count.min((self.buf_len - self.buf_pos) as u64);
            self.budget.lock().unwrap().charge(n)?;
            self.buf_pos += n as usize;
            skipped += n;
            count -= n;
        }
        Ok(skipped)
    }

    // Materialising path: the budget is the RAM cap, charged on
    // actual bytes, and the Vec grows by bounded chunks instead of
    // a declared-size preallocation.
    pub fn read_to_end_capped(&mut self) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            if self.buf_pos >= self.buf_len {
                self.fill()?;
                if self.buf_len == 0 {
                    return Ok(out);
                }
            }
            self.budget
                .lock()
                .unwrap()
                .charge((self.buf_len - self.buf_pos) as u64)?;
            out.extend_from_slice(&self.buffer[self.buf_pos..self.buf_len]);
            self.buf_pos = self.buf_len;
        }
    }
}

// Sequential ZipInputStream state. The guest stream is spooled to a
// temp file in bounded chunks on construction, then entries stream
// from that file through the same central reader and one shared
// actual-bytes budget. The spool is removed on drop.
pub struct ZipInputState {
    pub spool: std::path::PathBuf,
    pub dir: ZipDir,
    pub index: usize,
    pub current: Option<ZipEntryReader>,
    pub budget: SharedZipBudget,
}

impl std::fmt::Debug for ZipInputState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZipInputState")
            .field("index", &self.index)
            .finish()
    }
}

impl Drop for ZipInputState {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.spool);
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
    let Some(naive) = chrono::NaiveDate::from_ymd_opt(year, month, day)
        .and_then(|date| date.and_hms_opt(hour, minute, second))
    else {
        return -1;
    };

    chrono::Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(-1)
}

fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn rd64(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().unwrap()))
}

// Central directory parsed from the file tail and directory region
// only, entry by entry. The archive itself is never read whole, so
// a multi-gigabyte archive costs the directory, not its size.
pub fn parse_zip_dir_file(file: &mut std::fs::File) -> Option<ZipDir> {
    let len = file.metadata().ok()?.len();
    if len < 22 {
        return None;
    }

    let tail_len = len.min(65557);
    let tail_start = len - tail_len;
    let mut tail = vec![0u8; tail_len as usize];
    file.seek(SeekFrom::Start(tail_start)).ok()?;
    file.read_exact(&mut tail).ok()?;

    let mut eocd = None;
    let mut i = tail.len() - 22;
    loop {
        if tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]
            && i + 22 + rd16(&tail, i + 20) as usize == tail.len()
        {
            eocd = Some(tail_start + i as u64);
            break;
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }

    let eocd = eocd?;
    let eocd_at = (eocd - tail_start) as usize;
    let mut total = rd16(&tail, eocd_at + 10) as u64;
    let mut cd_size = rd32(&tail, eocd_at + 12) as u64;
    let mut cd_offset = rd32(&tail, eocd_at + 16) as u64;
    if total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        if eocd < 20 {
            return None;
        }
        let mut locator = [0u8; 20];
        file.seek(SeekFrom::Start(eocd - 20)).ok()?;
        file.read_exact(&mut locator).ok()?;
        if locator[0..4] != [0x50, 0x4b, 0x06, 0x07] {
            return None;
        }
        let z64_offset = rd64(&locator, 8)?;
        let mut record = [0u8; 56];
        file.seek(SeekFrom::Start(z64_offset)).ok()?;
        file.read_exact(&mut record).ok()?;
        if record[0..4] != [0x50, 0x4b, 0x06, 0x06] {
            return None;
        }
        total = rd64(&record, 32)?;
        cd_size = rd64(&record, 40)?;
        cd_offset = rd64(&record, 48)?;
    }

    if total > MAX_ZIP_ENTRIES as u64 || cd_offset.checked_add(cd_size).is_none_or(|end| end > len)
    {
        return None;
    }

    let mut dir = ZipDir::default();
    file.seek(SeekFrom::Start(cd_offset)).ok()?;
    let mut consumed = 0u64;
    for _ in 0..total {
        let mut fixed = [0u8; 46];
        file.read_exact(&mut fixed).ok()?;
        if fixed[0..4] != [0x50, 0x4b, 0x01, 0x02] {
            return None;
        }
        let flags = rd16(&fixed, 8);
        if flags & 0x1 != 0 {
            return None;
        }
        let method = rd16(&fixed, 10);
        let mod_time_ms = dos_datetime_to_epoch_ms(rd16(&fixed, 14), rd16(&fixed, 12));
        let crc = rd32(&fixed, 16);
        let mut comp_size = rd32(&fixed, 20) as u64;
        let mut size = rd32(&fixed, 24) as u64;
        let name_len = rd16(&fixed, 28) as usize;
        let extra_len = rd16(&fixed, 30) as usize;
        let comment_len = rd16(&fixed, 32) as usize;
        let mut local_offset = rd32(&fixed, 42) as u64;

        let mut rest = vec![0u8; name_len + extra_len + comment_len];
        file.read_exact(&mut rest).ok()?;
        consumed += 46 + rest.len() as u64;
        if consumed > cd_size {
            return None;
        }
        let name = String::from_utf8_lossy(&rest[..name_len]).into_owned();

        if comp_size == 0xFFFF_FFFF || size == 0xFFFF_FFFF || local_offset == 0xFFFF_FFFF {
            let extra = &rest[name_len..name_len + extra_len];
            let mut q = 0usize;
            let mut ok = false;
            while q + 4 <= extra.len() {
                let tag = rd16(extra, q);
                let sz = rd16(extra, q + 2) as usize;
                let field_end = q + 4 + sz;
                if field_end > extra.len() {
                    return None;
                }
                if tag == 0x0001 {
                    let mut r = q + 4;
                    let take64 = |r: &mut usize| -> Option<u64> {
                        let value = rd64(extra.get(..field_end)?, *r)?;
                        *r += 8;
                        Some(value)
                    };
                    if size == 0xFFFF_FFFF {
                        size = take64(&mut r)?;
                    }
                    if comp_size == 0xFFFF_FFFF {
                        comp_size = take64(&mut r)?;
                    }
                    if local_offset == 0xFFFF_FFFF {
                        local_offset = take64(&mut r)?;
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
        dir.entries.insert(
            name,
            ZipEntryMeta {
                local_offset,
                method,
                crc,
                comp_size,
                size,
                mod_time_ms,
            },
        );
    }
    if consumed != cd_size {
        return None;
    }

    Some(dir)
}
