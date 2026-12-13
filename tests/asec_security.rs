//! Regression tests for security slice A: monitor validation, class-init
//! locking, and interpreter preemption. Hand-crafted dex (builder copied
//! from interp_security.rs) because monitor-exit on a non-owner and
//! similar shapes cannot be produced by a Java compiler.

use std::collections::HashMap;
use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};

// Hand-crafted dex builder: malformed payloads and cross-type bytecode
// cannot be produced by a Java compiler, so these regressions build dex
// bytes directly and run them through execute_method.

#[derive(Clone)]
struct TrySpec {
    start: u32,
    count: u16,
    catches: Vec<(String, u32)>,
}

#[derive(Clone)]
struct CodeSpec {
    registers: u16,
    ins: u16,
    outs: u16,
    insns: Vec<u16>,
    tries: Vec<TrySpec>,
}

impl CodeSpec {
    fn new(registers: u16, ins: u16, insns: Vec<u16>) -> Self {
        Self { registers, ins, outs: 1, insns, tries: Vec::new() }
    }

    fn catching(mut self, start: u32, count: u16, catch_type: &str, addr: u32) -> Self {
        self.tries.push(TrySpec { start, count, catches: vec![(catch_type.to_string(), addr)] });
        self
    }
}

struct MethodSpec {
    method_idx: u32,
    code: CodeSpec,
}

struct ClassSpec {
    desc: String,
    access: u32,
    superclass: Option<String>,
    interfaces: Vec<String>,
    field_idxs: Vec<u32>,
    methods: Vec<MethodSpec>,
}

#[derive(Default)]
struct DexBuilder {
    strings: Vec<String>,
    string_map: HashMap<String, u32>,
    types: Vec<String>,
    protos: Vec<(String, Vec<String>)>,
    fields: Vec<(String, String, String)>,
    methods: Vec<(String, String, String, Vec<String>)>,
    classes: Vec<ClassSpec>,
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
    fn new() -> Self {
        let mut builder = Self::default();
        builder.type_idx("V");
        builder
    }

    fn string_idx(&mut self, value: &str) -> u32 {
        if let Some(&idx) = self.string_map.get(value) {
            return idx;
        }

        let idx = self.strings.len() as u32;
        self.strings.push(value.to_string());
        self.string_map.insert(value.to_string(), idx);
        idx
    }

    fn type_idx(&mut self, desc: &str) -> u32 {
        if let Some(idx) = self.types.iter().position(|t| t == desc) {
            return idx as u32;
        }

        self.string_idx(desc);
        self.types.push(desc.to_string());
        (self.types.len() - 1) as u32
    }

    fn proto_idx(&mut self, ret: &str, params: &[&str]) -> u32 {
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

    fn method_idx(&mut self, class: &str, name: &str, ret: &str, params: &[&str]) -> u32 {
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

    fn field_idx(&mut self, class: &str, field_type: &str, name: &str) -> u32 {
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

    fn add_class(&mut self, desc: &str, superclass: Option<&str>, interfaces: &[&str], field_idxs: Vec<u32>, methods: Vec<MethodSpec>) {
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
            methods,
        });
    }

    fn add_interface(&mut self, desc: &str) {
        self.add_class(desc, Some("Ljava/lang/Object;"), &[], Vec::new(), Vec::new());
        self.classes.last_mut().unwrap().access = 0x601;
    }

    fn encode_code(&mut self, code: &CodeSpec) -> Vec<u8> {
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

    fn build(&mut self) -> Vec<u8> {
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
            uleb(0, &mut blob);
            uleb(class.field_idxs.len() as u32, &mut blob);
            uleb(class.methods.len() as u32, &mut blob);
            uleb(0, &mut blob);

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

fn const4(reg: u16, lit: i32) -> u16 {
    0x12 | (reg << 8) | (((lit & 0xf) as u16) << 12)
}

fn const16(reg: u16, lit: i32) -> [u16; 2] {
    [0x13 | (reg << 8), lit as u16]
}

fn const32(reg: u16, lit: i32) -> [u16; 3] {
    [0x14 | (reg << 8), lit as u16, ((lit as u32) >> 16) as u16]
}

fn ret(reg: u16) -> u16 {
    0x0f | (reg << 8)
}

fn move_ex(reg: u16) -> u16 {
    0x0d | (reg << 8)
}

fn check_cast(reg: u16, type_idx: u32) -> [u16; 2] {
    [0x1f | (reg << 8), type_idx as u16]
}

fn new_instance(reg: u16, type_idx: u32) -> [u16; 2] {
    [0x22 | (reg << 8), type_idx as u16]
}

fn new_array(dst: u16, size_reg: u16, type_idx: u32) -> [u16; 2] {
    [0x23 | (dst << 8) | (size_reg << 12), type_idx as u16]
}

fn array_length(dst: u16, src: u16) -> u16 {
    0x21 | (dst << 8) | (src << 12)
}

fn aget(op: u16, dst: u16, arr: u16, idx: u16) -> [u16; 2] {
    [op | (dst << 8), arr | (idx << 8)]
}

fn aput(op: u16, value: u16, arr: u16, idx: u16) -> [u16; 2] {
    [op | (value << 8), arr | (idx << 8)]
}

fn payload_insn(op: u16, reg: u16, offset: i32) -> [u16; 3] {
    [op | (reg << 8), offset as u16, ((offset as u32) >> 16) as u16]
}

fn invoke_static1(method_idx: u32, arg: u16) -> [u16; 3] {
    [0x71 | (1 << 12), method_idx as u16, arg]
}

fn move_result_object(reg: u16) -> u16 {
    0x0c | (reg << 8)
}

fn asec_setup(vm: &mut Vm, builder: &mut DexBuilder) -> Arc<DexFile> {
    let bytes = builder.build();
    let dex = Arc::new(DexFile::parse(&bytes).expect("crafted dex must parse"));
    vm.dex_files.push(dex.clone());
    dex
}

fn asec_run(vm: &mut Vm, dex: &Arc<DexFile>, class: &str, method: &str, args: &[u32]) -> Result<u64, String> {
    let def = dex.find_class(class).expect("crafted class");
    for encoded in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
        let (_, name, proto) = dex.get_method(encoded.method_idx).expect("crafted method");
        if name == method {
            let code = encoded.code.as_ref().expect("crafted code");
            return dalvikvm::interp::execute_method(vm, dex, class, method, proto, code, args);
        }
    }
    panic!("crafted method {} not found", method);
}

fn asec_instance(vm: &mut Vm, desc: &str) -> u32 {
    vm.alloc_instance(desc, dalvikvm::vm::InstanceFields::default())
}

fn asec_array(vm: &mut Vm, element_type: &str, data: ArrayData) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name(element_type),
        data,
    })
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn asec_spawn(vm_ptr: usize, body: impl FnOnce(&mut Vm) + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        dalvikvm::threading::run_guest_thread(move || {
            // SAFETY: the boxed Vm outlives every spawned guest thread in
            // these tests, and run_guest_thread holds the GIL for the
            // whole body so only one thread touches the Vm at a time.
            let vm = unsafe { &mut *(vm_ptr as *mut Vm) };
            body(vm);
        });
    })
}

fn asec_wait_until(flag: &AtomicBool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if flag.load(Ordering::SeqCst) {
            return true;
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    flag.load(Ordering::SeqCst)
}

fn monitor_enter(reg: u16) -> u16 {
    0x1d | (reg << 8)
}

fn monitor_exit(reg: u16) -> u16 {
    0x1e | (reg << 8)
}

// try { <op> v1; return 1; } catch (<catch_type>) { return 7; }
fn asec_monitor_op_code(op: u16, catch_type: &str) -> CodeSpec {
    let insns = vec![op, const4(0, 1), ret(0), move_ex(0), const4(0, 7), ret(0)];
    CodeSpec::new(2, 1, insns).catching(0, 3, catch_type, 3)
}

fn asec_monitor_vm(op: u16, catch_type: &str) -> (Vm, Arc<DexFile>) {
    let mut builder = DexBuilder::new();
    let method_idx = builder.method_idx("LMain;", "probe", "I", &["Ljava/lang/Object;"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx, code: asec_monitor_op_code(op, catch_type) }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);
    (vm, dex)
}

#[test]
fn asec_monitor_enter_null_throws_catchable_npe() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_enter(1), "Ljava/lang/NullPointerException;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[0]).unwrap(), 7, "monitor-enter on null must throw NullPointerException");
}

#[test]
fn asec_monitor_exit_null_throws_catchable_npe() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_exit(1), "Ljava/lang/NullPointerException;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[0]).unwrap(), 7, "monitor-exit on null must throw NullPointerException");
}

#[test]
fn asec_monitor_enter_forged_id_throws_catchable_npe() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_enter(1), "Ljava/lang/NullPointerException;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[999_999]).unwrap(), 7, "monitor-enter on a forged id must not create a phantom monitor");
    assert_eq!(vm.monitor_hold_count(999_999), 0);
}

#[test]
fn asec_monitor_exit_non_owner_throws_catchable_imse() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_exit(1), "Ljava/lang/IllegalMonitorStateException;");
    let lock = asec_instance(&mut vm, "Ljava/lang/Object;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[lock]).unwrap(), 7, "monitor-exit without owning must throw IllegalMonitorStateException");
}

#[test]
fn asec_monitor_exit_non_owner_catchable_as_runtime_exception() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_exit(1), "Ljava/lang/RuntimeException;");
    let lock = asec_instance(&mut vm, "Ljava/lang/Object;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[lock]).unwrap(), 7, "IllegalMonitorStateException must be catchable as RuntimeException");
}

#[test]
fn asec_monitor_reentrant_enter_exit_then_extra_exit_throws() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    let method_idx = builder.method_idx("LMain;", "probe", "I", &["Ljava/lang/Object;"]);
    let insns = vec![monitor_enter(1), monitor_enter(1), monitor_exit(1), monitor_exit(1), monitor_exit(1), const4(0, 1), ret(0), move_ex(0), const4(0, 7), ret(0)];
    let code = CodeSpec::new(2, 1, insns).catching(0, 7, "Ljava/lang/IllegalMonitorStateException;", 7);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx, code }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);
    let lock = asec_instance(&mut vm, "Ljava/lang/Object;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[lock]).unwrap(), 7, "balanced reentrant enter/exit must work and the extra exit must throw");
    assert_eq!(vm.monitor_hold_count(lock), 0, "monitor must be fully released after balanced exits");
}

#[test]
fn asec_monitor_exit_other_threads_monitor_throws_and_keeps_lock() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_exit(1), "Ljava/lang/IllegalMonitorStateException;");
    let lock = asec_instance(&mut vm, "Ljava/lang/Object;");
    let vm_ptr = &mut vm as *mut Vm as usize;

    let held = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let held_flag = Arc::clone(&held);
    let release_flag = Arc::clone(&release);
    let owner = asec_spawn(vm_ptr, move |vm| {
        vm.monitor_enter(lock);
        held_flag.store(true, Ordering::SeqCst);
        while !release_flag.load(Ordering::SeqCst) {
            dalvikvm::threading::sleep_releasing(Duration::from_millis(5));
        }

        vm.monitor_exit(lock);
    });

    assert!(asec_wait_until(&held, Duration::from_secs(5)), "owner thread must take the monitor");
    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[lock]).unwrap(), 7, "exiting another thread's monitor must throw");

    release.store(true, Ordering::SeqCst);
    owner.join().unwrap();
}

fn sget(reg: u16, field_idx: u32) -> [u16; 2] {
    [0x60 | (reg << 8), field_idx as u16]
}

fn sput(reg: u16, field_idx: u32) -> [u16; 2] {
    [0x67 | (reg << 8), field_idx as u16]
}

fn add_int_lit8(dst: u16, src: u16, lit: i32) -> [u16; 2] {
    [0xd8 | (dst << 8), src | (((lit & 0xff) as u16) << 8)]
}

fn invoke_static0(method_idx: u32) -> [u16; 3] {
    [0x71, method_idx as u16, 0]
}

fn return_void() -> u16 {
    0x0e
}

// <clinit> { count = count + 1; } plus an empty static touch().
fn asec_counting_class(builder: &mut DexBuilder, desc: &str, superclass: &str) {
    let count_idx = builder.field_idx(desc, "I", "count");
    let clinit_idx = builder.method_idx(desc, "<clinit>", "V", &[]);
    let touch_idx = builder.method_idx(desc, "touch", "V", &[]);
    let mut clinit = Vec::new();
    clinit.extend_from_slice(&sget(0, count_idx));
    clinit.extend_from_slice(&add_int_lit8(0, 0, 1));
    clinit.extend_from_slice(&sput(0, count_idx));
    clinit.push(return_void());
    builder.add_class(desc, Some(superclass), &[], vec![count_idx], vec![
        MethodSpec { method_idx: clinit_idx, code: CodeSpec::new(1, 0, clinit) },
        MethodSpec { method_idx: touch_idx, code: CodeSpec::new(0, 0, vec![return_void()]) },
    ]);
}

#[test]
fn asec_clinit_runs_exactly_once_superclass_first() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    asec_counting_class(&mut builder, "LBase;", "Ljava/lang/Object;");
    asec_counting_class(&mut builder, "LSub;", "LBase;");
    let touch_idx = builder.method_idx("LSub;", "touch", "V", &[]);
    let base_count_idx = builder.field_idx("LBase;", "I", "count");
    let sub_count_idx = builder.field_idx("LSub;", "I", "count");
    let probe_idx = builder.method_idx("LMain;", "probe", "I", &[]);
    let mut probe = Vec::new();
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.extend_from_slice(&sget(0, base_count_idx));
    probe.extend_from_slice(&sget(1, sub_count_idx));
    probe.extend_from_slice(&[0x90 | (0 << 8), 0 | (1 << 8)]); // add-int v0, v0, v1
    probe.push(ret(0));
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx: probe_idx, code: CodeSpec::new(2, 0, probe) }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[]).unwrap(), 2, "base and sub <clinit> must each run exactly once across repeated active use");
    assert!(vm.is_class_initialized("LSub;"));
}

#[test]
fn asec_clinit_failure_then_no_class_def_found() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    let clinit_idx = builder.method_idx("LBad;", "<clinit>", "V", &[]);
    let touch_idx = builder.method_idx("LBad;", "touch", "V", &[]);
    // div-int v0, v0, v1 with v1 = 0: ArithmeticException in <clinit>.
    let clinit = vec![const4(0, 1), const4(1, 0), 0x93, 0 | (1 << 8), return_void()];
    builder.add_class("LBad;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: clinit_idx, code: CodeSpec::new(2, 0, clinit) },
        MethodSpec { method_idx: touch_idx, code: CodeSpec::new(0, 0, vec![return_void()]) },
    ]);
    let probe_idx = builder.method_idx("LMain;", "probe", "I", &[]);
    let mut probe = Vec::new();
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.push(const4(0, 1));
    probe.push(ret(0));
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx: probe_idx, code: CodeSpec::new(1, 0, probe) }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);

    let first = asec_run(&mut vm, &dex, "LMain;", "probe", &[]).unwrap_err();
    assert!(first.contains("ExceptionInInitializerError"), "first active use must surface ExceptionInInitializerError, got: {first}");
    assert!(!vm.is_class_initialized("LBad;"), "failed class must not be published as initialized");

    let second = asec_run(&mut vm, &dex, "LMain;", "probe", &[]).unwrap_err();
    assert!(second.contains("NoClassDefFoundError"), "later active use of an erroneous class must throw NoClassDefFoundError, got: {second}");
}

#[test]
fn asec_clinit_recursive_active_use_returns() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    let count_idx = builder.field_idx("LSelf;", "I", "count");
    let clinit_idx = builder.method_idx("LSelf;", "<clinit>", "V", &[]);
    let touch_idx = builder.method_idx("LSelf;", "touch", "V", &[]);
    let mut clinit = Vec::new();
    clinit.extend_from_slice(&invoke_static0(touch_idx));
    clinit.push(const4(0, 5));
    clinit.extend_from_slice(&sput(0, count_idx));
    clinit.push(return_void());
    builder.add_class("LSelf;", Some("Ljava/lang/Object;"), &[], vec![count_idx], vec![
        MethodSpec { method_idx: clinit_idx, code: CodeSpec::new(1, 0, clinit) },
        MethodSpec { method_idx: touch_idx, code: CodeSpec::new(0, 0, vec![return_void()]) },
    ]);
    let probe_idx = builder.method_idx("LMain;", "probe", "I", &[]);
    let mut probe = Vec::new();
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.extend_from_slice(&sget(0, count_idx));
    probe.push(ret(0));
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx: probe_idx, code: CodeSpec::new(1, 0, probe) }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[]).unwrap(), 5, "recursive active use from the initializing thread must return, not deadlock");
}

#[test]
fn asec_clinit_concurrent_initializer_waits_and_runs_once() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    let count_idx = builder.field_idx("LSlow;", "I", "count");
    let slow_type_idx = builder.type_idx("LSlow;");
    let clinit_idx = builder.method_idx("LSlow;", "<clinit>", "V", &[]);
    let touch_idx = builder.method_idx("LSlow;", "touch", "V", &[]);
    // <clinit> blocks on the LSlow class-object monitor (held by the
    // test), then publishes count = count + 1.
    let mut clinit = Vec::new();
    clinit.extend_from_slice(&[0x1c, slow_type_idx as u16]); // const-class v0, LSlow;
    clinit.push(monitor_enter(0));
    clinit.extend_from_slice(&sget(1, count_idx));
    clinit.extend_from_slice(&add_int_lit8(1, 1, 1));
    clinit.extend_from_slice(&sput(1, count_idx));
    clinit.push(monitor_exit(0));
    clinit.push(return_void());
    builder.add_class("LSlow;", Some("Ljava/lang/Object;"), &[], vec![count_idx], vec![
        MethodSpec { method_idx: clinit_idx, code: CodeSpec::new(2, 0, clinit) },
        MethodSpec { method_idx: touch_idx, code: CodeSpec::new(0, 0, vec![return_void()]) },
    ]);
    let probe_idx = builder.method_idx("LMain;", "probe", "I", &[]);
    let mut probe = Vec::new();
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.extend_from_slice(&sget(0, count_idx));
    probe.push(ret(0));
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx: probe_idx, code: CodeSpec::new(1, 0, probe) }]);

    let mut vm = Box::new(Vm::new());
    let dex = asec_setup(&mut vm, &mut builder);
    let class_object = vm.get_or_create_class_object("LSlow;");
    vm.monitor_enter(class_object);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let first_done = Arc::new(AtomicBool::new(false));
    let second_done = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for done in [Arc::clone(&first_done), Arc::clone(&second_done)] {
        let dex = Arc::clone(&dex);
        handles.push(asec_spawn(vm_ptr, move |vm| {
            let result = asec_run(vm, &dex, "LMain;", "probe", &[]).unwrap();
            assert_eq!(result, 1, "both threads must observe the single completed initialization");
            done.store(true, Ordering::SeqCst);
        }));
        std::thread::sleep(Duration::from_millis(150));
    }

    assert!(!first_done.load(Ordering::SeqCst), "initializer must block inside <clinit>");
    assert!(!second_done.load(Ordering::SeqCst), "concurrent active use must wait for initialization, not run against half-initialized statics");
    assert!(!vm.is_class_initialized("LSlow;"), "class must not be published before <clinit> completes");

    vm.monitor_exit(class_object);
    for handle in handles {
        handle.join().unwrap();
    }
    assert!(first_done.load(Ordering::SeqCst) && second_done.load(Ordering::SeqCst));
}

fn if_eqz(reg: u16, offset: i32) -> [u16; 2] {
    [0x38 | (reg << 8), offset as u16]
}

// spin: while (stop == 0) { count++; } return count;
fn asec_spin_vm() -> (Box<Vm>, Arc<DexFile>) {
    let mut builder = DexBuilder::new();
    let stop_idx = builder.field_idx("LMain;", "I", "stop");
    let count_a_idx = builder.field_idx("LMain;", "I", "countA");
    let count_b_idx = builder.field_idx("LMain;", "I", "countB");
    let spin_a = builder.method_idx("LMain;", "countA", "I", &[]);
    let spin_b = builder.method_idx("LMain;", "countB", "I", &[]);
    let stop_method = builder.method_idx("LMain;", "requestStop", "V", &[]);
    let mut stop_insns = vec![const4(0, 1)];
    stop_insns.extend_from_slice(&sput(0, stop_idx));
    stop_insns.push(return_void());
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], vec![stop_idx, count_a_idx, count_b_idx], vec![
        MethodSpec { method_idx: spin_a, code: CodeSpec::new(1, 0, {
            let mut insns = Vec::new();
            insns.extend_from_slice(&sget(0, stop_idx));
            insns.extend_from_slice(&if_eqz(0, 5));
            insns.extend_from_slice(&sget(0, count_a_idx));
            insns.push(ret(0));
            insns.extend_from_slice(&sget(0, count_a_idx));
            insns.extend_from_slice(&add_int_lit8(0, 0, 1));
            insns.extend_from_slice(&sput(0, count_a_idx));
            insns.push(0x28 | (((-13i32 & 0xff) as u16) << 8));
            insns
        }) },
        MethodSpec { method_idx: spin_b, code: CodeSpec::new(1, 0, {
            let mut insns = Vec::new();
            insns.extend_from_slice(&sget(0, stop_idx));
            insns.extend_from_slice(&if_eqz(0, 5));
            insns.extend_from_slice(&sget(0, count_b_idx));
            insns.push(ret(0));
            insns.extend_from_slice(&sget(0, count_b_idx));
            insns.extend_from_slice(&add_int_lit8(0, 0, 1));
            insns.extend_from_slice(&sput(0, count_b_idx));
            insns.push(0x28 | (((-13i32 & 0xff) as u16) << 8));
            insns
        }) },
        MethodSpec { method_idx: stop_method, code: CodeSpec::new(1, 0, stop_insns) },
    ]);

    let mut vm = Box::new(Vm::new());
    let dex = asec_setup(&mut vm, &mut builder);
    (vm, dex)
}

#[test]
fn asec_preempt_busy_guest_thread_does_not_starve_others() {
    let _serial = serial();
    let (mut vm, dex) = asec_spin_vm();
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let spinner_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&spinner_done);
    let spinner_dex = Arc::clone(&dex);
    let spinner = asec_spawn(vm_ptr, move |vm| {
        let count = asec_run(vm, &spinner_dex, "LMain;", "countA", &[]).unwrap();
        assert!(count > 0, "spinner must have made progress");
        done.store(true, Ordering::SeqCst);
    });

    std::thread::sleep(Duration::from_millis(200));
    assert!(!spinner_done.load(Ordering::SeqCst), "spinner runs until stop is set");

    // This active use needs the GIL: without preemption the busy
    // spinner holds it forever and this never runs.
    let stopper_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&stopper_done);
    let stopper = asec_spawn(vm_ptr, move |vm| {
        asec_run(vm, &dex, "LMain;", "requestStop", &[]).unwrap();
        done.store(true, Ordering::SeqCst);
    });

    assert!(asec_wait_until(&stopper_done, Duration::from_secs(5)), "stopper must get a GIL slice while another guest thread busy-loops");
    assert!(asec_wait_until(&spinner_done, Duration::from_secs(5)), "spinner must observe stop and finish");
    spinner.join().unwrap();
    stopper.join().unwrap();
}

#[test]
fn asec_preempt_two_busy_threads_both_progress() {
    let _serial = serial();
    let (mut vm, dex) = asec_spin_vm();
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let mut handles = Vec::new();
    let counts = Arc::new(Mutex::new(Vec::new()));
    for name in ["countA", "countB"] {
        let dex = Arc::clone(&dex);
        let counts = Arc::clone(&counts);
        handles.push(asec_spawn(vm_ptr, move |vm| {
            let count = asec_run(vm, &dex, "LMain;", name, &[]).unwrap();
            counts.lock().unwrap().push(count);
        }));
    }

    std::thread::sleep(Duration::from_millis(400));
    asec_run(&mut vm, &dex, "LMain;", "requestStop", &[]).unwrap();
    for handle in handles {
        handle.join().unwrap();
    }

    let counts = counts.lock().unwrap();
    assert_eq!(counts.len(), 2);
    assert!(counts.iter().all(|&count| count > 100), "both busy threads must receive slices, got counts {counts:?}");
}
