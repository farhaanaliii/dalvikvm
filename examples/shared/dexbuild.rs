//! A minimal DEX 035 assembler, written by hand for the examples.
//!
//! It builds one class, `LExample;`, with four static methods:
//!
//! - `main([Ljava/lang/String;)V` prints [`GREETING`] through `System.out`
//! - `add(II)I` returns the sum of its arguments
//! - `greet()Ljava/lang/String;` returns [`GREETING`]
//! - `boom()V` throws a `RuntimeException` carrying [`BOOM_MESSAGE`]
//!
//! The point is that a dex file is just bytes: string/type/proto/field and
//! method tables, a class definition, and code items holding Dalvik
//! instructions. Everything below follows the published DEX format; the
//! header is finished with the real SHA-1 signature and Adler-32 checksum
//! the VM's parser verifies.

use dalvikvm::dex::adler32;
use sha1::{Digest, Sha1};

pub const CLASS_DESC: &str = "LExample;";
pub const GREETING: &str = "Hello from a hand-built dex!";
pub const BOOM_MESSAGE: &str = "boom from a hand-built dex";

const ACC_PUBLIC: u32 = 0x0001;
const ACC_STATIC: u32 = 0x0008;
const NO_INDEX: u32 = 0xffff_ffff;

#[derive(PartialEq, Clone)]
struct Proto {
    shorty_idx: u32,
    return_type_idx: u32,
    parameters: Vec<u16>,
}

struct CodeItem {
    registers_size: u16,
    ins_size: u16,
    outs_size: u16,
    insns: Vec<u16>,
}

struct Tables {
    strings: Vec<String>,
    types: Vec<u32>,
    protos: Vec<Proto>,
    fields: Vec<(u16, u16, u32)>,
    methods: Vec<(u16, u16, u32)>,
}

impl Tables {
    fn string(&mut self, value: &str) -> u32 {
        assert!(value.is_ascii(), "dexbuild only encodes ASCII strings: {value}");

        if let Some(idx) = self.strings.iter().position(|s| s == value) {
            return idx as u32;
        }

        self.strings.push(value.to_string());
        (self.strings.len() - 1) as u32
    }

    fn type_idx(&mut self, descriptor: &str) -> u16 {
        let string_idx = self.string(descriptor);

        if let Some(idx) = self.types.iter().position(|&s| s == string_idx) {
            return idx as u16;
        }

        self.types.push(string_idx);
        (self.types.len() - 1) as u16
    }

    fn proto(&mut self, shorty: &str, return_type: u16, parameters: Vec<u16>) -> u16 {
        let proto = Proto { shorty_idx: self.string(shorty), return_type_idx: return_type as u32, parameters };

        if let Some(idx) = self.protos.iter().position(|p| *p == proto) {
            return idx as u16;
        }

        self.protos.push(proto);
        (self.protos.len() - 1) as u16
    }

    fn field(&mut self, class_idx: u16, type_idx: u16, name: &str) -> u16 {
        let field = (class_idx, type_idx, self.string(name));

        if let Some(idx) = self.fields.iter().position(|f| *f == field) {
            return idx as u16;
        }

        self.fields.push(field);
        (self.fields.len() - 1) as u16
    }

    fn method(&mut self, class_idx: u16, proto_idx: u16, name: &str) -> u16 {
        let method = (class_idx, proto_idx, self.string(name));

        if let Some(idx) = self.methods.iter().position(|m| *m == method) {
            return idx as u16;
        }

        self.methods.push(method);
        (self.methods.len() - 1) as u16
    }
}

fn uleb128(value: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = value;

    loop {
        let mut byte = (rest & 0x7f) as u8;
        rest >>= 7;

        if rest != 0 {
            byte |= 0x80;
        }

        out.push(byte);

        if rest == 0 {
            return out;
        }
    }
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn align4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

/// Format 21c: `op vAA, index@BBBB` (const-string, sget-object, new-instance).
fn insn21c(opcode: u8, reg: u8, index: u16) -> [u16; 2] {
    [opcode as u16 | (reg as u16) << 8, index]
}

/// Format 11x: `op vAA` (return, return-object, throw).
fn insn11x(opcode: u8, reg: u8) -> u16 {
    opcode as u16 | (reg as u16) << 8
}

/// Format 23x: `op vAA, vBB, vCC` (add-int and friends).
fn insn23x(opcode: u8, dest: u8, lhs: u8, rhs: u8) -> [u16; 2] {
    [opcode as u16 | (dest as u16) << 8, lhs as u16 | (rhs as u16) << 8]
}

/// Format 35c: `op {vC, vD, ...}, method@BBBB` (the invoke family).
/// The first code unit packs the argument count into bits 12-15 and the
/// optional fifth register into bits 8-11; the third unit packs the first
/// four registers into nibbles, lowest register first.
fn insn35c(opcode: u8, regs: &[u8], method_idx: u16) -> [u16; 3] {
    let mut word2: u16 = 0;

    for (i, &reg) in regs.iter().enumerate() {
        if i < 4 {
            word2 |= (reg as u16) << (4 * i);
        }
    }

    let fifth = if regs.len() == 5 { regs[4] as u16 } else { 0 };

    [opcode as u16 | fifth << 8 | (regs.len() as u16) << 12, method_idx, word2]
}

pub fn build_example_dex() -> Vec<u8> {
    let mut tables = Tables { strings: Vec::new(), types: Vec::new(), protos: Vec::new(), fields: Vec::new(), methods: Vec::new() };

    let example = tables.type_idx(CLASS_DESC);
    let object = tables.type_idx("Ljava/lang/Object;");
    let system = tables.type_idx("Ljava/lang/System;");
    let print_stream = tables.type_idx("Ljava/io/PrintStream;");
    let string_type = tables.type_idx("Ljava/lang/String;");
    let runtime_exception = tables.type_idx("Ljava/lang/RuntimeException;");
    let string_array = tables.type_idx("[Ljava/lang/String;");
    let void = tables.type_idx("V");
    let int = tables.type_idx("I");

    let proto_main = tables.proto("VL", void, vec![string_array]);
    let proto_add = tables.proto("III", int, vec![int, int]);
    let proto_void = tables.proto("V", void, vec![]);
    let proto_greet = tables.proto("L", string_type, vec![]);
    let proto_string_void = tables.proto("VL", void, vec![string_type]);

    let field_out = tables.field(system, print_stream, "out");

    let method_main = tables.method(example, proto_main, "main");
    let method_add = tables.method(example, proto_add, "add");
    let method_boom = tables.method(example, proto_void, "boom");
    let method_greet = tables.method(example, proto_greet, "greet");
    let method_println = tables.method(print_stream, proto_string_void, "println");
    let method_exception_init = tables.method(runtime_exception, proto_string_void, "<init>");

    let greeting_idx = tables.string(GREETING) as u16;
    let boom_idx = tables.string(BOOM_MESSAGE) as u16;

    // main: sget-object v0, System.out; const-string v1, GREETING;
    //       invoke-virtual {v0, v1}, PrintStream.println; return-void
    // v2 is the String[] argument register (ins_size = 1) and stays unused.
    let code_main = CodeItem {
        registers_size: 3,
        ins_size: 1,
        outs_size: 2,
        insns: [
            insn21c(0x62, 0, field_out).as_slice(),
            insn21c(0x1a, 1, greeting_idx).as_slice(),
            insn35c(0x6e, &[0, 1], method_println).as_slice(),
            &[insn11x(0x0e, 0)],
        ]
        .concat(),
    };

    // add: add-int v0, v0, v1; return v0 (v0 and v1 are the two int arguments)
    let code_add = CodeItem {
        registers_size: 2,
        ins_size: 2,
        outs_size: 0,
        insns: [insn23x(0x90, 0, 0, 1).as_slice(), &[insn11x(0x0f, 0)]].concat(),
    };

    // boom: new-instance v0, RuntimeException; const-string v1, BOOM_MESSAGE;
    //       invoke-direct {v0, v1}, RuntimeException.<init>(String); throw v0
    let code_boom = CodeItem {
        registers_size: 2,
        ins_size: 0,
        outs_size: 2,
        insns: [
            insn21c(0x22, 0, runtime_exception).as_slice(),
            insn21c(0x1a, 1, boom_idx).as_slice(),
            insn35c(0x70, &[0, 1], method_exception_init).as_slice(),
            &[insn11x(0x27, 0)],
        ]
        .concat(),
    };

    // greet: const-string v0, GREETING; return-object v0
    let code_greet = CodeItem {
        registers_size: 1,
        ins_size: 0,
        outs_size: 0,
        insns: [insn21c(0x1a, 0, greeting_idx).as_slice(), &[insn11x(0x11, 0)]].concat(),
    };

    let codes: [(u16, &CodeItem); 4] = [(method_main, &code_main), (method_add, &code_add), (method_boom, &code_boom), (method_greet, &code_greet)];

    assemble(&mut tables, example, object, &codes)
}

fn assemble(tables: &mut Tables, class_idx: u16, superclass_idx: u16, codes: &[(u16, &CodeItem)]) -> Vec<u8> {
    let header_size = 0x70u32;
    let string_ids_off = header_size;
    let type_ids_off = string_ids_off + 4 * tables.strings.len() as u32;
    let proto_ids_off = type_ids_off + 4 * tables.types.len() as u32;
    let field_ids_off = proto_ids_off + 12 * tables.protos.len() as u32;
    let method_ids_off = field_ids_off + 8 * tables.fields.len() as u32;
    let class_defs_off = method_ids_off + 8 * tables.methods.len() as u32;
    let data_off = class_defs_off + 32;

    let mut data: Vec<u8> = Vec::new();
    let data_at = |data: &Vec<u8>| data_off + data.len() as u32;

    // string_data_item: ULEB128 UTF-16 length, MUTF-8 bytes, NUL terminator.
    // Every string here is ASCII, so MUTF-8 bytes are the plain bytes.
    let mut string_data_offs = Vec::new();

    for value in &tables.strings {
        string_data_offs.push(data_at(&data));
        data.extend_from_slice(&uleb128(value.len() as u32));
        data.extend_from_slice(value.as_bytes());
        data.push(0);
    }

    // type_list items for the distinct non-empty parameter lists, 4-aligned.
    let mut type_list_offs: Vec<(Vec<u16>, u32)> = Vec::new();

    for proto in &tables.protos {
        if proto.parameters.is_empty() || type_list_offs.iter().any(|(params, _)| *params == proto.parameters) {
            continue;
        }

        align4(&mut data);
        let off = data_at(&data);
        push_u32(&mut data, proto.parameters.len() as u32);

        for &param in &proto.parameters {
            push_u16(&mut data, param);
        }

        type_list_offs.push((proto.parameters.clone(), off));
    }

    let type_list_off = |params: &[u16]| -> u32 {
        if params.is_empty() {
            return 0;
        }

        type_list_offs.iter().find(|(p, _)| p == params).map(|(_, off)| *off).unwrap_or(0)
    };

    // code_items, 4-aligned, recorded per method index.
    let mut code_offs: Vec<(u16, u32)> = Vec::new();

    for (method_idx, code) in codes {
        align4(&mut data);
        code_offs.push((*method_idx, data_at(&data)));
        push_u16(&mut data, code.registers_size);
        push_u16(&mut data, code.ins_size);
        push_u16(&mut data, code.outs_size);
        push_u16(&mut data, 0);
        push_u32(&mut data, 0);
        push_u32(&mut data, code.insns.len() as u32);

        for &insn in &code.insns {
            push_u16(&mut data, insn);
        }
    }

    // class_data_item: no fields, four direct methods in method-index order.
    align4(&mut data);
    let class_data_off = data_at(&data);
    let mut sorted_codes: Vec<&(u16, &CodeItem)> = codes.iter().collect();
    sorted_codes.sort_by_key(|(idx, _)| *idx);

    data.extend_from_slice(&uleb128(0));
    data.extend_from_slice(&uleb128(0));
    data.extend_from_slice(&uleb128(sorted_codes.len() as u32));
    data.extend_from_slice(&uleb128(0));

    let mut last_idx = 0u32;

    for (method_idx, _) in &sorted_codes {
        let idx = *method_idx as u32;
        data.extend_from_slice(&uleb128(idx - last_idx));
        data.extend_from_slice(&uleb128(ACC_PUBLIC | ACC_STATIC));
        data.extend_from_slice(&uleb128(code_offs.iter().find(|(m, _)| m == method_idx).map(|(_, off)| *off).unwrap_or(0)));
        last_idx = idx;
    }

    // map_list, entries sorted by offset.
    align4(&mut data);
    let map_off = data_at(&data);
    let first_code_off = code_offs.iter().map(|(_, off)| *off).min().unwrap_or(0);
    let mut map_entries: Vec<(u16, u32, u32)> = vec![
        (0x0000, 1, 0),
        (0x0001, tables.strings.len() as u32, string_ids_off),
        (0x0002, tables.types.len() as u32, type_ids_off),
        (0x0003, tables.protos.len() as u32, proto_ids_off),
        (0x0004, tables.fields.len() as u32, field_ids_off),
        (0x0005, tables.methods.len() as u32, method_ids_off),
        (0x0006, 1, class_defs_off),
        (0x1000, 1, map_off),
        (0x1001, tables.strings.len() as u32, string_data_offs[0]),
        (0x1002, type_list_offs.len() as u32, type_list_offs[0].1),
        (0x2000, 1, class_data_off),
        (0x2001, codes.len() as u32, first_code_off),
    ];
    map_entries.sort_by_key(|(_, _, off)| *off);

    push_u32(&mut data, map_entries.len() as u32);

    for (kind, size, off) in &map_entries {
        push_u16(&mut data, *kind);
        push_u16(&mut data, 0);
        push_u32(&mut data, *size);
        push_u32(&mut data, *off);
    }

    let file_size = data_off + data.len() as u32;

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"dex\n035\0");
    push_u32(&mut out, 0);
    out.extend_from_slice(&[0u8; 20]);
    push_u32(&mut out, file_size);
    push_u32(&mut out, header_size);
    push_u32(&mut out, 0x1234_5678);
    push_u32(&mut out, 0);
    push_u32(&mut out, 0);
    push_u32(&mut out, map_off);
    push_u32(&mut out, tables.strings.len() as u32);
    push_u32(&mut out, string_ids_off);
    push_u32(&mut out, tables.types.len() as u32);
    push_u32(&mut out, type_ids_off);
    push_u32(&mut out, tables.protos.len() as u32);
    push_u32(&mut out, proto_ids_off);
    push_u32(&mut out, tables.fields.len() as u32);
    push_u32(&mut out, field_ids_off);
    push_u32(&mut out, tables.methods.len() as u32);
    push_u32(&mut out, method_ids_off);
    push_u32(&mut out, 1);
    push_u32(&mut out, class_defs_off);
    push_u32(&mut out, file_size - data_off);
    push_u32(&mut out, data_off);

    for off in &string_data_offs {
        push_u32(&mut out, *off);
    }

    for &string_idx in &tables.types {
        push_u32(&mut out, string_idx);
    }

    for proto in &tables.protos {
        push_u32(&mut out, proto.shorty_idx);
        push_u32(&mut out, proto.return_type_idx);
        push_u32(&mut out, type_list_off(&proto.parameters));
    }

    for &(class, ty, name) in &tables.fields {
        push_u16(&mut out, class);
        push_u16(&mut out, ty);
        push_u32(&mut out, name);
    }

    for &(class, proto, name) in &tables.methods {
        push_u16(&mut out, class);
        push_u16(&mut out, proto);
        push_u32(&mut out, name);
    }

    push_u32(&mut out, class_idx as u32);
    push_u32(&mut out, ACC_PUBLIC);
    push_u32(&mut out, superclass_idx as u32);
    push_u32(&mut out, 0);
    push_u32(&mut out, NO_INDEX);
    push_u32(&mut out, 0);
    push_u32(&mut out, class_data_off);
    push_u32(&mut out, 0);

    out.extend_from_slice(&data);

    let signature = Sha1::digest(&out[32..]);
    out[12..32].copy_from_slice(&signature);

    let checksum = adler32(&out[12..]);
    out[8..12].copy_from_slice(&checksum.to_le_bytes());

    out
}
