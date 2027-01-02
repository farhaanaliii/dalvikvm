//! Fluent IR builder pins: hello through DexFile::from_program,
//! locals/params/wide layout, labels and tries, and strict
//! named errors. No smali anywhere in this path.

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::execute_method;
use dalvikvm::ir::{Access, Initial, ProgramBuilder, RawRef};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

fn hello_program() -> dalvikvm::ir::Program {
    let mut builder = ProgramBuilder::new();
    builder.class("LHello;", Access::PUBLIC, |class| {
        class.method("main", "([Ljava/lang/String;)V", Access::PUBLIC | Access::STATIC, |method| {
            let out = method.local();
            let text = method.local();
            method
                .sget_object(out, "Ljava/lang/System;", "out", "Ljava/io/PrintStream;")
                .const_string(text, "Hello, world!")
                .invoke_virtual("Ljava/io/PrintStream;", "println", "(Ljava/lang/String;)V", &[out, text])
                .return_void();
        });
    });
    builder.build().unwrap()
}

#[test]
fn hello_builds_validates_and_runs_from_program() {
    let program = hello_program();
    program.validate().unwrap();
    let dex = Arc::new(DexFile::from_program(&program).unwrap());
    let def = dex.find_class("LHello;").unwrap();
    let method = &def.direct_methods[0];
    let (_, _, proto) = dex.get_method(method.method_idx).unwrap();
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));
    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });
    execute_method(&mut vm, &dex, "LHello;", "main", proto, method.code.as_ref().unwrap(), &[args])
        .unwrap();
}

#[test]
fn locals_params_wide_and_labels_execute() {
    // sum(n): loop with a wide accumulator check on the side.
    let mut builder = ProgramBuilder::new();
    builder.class("LCalc;", Access::PUBLIC, |class| {
        class.field_initial("LIMIT", "I", Access::PUBLIC | Access::STATIC | Access::FINAL, Initial::Int(100));
        class.method("sum", "(I)I", Access::PUBLIC | Access::STATIC, |method| {
            method.locals(4);
            let n = method.param(0);
            let acc = 0;
            let i = 1;
            let wide = 2;
            method
                .const_i32(acc, 0)
                .const_i32(i, 1)
                .const_i64(wide, 41)
                .label("loop")
                .if_gt(i, n, "done")
                .add_int(acc, acc, i)
                .add_int_lit8(i, i, 1)
                .goto("loop")
                .label("done")
                .long_to_int(i, wide)
                .add_int(acc, acc, i)
                .return_reg(acc);
        });
    });
    let program = builder.build().unwrap();
    let dex = Arc::new(DexFile::from_program(&program).unwrap());
    let def = dex.find_class("LCalc;").unwrap();
    let method = &def.direct_methods[0];
    let (_, _, proto) = dex.get_method(method.method_idx).unwrap();
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));
    let result = execute_method(&mut vm, &dex, "LCalc;", "sum", proto,
                                 method.code.as_ref().unwrap(), &[10]).unwrap();
    assert_eq!(result, 55 + 41);
}

#[test]
fn constructor_virtual_and_try_shapes_validate() {
    let mut builder = ProgramBuilder::new();
    builder.class("LThing;", Access::PUBLIC, |class| {
        class.field("value", "I", Access::PRIVATE);
        class.constructor("()V", Access::PUBLIC, |method| {
            method.locals(1);
            let this = method.this_reg();
            method
                .invoke_direct("Ljava/lang/Object;", "<init>", "()V", &[this])
                .const_i32(0, 7)
                .iput(0, this, "LThing;", "value", "I")
                .return_void();
        });
        class.method("get", "()I", Access::PUBLIC, |method| {
            method.locals(1);
            let this = method.this_reg();
            method
                .label("try")
                .iget(0, this, "LThing;", "value", "I")
                .label("end")
                .return_reg(0)
                .label("handler")
                .move_exception(0)
                .const_i32(0, -1)
                .return_reg(0)
                .try_catch("try", "end", &[(Some("Ljava/lang/Exception;"), "handler")]);
        });
        class.method("name", "()Ljava/lang/String;", Access::PUBLIC | Access::ABSTRACT, |_| {});
    });
    let program = builder.build().unwrap();
    let class = &program.classes[0];
    assert_eq!(class.direct_methods.len(), 1, "constructor is direct");
    assert_eq!(class.virtual_methods.len(), 2, "get and abstract name are virtual");
    DexFile::from_program(&program).unwrap();
}

#[test]
fn strict_errors_are_named() {
    let cases: Vec<(ProgramBuilder, &str)> = {
        let mut bad_descriptor = ProgramBuilder::new();
        bad_descriptor.class("Hello", Access::PUBLIC, |_| {});
        let mut duplicate = ProgramBuilder::new();
        duplicate.class("LA;", Access::PUBLIC, |_| {}).class("LA;", Access::PUBLIC, |_| {});
        let mut unknown_label = ProgramBuilder::new();
        unknown_label.class("LA;", Access::PUBLIC, |class| {
            class.method("m", "()V", Access::PUBLIC | Access::STATIC, |method| {
                method.goto("nowhere").return_void();
            });
        });
        let mut abstract_code = ProgramBuilder::new();
        abstract_code.class("LA;", Access::PUBLIC | Access::ABSTRACT, |class| {
            class.method("m", "()V", Access::PUBLIC | Access::ABSTRACT, |method| {
                method.return_void();
            });
        });
        let mut bad_return = ProgramBuilder::new();
        bad_return.class("LA;", Access::PUBLIC, |class| {
            class.method("m", "()I", Access::PUBLIC | Access::STATIC, |method| {
                method.return_void();
            });
        });
        let mut conflict = ProgramBuilder::new();
        conflict.class("LA;", Access::PUBLIC | Access::FINAL | Access::ABSTRACT, |_| {});
        let mut empty = ProgramBuilder::new();
        empty.class("LA;", Access::PUBLIC, |class| {
            class.method("m", "()V", Access::PUBLIC | Access::STATIC, |_| {});
        });
        vec![
            (bad_descriptor, "bad class descriptor 'Hello'"),
            (duplicate, "duplicate class definition for LA;"),
            (unknown_label, "unknown label 'nowhere'"),
            (abstract_code, "abstract/native method has code"),
            (bad_return, "return-void does not match return type I"),
            (conflict, "conflicting access flags 'final' and 'abstract'"),
            (empty, "method has no instructions"),
        ]
    };
    for (builder, expected) in cases {
        let err = builder.build().unwrap_err();
        assert!(err.contains(expected), "expected '{expected}' in '{err}'");
    }
}

#[test]
fn manual_raw_opcodes_execute() {
    // Frozen IR opcode numbers: Const 5, Invoke 27, MoveResult 2,
    // Return 4, Binary 29 (add-int sub-op 0), Unary 28
    // (long-to-int sub-op 9), ConstMethodHandle 33,
    // ConstMethodType 34. No typed helper emits these.
    let mut builder = ProgramBuilder::new();
    builder.class("LRaw;", Access::PUBLIC, |class| {
        class.method("add", "(II)I", Access::PUBLIC | Access::STATIC, |method| {
            method.locals(1);
            let lhs = method.param(0);
            let rhs = method.param(1);
            method
                .raw(29, 0, RawRef::Reg(lhs), u32::from(rhs) << 16, &[])
                .raw(4, 0, RawRef::None, 0, &[]);
        });
        class.method("wide", "()I", Access::PUBLIC | Access::STATIC, |method| {
            method.locals(3);
            method
                .raw(5, 0, RawRef::WideLit(41), 0, &[])
                .raw(28, 2, RawRef::Reg(0), 9, &[])
                .raw(4, 2, RawRef::None, 0, &[]);
        });
        class.method("handles", "()V", Access::PUBLIC | Access::STATIC, |method| {
            method.locals(2);
            method
                .raw(34, 0, RawRef::Proto("(II)I".to_string()), 0, &[])
                .raw(33, 1, RawRef::HandleMethod(6, "LRaw;".to_string(), "add".to_string(), "(II)I".to_string()), 0, &[])
                .raw(4, 0, RawRef::None, 3, &[]);
        });
        class.method("main", "()I", Access::PUBLIC | Access::STATIC, |method| {
            method.locals(2);
            method
                .raw(5, 0, RawRef::Lit(40), 0, &[])
                .raw(5, 1, RawRef::Lit(2), 0, &[])
                .raw(27, 3, RawRef::Method("LRaw;".to_string(), "add".to_string(), "(II)I".to_string()), 0, &[0, 1])
                .raw(2, 0, RawRef::None, 0, &[])
                .raw(4, 0, RawRef::None, 0, &[]);
        });
    });
    let program = builder.build().unwrap();
    program.validate().unwrap();
    let dex = Arc::new(DexFile::from_program(&program).unwrap());
    let def = dex.find_class("LRaw;").unwrap();
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));
    for (name, expected) in [("main", 42), ("wide", 41)] {
        let method = def.direct_methods.iter()
            .find(|method| dex.get_method(method.method_idx).unwrap().1 == name)
            .unwrap();
        let (_, _, proto) = dex.get_method(method.method_idx).unwrap();
        let result = execute_method(&mut vm, &dex, "LRaw;", name, proto,
                                     method.code.as_ref().unwrap(), &[]).unwrap();
        assert_eq!(result, expected, "{name}");
    }
}

#[test]
fn raw_invalid_shapes_are_named() {
    fn case(signature: &str, build: impl FnOnce(&mut dalvikvm::ir::MethodBuilder)) -> ProgramBuilder {
        let mut builder = ProgramBuilder::new();
        builder.class("LA;", Access::PUBLIC, |class| {
            class.method("m", signature, Access::PUBLIC | Access::STATIC, build);
        });
        builder
    }
    let cases: Vec<(ProgramBuilder, &str)> = vec![
        (case("()V", |method| { method.locals(1).raw(35, 0, RawRef::None, 0, &[]).return_void(); }),
         "raw opcode 35 unknown"),
        (case("()V", |method| { method.locals(1).raw(999, 0, RawRef::None, 0, &[]).return_void(); }),
         "raw opcode 999 unknown"),
        (case("()V", |method| { method.locals(2).raw(29, 0, RawRef::Text("x".to_string()), 0, &[]).return_void(); }),
         "raw opcode 29 (Binary) expects Reg operand, got Text"),
        (case("()V", |method| { method.locals(2).raw(29, 0, RawRef::Reg(1), 0, &[0]).return_void(); }),
         "raw opcode 29 (Binary) takes no register list"),
        (case("()V", |method| {
            method.locals(1)
                .raw(27, 3, RawRef::Method("LA;".to_string(), "m".to_string(), "()V".to_string()), 1, &[])
                .return_void();
        }), "raw opcode 27 (Invoke) aux must be 0"),
        (case("()V", |method| { method.locals(1).raw(18, 0, RawRef::Label("end".to_string()), 0, &[]).label("end").return_void(); }),
         "raw opcode 18 (Switch) operand PayloadRef has no raw builder form"),
        (case("()V", |method| { method.locals(2).raw(29, 0, RawRef::Reg(1), 32, &[]).return_void(); }),
         "sub-op 32 out of range for Binary"),
        (case("()V", |method| { method.locals(1).raw(5, 99, RawRef::Lit(1), 0, &[]).return_void(); }),
         "register 99 out of range"),
        (case("()V", |method| { method.locals(2).raw(29, 0, RawRef::Reg(99), 0, &[]).return_void(); }),
         "register 99 out of range"),
        (case("()V", |method| { method.locals(2).raw(29, 0, RawRef::Reg(1), 99 << 16, &[]).return_void(); }),
         "register 99 out of range"),
        (case("()V", |method| { method.locals(2).raw(1, 0, RawRef::Reg(1), 9, &[]).return_void(); }),
         "move tag 9 out of range"),
        (case("()V", |method| {
            method.locals(1)
                .raw(27, 5, RawRef::Method("LA;".to_string(), "m".to_string(), "()V".to_string()), 0, &[])
                .return_void();
        }), "invoke kind/range dst 5 invalid"),
        (case("()V", |method| {
            method.locals(1).raw(20, 0, RawRef::Label("end".to_string()), 6 | (1 << 16), &[]).label("end").return_void();
        }), "zero-test branch second register must be 0"),
        (case("()V", |method| { method.locals(2).raw(4, 1, RawRef::None, 3, &[]); }),
         "void return dst must be 0"),
    ];
    for (builder, expected) in cases {
        let err = builder.build().unwrap_err();
        assert!(err.contains(expected), "expected '{expected}' in '{err}'");
    }
}
