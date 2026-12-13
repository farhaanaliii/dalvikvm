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

fn interpsec_setup(vm: &mut Vm, builder: &mut DexBuilder) -> Arc<DexFile> {
    let bytes = builder.build();
    let dex = Arc::new(DexFile::parse(&bytes).expect("crafted dex must parse"));
    vm.dex_files.push(dex.clone());
    dex
}

fn interpsec_run(vm: &mut Vm, dex: &Arc<DexFile>, class: &str, method: &str, args: &[u32]) -> Result<u64, String> {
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

fn interpsec_instance(vm: &mut Vm, desc: &str) -> u32 {
    vm.alloc_instance(desc, dalvikvm::vm::InstanceFields::default())
}

fn interpsec_array(vm: &mut Vm, element_type: &str, data: ArrayData) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name(element_type),
        data,
    })
}

// try { const4 v0, 1; check-cast v3, target; return v0; }
// catch (ClassCastException) { return 7; }  with registers=4, ins=1 (arg v3)
fn interpsec_cast_code(target_idx: u32) -> CodeSpec {
    let mut insns = vec![const4(0, 1)];
    insns.extend_from_slice(&check_cast(3, target_idx));
    insns.extend_from_slice(&[ret(0), move_ex(1), const4(0, 7), ret(0)]);
    CodeSpec::new(4, 1, insns).catching(0, 4, "Ljava/lang/ClassCastException;", 4)
}

#[test]
fn interpsec_checkcast_mismatch_throws_catchable() {
    let mut builder = DexBuilder::new();
    let integer_idx = builder.type_idx("Ljava/lang/Integer;");
    let method_idx = builder.method_idx("LMain;", "cast", "I", &["Ljava/lang/Object;"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx, code: interpsec_cast_code(integer_idx) }]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let string_id = vm.heap.alloc_string("not an integer");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "cast", &[string_id]).unwrap(), 7, "String cast to Integer must throw ClassCastException");

    let integer_id = interpsec_instance(&mut vm, "Ljava/lang/Integer;");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "cast", &[integer_id]).unwrap(), 1, "Integer cast to Integer must pass");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "cast", &[0]).unwrap(), 1, "null cast must pass");
}

#[test]
fn interpsec_checkcast_subclass_interface_and_downcast() {
    let mut builder = DexBuilder::new();
    builder.add_interface("LIface;");
    let a_idx = builder.type_idx("LA;");
    let b_idx = builder.type_idx("LB;");
    let iface_idx = builder.type_idx("LIface;");
    let cast_a = builder.method_idx("LMain;", "castA", "I", &["Ljava/lang/Object;"]);
    let cast_b = builder.method_idx("LMain;", "castB", "I", &["Ljava/lang/Object;"]);
    let cast_iface = builder.method_idx("LMain;", "castIface", "I", &["Ljava/lang/Object;"]);
    builder.add_class("LA;", Some("Ljava/lang/Object;"), &["LIface;"], Vec::new(), Vec::new());
    builder.add_class("LB;", Some("LA;"), &[], Vec::new(), Vec::new());
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: cast_a, code: interpsec_cast_code(a_idx) },
        MethodSpec { method_idx: cast_b, code: interpsec_cast_code(b_idx) },
        MethodSpec { method_idx: cast_iface, code: interpsec_cast_code(iface_idx) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let b_id = interpsec_instance(&mut vm, "LB;");
    let a_id = interpsec_instance(&mut vm, "LA;");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castA", &[b_id]).unwrap(), 1, "subclass cast to superclass must pass");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castIface", &[b_id]).unwrap(), 1, "implementor cast to interface must pass");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castB", &[a_id]).unwrap(), 7, "superclass cast to subclass must throw");
}

#[test]
fn interpsec_checkcast_array_and_forged_id_throw() {
    let mut builder = DexBuilder::new();
    let string_array_idx = builder.type_idx("[Ljava/lang/String;");
    let int_array_idx = builder.type_idx("[I");
    let object_idx = builder.type_idx("Ljava/lang/Object;");
    let string_idx = builder.type_idx("Ljava/lang/String;");
    let cast_string_array = builder.method_idx("LMain;", "castStringArray", "I", &["Ljava/lang/Object;"]);
    let cast_int_array = builder.method_idx("LMain;", "castIntArray", "I", &["Ljava/lang/Object;"]);
    let cast_object = builder.method_idx("LMain;", "castObject", "I", &["Ljava/lang/Object;"]);
    let cast_string = builder.method_idx("LMain;", "castString", "I", &["Ljava/lang/Object;"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: cast_string_array, code: interpsec_cast_code(string_array_idx) },
        MethodSpec { method_idx: cast_int_array, code: interpsec_cast_code(int_array_idx) },
        MethodSpec { method_idx: cast_object, code: interpsec_cast_code(object_idx) },
        MethodSpec { method_idx: cast_string, code: interpsec_cast_code(string_idx) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let int_array_id = interpsec_array(&mut vm, "I", ArrayData::Int(vec![1, 2]));
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castStringArray", &[int_array_id]).unwrap(), 7, "int[] cast to String[] must throw");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castIntArray", &[int_array_id]).unwrap(), 1, "int[] cast to int[] must pass");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castObject", &[int_array_id]).unwrap(), 1, "array cast to Object must pass");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castString", &[999_999]).unwrap(), 7, "forged heap id cast to String must throw");
}

#[test]
fn interpsec_checkcast_tiny_method_throws_to_caller() {
    let mut builder = DexBuilder::new();
    let integer_idx = builder.type_idx("Ljava/lang/Integer;");
    let callee_idx = builder.method_idx("LMain;", "callee", "Ljava/lang/Object;", &["Ljava/lang/Object;"]);
    let caller_idx = builder.method_idx("LMain;", "caller", "I", &["Ljava/lang/Object;"]);

    // Tiny-eligible callee: check-cast v1, Integer; return-object v1.
    let mut callee_insns = Vec::new();
    callee_insns.extend_from_slice(&check_cast(1, integer_idx));
    callee_insns.push(0x11 | (1 << 8));
    let callee = CodeSpec::new(2, 1, callee_insns);

    // Caller: try { invoke-static callee(v3); move-result-object v0;
    // const4 v0, 1; return v0; } catch (ClassCastException) { return 7; }
    let mut caller_insns = Vec::new();
    caller_insns.extend_from_slice(&invoke_static1(callee_idx, 3));
    caller_insns.extend_from_slice(&[move_result_object(0), const4(0, 1), ret(0), move_ex(1), const4(0, 7), ret(0)]);
    let caller = CodeSpec::new(4, 1, caller_insns).catching(0, 6, "Ljava/lang/ClassCastException;", 6);

    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: callee_idx, code: callee },
        MethodSpec { method_idx: caller_idx, code: caller },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let string_id = vm.heap.alloc_string("tiny cast");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "caller", &[string_id]).unwrap(), 7, "tiny checkcast must throw to caller catch");
    let integer_id = interpsec_instance(&mut vm, "Ljava/lang/Integer;");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "caller", &[integer_id]).unwrap(), 1, "tiny checkcast of matching type must pass");
}

#[test]
fn interpsec_checkcast_known_native_throws_unknown_native_lenient() {
    let mut builder = DexBuilder::new();
    let string_idx = builder.type_idx("Ljava/lang/String;");
    let serializable_idx = builder.type_idx("Ljava/io/Serializable;");
    let cast_string = builder.method_idx("LMain;", "castString", "I", &["Ljava/lang/Object;"]);
    let cast_serializable = builder.method_idx("LMain;", "castSerializable", "I", &["Ljava/lang/Object;"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: cast_string, code: interpsec_cast_code(string_idx) },
        MethodSpec { method_idx: cast_serializable, code: interpsec_cast_code(serializable_idx) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let list_id = interpsec_instance(&mut vm, "Ljava/util/ArrayList;");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castString", &[list_id]).unwrap(), 7, "ArrayList cast to String must throw");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castSerializable", &[list_id]).unwrap(), 1, "ArrayList cast to Serializable must pass");

    // Partial pin: native classes with no hierarchy table entry cannot be
    // proven incompatible, so the cast stays lenient instead of breaking
    // legitimate casts to interfaces the VM does not model yet.
    let pattern_id = interpsec_instance(&mut vm, "Ljava/util/regex/Pattern;");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "castSerializable", &[pattern_id]).unwrap(), 1);
}

// switch v3, +7; return 3; return 6; <payload at pc 7>, registers=4, ins=1
fn interpsec_switch_code(op: u16, offset: i32, payload: &[u16]) -> CodeSpec {
    let mut insns = Vec::new();
    insns.extend_from_slice(&payload_insn(op, 3, offset));
    insns.extend_from_slice(&[const4(0, 3), ret(0), const4(0, 6), ret(0)]);
    insns.extend_from_slice(payload);
    CodeSpec::new(4, 1, insns)
}

#[test]
fn interpsec_switch_valid_packed_and_sparse_still_branch() {
    let mut builder = DexBuilder::new();
    let packed_idx = builder.method_idx("LMain;", "packed", "I", &["I"]);
    let sparse_idx = builder.method_idx("LMain;", "sparse", "I", &["I"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: packed_idx, code: interpsec_switch_code(0x2b, 7, &[0x0100, 2, 0, 0, 3, 0, 5, 0]) },
        MethodSpec { method_idx: sparse_idx, code: interpsec_switch_code(0x2c, 7, &[0x0200, 2, 10, 0, 20, 0, 5, 0, 3, 0]) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "packed", &[1]).unwrap(), 6);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "packed", &[0]).unwrap(), 3);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "packed", &[5]).unwrap(), 3);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "sparse", &[10]).unwrap(), 6);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "sparse", &[20]).unwrap(), 3);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "sparse", &[11]).unwrap(), 3);
}

#[test]
fn interpsec_switch_malformed_payload_no_panic() {
    let mut builder = DexBuilder::new();
    let packed_truncated = builder.method_idx("LMain;", "packedTruncated", "I", &["I"]);
    let sparse_truncated = builder.method_idx("LMain;", "sparseTruncated", "I", &["I"]);
    let packed_bad_offset = builder.method_idx("LMain;", "packedBadOffset", "I", &["I"]);
    let sparse_bad_offset = builder.method_idx("LMain;", "sparseBadOffset", "I", &["I"]);
    let packed_bad_target = builder.method_idx("LMain;", "packedBadTarget", "I", &["I"]);
    let packed_wrong_ident = builder.method_idx("LMain;", "packedWrongIdent", "I", &["I"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: packed_truncated, code: interpsec_switch_code(0x2b, 7, &[0x0100, 100, 0, 0, 5, 0]) },
        MethodSpec { method_idx: sparse_truncated, code: interpsec_switch_code(0x2c, 7, &[0x0200, 0xffff, 0, 0]) },
        MethodSpec { method_idx: packed_bad_offset, code: interpsec_switch_code(0x2b, i32::MAX, &[]) },
        MethodSpec { method_idx: sparse_bad_offset, code: interpsec_switch_code(0x2c, -100_000, &[]) },
        MethodSpec { method_idx: packed_bad_target, code: interpsec_switch_code(0x2b, 7, &[0x0100, 1, 0, 0, 0x7fff, 0x7fff]) },
        MethodSpec { method_idx: packed_wrong_ident, code: interpsec_switch_code(0x2b, 7, &[0x0300, 1, 0, 0, 5, 0]) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    for method in ["packedTruncated", "sparseTruncated", "packedBadOffset", "sparseBadOffset", "packedBadTarget", "packedWrongIdent"] {
        assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", method, &[1]).unwrap(), 3, "{} must fall through, not panic", method);
        assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", method, &[0]).unwrap(), 3, "{} must fall through, not panic", method);
    }
}

// const4 v1, 0; fill-array-data v3, offset; aget v0, v3, v1; return v0;
// <payload at pc 7>, registers=4, ins=1 (array arg v3)
fn interpsec_fill_code(offset: i32, aget_op: u16, payload: &[u16]) -> CodeSpec {
    let mut insns = vec![const4(1, 0)];
    insns.extend_from_slice(&payload_insn(0x26, 3, offset));
    insns.extend_from_slice(&aget(aget_op, 0, 3, 1));
    insns.push(ret(0));
    insns.extend_from_slice(payload);
    CodeSpec::new(4, 1, insns)
}

#[test]
fn interpsec_fill_array_valid_still_fills() {
    let mut builder = DexBuilder::new();
    let fill_idx = builder.method_idx("LMain;", "fill", "I", &["[I"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: fill_idx, code: interpsec_fill_code(6, 0x44, &[0x0300, 4, 2, 0, 42, 0, 43, 0]) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let array_id = interpsec_array(&mut vm, "I", ArrayData::Int(vec![0, 0]));
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "fill", &[array_id]).unwrap(), 42);
    match vm.heap.get(array_id) {
        Some(DalvikObject::Array { data: ArrayData::Int(values), .. }) => assert_eq!(values, &vec![42, 43]),
        _ => panic!("array must stay an int array"),
    }
}

#[test]
fn interpsec_fill_array_malformed_payload_no_panic() {
    let mut builder = DexBuilder::new();
    let truncated_idx = builder.method_idx("LMain;", "fillTruncated", "I", &["[I"]);
    let bad_offset_idx = builder.method_idx("LMain;", "fillBadOffset", "I", &["[I"]);
    let wrong_width_idx = builder.method_idx("LMain;", "fillWrongWidth", "I", &["[I"]);
    let byte_huge_idx = builder.method_idx("LMain;", "fillByteHuge", "I", &["[B"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: truncated_idx, code: interpsec_fill_code(6, 0x44, &[0x0300, 4, 100, 0, 42, 0]) },
        MethodSpec { method_idx: bad_offset_idx, code: interpsec_fill_code(-1000, 0x44, &[]) },
        MethodSpec { method_idx: wrong_width_idx, code: interpsec_fill_code(6, 0x44, &[0x0300, 2, 2, 0, 42, 43]) },
        MethodSpec { method_idx: byte_huge_idx, code: interpsec_fill_code(6, 0x48, &[0x0300, 1, 0x4240, 0x000f, 0x0201]) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let truncated_id = interpsec_array(&mut vm, "I", ArrayData::Int(vec![5, 6, 7, 8]));
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "fillTruncated", &[truncated_id]).unwrap(), 5, "truncated fill payload must not fill or panic");

    let bad_offset_id = interpsec_array(&mut vm, "I", ArrayData::Int(vec![5]));
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "fillBadOffset", &[bad_offset_id]).unwrap(), 5, "negative fill offset must not wrap or panic");

    let wrong_width_id = interpsec_array(&mut vm, "I", ArrayData::Int(vec![5, 6]));
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "fillWrongWidth", &[wrong_width_id]).unwrap(), 5, "width-mismatched fill payload must not fill");

    let byte_id = interpsec_array(&mut vm, "B", ArrayData::Byte(vec![0, 0]));
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "fillByteHuge", &[byte_id]).unwrap(), 1, "huge declared fill size is capped to the array");
    match vm.heap.get(byte_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(values), .. }) => assert_eq!(values, &vec![1, 2]),
        _ => panic!("array must stay a byte array"),
    }
}

// try { const v1, len; new-array v0, v1, type; return 1; }
// catch (catch_type) { return 7; } with registers=3, ins=0
fn interpsec_new_array_code(len: i32, type_idx: u32, catch_type: &str) -> CodeSpec {
    let mut insns = Vec::new();
    insns.extend_from_slice(&const32(1, len));
    insns.extend_from_slice(&new_array(0, 1, type_idx));
    insns.extend_from_slice(&[const4(0, 1), ret(0), move_ex(1), const4(0, 7), ret(0)]);
    CodeSpec::new(3, 0, insns).catching(0, 7, catch_type, 7)
}

#[test]
fn interpsec_new_array_negative_length_throws_catchable() {
    let mut builder = DexBuilder::new();
    let long_array_idx = builder.type_idx("[J");
    let method_idx = builder.method_idx("LMain;", "negative", "I", &[]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx, code: interpsec_new_array_code(-1, long_array_idx, "Ljava/lang/NegativeArraySizeException;") },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "negative", &[]).unwrap(), 7, "new long[-1] must throw NegativeArraySizeException, not allocate");
}

#[test]
fn interpsec_new_array_huge_length_throws_oom_catchable() {
    let mut builder = DexBuilder::new();
    let byte_array_idx = builder.type_idx("[B");
    let long_array_idx = builder.type_idx("[J");
    let int_array_idx = builder.type_idx("[I");
    let huge_byte = builder.method_idx("LMain;", "hugeByte", "I", &[]);
    let huge_long = builder.method_idx("LMain;", "hugeLong", "I", &[]);
    let small = builder.method_idx("LMain;", "small", "I", &[]);

    let mut small_insns = vec![const4(1, 3)];
    small_insns.extend_from_slice(&new_array(0, 1, int_array_idx));
    small_insns.extend_from_slice(&[array_length(0, 0), ret(0)]);

    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: huge_byte, code: interpsec_new_array_code(10_000_000, byte_array_idx, "Ljava/lang/OutOfMemoryError;") },
        MethodSpec { method_idx: huge_long, code: interpsec_new_array_code(1_000_000, long_array_idx, "Ljava/lang/OutOfMemoryError;") },
        MethodSpec { method_idx: small, code: CodeSpec::new(3, 0, small_insns) },
    ]);

    let mut vm = Vm::new();
    vm.max_heap_bytes = 1024 * 1024;
    let dex = interpsec_setup(&mut vm, &mut builder);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "hugeByte", &[]).unwrap(), 7, "array larger than the heap limit must throw OutOfMemoryError");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "hugeLong", &[]).unwrap(), 7, "wide-element array larger than the heap limit must throw OutOfMemoryError");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "small", &[]).unwrap(), 3, "small array must still allocate");
}

fn interpsec_retain_over_limit(vm: &mut Vm) {
    vm.max_heap_bytes = 256 * 1024;
    let mut retained = Vec::new();
    for _ in 0..8 {
        retained.push(interpsec_array(vm, "B", ArrayData::Byte(vec![0; 64 * 1024])));
    }
    vm.enum_values.insert("interpsec_retained".to_string(), retained);
    vm.maybe_collect();
}

#[test]
fn interpsec_pending_oom_guest_catchable() {
    let mut builder = DexBuilder::new();
    let method_idx = builder.method_idx("LMain;", "loop", "I", &[]);

    // const16 v0, 2000; loop: add-int/lit8 v0, v0, -1; if-gtz v0, loop;
    // return 1; catch (OutOfMemoryError) { return 7; }
    let mut insns = Vec::new();
    insns.extend_from_slice(&const16(0, 2000));
    insns.extend_from_slice(&[0xd8, 0x00 | (0xff << 8)]);
    insns.extend_from_slice(&[0x3c, (-2i16) as u16]);
    insns.extend_from_slice(&[const4(1, 1), ret(1), move_ex(1), const4(1, 7), ret(1)]);
    let code = CodeSpec::new(2, 0, insns).catching(0, 8, "Ljava/lang/OutOfMemoryError;", 8);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx, code }]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    interpsec_retain_over_limit(&mut vm);
    assert!(vm.pending_oom, "heap accounting must raise pending OOM over the limit");

    vm.pending_oom = false;
    vm.heap.oom_pending = true;
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "loop", &[]).unwrap(), 7, "pending OOM must surface as a guest-catchable OutOfMemoryError");
    assert!(!vm.pending_oom, "caught OOM must clear the pending flag");
}

#[test]
fn interpsec_alloc_failure_throws_oom_not_null() {
    let mut builder = DexBuilder::new();
    let a_idx = builder.type_idx("LA;");
    let byte_array_idx = builder.type_idx("[B");
    let new_instance_idx = builder.method_idx("LMain;", "makeInstance", "I", &[]);
    let new_array_idx = builder.method_idx("LMain;", "makeArray", "I", &[]);

    let mut instance_insns = Vec::new();
    instance_insns.extend_from_slice(&new_instance(0, a_idx));
    instance_insns.extend_from_slice(&[const4(0, 1), ret(0), move_ex(1), const4(0, 7), ret(0)]);
    let instance_code = CodeSpec::new(3, 0, instance_insns).catching(0, 5, "Ljava/lang/OutOfMemoryError;", 5);

    builder.add_class("LA;", Some("Ljava/lang/Object;"), &[], Vec::new(), Vec::new());
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: new_instance_idx, code: instance_code },
        MethodSpec { method_idx: new_array_idx, code: interpsec_new_array_code(16, byte_array_idx, "Ljava/lang/OutOfMemoryError;") },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    interpsec_retain_over_limit(&mut vm);
    vm.pending_oom = false;
    vm.heap.oom_pending = false;

    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "makeInstance", &[]).unwrap(), 7, "failed instance allocation must throw OutOfMemoryError, not yield null");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "makeArray", &[]).unwrap(), 7, "failed array allocation must throw OutOfMemoryError, not yield null");
}

// try { const16 v1, idx; aget<op> v0, v3, v1; return v0; }
// catch (catch_type) { return 7; } with registers=4, ins=1 (array arg v3)
fn interpsec_aget_code(op: u16, idx: i32, catch_type: &str) -> CodeSpec {
    let mut insns = Vec::new();
    insns.extend_from_slice(&const16(1, idx));
    insns.extend_from_slice(&aget(op, 0, 3, 1));
    insns.extend_from_slice(&[ret(0), move_ex(1), const4(0, 7), ret(0)]);
    CodeSpec::new(4, 1, insns).catching(0, 5, catch_type, 5)
}

// try { const16 v1, idx; aput<op> v5, v4, v1; return 1; }
// catch (catch_type) { return 7; } with registers=6, ins=2 (array v4, value v5)
fn interpsec_aput_code(op: u16, idx: i32, catch_type: &str) -> CodeSpec {
    let mut insns = Vec::new();
    insns.extend_from_slice(&const16(1, idx));
    insns.extend_from_slice(&aput(op, 5, 4, 1));
    insns.extend_from_slice(&[const4(0, 1), ret(0), move_ex(1), const4(0, 7), ret(0)]);
    CodeSpec::new(6, 2, insns).catching(0, 6, catch_type, 6)
}

#[test]
fn interpsec_aget_cross_type_rejected() {
    let mut builder = DexBuilder::new();
    let specs: Vec<(&str, CodeSpec)> = vec![
        ("agetObject", interpsec_aget_code(0x46, 0, "Ljava/lang/ClassCastException;")),
        ("agetInt", interpsec_aget_code(0x44, 0, "Ljava/lang/ClassCastException;")),
        ("agetBoolean", interpsec_aget_code(0x47, 0, "Ljava/lang/ClassCastException;")),
        ("agetByte", interpsec_aget_code(0x48, 0, "Ljava/lang/ClassCastException;")),
        ("agetWide", interpsec_aget_code(0x45, 0, "Ljava/lang/ClassCastException;")),
    ];
    let mut methods = Vec::new();
    for (name, code) in specs {
        let method_idx = builder.method_idx("LMain;", name, "I", &["Ljava/lang/Object;"]);
        methods.push(MethodSpec { method_idx, code });
    }
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), methods);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let string_id = vm.heap.alloc_string("element");
    let int_array_id = interpsec_array(&mut vm, "I", ArrayData::Int(vec![42]));
    let object_array_id = interpsec_array(&mut vm, "Ljava/lang/Object;", ArrayData::Object(vec![string_id]));
    let byte_array_id = interpsec_array(&mut vm, "B", ArrayData::Byte(vec![1]));
    let boolean_array_id = interpsec_array(&mut vm, "Z", ArrayData::Boolean(vec![1]));

    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetObject", &[int_array_id]).unwrap(), 7, "aget-object on int[] must not forge an object id");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetInt", &[object_array_id]).unwrap(), 7, "aget on Object[] must not leak an object id as int");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetBoolean", &[byte_array_id]).unwrap(), 7, "aget-boolean on byte[] must throw");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetByte", &[boolean_array_id]).unwrap(), 7, "aget-byte on boolean[] must throw");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetWide", &[int_array_id]).unwrap(), 7, "aget-wide on int[] must throw");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetObject", &[999_999]).unwrap(), 7, "aget-object on forged id must throw");

    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetInt", &[int_array_id]).unwrap(), 42, "aget on int[] must still work");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetObject", &[object_array_id]).unwrap(), string_id as u64, "aget-object on Object[] must still work");
}

#[test]
fn interpsec_aput_cross_type_rejected() {
    let mut builder = DexBuilder::new();
    let aput_object = builder.method_idx("LMain;", "aputObject", "I", &["Ljava/lang/Object;", "Ljava/lang/Object;"]);
    let aput_int = builder.method_idx("LMain;", "aputInt", "I", &["Ljava/lang/Object;", "I"]);
    let aput_boolean = builder.method_idx("LMain;", "aputBoolean", "I", &["Ljava/lang/Object;", "I"]);

    // aput-wide v5, v4, v1 with registers=7, ins=3 (array v4, wide value v5)
    let mut wide_insns = Vec::new();
    wide_insns.extend_from_slice(&const16(1, 0));
    wide_insns.extend_from_slice(&aput(0x4c, 5, 4, 1));
    wide_insns.extend_from_slice(&[const4(0, 1), ret(0), move_ex(1), const4(0, 7), ret(0)]);
    let aput_wide_code = CodeSpec::new(7, 3, wide_insns).catching(0, 6, "Ljava/lang/ArrayStoreException;", 6);
    let aput_wide = builder.method_idx("LMain;", "aputWide", "I", &["Ljava/lang/Object;", "J"]);

    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: aput_object, code: interpsec_aput_code(0x4d, 0, "Ljava/lang/ArrayStoreException;") },
        MethodSpec { method_idx: aput_int, code: interpsec_aput_code(0x4b, 0, "Ljava/lang/ArrayStoreException;") },
        MethodSpec { method_idx: aput_boolean, code: interpsec_aput_code(0x4e, 0, "Ljava/lang/ArrayStoreException;") },
        MethodSpec { method_idx: aput_wide, code: aput_wide_code },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let string_id = vm.heap.alloc_string("value");
    let integer_id = interpsec_instance(&mut vm, "Ljava/lang/Integer;");
    let int_array_id = interpsec_array(&mut vm, "I", ArrayData::Int(vec![42]));
    let object_array_id = interpsec_array(&mut vm, "Ljava/lang/Object;", ArrayData::Object(vec![0]));
    let byte_array_id = interpsec_array(&mut vm, "B", ArrayData::Byte(vec![1]));
    let string_array_id = interpsec_array(&mut vm, "Ljava/lang/String;", ArrayData::Object(vec![0]));

    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputObject", &[int_array_id, string_id]).unwrap(), 7, "aput-object into int[] must throw ArrayStoreException");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputInt", &[object_array_id, 999_999]).unwrap(), 7, "aput int into Object[] must not forge an object id");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputBoolean", &[byte_array_id, 1]).unwrap(), 7, "aput-boolean into byte[] must throw");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputWide", &[object_array_id, 1, 0]).unwrap(), 7, "aput-wide into Object[] must throw");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputObject", &[string_array_id, integer_id]).unwrap(), 7, "storing Integer into String[] must throw ArrayStoreException");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputObject", &[string_array_id, 999_999]).unwrap(), 7, "storing forged id into String[] must throw");

    match vm.heap.get(int_array_id) {
        Some(DalvikObject::Array { data: ArrayData::Int(values), .. }) => assert_eq!(values, &vec![42], "rejected aput must not write"),
        _ => panic!("array must stay an int array"),
    }
    match vm.heap.get(object_array_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(values), .. }) => assert_eq!(values, &vec![0], "rejected aput must not write"),
        _ => panic!("array must stay an object array"),
    }

    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputObject", &[string_array_id, string_id]).unwrap(), 1, "storing String into String[] must pass");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputObject", &[string_array_id, 0]).unwrap(), 1, "storing null into String[] must pass");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputInt", &[int_array_id, 43]).unwrap(), 1, "aput into int[] must still work");
}

#[test]
fn interpsec_aget_aput_null_and_oob_throw() {
    let mut builder = DexBuilder::new();
    let aget_null = builder.method_idx("LMain;", "agetNull", "I", &["Ljava/lang/Object;"]);
    let aget_oob = builder.method_idx("LMain;", "agetOob", "I", &["Ljava/lang/Object;"]);
    let aget_negative = builder.method_idx("LMain;", "agetNegative", "I", &["Ljava/lang/Object;"]);
    let aput_null = builder.method_idx("LMain;", "aputNull", "I", &["Ljava/lang/Object;", "I"]);
    let aput_oob = builder.method_idx("LMain;", "aputOob", "I", &["Ljava/lang/Object;", "I"]);
    let aput_negative = builder.method_idx("LMain;", "aputNegative", "I", &["Ljava/lang/Object;", "I"]);
    let length_idx = builder.method_idx("LMain;", "length", "I", &["Ljava/lang/Object;"]);

    let length_insns = vec![array_length(0, 3), ret(0), move_ex(1), const4(0, 7), ret(0)];
    let length_code = CodeSpec::new(4, 1, length_insns).catching(0, 2, "Ljava/lang/NullPointerException;", 2);

    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: aget_null, code: interpsec_aget_code(0x44, 0, "Ljava/lang/NullPointerException;") },
        MethodSpec { method_idx: aget_oob, code: interpsec_aget_code(0x44, 5, "Ljava/lang/ArrayIndexOutOfBoundsException;") },
        MethodSpec { method_idx: aget_negative, code: interpsec_aget_code(0x44, -1, "Ljava/lang/ArrayIndexOutOfBoundsException;") },
        MethodSpec { method_idx: aput_null, code: interpsec_aput_code(0x4b, 0, "Ljava/lang/NullPointerException;") },
        MethodSpec { method_idx: aput_oob, code: interpsec_aput_code(0x4b, 5, "Ljava/lang/ArrayIndexOutOfBoundsException;") },
        MethodSpec { method_idx: aput_negative, code: interpsec_aput_code(0x4b, -1, "Ljava/lang/ArrayIndexOutOfBoundsException;") },
        MethodSpec { method_idx: length_idx, code: length_code },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    let int_array_id = interpsec_array(&mut vm, "I", ArrayData::Int(vec![1, 2]));

    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetNull", &[0]).unwrap(), 7, "aget on null must throw NullPointerException");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetOob", &[int_array_id]).unwrap(), 7);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "agetNegative", &[int_array_id]).unwrap(), 7);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputNull", &[0, 1]).unwrap(), 7, "aput on null must throw NullPointerException");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputOob", &[int_array_id, 1]).unwrap(), 7, "aput out of bounds must throw, not no-op");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "aputNegative", &[int_array_id, 1]).unwrap(), 7);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "length", &[0]).unwrap(), 7, "array-length on null must throw NullPointerException");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "length", &[int_array_id]).unwrap(), 2);
}

#[test]
fn interpsec_hierarchy_cycle_no_stack_abort() {
    let mut builder = DexBuilder::new();
    let a_idx = builder.type_idx("LA;");
    let c_idx = builder.type_idx("LC;");
    let x_field = builder.field_idx("LA;", "I", "x");
    let y_field = builder.field_idx("LB;", "I", "y");
    let z_field = builder.field_idx("LC;", "I", "z");
    let make_a = builder.method_idx("LMain;", "makeA", "I", &[]);
    let make_c = builder.method_idx("LMain;", "makeC", "I", &[]);

    let make_code = |type_idx: u32| {
        let mut insns = Vec::new();
        insns.extend_from_slice(&new_instance(0, type_idx));
        insns.extend_from_slice(&[const4(0, 1), ret(0)]);
        CodeSpec::new(2, 0, insns)
    };

    builder.add_class("LA;", Some("LB;"), &[], vec![x_field], Vec::new());
    builder.add_class("LB;", Some("LA;"), &[], vec![y_field], Vec::new());
    builder.add_class("LC;", Some("LC;"), &[], vec![z_field], Vec::new());
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: make_a, code: make_code(a_idx) },
        MethodSpec { method_idx: make_c, code: make_code(c_idx) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "makeA", &[]).unwrap(), 1, "A extends B extends A must not overflow the host stack");
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "makeC", &[]).unwrap(), 1, "self-extending class must not overflow the host stack");
    dalvikvm::interp::ensure_class_initialized(&mut vm, "LA;").unwrap();

    let a_id = interpsec_instance(&mut vm, "LA;");
    let missing = dalvikvm::interp::invoke_instance_method(&mut vm, a_id, "noSuchMethodXyz", &[]);
    assert!(missing.is_err(), "missing method on cyclic hierarchy must error, not hang: {:?}", missing);
    assert_eq!(vm.get_or_compute_field_slot("LA;", "noSuchFieldXyz"), None, "missing field on cyclic hierarchy must terminate");
}

#[test]
fn interpsec_deep_hierarchy_chain_no_stack_abort() {
    let mut builder = DexBuilder::new();
    let depth = 3000;
    let top_desc = format!("LD{};", depth - 1);
    let top_idx = builder.type_idx(&top_desc);
    let make_top = builder.method_idx("LMain;", "makeTop", "I", &[]);

    for i in 0..depth {
        let desc = format!("LD{};", i);
        let superclass = if i == 0 { "Ljava/lang/Object;".to_string() } else { format!("LD{};", i - 1) };
        builder.add_class(&desc, Some(&superclass), &[], Vec::new(), Vec::new());
    }

    let mut insns = Vec::new();
    insns.extend_from_slice(&new_instance(0, top_idx));
    insns.extend_from_slice(&[const4(0, 1), ret(0)]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: make_top, code: CodeSpec::new(2, 0, insns) },
    ]);

    let mut vm = Vm::new();
    let dex = interpsec_setup(&mut vm, &mut builder);
    assert_eq!(interpsec_run(&mut vm, &dex, "LMain;", "makeTop", &[]).unwrap(), 1, "deep hierarchy must initialize and lay out iteratively");
}

#[test]
fn interpsec_andthen_self_cycle_no_stack_abort() {
    let mut vm = Vm::new();
    let mut fields = dalvikvm::fast_hash::FastHashMap::default();
    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/function/Function$AndThen;"),
        fields: fields.clone().into(),
    });
    fields.insert("first".to_string(), id);
    fields.insert("after".to_string(), id);
    if let Some(DalvikObject::Instance { fields: stored, .. }) = vm.heap.get_mut(id) {
        *stored = fields.into();
    }

    let arg_id = vm.heap.alloc_string("x");
    let result = dalvikvm::interp::invoke_instance_method(&mut vm, id, "apply", &[arg_id]);
    let err = result.expect_err("self-referential andThen must error, not overflow the host stack");
    assert!(err.contains("StackOverflowError"), "got: {}", err);
}
