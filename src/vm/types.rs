use super::*;
/// Structured interpreter error. The message is the Java-visible error
/// identity; the fault report is attached once by the innermost
/// interpreter frame and carried separately, never embedded in (or
/// detected by searching) the message string. Display renders the
/// message followed by the report, exactly once.
#[derive(Debug, Clone)]
pub struct VmError {
    message: String,
    fault_report: Option<String>,
}
impl VmError {
    pub fn new(message: String) -> Self {
        Self { message, fault_report: None }
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn into_message(self) -> String {
        self.message
    }

    pub fn fault_attached(&self) -> bool {
        self.fault_report.is_some()
    }

    pub fn fault_report(&self) -> Option<&str> {
        self.fault_report.as_deref()
    }

    pub fn attach_fault(&mut self, report: String) {
        if self.fault_report.is_none() {
            self.fault_report = Some(report);
        }
    }
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(report) = &self.fault_report {
            write!(f, "\n{}", report)?;
        }
        Ok(())
    }
}

impl std::error::Error for VmError {}

impl From<String> for VmError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for VmError {
    fn from(message: &str) -> Self {
        Self::new(message.to_string())
    }
}

impl std::ops::Deref for VmError {
    type Target = str;

    fn deref(&self) -> &str {
        &self.message
    }
}

impl PartialEq<str> for VmError {
    fn eq(&self, other: &str) -> bool {
        self.message == other
    }
}

impl PartialEq<&str> for VmError {
    fn eq(&self, other: &&str) -> bool {
        self.message == *other
    }
}

#[derive(Debug, Clone)]
pub enum ArrayData {
    Boolean(Vec<u8>),
    Byte(Vec<i8>),
    Char(Vec<u16>),
    Short(Vec<i16>),
    Int(Vec<i32>),
    Long(Vec<i64>),
    Float(Vec<f32>),
    Double(Vec<f64>),
    Object(Vec<ObjectId>),
}

impl ArrayData {
    pub fn len(&self) -> usize {
        match self {
            ArrayData::Boolean(v) => v.len(),
            ArrayData::Byte(v) => v.len(),
            ArrayData::Char(v) => v.len(),
            ArrayData::Short(v) => v.len(),
            ArrayData::Int(v) => v.len(),
            ArrayData::Long(v) => v.len(),
            ArrayData::Float(v) => v.len(),
            ArrayData::Double(v) => v.len(),
            ArrayData::Object(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

}

// Zip stream entry: name, data, method, time millis, comment.
pub type ZipEntry = (String, Vec<u8>, i32, i64, Option<String>);

// One lazy stream pipeline for object and primitive streams. Kind
// tags: 0 int, 1 long, 2 double, 3 object. Values ride as u64 words:
// int zero-extended, long and double raw bits, object heap ids.
// Intermediate operations only append an op; nothing runs until a
// terminal operation pulls, so laziness and short-circuit counts
// match the JDK. `used` enforces the operated-upon rule.
#[derive(Debug, Clone)]
pub enum StreamOp {
    Filter(u32, u8),
    Map(u32, u8, u8),
    Peek(u32, u8),
    FlatMap(u32, u8, u8),
    Distinct(u8),
    Sorted(u32, u8),
    Limit(u64),
    Skip(u64),
    TakeWhile(u32, u8),
    DropWhile(u32, u8),
}

#[derive(Debug, Clone)]
pub enum StreamSource {
    Elems(Vec<u64>),
    Collection(u32),
    Spliterator(u32),
    SpliteratorSupplier(u32),
    Range(i64, i64, bool, u8),
    Iterate { seed: u64, next_fn: u32, pred: u32, kind: u8 },
    Generate(u32, u8),
    Concat(u32, u32),
}

#[derive(Debug, Clone)]
pub struct StreamData {
    pub kind: u8,
    pub source: StreamSource,
    pub ops: Vec<StreamOp>,
    pub used: bool,
    pub close_handlers: Vec<u32>,
}

impl StreamData {
    pub fn elems(kind: u8, elems: Vec<u64>) -> Self {
        Self { kind, source: StreamSource::Elems(elems), ops: Vec::new(), used: false, close_handlers: Vec::new() }
    }

    pub fn objects(elems: Vec<u32>) -> Self {
        Self::elems(3, elems.into_iter().map(|id| id as u64).collect())
    }

    // Every heap id this pipeline keeps alive: source elements and
    // suppliers, operation functions, concat sides, close handlers.
    pub fn mark_ids(&self, push: &mut impl FnMut(u32)) {
        match &self.source {
            StreamSource::Elems(elems) => {
                if self.kind == 3 {
                    for &id in elems {
                        push(id as u32);
                    }
                }
            }
            StreamSource::Collection(id) | StreamSource::Spliterator(id) | StreamSource::SpliteratorSupplier(id) | StreamSource::Generate(id, _) => push(*id),
            StreamSource::Range(..) => {}
            StreamSource::Iterate { seed, next_fn, pred, kind } => {
                if *kind == 3 {
                    push(*seed as u32);
                }
                push(*next_fn);
                push(*pred);
            }
            StreamSource::Concat(a, b) => {
                push(*a);
                push(*b);
            }
        }
        for op in &self.ops {
            match op {
                StreamOp::Filter(f, _) | StreamOp::Map(f, _, _) | StreamOp::Peek(f, _) | StreamOp::FlatMap(f, _, _)
                | StreamOp::Sorted(f, _) | StreamOp::TakeWhile(f, _) | StreamOp::DropWhile(f, _) => push(*f),
                StreamOp::Distinct(_) | StreamOp::Limit(_) | StreamOp::Skip(_) => {}
            }
        }
        for &handler in &self.close_handlers {
            push(handler);
        }
    }
}

#[derive(Debug, Clone)]
pub enum NativeResource {
    Hasher(String, Vec<u8>),
    Buffer(Vec<u8>),
    Stream(StreamData),
    Crc32(crc32fast::Hasher),
    Deflater(std::sync::Arc<std::sync::Mutex<flate2::Compress>>),
    Inflater(std::sync::Arc<std::sync::Mutex<flate2::Decompress>>),
    ZipArchive(Vec<ZipEntry>),
    ZipStream(std::sync::Arc<std::sync::Mutex<super::ZipEntryReader>>),
    ZipInput(std::sync::Arc<std::sync::Mutex<super::ZipInputState>>),
}
