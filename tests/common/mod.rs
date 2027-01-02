#![allow(dead_code)]

//! Shared hand-crafted dex helpers for the security regression suites.
//! Malformed payloads and cross-type bytecode cannot be produced by a
//! Java compiler, so these tests build dex bytes directly and run them
//! through execute_method.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use dalvikvm::dex::DexFile;
use dalvikvm::vm::Vm;

// One smali string literal for a host value (a Windows temp path
// carries backslashes, and a path may carry quotes or control
// characters): escape backslash, quote, and controls so the
// literal the guest receives is the exact host string, never a
// smali escape sequence read out of the path itself.
pub fn smali_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 || ch as u32 == 0x7f => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[derive(Clone)]
pub struct TrySpec {
    pub start: u32,
    pub count: u16,
    pub catches: Vec<(String, u32)>,
}

#[derive(Clone)]
pub struct CodeSpec {
    pub registers: u16,
    pub ins: u16,
    pub outs: u16,
    pub insns: Vec<u16>,
    pub tries: Vec<TrySpec>,
}

impl CodeSpec {
    pub fn new(registers: u16, ins: u16, insns: Vec<u16>) -> Self {
        Self { registers, ins, outs: 1, insns, tries: Vec::new() }
    }

    pub fn catching(mut self, start: u32, count: u16, catch_type: &str, addr: u32) -> Self {
        self.tries.push(TrySpec { start, count, catches: vec![(catch_type.to_string(), addr)] });
        self
    }
}

pub struct MethodSpec {
    pub method_idx: u32,
    pub code: CodeSpec,
}

pub struct ClassSpec {
    pub desc: String,
    pub access: u32,
    pub superclass: Option<String>,
    pub interfaces: Vec<String>,
    pub field_idxs: Vec<u32>,
    pub static_field_idxs: Vec<u32>,
    pub methods: Vec<MethodSpec>,
}

#[derive(Default)]
pub struct DexBuilder {
    pub strings: Vec<String>,
    pub string_map: HashMap<String, u32>,
    pub types: Vec<String>,
    pub protos: Vec<(String, Vec<String>)>,
    pub fields: Vec<(String, String, String)>,
    pub methods: Vec<(String, String, String, Vec<String>)>,
    pub classes: Vec<ClassSpec>,
}

fn uleb(mut value: u32, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn align4(offset: usize) -> usize {
    (offset + 3) & !3
}

impl DexBuilder {
    pub fn new() -> Self {
        let mut builder = Self::default();
        builder.type_idx("V");
        builder
    }

    pub fn string_idx(&mut self, value: &str) -> u32 {
        if let Some(&idx) = self.string_map.get(value) {
            return idx;
        }

        let idx = self.strings.len() as u32;
        self.strings.push(value.to_string());
        self.string_map.insert(value.to_string(), idx);
        idx
    }

    pub fn type_idx(&mut self, desc: &str) -> u32 {
        if let Some(idx) = self.types.iter().position(|t| t == desc) {
            return idx as u32;
        }

        self.string_idx(desc);
        self.types.push(desc.to_string());
        (self.types.len() - 1) as u32
    }

    pub fn proto_idx(&mut self, ret: &str, params: &[&str]) -> u32 {
        let params: Vec<String> = params.iter().map(|p| p.to_string()).collect();
        if let Some(idx) = self.protos.iter().position(|(r, ps)| r == ret && *ps == params) {
            return idx as u32;
        }

        self.type_idx(ret);
        for param in &params {
            self.type_idx(param);
        }

        let shorty_char = |desc: &str| match desc.chars().next().unwrap() {
            'L' | '[' => 'L',
            other => other,
        };
        let mut shorty = String::new();
        shorty.push(shorty_char(ret));
        for param in &params {
            shorty.push(shorty_char(param));
        }
        self.string_idx(&shorty);

        self.protos.push((ret.to_string(), params));
        (self.protos.len() - 1) as u32
    }

    pub fn method_idx(&mut self, class: &str, name: &str, ret: &str, params: &[&str]) -> u32 {
        let key = (class.to_string(), name.to_string(), ret.to_string(), params.iter().map(|p| p.to_string()).collect::<Vec<_>>());
        if let Some(idx) = self.methods.iter().position(|m| *m == key) {
            return idx as u32;
        }

        self.type_idx(class);
        self.string_idx(name);
        self.proto_idx(ret, params);
        self.methods.push(key);
        (self.methods.len() - 1) as u32
    }

    pub fn field_idx(&mut self, class: &str, field_type: &str, name: &str) -> u32 {
        let key = (class.to_string(), field_type.to_string(), name.to_string());
        if let Some(idx) = self.fields.iter().position(|f| *f == key) {
            return idx as u32;
        }

        self.type_idx(class);
        self.type_idx(field_type);
        self.string_idx(name);
        self.fields.push(key);
        (self.fields.len() - 1) as u32
    }

    pub fn add_class(&mut self, desc: &str, superclass: Option<&str>, interfaces: &[&str], field_idxs: Vec<u32>, methods: Vec<MethodSpec>) {
        self.type_idx(desc);
        if let Some(superclass) = superclass {
            self.type_idx(superclass);
        }
        for iface in interfaces {
            self.type_idx(iface);
        }

        self.classes.push(ClassSpec {
            desc: desc.to_string(),
            access: 0x1,
            superclass: superclass.map(|s| s.to_string()),
            interfaces: interfaces.iter().map(|s| s.to_string()).collect(),
            field_idxs,
            static_field_idxs: Vec::new(),
            methods,
        });
    }

    pub fn add_class_with_static_fields(&mut self, desc: &str, superclass: Option<&str>, interfaces: &[&str], static_field_idxs: Vec<u32>, methods: Vec<MethodSpec>) {
        self.add_class(desc, superclass, interfaces, Vec::new(), methods);
        self.classes.last_mut().unwrap().static_field_idxs = static_field_idxs;
    }

    pub fn add_interface(&mut self, desc: &str) {
        self.add_class(desc, Some("Ljava/lang/Object;"), &[], Vec::new(), Vec::new());
        self.classes.last_mut().unwrap().access = 0x601;
    }

    pub fn encode_code(&mut self, code: &CodeSpec) -> Vec<u8> {
        let mut out = Vec::new();
        let put_u16 = |out: &mut Vec<u8>, value: u16| out.extend_from_slice(&value.to_le_bytes());
        let put_u32 = |out: &mut Vec<u8>, value: u32| out.extend_from_slice(&value.to_le_bytes());

        put_u16(&mut out, code.registers);
        put_u16(&mut out, code.ins);
        put_u16(&mut out, code.outs);
        put_u16(&mut out, code.tries.len() as u16);
        put_u32(&mut out, 0);
        put_u32(&mut out, code.insns.len() as u32);
        for insn in &code.insns {
            put_u16(&mut out, *insn);
        }

        if !code.tries.is_empty() {
            if code.insns.len() % 2 == 1 {
                put_u16(&mut out, 0);
            }

            let mut handler_blobs = Vec::new();
            for try_spec in &code.tries {
                let mut blob = Vec::new();
                uleb(try_spec.catches.len() as u32, &mut blob);
                for (catch_type, addr) in &try_spec.catches {
                    let type_idx = self.type_idx(catch_type);
                    uleb(type_idx, &mut blob);
                    uleb(*addr, &mut blob);
                }
                handler_blobs.push(blob);
            }

            let mut handler_offset = 1u16;
            let mut handler_offsets = Vec::new();
            for blob in &handler_blobs {
                handler_offsets.push(handler_offset);
                handler_offset += blob.len() as u16;
            }

            for (try_spec, offset) in code.tries.iter().zip(&handler_offsets) {
                put_u32(&mut out, try_spec.start);
                put_u16(&mut out, try_spec.count);
                put_u16(&mut out, *offset);
            }

            uleb(handler_blobs.len() as u32, &mut out);
            for blob in handler_blobs {
                out.extend_from_slice(&blob);
            }
        }

        out
    }

    pub fn build(&mut self) -> Vec<u8> {
        let mut code_blobs: Vec<Vec<Vec<u8>>> = Vec::new();
        for class_idx in 0..self.classes.len() {
            let mut blobs = Vec::new();
            for method_idx in 0..self.classes[class_idx].methods.len() {
                let code = self.classes[class_idx].methods[method_idx].code.clone();
                blobs.push(self.encode_code(&code));
            }
            code_blobs.push(blobs);
        }

        let string_ids_off = 112usize;
        let type_ids_off = string_ids_off + self.strings.len() * 4;
        let proto_ids_off = type_ids_off + self.types.len() * 4;
        let field_ids_off = proto_ids_off + self.protos.len() * 12;
        let method_ids_off = field_ids_off + self.fields.len() * 8;
        let class_defs_off = method_ids_off + self.methods.len() * 8;
        let data_off = align4(class_defs_off + self.classes.len() * 32);

        let mut cursor = data_off;
        let mut string_offsets = Vec::new();
        for string in &self.strings {
            string_offsets.push(cursor);
            let mut len_blob = Vec::new();
            uleb(string.len() as u32, &mut len_blob);
            cursor += len_blob.len() + string.len() + 1;
        }

        let mut proto_param_offsets = Vec::new();
        for (_, params) in &self.protos {
            if params.is_empty() {
                proto_param_offsets.push(0usize);
            } else {
                cursor = align4(cursor);
                proto_param_offsets.push(cursor);
                cursor += 4 + params.len() * 2;
            }
        }

        let mut iface_offsets = Vec::new();
        for class in &self.classes {
            if class.interfaces.is_empty() {
                iface_offsets.push(0usize);
            } else {
                cursor = align4(cursor);
                iface_offsets.push(cursor);
                cursor += 4 + class.interfaces.len() * 2;
            }
        }

        let mut code_offsets: Vec<Vec<usize>> = Vec::new();
        for blobs in &code_blobs {
            let mut offsets = Vec::new();
            for blob in blobs {
                cursor = align4(cursor);
                offsets.push(cursor);
                cursor += blob.len();
            }
            code_offsets.push(offsets);
        }

        let mut class_data_blobs = Vec::new();
        let mut class_data_offsets = Vec::new();
        for (class_idx, class) in self.classes.iter().enumerate() {
            let mut blob = Vec::new();
            uleb(class.static_field_idxs.len() as u32, &mut blob);
            uleb(class.field_idxs.len() as u32, &mut blob);
            uleb(class.methods.len() as u32, &mut blob);
            uleb(0, &mut blob);

            let mut static_field_idxs = class.static_field_idxs.clone();
            static_field_idxs.sort_unstable();
            let mut last = 0u32;
            for field_idx in static_field_idxs {
                uleb(field_idx - last, &mut blob);
                uleb(0x9, &mut blob);
                last = field_idx;
            }

            let mut field_idxs = class.field_idxs.clone();
            field_idxs.sort_unstable();
            let mut last = 0u32;
            for field_idx in field_idxs {
                uleb(field_idx - last, &mut blob);
                uleb(0x1, &mut blob);
                last = field_idx;
            }

            let mut method_order: Vec<usize> = (0..class.methods.len()).collect();
            method_order.sort_by_key(|&i| class.methods[i].method_idx);
            let mut last = 0u32;
            for method_pos in method_order {
                let method = &class.methods[method_pos];
                uleb(method.method_idx - last, &mut blob);
                uleb(0x9, &mut blob);
                uleb(code_offsets[class_idx][method_pos] as u32, &mut blob);
                last = method.method_idx;
            }

            class_data_offsets.push(cursor);
            cursor += blob.len();
            class_data_blobs.push(blob);
        }

        let file_size = cursor;
        let mut bytes = vec![0u8; file_size];
        let put_u32 = |bytes: &mut [u8], offset: usize, value: u32| {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        };
        let put_u16 = |bytes: &mut [u8], offset: usize, value: u16| {
            bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        };

        bytes[0..8].copy_from_slice(b"dex\n035\0");
        put_u32(&mut bytes, 32, file_size as u32);
        put_u32(&mut bytes, 36, 112);
        put_u32(&mut bytes, 40, 0x1234_5678);
        put_u32(&mut bytes, 56, self.strings.len() as u32);
        put_u32(&mut bytes, 60, string_ids_off as u32);
        put_u32(&mut bytes, 64, self.types.len() as u32);
        put_u32(&mut bytes, 68, type_ids_off as u32);
        put_u32(&mut bytes, 72, self.protos.len() as u32);
        put_u32(&mut bytes, 76, proto_ids_off as u32);
        put_u32(&mut bytes, 80, self.fields.len() as u32);
        put_u32(&mut bytes, 84, field_ids_off as u32);
        put_u32(&mut bytes, 88, self.methods.len() as u32);
        put_u32(&mut bytes, 92, method_ids_off as u32);
        put_u32(&mut bytes, 96, self.classes.len() as u32);
        put_u32(&mut bytes, 100, class_defs_off as u32);
        put_u32(&mut bytes, 104, (file_size - data_off) as u32);
        put_u32(&mut bytes, 108, data_off as u32);

        for (i, offset) in string_offsets.iter().enumerate() {
            put_u32(&mut bytes, string_ids_off + i * 4, *offset as u32);
            let string = &self.strings[i];
            let mut len_blob = Vec::new();
            uleb(string.len() as u32, &mut len_blob);
            bytes[*offset..*offset + len_blob.len()].copy_from_slice(&len_blob);
            bytes[*offset + len_blob.len()..*offset + len_blob.len() + string.len()].copy_from_slice(string.as_bytes());
        }

        for (i, desc) in self.types.iter().enumerate() {
            let string_idx = self.string_map[desc];
            put_u32(&mut bytes, type_ids_off + i * 4, string_idx);
        }

        let shorty_char = |desc: &str| -> char {
            match desc.chars().next().unwrap() {
                'L' | '[' => 'L',
                other => other,
            }
        };
        for (i, (ret, params)) in self.protos.iter().enumerate() {
            let mut shorty = String::new();
            shorty.push(shorty_char(ret));
            for param in params {
                shorty.push(shorty_char(param));
            }

            let shorty_idx = *self.string_map.get(&shorty).unwrap_or(&0);
            let ret_idx = self.types.iter().position(|t| t == ret).unwrap() as u32;
            put_u32(&mut bytes, proto_ids_off + i * 12, shorty_idx);
            put_u32(&mut bytes, proto_ids_off + i * 12 + 4, ret_idx);
            put_u32(&mut bytes, proto_ids_off + i * 12 + 8, proto_param_offsets[i] as u32);

            if !params.is_empty() {
                let offset = proto_param_offsets[i];
                put_u32(&mut bytes, offset, params.len() as u32);
                for (j, param) in params.iter().enumerate() {
                    let param_idx = self.types.iter().position(|t| t == param).unwrap() as u16;
                    put_u16(&mut bytes, offset + 4 + j * 2, param_idx);
                }
            }
        }

        for (i, (class, field_type, name)) in self.fields.iter().enumerate() {
            let class_idx = self.types.iter().position(|t| t == class).unwrap() as u16;
            let type_idx = self.types.iter().position(|t| t == field_type).unwrap() as u16;
            put_u16(&mut bytes, field_ids_off + i * 8, class_idx);
            put_u16(&mut bytes, field_ids_off + i * 8 + 2, type_idx);
            put_u32(&mut bytes, field_ids_off + i * 8 + 4, self.string_map[name]);
        }

        for (i, (class, name, ret, params)) in self.methods.iter().enumerate() {
            let class_idx = self.types.iter().position(|t| t == class).unwrap() as u16;
            let proto_idx = self.protos.iter().position(|(r, ps)| r == ret && ps == params).unwrap() as u16;
            put_u16(&mut bytes, method_ids_off + i * 8, class_idx);
            put_u16(&mut bytes, method_ids_off + i * 8 + 2, proto_idx);
            put_u32(&mut bytes, method_ids_off + i * 8 + 4, self.string_map[name]);
        }

        for (i, class) in self.classes.iter().enumerate() {
            let offset = class_defs_off + i * 32;
            let class_idx = self.types.iter().position(|t| t == &class.desc).unwrap() as u32;
            let superclass_idx = match &class.superclass {
                Some(superclass) => self.types.iter().position(|t| t == superclass).unwrap() as u32,
                None => 0xffff_ffff,
            };

            put_u32(&mut bytes, offset, class_idx);
            put_u32(&mut bytes, offset + 4, class.access);
            put_u32(&mut bytes, offset + 8, superclass_idx);
            put_u32(&mut bytes, offset + 12, iface_offsets[i] as u32);
            put_u32(&mut bytes, offset + 16, 0xffff_ffff);
            put_u32(&mut bytes, offset + 24, class_data_offsets[i] as u32);

            if !class.interfaces.is_empty() {
                let iface_offset = iface_offsets[i];
                put_u32(&mut bytes, iface_offset, class.interfaces.len() as u32);
                for (j, iface) in class.interfaces.iter().enumerate() {
                    let iface_idx = self.types.iter().position(|t| t == iface).unwrap() as u16;
                    put_u16(&mut bytes, iface_offset + 4 + j * 2, iface_idx);
                }
            }

            for (j, blob) in code_blobs[i].iter().enumerate() {
                let code_offset = code_offsets[i][j];
                bytes[code_offset..code_offset + blob.len()].copy_from_slice(blob);
            }
            let data_offset = class_data_offsets[i];
            bytes[data_offset..data_offset + class_data_blobs[i].len()].copy_from_slice(&class_data_blobs[i]);
        }

        let checksum = dalvikvm::dex::adler32(&bytes[12..]);
        put_u32(&mut bytes, 8, checksum);
        bytes
    }
}


pub fn const4(reg: u16, lit: i32) -> u16 {
    0x12 | (reg << 8) | (((lit & 0xf) as u16) << 12)
}

pub fn ret(reg: u16) -> u16 {
    0x0f | (reg << 8)
}

pub fn move_ex(reg: u16) -> u16 {
    0x0d | (reg << 8)
}

pub fn setup(vm: &mut Vm, builder: &mut DexBuilder) -> Arc<DexFile> {
    let bytes = builder.build();
    let dex = Arc::new(DexFile::parse(&bytes).expect("crafted dex must parse"));
    vm.dex_files.push(dex.clone());
    dex
}

pub fn run(vm: &mut Vm, dex: &Arc<DexFile>, class: &str, method: &str, args: &[u32]) -> Result<u64, String> {
    let def = dex.find_class(class).expect("crafted class");
    for encoded in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
        let (_, name, proto) = dex.get_method(encoded.method_idx).expect("crafted method");
        if name == method {
            let code = encoded.code.as_ref().expect("crafted code");
            return dalvikvm::interp::execute_method(vm, dex, class, method, proto, code, args).map_err(|e| e.to_string());
        }
    }
    panic!("crafted method {} not found", method);
}

pub fn instance(vm: &mut Vm, desc: &str) -> u32 {
    vm.alloc_instance(desc, dalvikvm::vm::InstanceFields::default())
}

// One serial lock for every suite that needs the process-global
// GIL to itself. The suites share one test binary now, so a
// per-suite lock would no longer exclude the other suites.
static SERIAL: Mutex<()> = Mutex::new(());

pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
