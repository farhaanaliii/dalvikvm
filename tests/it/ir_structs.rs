//! Direct IR construction: a hello program built from the public
//! structs alone, bridged through `DexFile::from_program` and
//! executed, plus the invalid definitions the central validation
//! rejects by name.

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::ir::*;
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};

fn hello() -> Program {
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
        ]
        .into_boxed_slice(),
        fields: vec![FieldRef { class: TypeId(2), ty: TypeId(3), name: StringId(9) }].into_boxed_slice(),
        methods: vec![
            MethodRef { class: TypeId(0), proto: ProtoId(0), name: StringId(8) },
            MethodRef { class: TypeId(3), proto: ProtoId(1), name: StringId(10) },
        ]
        .into_boxed_slice(),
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
                    ]
                    .into_boxed_slice(),
                    payloads: Arc::from([]),
                    register_lists: vec![RegisterList::new(&[1, 0]).unwrap()].into_boxed_slice(),
                    tries: Arc::from([]),
                    debug: DebugInfo::default(),
                })),
                annotations: Box::new([]),
                parameter_annotations: empty_parameter_annotations(1),
                annotation_default: None,
            }]
            .into_boxed_slice(),
            virtual_methods: Box::new([]),
            annotations: Box::new([]),
        }]
        .into_boxed_slice(),
    }
}

#[test]
fn manual_hello_from_direct_structs_runs() {
    let program = hello();
    program.validate_definitions().unwrap();
    let dex = Arc::new(DexFile::from_program(&program).unwrap());

    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));
    vm.stdout_buffer = Some(String::new());
    let def = dex.find_class("LHello;").unwrap();
    let main = &def.direct_methods[0];
    let (_, name, proto) = dex.get_method(main.method_idx).unwrap();
    assert_eq!(name, "main");
    let proto = proto.clone();
    let code = Arc::clone(main.code.as_ref().unwrap());
    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });
    ensure_class_initialized(&mut vm, "LHello;").unwrap();
    execute_method(&mut vm, &dex, "LHello;", "main", &proto, &code, &[args]).unwrap();
    assert_eq!(vm.stdout_buffer.take().unwrap(), "hello\n");
}

#[test]
fn invalid_definitions_are_rejected_by_name() {
    type Mutate = Box<dyn Fn(&mut Program)>;
    let cases: Vec<(Mutate, &str)> = vec![
        (Box::new(|p| p.classes[0].access = Access(0x8000_0000)), "class LHello; access flags 0x80000000 have unknown bits"),
        (Box::new(|p| p.classes[0].access = Access::PUBLIC | Access::PRIVATE), "class LHello; access flags 0x3 have conflicting visibility"),
        (Box::new(|p| p.classes[0].access = Access::PUBLIC | Access::FINAL | Access::INTERFACE), "class LHello; access flags 0x211 conflict: final with interface"),
        (Box::new(|p| p.classes[0].direct_methods[0].access = Access::PUBLIC | Access::ABSTRACT | Access::FINAL), "method LHello;.main access flags 0x411 conflict: abstract with final"),
        (Box::new(|p| p.classes[0].direct_methods[0].access = Access::PUBLIC), "method LHello;.main is a direct method but access flags 0x1 say otherwise"),
        (Box::new(|p| {
            p.classes[0].instance_fields = vec![Field {
                reference: FieldId(0),
                access: Access::PUBLIC | Access::STATIC,
                annotations: Box::new([]),
                initial_value: None,
            }]
            .into_boxed_slice();
        }), "field LHello;.out is an instance field but access flags 0x9 say otherwise"),
        (Box::new(|p| p.strings[0] = Arc::from("Hello")), "method 0 class descriptor 'Hello' is invalid"),
        (Box::new(|p| p.strings[7] = Arc::from("VI")), "proto 0 shorty 'VI' does not match 'VL'"),
        (Box::new(|p| p.classes[0].direct_methods[0].code = None), "method LHello;.main has no code and is neither abstract nor native"),
        (Box::new(|p| p.classes[0].direct_methods[0].access = Access::PUBLIC | Access::STATIC | Access::ABSTRACT), "method LHello;.main access flags 0x409 conflict: abstract with static"),
    ];
    for (mutate, needle) in cases {
        let mut program = hello();
        mutate(&mut program);
        let err = DexFile::from_program(&program).err().unwrap();
        assert!(err.contains(needle), "want '{needle}', got '{err}'");
    }
}
