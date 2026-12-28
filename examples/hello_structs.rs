//! Advanced Hello: build a program from the IR structs
//! directly, no dex file, no smali, and no fluent builder,
//! then run it through `DexFile::from_program`. Nothing
//! shared with the other examples.
//!
//! This is the raw front door `hello_builder` wraps: interned
//! tables are built by hand, so every id below is an index into
//! `strings` or `types`. `Program::validate` checks the result
//! by name before anything runs. Prefer the builder unless you
//! already hold tables in this shape.
//!
//! Run:
//!
//! ```sh
//! cargo run --example hello_structs
//! ```
//!
//! Expected output:
//!
//! ```text
//! hello
//! ```

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::ir::*;
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

fn hello() -> Program {
    // Index: 0 LHello;  1 Object  2 System  3 PrintStream
    // 4 String  5 String[]  6 V  7 VL (shorty)  8 main  9 out
    // 10 println  11 hello. Types 0..7 reuse strings 0..7.
    let strings = [
        "LHello;", "Ljava/lang/Object;", "Ljava/lang/System;", "Ljava/io/PrintStream;",
        "Ljava/lang/String;", "[Ljava/lang/String;", "V", "VL", "main", "out", "println", "hello",
    ];

    Program {
        strings: strings.iter().map(|s| Arc::from(*s)).collect(),
        types: (0..7).map(StringId).collect(),

        protos: vec![
            Proto { shorty: StringId(7), return_type: TypeId(6), parameters: vec![TypeId(5)].into_boxed_slice() },
            Proto { shorty: StringId(7), return_type: TypeId(6), parameters: vec![TypeId(4)].into_boxed_slice() },
        ].into_boxed_slice(),

        fields: vec![FieldRef { class: TypeId(2), ty: TypeId(3), name: StringId(9) }].into_boxed_slice(),
        methods: vec![
            MethodRef { class: TypeId(0), proto: ProtoId(0), name: StringId(8) },
            MethodRef { class: TypeId(3), proto: ProtoId(1), name: StringId(10) },
        ].into_boxed_slice(),

        method_handles: Box::new([]),
        call_sites: Box::new([]),

        classes: vec![ClassDef {
            ty: TypeId(0),
            access: Access::PUBLIC,
            superclass: Some(TypeId(1)),
            interfaces: Box::new([]),
            source_file: None,
            static_fields: Box::new([]),
            instance_fields: Box::new([]),
            direct_methods: vec![MethodDef {
                reference: MethodId(0),
                access: Access::PUBLIC | Access::STATIC,
                code: Some(Arc::new(Code {
                    registers: 3,
                    ins: 1,
                    outs: 2,
                    insns: vec![
                        Insn { op: Op::ConstString, operand: Operand::StringRef, dst: 0, src: 11, aux: 0 },
                        Insn { op: Op::StaticGet, operand: Operand::FieldRef, dst: 1, src: 0, aux: 2 },
                        Insn { op: Op::Invoke, operand: Operand::MethodRef, dst: InvokeKind::Virtual as u16, src: 1, aux: 0 },
                        Insn { op: Op::Return, operand: Operand::None, dst: 0, src: 0, aux: ReturnKind::Void as u32 },
                    ].into_boxed_slice(),
                    payloads: Arc::from([]),
                    register_lists: vec![RegisterList::new(&[1, 0]).unwrap()].into_boxed_slice(),
                    tries: Arc::from([]),
                    debug: DebugInfo::default(),
                })),
                annotations: Box::new([]),
                parameter_annotations: empty_parameter_annotations(1),
                annotation_default: None,
            }].into_boxed_slice(),
            virtual_methods: Box::new([]),
            annotations: Box::new([]),
        }].into_boxed_slice(),
    }
}

fn main() {
    let program = hello();
    let dex = Arc::new(DexFile::from_program(&program).expect("hello_structs: program did not link"));
    run_main(&dex, "LHello;");
}

/// The whole run sequence, visible: build a VM, give it the dex,
/// find `main`, pass an empty `String[]`, initialize, execute.
fn run_main(dex: &Arc<DexFile>, class_desc: &str) {
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(dex));

    let def = dex.find_class(class_desc).expect("hello_structs: class not found");
    let main = def.direct_methods.iter().find(|method| {
        dex.get_method(method.method_idx).is_some_and(|(_, name, _)| name == "main")
    }).expect("hello_structs: main not found");
    let (_, _, proto) = dex.get_method(main.method_idx).expect("hello_structs: main not found");
    let proto = proto.clone();
    let code = Arc::clone(main.code.as_ref().expect("hello_structs: main has no code"));

    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });

    ensure_class_initialized(&mut vm, class_desc).expect("hello_structs: class init failed");
    execute_method(&mut vm, dex, class_desc, "main", &proto, &code, &[args])
        .expect("hello_structs: main threw");
}

