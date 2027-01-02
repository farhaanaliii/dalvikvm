//! Parsed dex model and dex frontend.
//!
//! `DexFile` is immutable parsed data plus the common IR
//! program, inspectable without a Vm and shareable across Vms.
//! Vm-local runtime state lives in `DexRuntime`, owned by each
//! Vm. The `frontend` module emits canonical
//! `dalvikvm_ir::Program` from parsed dex; there is no dex
//! writer.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicUsize, Ordering};
use dalvikvm_ir::clean_class_name;

mod describe;
pub mod frontend;
pub use describe::describe_insn;

pub fn adler32_update(a: u32, b: u32, data: &[u8]) -> (u32, u32) {
    // Deferred modulo: 5552 is the largest chunk for which the b
    // accumulator cannot overflow u32 starting from a, b < 65521 (the
    // standard zlib NMAX). Reducing once per chunk instead of twice
    // per byte matters here because the dex checksum runs over the
    // whole file on every parse.
    let (mut a, mut b) = (a % 65521, b % 65521);

    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }

        a %= 65521;
        b %= 65521;
    }

    (a, b)
}

pub fn adler32(data: &[u8]) -> u32 {
    let (a, b) = adler32_update(1, 0, data);
    (b << 16) | a
}

const MAX_ANNOTATION_DEPTH: usize = 64;
const NO_INDEX: u32 = 0xffff_ffff;

fn check_table(bytes: &[u8], offset: u32, count: u32, entry_size: usize, name: &str) -> Result<(), String> {
    if count == 0 {
        return Ok(());
    }

    let offset = offset as usize;
    if offset >= bytes.len() || count as usize > (bytes.len() - offset) / entry_size {
        return Err(format!("DEX {} table of {} entries at offset {} exceeds file size {}", name, count, offset, bytes.len()));
    }

    Ok(())
}

fn check_count(count: usize, remaining: usize, min_entry_size: usize, name: &str) -> Result<(), String> {
    if count > remaining / min_entry_size {
        return Err(format!("DEX {} count {} exceeds {} remaining bytes", name, count, remaining));
    }

    Ok(())
}

fn amplification_budget(file_size: usize) -> usize {
    file_size.saturating_mul(32).saturating_add(16 * 1024 * 1024)
}

fn charge_amplification(total: &AtomicUsize, amount: usize, budget: usize, name: &str) -> Result<(), String> {
    let mut current = total.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(amount).ok_or_else(|| format!("DEX {} size overflow", name))?;
        match total.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => {
                current = next;
                break;
            }
            Err(actual) => current = actual,
        }
    }
    if current > budget {
        return Err(format!("DEX {} materialized size exceeds amplification budget {}", name, budget));
    }

    Ok(())
}

fn read_type_list(bytes: &[u8], offset: usize, types_len: usize, name: &str, materialized: &AtomicUsize, budget: usize) -> Result<Vec<u16>, String> {
    let mut reader = BinaryReader::at(bytes, offset);
    let count = reader.read_u32()? as usize;
    check_count(count, reader.remaining(), 2, name)?;
    charge_amplification(materialized, count * 2, budget, name)?;

    let mut list = Vec::with_capacity(count);
    for _ in 0..count {
        let type_idx = reader.read_u16()?;
        if type_idx as usize >= types_len {
            return Err(format!("DEX {} type_idx {} out of bounds ({} types)", name, type_idx, types_len));
        }

        list.push(type_idx);
    }

    Ok(list)
}

fn read_encoded_fields(reader: &mut BinaryReader, count: u32, fields_len: usize, materialized: &AtomicUsize, budget: usize) -> Result<Vec<EncodedField>, String> {
    charge_amplification(materialized, count as usize * 8, budget, "encoded fields")?;
    let mut fields = Vec::new();
    let mut last_idx: u32 = 0;
    for _ in 0..count {
        let diff = reader.read_uleb128()?;
        last_idx = last_idx.checked_add(diff).ok_or_else(|| "DEX field index overflow".to_string())?;
        if last_idx as usize >= fields_len {
            return Err(format!("DEX encoded field_idx {} out of bounds ({} fields)", last_idx, fields_len));
        }

        let flags = reader.read_uleb128()?;
        fields.push(EncodedField { field_idx: last_idx, access_flags: flags });
    }

    Ok(fields)
}

fn read_encoded_methods(bytes: &[u8], reader: &mut BinaryReader, count: u32, methods_len: usize, materialized: &AtomicUsize, budget: usize) -> Result<Vec<EncodedMethod>, String> {
    charge_amplification(materialized, count as usize * 32, budget, "encoded methods")?;
    let mut methods = Vec::new();
    let mut last_idx: u32 = 0;
    for _ in 0..count {
        let diff = reader.read_uleb128()?;
        last_idx = last_idx.checked_add(diff).ok_or_else(|| "DEX method index overflow".to_string())?;
        if last_idx as usize >= methods_len {
            return Err(format!("DEX encoded method_idx {} out of bounds ({} methods)", last_idx, methods_len));
        }

        let flags = reader.read_uleb128()?;
        let code_off = reader.read_uleb128()?;
        let code = if code_off != 0 {
            Some(Arc::new(DexFile::parse_code_item(bytes, code_off as usize, materialized, budget)?))
        } else {
            None
        };

        methods.push(EncodedMethod { method_idx: last_idx, access_flags: flags, code });
    }

    Ok(methods)
}

fn check_index(idx: usize, len: usize, what: &str, table: &str) -> Result<(), String> {
    if idx >= len {
        return Err(format!("DEX {} {} out of bounds ({} {})", what, idx, len, table));
    }

    Ok(())
}

pub struct BinaryReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinaryReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn at(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos;
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn read_u8(&mut self) -> Result<u8, String> {
        if self.pos >= self.data.len() {
            return Err("Unexpected end of data".to_string());
        }
        let val = self.data[self.pos];
        self.pos += 1;
        Ok(val)
    }

    pub fn read_u16(&mut self) -> Result<u16, String> {
        if self.pos + 2 > self.data.len() {
            return Err("Unexpected end of data".to_string());
        }
        let val = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(val)
    }

    pub fn read_u32(&mut self) -> Result<u32, String> {
        if self.pos + 4 > self.data.len() {
            return Err("Unexpected end of data".to_string());
        }
        let val = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(val)
    }

    pub fn read_uleb128(&mut self) -> Result<u32, String> {
        let mut result: u32 = 0;
        let mut shift = 0;
        loop {
            let byte = self.read_u8()?;
            if shift == 28 && byte > 0x0f {
                return Err("Malformed ULEB128".to_string());
            }

            result |= ((byte & 0x7f) as u32) << shift;
            if (byte & 0x80) == 0 {
                break;
            }

            shift += 7;
        }

        Ok(result)
    }

    pub fn read_sleb128(&mut self) -> Result<i32, String> {
        let mut result: i32 = 0;
        let mut shift = 0;
        let mut byte;
        loop {
            byte = self.read_u8()?;
            if shift == 28 && !matches!(byte, 0x00..=0x07 | 0x78..=0x7f) {
                return Err("Malformed SLEB128".to_string());
            }

            result |= ((byte & 0x7f) as i32) << shift;
            shift += 7;
            if (byte & 0x80) == 0 {
                break;
            }
        }

        if shift < 32 && (byte & 0x40) != 0 {
            result |= -1 << shift;
        }
        Ok(result)
    }

    pub fn read_mutf8(&mut self) -> Result<String, String> {
        let utf16_size = self.read_uleb128()? as usize;
        if utf16_size > self.remaining() {
            return Err("DEX string length exceeds remaining bytes".to_string());
        }

        let mut bytes = Vec::new();
        loop {
            let b = self.read_u8()?;
            if b == 0 {
                break;
            }
            bytes.push(b);
        }

        if bytes.iter().all(|&b| b < 0x80) {
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }

        let mut units: Vec<u16> = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            let b1 = bytes[i];
            i += 1;

            if b1 < 0x80 {
                units.push(b1 as u16);
            } else if (b1 & 0xe0) == 0xc0 {
                if i >= bytes.len() {
                    return Err("Truncated MUTF-8 sequence".to_string());
                }
                let b2 = bytes[i];
                i += 1;
                let ch = (((b1 & 0x1f) as u16) << 6) | ((b2 & 0x3f) as u16);
                units.push(ch);
            } else if (b1 & 0xf0) == 0xe0 {
                if i + 1 >= bytes.len() {
                    return Err("Truncated MUTF-8 sequence".to_string());
                }
                let b2 = bytes[i];
                let b3 = bytes[i + 1];
                i += 2;
                let ch = (((b1 & 0x0f) as u32) << 12)
                    | (((b2 & 0x3f) as u32) << 6)
                    | ((b3 & 0x3f) as u32);
                units.push(ch as u16);
            } else {
                units.push(0xFFFD);
            }
        }

        Ok(String::from_utf16_lossy(&units))
    }
}

#[derive(Debug, Clone)]
pub struct DexHeader {
    pub magic: [u8; 8],
    pub checksum: u32,
    pub signature: [u8; 20],

    pub file_size: u32,
    pub header_size: u32,
    pub endian_tag: u32,

    pub link_size: u32,
    pub link_off: u32,
    pub map_off: u32,

    pub string_ids_size: u32,
    pub string_ids_off: u32,

    pub type_ids_size: u32,
    pub type_ids_off: u32,

    pub proto_ids_size: u32,
    pub proto_ids_off: u32,

    pub field_ids_size: u32,
    pub field_ids_off: u32,

    pub method_ids_size: u32,
    pub method_ids_off: u32,

    pub class_defs_size: u32,
    pub class_defs_off: u32,

    pub data_size: u32,
    pub data_off: u32,
}

#[derive(Debug, Clone)]
pub struct ProtoId {
    pub shorty_idx: u32,
    pub return_type_idx: u32,
    pub parameters: Vec<u16>,
    pub signature: String,
}

#[derive(Debug, Clone)]
pub struct FieldId {
    pub class_idx: u16,
    pub type_idx: u16,
    pub name_idx: u32,
}

#[derive(Debug, Clone)]
pub struct MethodId {
    pub class_idx: u16,
    pub proto_idx: u16,
    pub name_idx: u32,
}

#[derive(Debug, Clone)]
pub struct EncodedField {
    pub field_idx: u32,
    pub access_flags: u32,
}

#[derive(Debug, Clone)]
pub struct EncodedMethod {
    pub method_idx: u32,
    pub access_flags: u32,
    pub code: Option<Arc<CodeItem>>,
}

#[derive(Debug, Clone)]
pub struct TryItem {
    pub start_addr: u32,
    pub insn_count: u16,
    pub handler_off: u16,
}

#[derive(Debug, Clone)]
pub struct CatchHandler {
    pub offset: u16,
    pub pairs: Vec<(u32, u32)>,
    pub catch_all_addr: Option<u32>,
}

#[derive(Debug)]
pub struct CodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub tries_size: u16,

    pub debug_info_off: u32,
    pub insns_size: u32,
    pub insns: Vec<u16>,

    pub tries: Vec<TryItem>,
    pub handlers: Vec<CatchHandler>,

    #[doc(hidden)]
    pub predecoded: OnceLock<dalvikvm_ir::opcode::PredecodedCode>,
    pub(crate) ir: OnceLock<Result<Arc<dalvikvm_ir::Code>, String>>,
    pub(crate) debug_lines: OnceLock<Vec<(dalvikvm_ir::InsnId, u32)>>,
}

impl CodeItem {
    pub fn new(registers_size: u16, ins_size: u16, outs_size: u16, insns: Vec<u16>) -> Self {
        let item = Self {
            registers_size,
            ins_size,
            outs_size,
            tries_size: 0,
            debug_info_off: 0,
            insns_size: insns.len() as u32,
            insns,
            tries: Vec::new(),
            handlers: Vec::new(),
            predecoded: OnceLock::new(),
            ir: OnceLock::new(),
            debug_lines: OnceLock::new(),
        };
        let _ = item.ir.set(crate::frontend::emit_synthetic(&item).map(Arc::new));
        item
    }

    #[doc(hidden)]
    pub fn predecoded(&self, dex: &DexFile) -> Result<&dalvikvm_ir::opcode::PredecodedCode, String> {
        if let Some(pre) = self.predecoded.get() {
            return Ok(pre);
        }
        if let Some(ir) = self.ir.get() {
            let ir = ir.clone()?;
            return Ok(self.predecoded.get_or_init(|| dalvikvm_ir::opcode::predecode_ir(&ir)));
        }
        let (ir, pre) = crate::frontend::emit_and_predecode(dex, self)?;
        let _ = self.ir.set(Ok(ir));
        Ok(self.predecoded.get_or_init(|| pre))
    }
}

impl Clone for CodeItem {
    fn clone(&self) -> Self {
        Self {
            registers_size: self.registers_size,
            ins_size: self.ins_size,
            outs_size: self.outs_size,
            tries_size: self.tries_size,
            debug_info_off: self.debug_info_off,
            insns_size: self.insns_size,
            insns: self.insns.clone(),
            tries: self.tries.clone(),
            handlers: self.handlers.clone(),
            predecoded: OnceLock::new(),
            ir: { let cell = OnceLock::new(); if let Some(ir) = self.ir.get() { let _ = cell.set(ir.clone()); } cell },
            debug_lines: { let cell = OnceLock::new(); if let Some(lines) = self.debug_lines.get() { let _ = cell.set(lines.clone()); } cell },
        }
    }
}

#[derive(Debug, Clone)]
pub struct EncodedAnnotation {
    pub visibility: u8,
    pub type_name: String,
    pub elements: HashMap<String, AnnotationValue>,
}

#[derive(Debug, Clone)]
pub enum AnnotationValue {
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    Type(String),
    Field(String, String),
    Enum(String, String),
    MethodHandle(u32),
    MethodType(u32),
    Array(Vec<AnnotationValue>),
    Annotation(EncodedAnnotation),
    Null,
    Boolean(bool),
}

#[derive(Debug, Clone)]
pub struct ClassDef {
    pub class_idx: u32,
    pub access_flags: u32,
    pub superclass_idx: u32,

    pub interfaces: Vec<u16>,
    pub source_file_idx: u32,
    pub static_values_off: u32,

    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,

    pub annotations: Vec<EncodedAnnotation>,
    pub field_annotations: HashMap<String, Vec<EncodedAnnotation>>,
    pub method_annotations: HashMap<u32, Vec<EncodedAnnotation>>,
    /// Method index to one annotation list per parameter.
    pub parameter_annotations: HashMap<u32, Vec<Vec<EncodedAnnotation>>>,
    /// Encoded-array initial values aligned with static fields.
    pub static_values: Vec<AnnotationValue>,
}


// Field map: DexFile is the parsed model only. Immutable parsed
// data (header, string/type/proto/field/method tables, class defs
// with annotations and static values, class map, type names, raw
// bytes) and the common IR program plus the derived debug index
// live here and hold no Vm-local ids, so one parsed dex can be
// inspected without a Vm and shared across Vms. Everything a Vm
// resolves at runtime (interned string ids, class object ids,
// static field slots and declaring classes) lives in DexRuntime,
// owned by the Vm in a vec parallel to its dex_files.
pub struct DexFile {
    pub header: DexHeader,

    pub strings: Vec<String>,
    pub types: Vec<u32>,
    pub protos: Vec<ProtoId>,
    pub fields: Vec<FieldId>,
    pub methods: Vec<MethodId>,
    pub class_defs: Vec<ClassDef>,

    class_map: HashMap<String, usize>,
    pub type_names: Vec<String>,

    pub raw_bytes: Arc<Vec<u8>>,
    program: OnceLock<Result<dalvikvm_ir::SharedProgram, String>>,
    debug_index: OnceLock<HashMap<u32, (usize, usize, bool)>>,
}

/// Runtime state one Vm resolved against one parsed dex. Heap ids
/// and static-slot indices are Vm-local, so this never lives in
/// DexFile: two Vms sharing a parsed dex each own their runtime
/// and can never hand each other an id or slot. Cells are atomic
/// because guest threads of the owning Vm read them concurrently.
pub struct DexRuntime {
    #[doc(hidden)]
    pub interned_string_ids: Box<[std::sync::atomic::AtomicU32]>,
    #[doc(hidden)]
    pub class_object_ids: Box<[std::sync::atomic::AtomicU32]>,
    #[doc(hidden)]
    pub static_field_declaring_classes: Box<[dalvikvm_ir::opcode::BakedCell<(u64, String, bool)>]>,
    #[doc(hidden)]
    pub static_field_slots: Box<[std::sync::atomic::AtomicU32]>,
}

impl DexRuntime {
    pub fn new(dex: &DexFile) -> Self {
        Self {
            interned_string_ids: (0..dex.strings.len()).map(|_| std::sync::atomic::AtomicU32::new(0)).collect(),
            class_object_ids: (0..dex.types.len()).map(|_| std::sync::atomic::AtomicU32::new(0)).collect(),
            static_field_declaring_classes: (0..dex.fields.len()).map(|_| dalvikvm_ir::opcode::BakedCell::new()).collect(),
            static_field_slots: (0..dex.fields.len()).map(|_| std::sync::atomic::AtomicU32::new(u32::MAX)).collect(),
        }
    }

    #[doc(hidden)]
    pub fn reset(&self) {
        for cell in &self.static_field_slots {
            cell.store(u32::MAX, std::sync::atomic::Ordering::Relaxed);
        }
        for cell in self.interned_string_ids.iter().chain(self.class_object_ids.iter()) {
            cell.store(0, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

// Class defs parse independently from immutable dex bytes and the
// already parsed string, type, field, and method tables. Above the
// threshold they parse on bounded scoped workers with stride
// assignment for balance, then merge in class index order. The
// first error by class index wins, exactly as the sequential loop
// reported it. Small dex files stay sequential and spawn nothing.
// If the OS refuses a worker spawn under resource pressure, that
// worker stride parses sequentially on the calling thread instead
// of panicking; order, first error, and output are unchanged.
const PARALLEL_CLASS_DEFS_MIN: usize = 512;
const PARALLEL_CLASS_DEFS_AUTO_WORKERS: usize = 4;

/// Automatic class-def parse worker count: OS cores capped at 4.
/// If the OS does not report a core count, parse sequentially.
pub fn auto_parse_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(PARALLEL_CLASS_DEFS_AUTO_WORKERS)
}

fn parse_class_defs(bytes: &[u8], class_defs_off: u32, class_defs_size: u32, tables: ClassDefTables<'_>, threads: usize, materialized: &AtomicUsize, budget: usize) -> Result<Vec<ClassDef>, String> {
    let count = class_defs_size as usize;
    let workers = threads.max(1).min(count.max(1));
    if count < PARALLEL_CLASS_DEFS_MIN || workers <= 1 {
        return (0..count).map(|i| parse_class_def(bytes, class_defs_off, i, tables, materialized, budget)).collect();
    }
    parse_class_defs_workers(bytes, class_defs_off, count, tables, ClassDefWorkers { workers, spawn_budget: workers }, materialized, budget)
}

type ClassDefTables<'a> = (&'a [String], &'a [u32], &'a [FieldId], &'a [MethodId], &'a [ProtoId]);

#[derive(Clone, Copy)]
struct ClassDefWorkers {
    workers: usize,
    spawn_budget: usize,
}
type StrideResults = Vec<Option<Result<ClassDef, String>>>;

// spawn_budget caps how many worker spawns are attempted; strides
// beyond it take the same sequential path as a refused spawn. The
// production caller passes the full worker count, tests pass less
// to pin the spawn-failure fallback deterministically, since a real
// OS refusal cannot be forced inside the test process.
fn parse_class_defs_workers(bytes: &[u8], class_defs_off: u32, count: usize, tables: ClassDefTables<'_>, plan: ClassDefWorkers, materialized: &AtomicUsize, budget: usize) -> Result<Vec<ClassDef>, String> {
    let ClassDefWorkers { workers, spawn_budget } = plan;
    let parse_stride = |worker: usize| {
        (worker..count).step_by(workers)
            .map(|i| Some(parse_class_def(bytes, class_defs_off, i, tables, materialized, budget)))
            .collect::<StrideResults>()
    };

    let mut slots: Vec<StrideResults> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        let mut done: Vec<Option<StrideResults>> = (0..workers).map(|_| None).collect();
        for (worker, slot) in done.iter_mut().enumerate() {
            let spawned = if worker < spawn_budget {
                std::thread::Builder::new().spawn_scoped(scope, move || parse_stride(worker)).ok()
            } else {
                None
            };
            match spawned {
                Some(handle) => handles.push((worker, handle)),
                None => *slot = Some(parse_stride(worker)),
            }
        }
        for (worker, handle) in handles {
            done[worker] = Some(match handle.join() {
                Ok(results) => results,
                Err(payload) => std::panic::resume_unwind(payload),
            });
        }
        done.into_iter().map(|slot| slot.expect("class def stride filled by worker or fallback")).collect()
    });

    (0..count).map(|i| slots[i % workers][i / workers].take().expect("class def result slot filled by its worker")).collect()
}

fn parse_class_def(bytes: &[u8], class_defs_off: u32, i: usize, tables: ClassDefTables<'_>, materialized: &AtomicUsize, budget: usize) -> Result<ClassDef, String> {
    let (strings, types, fields, methods, protos) = tables;
    let offset_pos = class_defs_off as usize + i * 32;
    let mut def_reader = BinaryReader::at(bytes, offset_pos);
    let class_idx = def_reader.read_u32()?;
    let access_flags = def_reader.read_u32()?;
    let superclass_idx = def_reader.read_u32()?;
    let interfaces_off = def_reader.read_u32()? as usize;
    let source_file_idx = def_reader.read_u32()?;
    let annotations_off = def_reader.read_u32()?;
    let class_data_off = def_reader.read_u32()? as usize;
    let static_values_off = def_reader.read_u32()?;

    if class_idx as usize >= types.len() {
        return Err(format!("DEX class_def class_idx {} out of bounds ({} types)", class_idx, types.len()));
    }

    if superclass_idx != NO_INDEX && superclass_idx as usize >= types.len() {
        return Err(format!("DEX class_def superclass_idx {} out of bounds ({} types)", superclass_idx, types.len()));
    }

    if source_file_idx != NO_INDEX && source_file_idx as usize >= strings.len() {
        return Err(format!("DEX class_def source_file_idx {} out of bounds ({} strings)", source_file_idx, strings.len()));
    }

    let interfaces = if interfaces_off != 0 {
        read_type_list(bytes, interfaces_off, types.len(), "interface", materialized, budget)?
    } else {
        Vec::new()
    };

    let mut static_fields = Vec::new();
    let mut instance_fields = Vec::new();
    let mut direct_methods = Vec::new();
    let mut virtual_methods = Vec::new();

    if class_data_off != 0 {
        let mut data_reader = BinaryReader::at(bytes, class_data_off);
        let static_fields_size = data_reader.read_uleb128()?;
        let instance_fields_size = data_reader.read_uleb128()?;
        let direct_methods_size = data_reader.read_uleb128()?;
        let virtual_methods_size = data_reader.read_uleb128()?;

        let remaining = data_reader.remaining();
        check_count(static_fields_size as usize, remaining, 2, "static fields")?;
        check_count(instance_fields_size as usize, remaining, 2, "instance fields")?;
        check_count(direct_methods_size as usize, remaining, 3, "direct methods")?;
        check_count(virtual_methods_size as usize, remaining, 3, "virtual methods")?;

        static_fields = read_encoded_fields(&mut data_reader, static_fields_size, fields.len(), materialized, budget)?;
        instance_fields = read_encoded_fields(&mut data_reader, instance_fields_size, fields.len(), materialized, budget)?;
        direct_methods = read_encoded_methods(bytes, &mut data_reader, direct_methods_size, methods.len(), materialized, budget)?;
        virtual_methods = read_encoded_methods(bytes, &mut data_reader, virtual_methods_size, methods.len(), materialized, budget)?;
    }

    let mut declared_parameters = HashMap::new();
    for method in direct_methods.iter().chain(&virtual_methods) {
        let proto_idx = methods[method.method_idx as usize].proto_idx as usize;
        let proto = protos.get(proto_idx).ok_or_else(|| format!("DEX method {} proto_idx {} out of bounds ({} protos)", method.method_idx, proto_idx, protos.len()))?;
        declared_parameters.entry(method.method_idx).or_insert(proto.parameters.len());
    }
    let (annotations, field_annotations, method_annotations, parameter_annotations) = if annotations_off != 0 {
        parse_annotations_directory(bytes, annotations_off as usize, &declared_parameters, methods.len(), &AnnotationContext { strings, types, fields, materialized, budget })?
    } else {
        (Vec::new(), HashMap::new(), HashMap::new(), HashMap::new())
    };

    let static_values = if static_values_off != 0 {
        let mut reader = BinaryReader::at(bytes, static_values_off as usize);
        let count = reader.read_uleb128()? as usize;
        check_count(count, reader.remaining(), 1, "static values")?;
        charge_amplification(materialized, count * 32, budget, "static values")?;
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(parse_encoded_value(
                &mut reader, strings, types, fields, 0, materialized, budget,
            )?);
        }
        values
    } else {
        Vec::new()
    };

    Ok(ClassDef {
        class_idx,
        access_flags,
        superclass_idx,
        interfaces,
        source_file_idx,
        static_values_off,
        static_fields,
        instance_fields,
        direct_methods,
        virtual_methods,
        annotations,
        field_annotations,
        method_annotations,
        parameter_annotations,
        static_values,
    })
}

impl DexFile {
    /// Parse with the automatic worker count, see
    /// [`auto_parse_threads`].
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_with_threads(bytes, auto_parse_threads())
    }

    /// Parse with an explicit class-def worker count, honored
    /// exactly above the small-dex threshold; 1 parses
    /// sequentially and spawns nothing. Class order and the first
    /// error by class index are identical at every count, and a
    /// refused worker spawn falls back to sequential parsing for
    /// that stride instead of panicking.
    pub fn parse_with_threads(bytes: &[u8], threads: usize) -> Result<Self, String> {
        if bytes.len() < 112 {
            return Err("Invalid DEX file: smaller than header size".to_string());
        }

        let magic = &bytes[0..8];
        if magic != b"dex\n035\0"
            && magic != b"dex\n037\0"
            && magic != b"dex\n038\0"
            && magic != b"dex\n039\0"
        {
            return Err(format!("Invalid or unsupported DEX magic {:?}: supported versions are 035, 037, 038, 039", String::from_utf8_lossy(magic)));
        }

        let calculated_checksum = adler32(&bytes[12..]);
        let mut reader = BinaryReader::new(bytes);

        let mut magic_arr = [0u8; 8];
        magic_arr.copy_from_slice(&bytes[0..8]);
        reader.set_pos(8);
        let checksum = reader.read_u32()?;
        if checksum != calculated_checksum {
            return Err("DEX Adler32 checksum mismatch".to_string());
        }

        let mut signature = [0u8; 20];
        signature.copy_from_slice(&bytes[12..32]);
        reader.set_pos(32);

        let file_size = reader.read_u32()?;
        let header_size = reader.read_u32()?;
        let endian_tag = reader.read_u32()?;
        let link_size = reader.read_u32()?;
        let link_off = reader.read_u32()?;
        let map_off = reader.read_u32()?;

        let string_ids_size = reader.read_u32()?;
        let string_ids_off = reader.read_u32()?;

        let type_ids_size = reader.read_u32()?;
        let type_ids_off = reader.read_u32()?;

        let proto_ids_size = reader.read_u32()?;
        let proto_ids_off = reader.read_u32()?;

        let field_ids_size = reader.read_u32()?;
        let field_ids_off = reader.read_u32()?;

        let method_ids_size = reader.read_u32()?;
        let method_ids_off = reader.read_u32()?;

        let class_defs_size = reader.read_u32()?;
        let class_defs_off = reader.read_u32()?;

        let data_size = reader.read_u32()?;
        let data_off = reader.read_u32()?;

        let header = DexHeader {
            magic: magic_arr,
            checksum,
            signature,

            file_size,
            header_size,
            endian_tag,

            link_size,
            link_off,
            map_off,

            string_ids_size,
            string_ids_off,

            type_ids_size,
            type_ids_off,

            proto_ids_size,
            proto_ids_off,

            field_ids_size,
            field_ids_off,

            method_ids_size,
            method_ids_off,

            class_defs_size,
            class_defs_off,

            data_size,
            data_off,
        };

        if header_size < 112 || endian_tag != 0x1234_5678 {
            return Err("Invalid DEX header size or endian tag".to_string());
        }

        if file_size as usize > bytes.len() {
            return Err("DEX file_size exceeds actual file length".to_string());
        }

        check_table(bytes, string_ids_off, string_ids_size, 4, "string_ids")?;
        check_table(bytes, type_ids_off, type_ids_size, 4, "type_ids")?;
        check_table(bytes, proto_ids_off, proto_ids_size, 12, "proto_ids")?;
        check_table(bytes, field_ids_off, field_ids_size, 8, "field_ids")?;
        check_table(bytes, method_ids_off, method_ids_size, 8, "method_ids")?;
        check_table(bytes, class_defs_off, class_defs_size, 32, "class_defs")?;

        let budget = amplification_budget(bytes.len());
        let materialized = AtomicUsize::new(0);

        let mut strings = Vec::with_capacity(string_ids_size as usize);
        for i in 0..string_ids_size {
            let offset_pos = string_ids_off as usize + i as usize * 4;
            let mut off_reader = BinaryReader::at(bytes, offset_pos);
            let str_off = off_reader.read_u32()? as usize;
            let mut str_reader = BinaryReader::at(bytes, str_off);
            let string = str_reader.read_mutf8()?;
            charge_amplification(&materialized, string.len(), budget, "strings")?;
            strings.push(string);
        }

        let mut types = Vec::with_capacity(type_ids_size as usize);
        for i in 0..type_ids_size {
            let offset_pos = type_ids_off as usize + i as usize * 4;
            let mut type_reader = BinaryReader::at(bytes, offset_pos);
            let string_idx = type_reader.read_u32()?;
            check_index(string_idx as usize, strings.len(), "type_id string_idx", "strings")?;
            types.push(string_idx);
        }

        let mut protos = Vec::with_capacity(proto_ids_size as usize);
        for i in 0..proto_ids_size {
            let offset_pos = proto_ids_off as usize + i as usize * 12;
            let mut proto_reader = BinaryReader::at(bytes, offset_pos);
            let shorty_idx = proto_reader.read_u32()?;
            let return_type_idx = proto_reader.read_u32()?;
            let parameters_off = proto_reader.read_u32()? as usize;

            check_index(shorty_idx as usize, strings.len(), "proto_id shorty_idx", "strings")?;
            check_index(return_type_idx as usize, types.len(), "proto_id return_type_idx", "types")?;

            let parameters = if parameters_off != 0 {
                read_type_list(bytes, parameters_off, types.len(), "proto parameter", &materialized, budget)?
            } else {
                Vec::new()
            };

            let get_type = |idx: u32| -> &str {
                types.get(idx as usize)
                    .and_then(|&s_idx| strings.get(s_idx as usize))
                    .map(|s| s.as_str())
                    .unwrap_or("")
            };

            let ret = get_type(return_type_idx);
            let signature_len = 2usize
                .checked_add(ret.len())
                .and_then(|n| parameters.iter().try_fold(n, |acc, &p_idx| acc.checked_add(get_type(p_idx as u32).len())))
                .ok_or_else(|| "DEX proto signature size overflow".to_string())?;
            charge_amplification(&materialized, signature_len, budget, "proto signatures")?;

            let mut signature = String::with_capacity(signature_len);
            signature.push('(');
            for &p_idx in &parameters {
                signature.push_str(get_type(p_idx as u32));
            }

            signature.push(')');
            signature.push_str(ret);

            protos.push(ProtoId {
                shorty_idx,
                return_type_idx,
                parameters,
                signature,
            });
        }

        let mut fields = Vec::with_capacity(field_ids_size as usize);
        for i in 0..field_ids_size {
            let offset_pos = field_ids_off as usize + i as usize * 8;
            let mut field_reader = BinaryReader::at(bytes, offset_pos);
            let field = FieldId {
                class_idx: field_reader.read_u16()?,
                type_idx: field_reader.read_u16()?,
                name_idx: field_reader.read_u32()?,
            };
            check_index(field.class_idx as usize, types.len(), "field_id class_idx", "types")?;
            check_index(field.type_idx as usize, types.len(), "field_id type_idx", "types")?;
            check_index(field.name_idx as usize, strings.len(), "field_id name_idx", "strings")?;
            fields.push(field);
        }

        let mut methods = Vec::with_capacity(method_ids_size as usize);
        for i in 0..method_ids_size {
            let offset_pos = method_ids_off as usize + i as usize * 8;
            let mut meth_reader = BinaryReader::at(bytes, offset_pos);
            let method = MethodId {
                class_idx: meth_reader.read_u16()?,
                proto_idx: meth_reader.read_u16()?,
                name_idx: meth_reader.read_u32()?,
            };
            check_index(method.class_idx as usize, types.len(), "method_id class_idx", "types")?;
            check_index(method.proto_idx as usize, protos.len(), "method_id proto_idx", "protos")?;
            check_index(method.name_idx as usize, strings.len(), "method_id name_idx", "strings")?;
            methods.push(method);
        }

        let class_defs = parse_class_defs(bytes, class_defs_off, class_defs_size, (&strings, &types, &fields, &methods, &protos), threads, &materialized, budget)?;

        let mut class_map = HashMap::new();
        for (i, def) in class_defs.iter().enumerate() {
            let str_idx = types.get(def.class_idx as usize).copied().unwrap_or(NO_INDEX) as usize;
            if let Some(name) = strings.get(str_idx) {
                charge_amplification(&materialized, name.len(), budget, "class names")?;
                if class_map.insert(name.clone(), i).is_some() {
                    return Err(format!("DEX duplicate class definition for {}", name));
                }
            }
        }

        let mut type_names = Vec::with_capacity(types.len());
        for &str_idx in &types {
            let name = strings.get(str_idx as usize).cloned().unwrap_or_default();
            charge_amplification(&materialized, name.len(), budget, "type names")?;
            type_names.push(name);
        }

        Ok(Self {
            header,
            strings,
            types,
            protos,
            fields,
            methods,
            class_defs,
            class_map,
            type_names,
            raw_bytes: Arc::new(bytes.to_vec()),
            program: OnceLock::new(),
            debug_index: OnceLock::new(),
        })
    }

    fn parse_code_item(bytes: &[u8], offset: usize, materialized: &AtomicUsize, budget: usize) -> Result<CodeItem, String> {
        let mut reader = BinaryReader::at(bytes, offset);
        let registers_size = reader.read_u16()?;
        let ins_size = reader.read_u16()?;
        let outs_size = reader.read_u16()?;
        let tries_size = reader.read_u16()?;

        let debug_info_off = reader.read_u32()?;
        let insns_size = reader.read_u32()?;

        check_count(insns_size as usize, reader.remaining(), 2, "code insns")?;
        charge_amplification(materialized, insns_size as usize * 2, budget, "code insns")?;
        let mut insns = Vec::with_capacity(insns_size as usize);
        for _ in 0..insns_size {
            insns.push(reader.read_u16()?);
        }

        let mut tries = Vec::new();
        let mut handlers = Vec::new();

        if tries_size > 0 {
            if insns_size % 2 == 1 {
                let _pad = reader.read_u16()?;
            }

            check_count(tries_size as usize, reader.remaining(), 8, "code tries")?;
            charge_amplification(materialized, tries_size as usize * 8, budget, "code tries")?;
            tries.reserve(tries_size as usize);
            for _ in 0..tries_size {
                tries.push(TryItem {
                    start_addr: reader.read_u32()?,
                    insn_count: reader.read_u16()?,
                    handler_off: reader.read_u16()?,
                });
            }

            let handlers_base = reader.pos();
            let handlers_count = reader.read_uleb128()?;
            check_count(handlers_count as usize, reader.remaining(), 1, "catch handlers")?;
            charge_amplification(materialized, handlers_count as usize * 32, budget, "catch handlers")?;
            for _ in 0..handlers_count {
                let handler_offset = u16::try_from(reader.pos() - handlers_base).map_err(|_| "DEX catch handler offset exceeds u16".to_string())?;
                let size = reader.read_sleb128()?;
                let abs_size = size.unsigned_abs();
                check_count(abs_size as usize, reader.remaining(), 2, "catch handler pairs")?;
                charge_amplification(materialized, abs_size as usize * 8, budget, "catch handler pairs")?;
                let mut pairs = Vec::with_capacity(abs_size as usize);
                for _ in 0..abs_size {
                    let type_idx = reader.read_uleb128()?;
                    let addr = reader.read_uleb128()?;
                    pairs.push((type_idx, addr));
                }

                let catch_all_addr = if size <= 0 {
                    Some(reader.read_uleb128()?)
                } else {
                    None
                };

                handlers.push(CatchHandler {
                    offset: handler_offset,
                    pairs,
                    catch_all_addr,
                });
            }
        }

        Ok(CodeItem {
            registers_size,
            ins_size,
            outs_size,
            tries_size,
            debug_info_off,
            insns_size,
            insns,
            tries,
            handlers,
            predecoded: OnceLock::new(),
            ir: OnceLock::new(),
            debug_lines: OnceLock::new(),
        })
    }

    /// The canonical IR for this dex, emitted once by the dex
    /// frontend. Predecode and the interpreter read only this;
    /// the parsed tables above are frontend input and caches.
    pub fn program(&self) -> Result<&dalvikvm_ir::SharedProgram, String> {
        self.program
            .get_or_init(|| crate::frontend::emit_lazy(self).map(|program| program.share()))
            .as_ref()
            .map_err(|err| err.clone())
    }

    /// Build the runtime tables from a canonical IR program
    /// emitted by a non-dex frontend. The interpreter reads IR
    /// directly, so code items seed their IR cell and no u16
    /// stream is encoded anywhere. Tables stay positional over
    /// the program ids, exactly as the dex frontend emits them.
    #[cold]
    pub fn from_program(program: &dalvikvm_ir::Program) -> Result<Self, String> {
        program.validate_definitions()?;
        fn index16(what: &str, value: u32) -> Result<u16, String> {
            u16::try_from(value).map_err(|_| format!("{what} index {value} over u16"))
        }
        let strings: Vec<String> = program.strings.iter().map(|s| s.to_string()).collect();
        let types: Vec<u32> = program.types.iter().map(|t| t.0).collect();
        let type_names: Vec<String> = types.iter().map(|t| strings[*t as usize].clone()).collect();
        let protos: Vec<ProtoId> = program
            .protos
            .iter()
            .map(|proto| {
                let params: String = proto
                    .parameters
                    .iter()
                    .map(|p| type_names[p.index()].as_str())
                    .collect();
                Ok(ProtoId {
                    shorty_idx: proto.shorty.0,
                    return_type_idx: proto.return_type.0,
                    parameters: proto.parameters.iter().map(|p| index16("proto parameter type", p.0)).collect::<Result<Vec<_>, _>>()?,
                    signature: format!("({params}){}", type_names[proto.return_type.index()]),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let fields: Vec<FieldId> = program
            .fields
            .iter()
            .map(|f| Ok(FieldId {
                class_idx: index16("field class type", f.class.0)?,
                type_idx: index16("field type", f.ty.0)?,
                name_idx: f.name.0,
            }))
            .collect::<Result<Vec<_>, String>>()?;
        let methods: Vec<MethodId> = program
            .methods
            .iter()
            .map(|m| Ok(MethodId {
                class_idx: index16("method class type", m.class.0)?,
                proto_idx: index16("method proto", m.proto.0)?,
                name_idx: m.name.0,
            }))
            .collect::<Result<Vec<_>, String>>()?;

        fn annotation_value(
            value: &dalvikvm_ir::AnnotationValue,
            program: &dalvikvm_ir::Program,
            strings: &[String],
            type_names: &[String],
        ) -> AnnotationValue {
            use dalvikvm_ir::AnnotationValue as Ir;
            match value {
                Ir::Byte(v) => AnnotationValue::Byte(*v),
                Ir::Short(v) => AnnotationValue::Short(*v),
                Ir::Char(v) => AnnotationValue::Char(*v),
                Ir::Int(v) => AnnotationValue::Int(*v),
                Ir::Long(v) => AnnotationValue::Long(*v),
                Ir::Float(v) => AnnotationValue::Float(*v),
                Ir::Double(v) => AnnotationValue::Double(*v),
                Ir::String(id) => AnnotationValue::String(strings[id.index()].clone()),
                Ir::Type(id) => AnnotationValue::Type(type_names[id.index()].clone()),
                Ir::Field(id) | Ir::Enum(id) => {
                    let field = &program.fields[id.index()];
                    let pair = (
                        type_names[field.class.index()].clone(),
                        strings[field.name.index()].clone(),
                    );
                    if matches!(value, Ir::Enum(_)) {
                        AnnotationValue::Enum(pair.0, pair.1)
                    } else {
                        AnnotationValue::Field(pair.0, pair.1)
                    }
                }
                Ir::Array(values) => AnnotationValue::Array(
                    values
                        .iter()
                        .map(|v| annotation_value(v, program, strings, type_names))
                        .collect(),
                ),
                Ir::Annotation(ann) => {
                    AnnotationValue::Annotation(annotation(ann, program, strings, type_names))
                }
                Ir::MethodHandle(id) => AnnotationValue::MethodHandle(id.0),
                Ir::MethodType(id) => AnnotationValue::MethodType(id.0),
                Ir::Null => AnnotationValue::Null,
                Ir::Boolean(v) => AnnotationValue::Boolean(*v),
            }
        }

        fn annotation(
            ann: &dalvikvm_ir::Annotation,
            program: &dalvikvm_ir::Program,
            strings: &[String],
            type_names: &[String],
        ) -> EncodedAnnotation {
            EncodedAnnotation {
                visibility: ann.visibility,
                type_name: type_names[ann.ty.index()].clone(),
                elements: ann
                    .elements
                    .iter()
                    .map(|(name, value)| {
                        (
                            strings[name.index()].clone(),
                            annotation_value(value, program, strings, type_names),
                        )
                    })
                    .collect(),
            }
        }

        let annotations = |list: &[dalvikvm_ir::Annotation]| -> Vec<EncodedAnnotation> {
            list.iter()
                .map(|ann| annotation(ann, program, &strings, &type_names))
                .collect()
        };

        let mut class_map = HashMap::new();
        let mut class_defs = Vec::new();
        for (i, class) in program.classes.iter().enumerate() {
            if class_map.insert(type_names[class.ty.index()].clone(), i).is_some() {
                return Err(format!(
                    "IR duplicate class definition for {}",
                    type_names[class.ty.index()]
                ));
            }
            let convert_fields = |fields: &[dalvikvm_ir::Field]| {
                fields
                    .iter()
                    .map(|f| EncodedField {
                        field_idx: f.reference.0,
                        access_flags: f.access.bits(),
                    })
                    .collect::<Vec<_>>()
            };
            let field_annotations: HashMap<String, Vec<EncodedAnnotation>> = class
                .static_fields
                .iter()
                .chain(class.instance_fields.iter())
                .filter(|f| !f.annotations.is_empty())
                .map(|f| {
                    let name = strings[program.fields[f.reference.index()].name.index()].clone();
                    (name, annotations(&f.annotations))
                })
                .collect();
            let mut method_annotations = HashMap::new();
            let mut parameter_annotations = HashMap::new();
            let mut convert_methods = |methods: &[dalvikvm_ir::MethodDef]| -> Vec<EncodedMethod> {
                methods
                    .iter()
                    .map(|method| {
                        if !method.annotations.is_empty() {
                            method_annotations
                                .insert(method.reference.0, annotations(&method.annotations));
                        }
                        if method.parameter_annotations.iter().any(|list| !list.is_empty()) {
                            parameter_annotations.insert(
                                method.reference.0,
                                method
                                    .parameter_annotations
                                    .iter()
                                    .map(|list| annotations(list))
                                    .collect(),
                            );
                        }
                        let code = method.code.as_ref().map(|code| {
                            let item = CodeItem {
                                registers_size: code.registers,
                                ins_size: code.ins,
                                outs_size: code.outs,
                                tries_size: code.tries.len() as u16,
                                debug_info_off: 0,
                                insns_size: code.insns.len() as u32,
                                insns: Vec::new(),
                                tries: Vec::new(),
                                handlers: Vec::new(),
                                predecoded: OnceLock::new(),
                                ir: OnceLock::new(),
                                debug_lines: OnceLock::new(),
                            };
                            let _ = item.ir.set(Ok(Arc::clone(code)));
                            let _ = item.debug_lines.set(code.debug.lines.to_vec());
                            Arc::new(item)
                        });
                        EncodedMethod {
                            method_idx: method.reference.0,
                            access_flags: method.access.bits(),
                            code,
                        }
                    })
                    .collect()
            };
            for method in class.direct_methods.iter().chain(class.virtual_methods.iter()) {
                if let Some(code) = &method.code {
                    index16("tries count", u32::try_from(code.tries.len()).unwrap_or(u32::MAX))?;
                }
            }
            let direct_methods = convert_methods(&class.direct_methods);
            let virtual_methods = convert_methods(&class.virtual_methods);
            class_defs.push(ClassDef {
                class_idx: class.ty.0,
                access_flags: class.access.bits(),
                superclass_idx: class.superclass.map_or(NO_INDEX, |s| s.0),
                interfaces: class.interfaces.iter().map(|i| index16("interface type", i.0)).collect::<Result<Vec<_>, _>>()?,
                source_file_idx: class.source_file.map_or(NO_INDEX, |s| s.0),
                static_values_off: 0,
                static_fields: convert_fields(&class.static_fields),
                instance_fields: convert_fields(&class.instance_fields),
                direct_methods,
                virtual_methods,
                annotations: annotations(&class.annotations),
                field_annotations,
                method_annotations,
                parameter_annotations,
                static_values: Vec::new(),
            });
        }
        let header = DexHeader {
            magic: *b"dex\n035\0",
            checksum: 0,
            signature: [0; 20],
            file_size: 0,
            header_size: 0x70,
            endian_tag: 0x1234_5678,
            link_size: 0,
            link_off: 0,
            map_off: 0,
            string_ids_size: strings.len() as u32,
            string_ids_off: 0,
            type_ids_size: types.len() as u32,
            type_ids_off: 0,
            proto_ids_size: protos.len() as u32,
            proto_ids_off: 0,
            field_ids_size: fields.len() as u32,
            field_ids_off: 0,
            method_ids_size: methods.len() as u32,
            method_ids_off: 0,
            class_defs_size: class_defs.len() as u32,
            class_defs_off: 0,
            data_size: 0,
            data_off: 0,
        };
        let seeded = OnceLock::new();
        let _ = seeded.set(Ok(Arc::new(program.clone())));
        Ok(Self {
            header,
            strings,
            types,
            protos,
            fields,
            methods,
            class_defs,
            class_map,
            type_names,
            raw_bytes: Arc::new(Vec::new()),
            program: seeded,
            debug_index: OnceLock::new(),
        })
    }

    /// The seeded program for a non-dex frontend, when present.
    /// Dex-parsed files emit lazily through `program` instead.
    pub(crate) fn seeded_program(&self) -> Option<&dalvikvm_ir::SharedProgram> {
        self.program.get().and_then(|result| result.as_ref().ok())
    }

    /// Inspection without a Vm: DexFile is the parsed model, so
    /// class, field, method, annotation, and static-value metadata
    /// reads straight off it. Runtime state a Vm resolved against
    /// this dex lives in that Vm's DexRuntime, never here.
    pub fn class_names(&self) -> impl Iterator<Item = &str> {
        self.class_defs.iter().filter_map(|def| self.type_names.get(def.class_idx as usize).map(|name| name.as_str()))
    }

    pub fn get_string(&self, idx: u32) -> Option<&str> {
        self.strings.get(idx as usize).map(|s| s.as_str())
    }

    #[inline(always)]
    pub fn get_type_name(&self, type_idx: u32) -> Option<&str> {
        self.type_names.get(type_idx as usize).map(|s| s.as_str())
    }

    #[inline(always)]
    pub fn get_field(&self, field_idx: u32) -> Option<(&str, &str, &str)> {
        let f = self.fields.get(field_idx as usize)?;
        Some((
            self.type_names.get(f.class_idx as usize)?,
            self.type_names.get(f.type_idx as usize)?,
            self.strings.get(f.name_idx as usize)?,
        ))
    }

    #[inline(always)]
    pub fn get_method(&self, method_idx: u32) -> Option<(&str, &str, &ProtoId)> {
        let m = self.methods.get(method_idx as usize)?;
        Some((
            self.type_names.get(m.class_idx as usize)?,
            self.strings.get(m.name_idx as usize)?,
            self.protos.get(m.proto_idx as usize)?,
        ))
    }

    pub fn find_class(&self, descriptor: &str) -> Option<&ClassDef> {
        let idx = self.class_map.get(descriptor)?;
        self.class_defs.get(*idx)
    }

    pub fn get_proto_signature<'a>(&self, proto: &'a ProtoId) -> Option<&'a str> {
        Some(proto.signature.as_str())
    }

    pub fn get_source_file(&self, class_name: &str) -> Option<&str> {
        let desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            std::borrow::Cow::Borrowed(class_name)
        } else {
            std::borrow::Cow::Owned(format!("L{};", clean_class_name(&class_name.replace('.', "/"))))
        };
        let def = self.find_class(desc.as_ref())?;
        if def.source_file_idx != 0xffff_ffff {
            self.get_string(def.source_file_idx)
        } else {
            None
        }
    }

    #[inline(never)]
    pub fn line_number(&self, debug_info_off: u32, insn_idx: usize) -> Option<u32> {
        if debug_info_off == 0 {
            return None;
        }
        let index = self.debug_index.get_or_init(|| {
            let mut map = HashMap::new();
            for (ci, def) in self.class_defs.iter().enumerate() {
                for (mi, method) in def.direct_methods.iter().enumerate() {
                    if let Some(code) = &method.code
                        && code.debug_info_off != 0 {
                        map.entry(code.debug_info_off).or_insert((ci, mi, true));
                    }
                }
                for (mi, method) in def.virtual_methods.iter().enumerate() {
                    if let Some(code) = &method.code
                        && code.debug_info_off != 0 {
                        map.entry(code.debug_info_off).or_insert((ci, mi, false));
                    }
                }
            }
            map
        });
        let (ci, mi, direct) = index.get(&debug_info_off).copied()?;
        let def = self.class_defs.get(ci)?;
        let method = if direct { def.direct_methods.get(mi) } else { def.virtual_methods.get(mi) }?;
        let code = method.code.as_ref()?;
        let lines = code.debug_lines.get_or_init(|| match code.ir.get() {
            Some(Ok(ir)) if !ir.debug.lines.is_empty() => ir.debug.lines.to_vec(),
            _ => crate::frontend::debug_lines(self, code),
        });
        lines.iter().rev().find(|(id, _)| id.index() <= insn_idx).map(|(_, line)| *line)
    }
}

fn parse_annotation_set(
    bytes: &[u8],
    offset: usize,
    strings: &[String],
    types: &[u32],
    fields: &[FieldId],
    materialized: &AtomicUsize,
    budget: usize,
) -> Result<Vec<EncodedAnnotation>, String> {
    let mut set_reader = BinaryReader::at(bytes, offset);
    let count = set_reader.read_u32()? as usize;
    check_count(count, set_reader.remaining(), 4, "annotation set")?;
    charge_amplification(materialized, count * 128, budget, "annotations")?;

    let mut list = Vec::with_capacity(count);
    for _ in 0..count {
        let item_off = set_reader.read_u32()? as usize;
        list.push(parse_annotation_item(bytes, item_off, strings, types, fields, materialized, budget)?);
    }

    Ok(list)
}

struct AnnotationContext<'a> { strings: &'a [String], types: &'a [u32], fields: &'a [FieldId], materialized: &'a AtomicUsize, budget: usize }

type AnnotationMaps = (Vec<EncodedAnnotation>, HashMap<String, Vec<EncodedAnnotation>>, HashMap<u32, Vec<EncodedAnnotation>>, HashMap<u32, Vec<Vec<EncodedAnnotation>>>);

fn parse_parameter_annotations(bytes: &[u8], offset: usize, expected: usize, ctx: &AnnotationContext<'_>) -> Result<Vec<Vec<EncodedAnnotation>>, String> {
    if offset == 0 {
        return Ok(vec![Vec::new(); expected]);
    }
    if offset >= bytes.len() {
        return Err(format!("DEX parameter annotations offset {} out of bounds ({} bytes)", offset, bytes.len()));
    }
    let mut reader = BinaryReader::at(bytes, offset);
    let size = reader.read_u32()? as usize;
    check_count(size, reader.remaining(), 4, "parameter annotations")?;
    if size > expected {
        return Err(format!("DEX parameter annotations has {} entries, expected at most {} parameters", size, expected));
    }
    charge_amplification(ctx.materialized, (expected + 1) * 64, ctx.budget, "parameter annotations")?;
    let mut list = Vec::with_capacity(size);
    for _ in 0..size {
        let set_off = reader.read_u32()? as usize;
        if set_off == 0 {
            list.push(Vec::new());
            continue;
        }
        if set_off >= bytes.len() {
            return Err(format!("DEX parameter annotations set offset {} out of bounds ({} bytes)", set_off, bytes.len()));
        }
        list.push(parse_annotation_set(bytes, set_off, ctx.strings, ctx.types, ctx.fields, ctx.materialized, ctx.budget)?);
    }
    // Real dexers trim trailing unannotated parameters; the IR
    // form is always proto-aligned, so pad the trimmed tail.
    list.resize_with(expected, Vec::new);
    Ok(list)
}

fn parse_annotations_directory(bytes: &[u8], offset: usize, declared_parameters: &HashMap<u32, usize>, methods_len: usize, ctx: &AnnotationContext<'_>) -> Result<AnnotationMaps, String> {
    let mut reader = BinaryReader::at(bytes, offset);
    let class_ann_off = reader.read_u32()? as usize;
    let fields_size = reader.read_u32()? as usize;
    let methods_size = reader.read_u32()? as usize;
    let params_size = reader.read_u32()? as usize;
    check_count(fields_size + methods_size + params_size, reader.remaining(), 8, "annotation directory")?;
    charge_amplification(ctx.materialized, (fields_size + methods_size + params_size) * 64, ctx.budget, "annotation directory")?;
    check_count(fields_size, reader.remaining(), 8, "field annotations")?;
    check_count(methods_size, reader.remaining(), 8, "method annotations")?;
    check_count(params_size, reader.remaining(), 8, "parameter annotations")?;

    let class_annotations = if class_ann_off != 0 {
        parse_annotation_set(bytes, class_ann_off, ctx.strings, ctx.types, ctx.fields, ctx.materialized, ctx.budget)?
    } else {
        Vec::new()
    };

    let mut field_annotations = HashMap::new();
    for _ in 0..fields_size {
        let field_idx = reader.read_u32()? as usize;
        let ann_off = reader.read_u32()? as usize;
        let fname = if let Some(f) = ctx.fields.get(field_idx) {
            ctx.strings.get(f.name_idx as usize).cloned().unwrap_or_default()
        } else {
            String::new()
        };

        charge_amplification(ctx.materialized, fname.len(), ctx.budget, "annotation directory")?;
        if ann_off != 0 && !fname.is_empty() {
            let list = parse_annotation_set(bytes, ann_off, ctx.strings, ctx.types, ctx.fields, ctx.materialized, ctx.budget)?;
            field_annotations.insert(fname, list);
        }
    }

    let mut method_annotations = HashMap::new();
    for _ in 0..methods_size {
        let method_idx = reader.read_u32()?;
        let ann_off = reader.read_u32()? as usize;
        if ann_off != 0 {
            let list = parse_annotation_set(bytes, ann_off, ctx.strings, ctx.types, ctx.fields, ctx.materialized, ctx.budget)?;
            method_annotations.insert(method_idx, list);
        }
    }

    let mut parameter_annotations = HashMap::new();
    for _ in 0..params_size {
        let method_idx = reader.read_u32()?;
        let ann_off = reader.read_u32()? as usize;
        if method_idx as usize >= methods_len {
            return Err(format!("DEX parameter annotations method_idx {} out of bounds ({} methods)", method_idx, methods_len));
        }
        let expected = *declared_parameters.get(&method_idx).ok_or_else(|| format!("DEX parameter annotations method_idx {} is not declared in this class", method_idx))?;
        if parameter_annotations.contains_key(&method_idx) {
            return Err(format!("DEX parameter annotations duplicate method_idx {}", method_idx));
        }
        let list = parse_parameter_annotations(bytes, ann_off, expected, ctx).map_err(|err| format!("DEX parameter annotations method_idx {}: {}", method_idx, err.strip_prefix("DEX ").unwrap_or(&err)))?;
        parameter_annotations.insert(method_idx, list);
    }

    Ok((class_annotations, field_annotations, method_annotations, parameter_annotations))
}

fn parse_annotation_item(
    bytes: &[u8],
    offset: usize,
    strings: &[String],
    types: &[u32],
    fields: &[FieldId],
    materialized: &AtomicUsize,
    budget: usize,
) -> Result<EncodedAnnotation, String> {
    let mut reader = BinaryReader::at(bytes, offset);
    let visibility = reader.read_u8()?;
    if visibility > 2 {
        return Err(format!("DEX annotation visibility {} invalid, expected 0 build, 1 runtime, or 2 system", visibility));
    }
    let ctx = EncodedCtx { strings, types, fields, materialized, budget };
    parse_encoded_annotation(&mut reader, &ctx, 0, visibility)
}

fn parse_encoded_annotation(
    reader: &mut BinaryReader,
    ctx: &EncodedCtx,
    depth: usize,
    visibility: u8,
) -> Result<EncodedAnnotation, String> {
    let type_idx = reader.read_uleb128()? as usize;
    let type_name = ctx.type_name(type_idx).to_string();

    ctx.charge(type_name.len(), "annotations")?;
    let num_elements = reader.read_uleb128()? as usize;
    check_count(num_elements, reader.remaining(), 2, "annotation elements")?;
    ctx.charge(num_elements * 64, "annotation elements")?;
    let mut elements = HashMap::new();
    for _ in 0..num_elements {
        let name_idx = reader.read_uleb128()? as usize;
        let elem_name = ctx.strings.get(name_idx).cloned().unwrap_or_default();
        ctx.charge(elem_name.len(), "annotation elements")?;
        let value = parse_encoded_value(reader, ctx.strings, ctx.types, ctx.fields, depth, ctx.materialized, ctx.budget)?;
        elements.insert(elem_name, value);
    }

    Ok(EncodedAnnotation { visibility, type_name, elements })
}

/// Raw encoded value with pool indexes unresolved. This is the one
/// encoded-value reader: the dex frontend maps indexes to names
/// with amplification charges, the IR frontend maps them to ids.
/// Enum arrives as both 0x1a and 0x1b in real dex; both read
/// as Enum. Width, depth, and count checks are hostile-input checks and
/// apply on both paths; charges apply only with a context.
pub(crate) enum RawEncoded {
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Proto(u32),
    Handle(u32),
    String(u32),
    Type(u32),
    Field(u32),
    Enum(u32),
    Array(Vec<RawEncoded>),
    Annotation(u32, Vec<(u32, RawEncoded)>),
    Null,
    Boolean(bool),
}

pub(crate) struct EncodedCtx<'a> {
    pub(crate) strings: &'a [String],
    pub(crate) types: &'a [u32],
    pub(crate) fields: &'a [FieldId],
    pub(crate) materialized: &'a AtomicUsize,
    pub(crate) budget: usize,
}

impl EncodedCtx<'_> {
    fn charge(&self, amount: usize, name: &str) -> Result<(), String> {
        charge_amplification(self.materialized, amount, self.budget, name)
    }

    fn type_name(&self, type_idx: usize) -> &str {
        self.types.get(type_idx).and_then(|str_idx| self.strings.get(*str_idx as usize)).map_or("", String::as_str)
    }

    fn field_names(&self, idx: u32) -> Option<(&str, &str)> {
        let field = self.fields.get(idx as usize)?;
        let class = self.type_name(field.class_idx as usize);
        let name = self.strings.get(field.name_idx as usize).map_or("", String::as_str);
        Some((class, name))
    }
}

pub(crate) fn parse_raw_encoded(reader: &mut BinaryReader, depth: usize, ctx: Option<&EncodedCtx>) -> Result<RawEncoded, String> {
    if depth > MAX_ANNOTATION_DEPTH {
        return Err(format!("DEX encoded annotation nesting exceeds depth {}", MAX_ANNOTATION_DEPTH));
    }
    let head = reader.read_u8()?;
    let kind = head & 0x1f;
    let size = (head >> 5) as usize + 1;
    let max_size = match kind {
        0x00 => 1,
        0x02 | 0x03 => 2,
        0x04 | 0x10 | 0x15 | 0x16 | 0x17 | 0x18 | 0x19 | 0x1a | 0x1b => 4,
        0x06 | 0x11 => 8,
        0x1c..=0x1e => 1,
        0x1f => 2,
        _ => return Err(format!("DEX encoded value has unknown type {:#04x}", kind)),
    };
    if size > max_size {
        return Err(format!("DEX encoded value type {:#04x} width {} exceeds maximum {}", kind, size, max_size));
    }
    let mut raw = 0u64;
    if !matches!(kind, 0x1c..=0x1f) {
        for i in 0..size {
            raw |= (reader.read_u8()? as u64) << (i * 8);
        }
    }
    let signed = |bits: u32| ((raw << (64 - bits)) as i64) >> (64 - bits);
    let idx = raw as u32;
    Ok(match kind {
        0x00 => RawEncoded::Byte(raw as i8),
        0x02 => RawEncoded::Short(signed(size as u32 * 8) as i16),
        0x03 => RawEncoded::Char(raw as u16),
        0x04 => RawEncoded::Int(signed(size as u32 * 8) as i32),
        0x06 => RawEncoded::Long(signed(size as u32 * 8)),
        0x10 => RawEncoded::Float(f32::from_bits((raw << ((4 - size) * 8)) as u32)),
        0x11 => RawEncoded::Double(f64::from_bits(raw << ((8 - size) * 8))),
        0x15 => RawEncoded::Proto(idx),
        0x16 => RawEncoded::Handle(idx),
        0x17 => {
            if let Some(ctx) = ctx { ctx.charge(ctx.strings.get(idx as usize).map_or(0, String::len), "annotation values")?; }
            RawEncoded::String(idx)
        }
        0x18 => {
            if let Some(ctx) = ctx { ctx.charge(ctx.type_name(idx as usize).len(), "annotation values")?; }
            RawEncoded::Type(idx)
        }
        0x19..=0x1b => {
            if let Some(ctx) = ctx && let Some((class, name)) = ctx.field_names(idx) {
                ctx.charge(class.len() + name.len(), "annotation values")?;
            }
            if kind == 0x19 { RawEncoded::Field(idx) } else { RawEncoded::Enum(idx) }
        }
        0x1c => {
            let count = reader.read_uleb128()? as usize;
            check_count(count, reader.remaining(), 1, "encoded array values")?;
            if let Some(ctx) = ctx { ctx.charge(count * 32, "encoded array values")?; }
            let mut values = Vec::with_capacity(count);
            for _ in 0..count {
                values.push(parse_raw_encoded(reader, depth + 1, ctx)?);
            }
            RawEncoded::Array(values)
        }
        0x1d => {
            let type_idx = reader.read_uleb128()?;
            if let Some(ctx) = ctx { ctx.charge(ctx.type_name(type_idx as usize).len(), "annotations")?; }
            let count = reader.read_uleb128()? as usize;
            check_count(count, reader.remaining(), 2, "annotation elements")?;
            if let Some(ctx) = ctx { ctx.charge(count * 64, "annotation elements")?; }
            let mut elements = Vec::with_capacity(count);
            for _ in 0..count {
                let name_idx = reader.read_uleb128()?;
                if let Some(ctx) = ctx { ctx.charge(ctx.strings.get(name_idx as usize).map_or(0, String::len), "annotation elements")?; }
                elements.push((name_idx, parse_raw_encoded(reader, depth + 1, ctx)?));
            }
            RawEncoded::Annotation(type_idx, elements)
        }
        0x1e => RawEncoded::Null,
        _ => RawEncoded::Boolean(head >> 5 != 0),
    })
}

fn dex_value(raw: RawEncoded, ctx: &EncodedCtx) -> AnnotationValue {
    match raw {
        RawEncoded::Byte(v) => AnnotationValue::Byte(v),
        RawEncoded::Short(v) => AnnotationValue::Short(v),
        RawEncoded::Char(v) => AnnotationValue::Char(v),
        RawEncoded::Int(v) => AnnotationValue::Int(v),
        RawEncoded::Long(v) => AnnotationValue::Long(v),
        RawEncoded::Float(v) => AnnotationValue::Float(v),
        RawEncoded::Double(v) => AnnotationValue::Double(v),
        RawEncoded::Proto(id) => AnnotationValue::MethodType(id),
        RawEncoded::Handle(id) => AnnotationValue::MethodHandle(id),
        RawEncoded::String(idx) => AnnotationValue::String(ctx.strings.get(idx as usize).cloned().unwrap_or_default()),
        RawEncoded::Type(idx) => AnnotationValue::Type(ctx.type_name(idx as usize).to_string()),
        RawEncoded::Field(idx) => ctx.field_names(idx).map_or(AnnotationValue::Null, |(c, n)| AnnotationValue::Field(c.into(), n.into())),
        RawEncoded::Enum(idx) => ctx.field_names(idx).map_or(AnnotationValue::Null, |(c, n)| AnnotationValue::Enum(c.into(), n.into())),
        RawEncoded::Array(values) => AnnotationValue::Array(values.into_iter().map(|v| dex_value(v, ctx)).collect()),
        RawEncoded::Annotation(type_idx, elements) => AnnotationValue::Annotation(EncodedAnnotation {
            visibility: 0,
            type_name: ctx.type_name(type_idx as usize).to_string(),
            elements: elements.into_iter().map(|(name, v)| (ctx.strings.get(name as usize).cloned().unwrap_or_default(), dex_value(v, ctx))).collect(),
        }),
        RawEncoded::Null => AnnotationValue::Null,
        RawEncoded::Boolean(v) => AnnotationValue::Boolean(v),
    }
}

fn parse_encoded_value(
    reader: &mut BinaryReader,
    strings: &[String],
    types: &[u32],
    fields: &[FieldId],
    depth: usize,
    materialized: &AtomicUsize,
    budget: usize,
) -> Result<AnnotationValue, String> {
    let ctx = EncodedCtx { strings, types, fields, materialized, budget };
    Ok(dex_value(parse_raw_encoded(reader, depth, Some(&ctx))?, &ctx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_class_defs(count: usize) -> (Vec<u8>, Vec<u32>) {
        let mut bytes = vec![0u8; count * 32];
        for i in 0..count {
            let def = i * 32;
            bytes[def..def + 4].copy_from_slice(&(i as u32).to_le_bytes());
            bytes[def + 8..def + 12].copy_from_slice(&NO_INDEX.to_le_bytes());
            bytes[def + 16..def + 20].copy_from_slice(&NO_INDEX.to_le_bytes());
        }
        (bytes, (0..count as u32).collect())
    }

    #[test]
    fn spawn_failure_fallback_keeps_order_and_first_error() {
        // spawn_budget below the worker count forces the refused-spawn
        // sequential path for the remaining strides, including all of
        // them at budget zero. Order and first error must not change.
        let (bytes, types) = synthetic_class_defs(600);
        for spawn_budget in [0, 1, 3] {
            let defs = parse_class_defs_workers(&bytes, 0, 600, (&[], &types, &[], &[], &[]), ClassDefWorkers { workers: 4, spawn_budget }, &AtomicUsize::new(0), usize::MAX).unwrap();
            assert_eq!(defs.len(), 600);
            for (i, def) in defs.iter().enumerate() {
                assert_eq!(def.class_idx as usize, i, "spawn_budget {}", spawn_budget);
            }
        }

        let mut bad = bytes;
        bad[10 * 32..10 * 32 + 4].copy_from_slice(&9999u32.to_le_bytes());
        bad[500 * 32..500 * 32 + 4].copy_from_slice(&8888u32.to_le_bytes());
        for spawn_budget in [0, 1] {
            let err = match parse_class_defs_workers(&bad, 0, 600, (&[], &types, &[], &[], &[]), ClassDefWorkers { workers: 4, spawn_budget }, &AtomicUsize::new(0), usize::MAX) {
                Ok(_) => panic!("bad class defs must fail"),
                Err(err) => err,
            };
            assert!(err.contains("class_idx 9999"), "spawn_budget {}: {}", spawn_budget, err);
        }
    }

    fn param_directory(entries: &[(u32, Option<Vec<Option<u8>>>)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let push = |bytes: &mut Vec<u8>, value: u32| bytes.extend(value.to_le_bytes());
        push(&mut bytes, 0); push(&mut bytes, 0); push(&mut bytes, 0); push(&mut bytes, entries.len() as u32);
        let entry_pos = bytes.len();
        for _ in entries { push(&mut bytes, 0); push(&mut bytes, 0); }
        for (i, (method_idx, refs)) in entries.iter().enumerate() {
            bytes[entry_pos + i * 8..entry_pos + i * 8 + 4].copy_from_slice(&method_idx.to_le_bytes());
            let Some(refs) = refs else { continue };
            let ref_off = bytes.len() as u32;
            bytes[entry_pos + i * 8 + 4..entry_pos + i * 8 + 8].copy_from_slice(&ref_off.to_le_bytes());
            push(&mut bytes, refs.len() as u32);
            let refs_pos = bytes.len();
            for _ in refs { push(&mut bytes, 0); }
            for (j, visibility) in refs.iter().enumerate() {
                let Some(visibility) = visibility else { continue };
                let set_off = bytes.len() as u32;
                bytes[refs_pos + j * 4..refs_pos + j * 4 + 4].copy_from_slice(&set_off.to_le_bytes());
                push(&mut bytes, 1);
                let item_off = (bytes.len() + 4) as u32;
                push(&mut bytes, item_off);
                bytes.extend([*visibility, 0, 0]);
            }
        }
        bytes
    }

    fn parse_params(bytes: &[u8], budget: usize) -> Result<HashMap<u32, Vec<Vec<EncodedAnnotation>>>, String> {
        parse_params_declared(bytes, 2, budget)
    }

    fn parse_params_declared(bytes: &[u8], parameters: usize, budget: usize) -> Result<HashMap<u32, Vec<Vec<EncodedAnnotation>>>, String> {
        let strings = vec!["LAnn;".to_string()];
        let declared = HashMap::from([(0, parameters)]);
        parse_annotations_directory(bytes, 0, &declared, 4, &AnnotationContext { strings: &strings, types: &[0], fields: &[], materialized: &AtomicUsize::new(0), budget }).map(|maps| maps.3)
    }

    #[test]
    fn parameter_annotations_directory_is_strict_and_aligned() {
        let valid = param_directory(&[(0, Some(vec![Some(1), Some(2)]))]);
        let parsed = parse_params(&valid, usize::MAX).unwrap();
        assert_eq!(parsed[&0].iter().map(|inner| inner[0].visibility).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(parsed[&0][0][0].type_name, "LAnn;");
        let empty = parse_params(&param_directory(&[(0, None)]), usize::MAX).unwrap();
        assert_eq!(empty[&0].iter().map(|inner| inner.len()).collect::<Vec<_>>(), [0, 0]);
        let empty_ref = parse_params(&param_directory(&[(0, Some(vec![None, Some(0)]))]), usize::MAX).unwrap();
        assert_eq!((empty_ref[&0][0].len(), empty_ref[&0][1][0].visibility), (0, 0));
        let trimmed = parse_params(&param_directory(&[(0, Some(vec![Some(1)]))]), usize::MAX).unwrap();
        assert_eq!((trimmed[&0].len(), trimmed[&0][0][0].visibility, trimmed[&0][1].len()), (2, 1, 0));
        let merger_shape = parse_params_declared(&param_directory(&[(0, Some(vec![Some(1), None, Some(2)]))]), 4, usize::MAX).unwrap();
        assert_eq!(merger_shape[&0].iter().map(|inner| inner.len()).collect::<Vec<_>>(), [1, 0, 1, 0]);
        assert_eq!((merger_shape[&0][0][0].visibility, merger_shape[&0][2][0].visibility), (1, 2));

        let cases: Vec<(Vec<u8>, &str)> = vec![
            (param_directory(&[(0, None), (0, None)]), "DEX parameter annotations duplicate method_idx 0"),
            (param_directory(&[(1, None)]), "DEX parameter annotations method_idx 1 is not declared in this class"),
            (param_directory(&[(9, None)]), "DEX parameter annotations method_idx 9 out of bounds (4 methods)"),
            (param_directory(&[(0, Some(vec![None, None, None]))]), "DEX parameter annotations method_idx 0: parameter annotations has 3 entries, expected at most 2 parameters"),
        ];
        for (bytes, expected) in cases { assert_eq!(parse_params(&bytes, usize::MAX).unwrap_err(), expected); }

        let mut short_directory = Vec::new();
        for value in [0u32, 0, 0, 2, 0, 0] { short_directory.extend(value.to_le_bytes()); }
        assert_eq!(parse_params(&short_directory, usize::MAX).unwrap_err(), "DEX annotation directory count 2 exceeds 8 remaining bytes");
        let mut short_refs = Vec::new();
        for value in [0u32, 0, 0, 1, 0, 24, 10] { short_refs.extend(value.to_le_bytes()); }
        assert_eq!(parse_params(&short_refs, usize::MAX).unwrap_err(), "DEX parameter annotations method_idx 0: parameter annotations count 10 exceeds 0 remaining bytes");
        let mut bad_offset = Vec::new();
        for value in [0u32, 0, 0, 1, 0, 9999] { bad_offset.extend(value.to_le_bytes()); }
        assert_eq!(parse_params(&bad_offset, usize::MAX).unwrap_err(), "DEX parameter annotations method_idx 0: parameter annotations offset 9999 out of bounds (24 bytes)");
        assert!(parse_params(&valid, 63).unwrap_err().contains("materialized size exceeds amplification budget 63"));
        let bad_visibility = param_directory(&[(0, Some(vec![Some(3), None]))]);
        assert_eq!(parse_params(&bad_visibility, usize::MAX).unwrap_err(), "DEX parameter annotations method_idx 0: annotation visibility 3 invalid, expected 0 build, 1 runtime, or 2 system");
    }

    #[test]
    fn parameter_annotations_bridge_parity() {
        let source = ".class public Lx;\n.super Ljava/lang/Object;\n.method public static f(IJ)V\n.registers 4\n.param p0\n.annotation runtime LMeta;\n.end annotation\n.end param\n.param p1\n.annotation build LMeta;\n    value = 0x7\n.end annotation\n.end param\nreturn-void\n.end method\n.method public static g(I)V\n.registers 2\nreturn-void\n.end method\n";
        let program = dalvikvm_smali::parse_to_ir(source).unwrap();
        let ir_shape: Vec<Vec<u8>> = program.classes[0].direct_methods[0].parameter_annotations.iter().map(|list| list.iter().map(|ann| ann.visibility).collect()).collect();
        assert_eq!(ir_shape, [vec![1], vec![0]]);
        let dex = DexFile::from_program(&program).unwrap();
        let bridged = &dex.class_defs[0].parameter_annotations;
        assert_eq!(bridged.len(), 1, "all-empty aligned method stays absent in bridge map");
        let lists = bridged.values().next().unwrap();
        assert_eq!(lists.iter().map(|list| list.iter().map(|ann| ann.visibility).collect::<Vec<_>>()).collect::<Vec<_>>(), ir_shape);
        assert_eq!(lists[0][0].type_name, "LMeta;");
        assert!(matches!(lists[1][0].elements.get("value"), Some(AnnotationValue::Int(7))));
        let roundtrip = crate::frontend::emit(&dex).unwrap();
        let rt_shape: Vec<Vec<u8>> = roundtrip.classes[0].direct_methods[0].parameter_annotations.iter().map(|list| list.iter().map(|ann| ann.visibility).collect()).collect();
        assert_eq!(rt_shape, ir_shape);
        assert_eq!(roundtrip.classes[0].direct_methods[1].parameter_annotations.len(), 1);
        assert!(roundtrip.classes[0].direct_methods[1].parameter_annotations[0].is_empty());
    }




#[test]
    fn bridge_table_index_errors() {
        use dalvikvm_ir::*;
        let ret = Insn { op: Op::Return, operand: Operand::None, dst: 0, src: 0, aux: 3 };
        let mut wide = Program {
            strings: ["LMain;", "Ljava/lang/Object;", "V", "main"].iter().map(|s| Arc::from(*s)).collect(),
            types: [StringId(0), StringId(1), StringId(2)].into(),
            protos: [Proto { shorty: StringId(2), return_type: TypeId(2), parameters: Box::new([]) }].into(),
            fields: Box::new([]),
            methods: [MethodRef { class: TypeId(0), proto: ProtoId(0), name: StringId(3) }].into(),
            method_handles: Box::new([]),
            call_sites: Box::new([]),
            classes: [ClassDef {
                ty: TypeId(0), access: Access::PUBLIC, superclass: Some(TypeId(1)), interfaces: Box::new([]),
                source_file: None, static_fields: Box::new([]), instance_fields: Box::new([]),
                direct_methods: [MethodDef {
                    reference: MethodId(0), access: Access::PUBLIC | Access::STATIC,
                    code: Some(Arc::new(Code { registers: 2, ins: 0, outs: 0, insns: [ret].into(), payloads: Arc::from([]), register_lists: Box::new([]), tries: Arc::from([]), debug: DebugInfo::default() })),
                    annotations: Box::new([]), parameter_annotations: Box::new([]), annotation_default: None,
                }].into(),
                virtual_methods: Box::new([]), annotations: Box::new([]),
            }].into(),
        };
        // Unique descriptors: validation rejects duplicate types
        // before the u16 table checks below can name the index.
        wide.strings = (0..65537).map(|i| Arc::from(format!("LT{i};").as_str())).collect();
        wide.strings[0] = Arc::from("LMain;");
        wide.strings[1] = Arc::from("Ljava/lang/Object;");
        wide.strings[2] = Arc::from("V");
        wide.strings[3] = Arc::from("LT3;");
        wide.strings = wide.strings.into_vec().into_iter().chain([Arc::from("main"), Arc::from("VL")]).collect();
        wide.methods[0].name = StringId(65537);
        wide.protos[0].shorty = StringId(65538);
        wide.types = (0..65537).map(StringId).collect();
        wide.protos[0].parameters = [TypeId(65536)].into();
        wide.classes[0].direct_methods[0].parameter_annotations = Box::from([Box::from([] as [Annotation; 0])]);
        let err = DexFile::from_program(&wide).err().unwrap();
        assert!(err.contains("proto parameter type index 65536 over u16"), "{err}");
        wide.protos[0].parameters = Box::new([]);
        wide.protos[0].shorty = StringId(2);
        wide.classes[0].direct_methods[0].parameter_annotations = Box::new([]);
        wide.classes[0].interfaces = [TypeId(65536)].into();
        let err = DexFile::from_program(&wide).err().unwrap();
        assert!(err.contains("interface type index 65536 over u16"), "{err}");
    }

    #[test]
    fn thread_count_keeps_order_and_first_error() {
        let (bytes, types) = synthetic_class_defs(600);
        for threads in [1, 2, 4, 64] {
            let defs = parse_class_defs(&bytes, 0, 600, (&[], &types, &[], &[], &[]), threads, &AtomicUsize::new(0), usize::MAX).unwrap();
            assert_eq!(defs.len(), 600);
            for (i, def) in defs.iter().enumerate() {
                assert_eq!(def.class_idx as usize, i, "threads {}", threads);
            }
        }

        let mut bad = bytes;
        bad[10 * 32..10 * 32 + 4].copy_from_slice(&9999u32.to_le_bytes());
        bad[500 * 32..500 * 32 + 4].copy_from_slice(&8888u32.to_le_bytes());
        for threads in [1, 4, 64] {
            let err = match parse_class_defs(&bad, 0, 600, (&[], &types, &[], &[], &[]), threads, &AtomicUsize::new(0), usize::MAX) {
                Ok(_) => panic!("bad class defs must fail"),
                Err(err) => err,
            };
            assert!(err.contains("class_idx 9999"), "threads {}: {}", threads, err);
        }
    }

    fn annotation_strings() -> Vec<String> {
        ["LMeta;", "value", "other", "LInner;"].iter().map(|s| s.to_string()).collect()
    }

    fn annotation_item(bytes: &[u8], budget: usize) -> Result<EncodedAnnotation, String> {
        parse_annotation_item(bytes, 0, &annotation_strings(), &[0, 3], &[], &AtomicUsize::new(0), budget)
    }

    #[test]
    fn nested_annotation_visibility_and_elements_are_pinned() {
        // Item: visibility 2, type 0, one element "value" holding a
        // nested annotation type 1 with one element "value" = int 7.
        let item = annotation_item(&[2, 0, 1, 1, 0x1d, 1, 1, 1, 0x04, 7], usize::MAX).unwrap();
        assert_eq!((item.visibility, item.type_name.as_str()), (2, "LMeta;"));
        let AnnotationValue::Annotation(nested) = &item.elements["value"] else { panic!("nested annotation missing") };
        assert_eq!((nested.visibility, nested.type_name.as_str()), (0, "LInner;"));
        assert!(matches!(nested.elements["value"], AnnotationValue::Int(7)));

        // Same nested annotation inside a 0x1c array element.
        let item = annotation_item(&[1, 0, 1, 1, 0x1c, 2, 0x1d, 1, 1, 2, 0x3f, 0x04, 9], usize::MAX).unwrap();
        let AnnotationValue::Array(values) = &item.elements["value"] else { panic!("array missing") };
        let AnnotationValue::Annotation(nested) = &values[0] else { panic!("nested annotation missing") };
        assert_eq!((nested.visibility, nested.type_name.as_str()), (0, "LInner;"));
        assert!(matches!(nested.elements["other"], AnnotationValue::Boolean(true)));
        assert!(matches!(values[1], AnnotationValue::Int(9)));
    }

    #[test]
    fn annotation_duplicate_and_out_of_range_indexes_are_pinned() {
        let item = annotation_item(&[0, 0, 2, 1, 0x04, 1, 1, 0x04, 2], usize::MAX).unwrap();
        assert_eq!(item.elements.len(), 1);
        assert!(matches!(item.elements["value"], AnnotationValue::Int(2)));

        let item = annotation_item(&[0, 99, 1, 99, 0x1e], usize::MAX).unwrap();
        assert_eq!(item.type_name, "");
        assert!(matches!(item.elements[""], AnnotationValue::Null));
    }

    #[test]
    fn annotation_depth_cap_is_pinned() {
        let chain = |wraps: usize| {
            let mut bytes = Vec::new();
            for _ in 0..wraps {
                bytes.extend_from_slice(&[0x1d, 0, 1, 1]);
            }
            bytes.extend_from_slice(&[0x04, 7]);
            bytes
        };
        let read = |bytes: &[u8]| parse_encoded_value(&mut BinaryReader::new(bytes), &annotation_strings(), &[0, 3], &[], 0, &AtomicUsize::new(0), usize::MAX);

        assert!(read(&chain(64)).is_ok());
        assert_eq!(read(&chain(65)).unwrap_err(), "DEX encoded annotation nesting exceeds depth 64");
    }

    #[test]
    fn annotation_hostile_counts_and_truncation_are_pinned() {
        assert_eq!(annotation_item(&[0, 0, 100, 1, 0x04, 1], usize::MAX).unwrap_err(), "DEX annotation elements count 100 exceeds 3 remaining bytes");
        assert_eq!(annotation_item(&[0, 0, 1, 1, 0x1d, 0, 100, 1, 0x04, 1], usize::MAX).unwrap_err(), "DEX annotation elements count 100 exceeds 3 remaining bytes");
        assert_eq!(annotation_item(&[0, 0, 1, 1, 0x04], usize::MAX).unwrap_err(), "Unexpected end of data");
    }

    #[test]
    fn raw_encoded_hostile_width_and_kind_are_pinned() {
        let read = |bytes: &[u8]| parse_raw_encoded(&mut BinaryReader::new(bytes), 0, None);
        assert!(matches!(read(&[0x1a, 3]).unwrap(), RawEncoded::Enum(3)));
        assert!(matches!(read(&[0x1b, 3]).unwrap(), RawEncoded::Enum(3)));
        assert_eq!(read(&[0x20, 1, 2]).err().unwrap(), "DEX encoded value type 0x00 width 2 exceeds maximum 1");
        assert!(read(&[0x1c, 100, 0x04, 1]).is_err());
    }

    #[test]
    fn annotation_budget_labels_and_order_are_pinned() {
        let nested = [2, 0, 1, 1, 0x1d, 1, 1, 1, 0x04, 7];
        // Outer charges: type 6, elements 64, name 5. Nested type
        // charge 7 under "annotations" crosses a budget of 80.
        assert_eq!(annotation_item(&nested, 80).unwrap_err(), "DEX annotations materialized size exceeds amplification budget 80");
        // Nested element count charge 64 under "annotation elements"
        // crosses a budget of 100 after the nested type charge.
        assert_eq!(annotation_item(&nested, 100).unwrap_err(), "DEX annotation elements materialized size exceeds amplification budget 100");
    }
}
