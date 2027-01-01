use super::*;
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::FileExt as _;
#[cfg(windows)]
use std::os::windows::fs::FileExt as _;
use std::sync::Mutex;

// Positional archive reads, one shape per platform: unix pread,
// windows seek_read, seek plus read elsewhere.
fn read_at(file: &std::fs::File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    #[cfg(unix)]
    return file.read_at(buf, offset);
    #[cfg(windows)]
    return file.seek_read(buf, offset);
    #[cfg(not(any(unix, windows)))]
    return (&*file).seek(SeekFrom::Start(offset)).and_then(|_| (&*file).read(buf));
}
fn read_exact_at(file: &std::fs::File, mut buf: &mut [u8], mut offset: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        match read_at(file, buf, offset) {
            Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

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
    pub fn mod_time_ms(&self) -> i64 {
        self.mod_time_ms
    }
}

impl ZipDir {
    pub fn order(&self) -> &[String] {
        &self.order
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

// One open archive handle shared by every entry reader in a
// session. Entries read with pread at their own offsets, so
// opening an entry costs no open, stat, seek, or close syscall;
// the directory cache owns the handle and its length.
#[derive(Clone)]
pub struct ZipArchiveCache {
    pub dir: Arc<ZipDir>,
    pub file: Arc<std::fs::File>,
    pub len: u64,
    // Whole-archive bytes for small archives, shared by every
    // entry reader: entry opens decode from the slice instead of
    // a pread per entry. Large archives stay streaming (None);
    // the caller bounds residency by the old cache caps.
    pub bytes: Option<Arc<Vec<u8>>>,
}

struct EntryFile {
    file: Arc<std::fs::File>,
    bytes: Option<Arc<Vec<u8>>>,
    pos: u64,
    end: u64,
    // Compressed bytes fetched with the local header in one
    // pread for small entries; empty when streaming from file.
    prefetch: Vec<u8>,
    prefetch_pos: usize,
}

impl EntryFile {
    fn empty(file: Arc<std::fs::File>) -> Self {
        EntryFile {
            file,
            bytes: None,
            pos: 0,
            end: 0,
            prefetch: Vec::new(),
            prefetch_pos: 0,
        }
    }
}

impl Read for EntryFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = buf.len().min((self.end - self.pos) as usize);
        if want == 0 {
            return Ok(0);
        }
        if let Some(bytes) = &self.bytes {
            let n = want.min(bytes.len() - self.pos as usize);
            buf[..n].copy_from_slice(&bytes[self.pos as usize..self.pos as usize + n]);
            self.pos += n as u64;
            return Ok(n);
        }
        if self.prefetch_pos < self.prefetch.len() {
            let n = want.min(self.prefetch.len() - self.prefetch_pos);
            buf[..n].copy_from_slice(&self.prefetch[self.prefetch_pos..self.prefetch_pos + n]);
            self.prefetch_pos += n;
            self.pos += n as u64;
            return Ok(n);
        }
        let n = read_at(&self.file, &mut buf[..want], self.pos)?;
        self.pos += n as u64;
        Ok(n)
    }
}

enum ZipEntryInner {
    Stored(EntryFile),
    Deflate(Box<flate2::read::DeflateDecoder<EntryFile>>),
}

// Decoder state is tens of kilobytes and classpath reads open
// thousands of small entries in sequence, so released decoders
// are pooled per thread and reset for the next entry instead of
// allocating and initialising fresh state per entry. The pool
// is bounded; concurrent readers past it allocate as before.
thread_local! {
    static DECODER_POOL: std::cell::RefCell<Vec<flate2::read::DeflateDecoder<EntryFile>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn take_decoder(entry_file: EntryFile) -> Box<flate2::read::DeflateDecoder<EntryFile>> {
    DECODER_POOL.with(|pool| match pool.borrow_mut().pop() {
        Some(mut decoder) => {
            decoder.reset(entry_file);
            Box::new(decoder)
        }
        None => Box::new(flate2::read::DeflateDecoder::new_with_buf(
            entry_file,
            vec![0u8; 8192],
        )),
    })
}

fn return_decoder(decoder: Box<flate2::read::DeflateDecoder<EntryFile>>) {
    DECODER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < 4 {
            pool.push(*decoder);
        }
    });
}

// Prefetch buffers are pooled the same way, bounded in count
// and size; they hold compressed bytes only, never expanded
// entry data, and only for entries under the prefetch cap.
thread_local! {
    static BUFFER_POOL: std::cell::RefCell<Vec<Vec<u8>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn take_buffer() -> Vec<u8> {
    BUFFER_POOL.with(|pool| pool.borrow_mut().pop().unwrap_or_default())
}

fn return_buffer(mut buffer: Vec<u8>) {
    if buffer.capacity() > 128 * 1024 {
        return;
    }
    buffer.clear();
    BUFFER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < 4 {
            pool.push(buffer);
        }
    });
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
            ZipEntryInner::Stored(inner) => comp_size - (inner.end - inner.pos),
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

impl Drop for ZipEntryReader {
    fn drop(&mut self) {
        self.release();
    }
}

// One range read from either backing: slice bytes truncate at the
// archive end for the header probe, exact reads error past it.
fn read_range(file: &std::fs::File, bytes: &Option<Arc<Vec<u8>>>, offset: u64, len: usize, exact: bool, out: &mut Vec<u8>) -> std::io::Result<()> {
    match bytes {
        Some(bytes) => {
            let start = offset as usize;
            let end = (start + len).min(bytes.len());
            if exact && end - start < len {
                return Err(zip_error("zip local name past archive".to_string()));
            }
            out.extend_from_slice(&bytes[start..end]);
        }
        None => {
            out.resize(len, 0);
            read_exact_at(file, out, offset)?;
        }
    }
    Ok(())
}

impl ZipEntryReader {
    pub fn open_shared(
        file: Arc<std::fs::File>,
        file_len: u64,
        bytes: Option<Arc<Vec<u8>>>,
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

        // Header and name in one pread: the directory name length
        // is the local length in every consistent archive, and a
        // mismatch falls back to reading the local name as declared.
        // Small entries fetch their compressed bytes in the same
        // pread, with slack for a short local extra field, so the
        // decoder reads from memory instead of a second syscall.
        // The cap bounds the buffer; larger entries stream.
        if meta.local_offset.checked_add(30).is_none_or(|end| end > file_len) {
            return Err(zip_error("zip local header past archive".to_string()));
        }
        const PREFETCH_MAX_COMP: u64 = 64 * 1024;
        let head_len = 30 + name.len();
        let avail = file_len.saturating_sub(meta.local_offset);
        let read_len = if meta.comp_size <= PREFETCH_MAX_COMP && avail > head_len as u64 {
            head_len + (64 + meta.comp_size as usize).min((avail - head_len as u64) as usize)
        } else {
            head_len
        };
        let mut head = take_buffer();
        read_range(&file, &bytes, meta.local_offset, read_len, false, &mut head)?;
        let header: [u8; 30] = head[..30].try_into().unwrap();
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
        let mut long_name = Vec::new();
        let local_name: &[u8] = if 30 + name_len <= head.len() {
            &head[30..30 + name_len]
        } else {
            read_range(&file, &bytes, meta.local_offset + 30, name_len, true, &mut long_name)?;
            &long_name
        };
        if method != meta.method
            || (local_name != name.as_bytes() && String::from_utf8_lossy(local_name) != name)
        {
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
        let data_rel = 30 + name_len + extra_len;
        let (prefetch, prefetch_pos) =
            if bytes.is_some() {
                return_buffer(head);
                (Vec::new(), 0)
            } else if meta.comp_size <= PREFETCH_MAX_COMP && data_rel + meta.comp_size as usize <= head.len() {
                head.truncate(data_rel + meta.comp_size as usize);
                (head, data_rel)
            } else {
                return_buffer(head);
                (Vec::new(), 0)
            };
        let entry_file = EntryFile {
            file,
            bytes,
            pos: data_start,
            end: data_start + meta.comp_size,
            prefetch,
            prefetch_pos,
        };
        let inner = if meta.method == 0 {
            ZipEntryInner::Stored(entry_file)
        } else {
            ZipEntryInner::Deflate(take_decoder(entry_file))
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
            // Bulk reads decode into the caller buffer, so the
            // entry buffer is allocated only by fill on the small,
            // skip, and materialising paths, not per opened entry.
            buffer: Vec::new(),
            buf_pos: 0,
            buf_len: 0,
            verified: false,
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }
    pub fn remaining(&self) -> u64 {
        self.size.saturating_sub(self.actual) + (self.buf_len - self.buf_pos) as u64
    }

    // Decoder state and the entry buffer are the large allocations
    // behind a stream; guest stream objects can outlive their reads
    // in the heap, so release both at EOF and on close instead of
    // holding one decoder per entry ever opened.
    pub fn release(&mut self) {
        let file = match &self.inner {
            ZipEntryInner::Stored(inner) => inner.file.clone(),
            ZipEntryInner::Deflate(inner) => inner.get_ref().file.clone(),
        };
        let inner = std::mem::replace(&mut self.inner, ZipEntryInner::Stored(EntryFile::empty(file)));
        match inner {
            ZipEntryInner::Stored(mut entry_file) => {
                return_buffer(std::mem::take(&mut entry_file.prefetch));
            }
            ZipEntryInner::Deflate(mut decoder) => {
                return_buffer(std::mem::take(&mut decoder.get_mut().prefetch));
                return_decoder(decoder);
            }
        }
        return_buffer(std::mem::take(&mut self.buffer));
        self.buf_pos = 0;
        self.buf_len = 0;
    }

    fn account(&mut self, n: usize) -> std::io::Result<()> {
        self.actual += n as u64;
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
        Ok(())
    }

    fn fill(&mut self) -> std::io::Result<()> {
        if self.buffer.is_empty() {
            self.buffer = take_buffer();
            self.buffer.resize(self.size.min(ZIP_ENTRY_BUFFER_BYTES as u64).max(1) as usize, 0);
        }
        // One byte past the declared size is enough to prove the
        // decoder overproduces; never decode unbounded output.
        let want =
            (self.size.saturating_sub(self.actual) + 1).min(self.buffer.len() as u64) as usize;
        let n = self.inner.read(&mut self.buffer[..want])?;
        if n == 0 {
            self.verify()?;
            self.release();
            return Ok(());
        }

        self.hasher.update(&self.buffer[..n]);
        self.account(n)?;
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
        if self.buf_pos >= self.buf_len && out.len() < 8192 {
            // Small reads serve from the entry buffer, filled in
            // one decode, instead of decoding, hashing, and
            // charging per guest call. A wrapper stream's own
            // buffering is bypassed on this path, so the reader
            // is where the buffering has to live.
            self.fill()?;
            if self.buf_len == 0 {
                return Ok(0);
            }
        }
        if self.buf_pos >= self.buf_len {
            // Decode straight into the caller buffer for bulk
            // reads; the entry buffer serves small, skip, and
            // materialising reads.
            let want = (self.size.saturating_sub(self.actual) + 1).min(out.len() as u64) as usize;
            let n = self.inner.read(&mut out[..want])?;
            if n == 0 {
                self.verify()?;
                self.release();
                return Ok(0);
            }
            self.hasher.update(&out[..n]);
            self.account(n)?;
            self.budget.lock().unwrap().charge(n as u64)?;
            return Ok(n);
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
    // a declared-size preallocation. Decoding lands in the output
    // directly; the entry buffer only drains bytes a prior small
    // read already filled.
    pub fn read_to_end_capped(&mut self) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        if self.buf_pos < self.buf_len {
            self.budget.lock().unwrap().charge((self.buf_len - self.buf_pos) as u64)?;
            out.extend_from_slice(&self.buffer[self.buf_pos..self.buf_len]);
            self.buf_pos = self.buf_len;
        }
        loop {
            let want = (self.size.saturating_sub(self.actual) + 1)
                .min(ZIP_ENTRY_BUFFER_BYTES as u64) as usize;
            let start = out.len();
            out.resize(start + want, 0);
            let n = self.inner.read(&mut out[start..])?;
            out.truncate(start + n);
            if n == 0 {
                self.verify()?;
                self.release();
                return Ok(out);
            }
            self.hasher.update(&out[start..]);
            self.account(n)?;
            self.budget.lock().unwrap().charge(n as u64)?;
        }
    }
}

// Sequential ZipInputStream state. The guest stream is spooled to a
// temp file in bounded chunks on construction, then entries stream
// from that file through the same central reader and one shared
// actual-bytes budget. The spool is removed on drop.
pub struct ZipInputState {
    pub spool: std::path::PathBuf,
    pub file: Option<Arc<std::fs::File>>,
    pub len: u64,
    pub dir: ZipDir,
    pub index: usize,
    pub current: Option<ZipEntryReader>,
    pub budget: SharedZipBudget,
}

impl ZipInputState {
    // Skip the unread remainder so CRC and budget settle exactly
    // as if the caller had read it, then clear the entry.
    pub fn skip_current(&mut self) -> std::io::Result<()> {
        if let Some(current) = self.current.as_mut() {
            let remaining = current.remaining();
            current.skip(remaining)?;
        }
        self.current = None;
        Ok(())
    }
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
pub(crate) fn dos_fields_to_epoch_ms(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> i64 {
    use chrono::TimeZone as _;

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

pub(crate) fn epoch_ms_to_dos_fields(millis: i64) -> (u16, u8, u8, u8, u8, u8) {
    use chrono::{Datelike as _, TimeZone as _, Timelike as _};

    let Some(local) = chrono::Local.timestamp_millis_opt(millis).single() else {
        return (1980, 1, 1, 0, 0, 0);
    };
    let year = local.year().clamp(1980, 2107) as u16;
    (year, local.month() as u8, local.day() as u8, local.hour() as u8, local.minute() as u8, local.second() as u8)
}

pub(super) fn dos_datetime_to_epoch_ms(dos_date: u16, dos_time: u16) -> i64 {
    let day = (dos_date & 0x1f) as u32;
    let month = ((dos_date >> 5) & 0x0f) as u32;
    let year = ((dos_date >> 9) & 0x7f) as i32 + 1980;
    let second = ((dos_time & 0x1f) as u32) * 2;
    let minute = ((dos_time >> 5) & 0x3f) as u32;
    let hour = ((dos_time >> 11) & 0x1f) as u32;
    dos_fields_to_epoch_ms(year, month, day, hour, minute, second)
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
    read_exact_at(file, &mut tail, tail_start).ok()?;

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
        read_exact_at(file, &mut locator, eocd - 20).ok()?;
        if locator[0..4] != [0x50, 0x4b, 0x06, 0x07] {
            return None;
        }
        let z64_offset = rd64(&locator, 8)?;
        let mut record = [0u8; 56];
        read_exact_at(file, &mut record, z64_offset).ok()?;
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
    let mut reader = std::io::BufReader::with_capacity(ZIP_ENTRY_BUFFER_BYTES, &mut *file);
    let mut consumed = 0u64;
    let mut rest = Vec::new();
    let mut last_dos = (0u16, 0u16, -1i64);
    for _ in 0..total {
        let mut fixed = [0u8; 46];
        reader.read_exact(&mut fixed).ok()?;
        if fixed[0..4] != [0x50, 0x4b, 0x01, 0x02] {
            return None;
        }
        let flags = rd16(&fixed, 8);
        if flags & 0x1 != 0 {
            return None;
        }
        let method = rd16(&fixed, 10);
        let dos = (rd16(&fixed, 14), rd16(&fixed, 12));
        if dos != (last_dos.0, last_dos.1) {
            last_dos = (dos.0, dos.1, dos_datetime_to_epoch_ms(dos.0, dos.1));
        }
        let mod_time_ms = last_dos.2;
        let crc = rd32(&fixed, 16);
        let mut comp_size = rd32(&fixed, 20) as u64;
        let mut size = rd32(&fixed, 24) as u64;
        let name_len = rd16(&fixed, 28) as usize;
        let extra_len = rd16(&fixed, 30) as usize;
        let comment_len = rd16(&fixed, 32) as usize;
        let mut local_offset = rd32(&fixed, 42) as u64;

        rest.resize(name_len + extra_len + comment_len, 0);
        reader.read_exact(&mut rest).ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dos_fields_convert_in_local_zone_and_round_trip() {
        use chrono::TimeZone as _;

        // A fixed DOS stamp is local wall time, not UTC: the epoch
        // must equal chrono Local's reading of the same fields, in
        // whatever zone the host runs. A UTC conversion is off by
        // the zone offset (the Windows -5h report).
        let naive = chrono::NaiveDate::from_ymd_opt(2024, 1, 15).unwrap().and_hms_opt(12, 30, 44).unwrap();
        let expected = chrono::Local.from_local_datetime(&naive).earliest().unwrap().timestamp_millis();
        assert_eq!(dos_fields_to_epoch_ms(2024, 1, 15, 12, 30, 44), expected);

        let (year, month, day, hour, minute, second) = epoch_ms_to_dos_fields(expected);
        assert_eq!((year, month, day, hour, minute, second), (2024, 1, 15, 12, 30, 44));
        assert_eq!(dos_fields_to_epoch_ms(2024, 2, 30, 0, 0, 0), -1);
    }
}
