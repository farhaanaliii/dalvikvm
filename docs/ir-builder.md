# IR builder

Dex and smali are not the only front doors. On dev, you can
build a program in Rust and execute it with no dex file and
no smali text anywhere. Beta.3 has no IR builder; this page
is dev-only.

Dex is a file format for shipping compiled code. If your
Rust program is generating the guest program at runtime,
writing dex bytes just to parse them back is wasted work
and a second place for bugs. The builder goes straight to
the canonical IR the interpreter executes, with the same
validation the dex and smali frontends get.

Typical shapes:

- A rules engine that compiles user rules into guest
  methods.
- A test harness that generates guest programs per case.
- A code generator that targets the VM instead of a file.
- Protected logic shipped as IR built at runtime, with no
  dex or smali text on disk.

## Fluent builder

Complete builder program. It builds, validates and
executes the guest `main`, and prints `Hello, world!`:

```rust
use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::ir::{Access, ProgramBuilder};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

fn run_main(dex: &Arc<DexFile>, class_desc: &str) {
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(dex));
    let def = dex.find_class(class_desc).unwrap();
    let main = def.direct_methods.iter()
        .find(|m| dex.get_method(m.method_idx).unwrap().1 == "main")
        .unwrap();
    let proto = dex.get_method(main.method_idx).unwrap().2.clone();
    let code = Arc::clone(main.code.as_ref().unwrap());
    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });
    ensure_class_initialized(&mut vm, class_desc).unwrap();
    execute_method(&mut vm, dex, class_desc, "main", &proto, &code, &[args]).unwrap();
}

fn main() {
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
    let program = builder.build().unwrap();
    let dex = Arc::new(DexFile::from_program(&program).unwrap());
    run_main(&dex, "LHello;");
}
```

The same program is the `hello_builder` example:

```bash
$ cargo run --release -q --example hello_builder
Hello, world!
```

Descriptors and signatures are text, references intern
centrally at `build()`, branch targets are labels, and
locals are allocated by the method builder. The result is
the same immutable IR the dex and smali frontends emit,
checked by central validation before it is returned, so
`DexFile::from_program` and the interpreter read it with no
builder-specific path. `build_shared` returns the shared
form of the same validated program.

## Building a class

`ProgramBuilder::class` takes a class descriptor, access
flags and a closure. Inside the closure, `ClassBuilder`
offers:

| Call | What it sets |
| --- | --- |
| `superclass("Lcom/example/Base;")` | Superclass; defaults to `Ljava/lang/Object;`, the dex rule, when omitted |
| `interface("Lcom/example/Iface;")` | One implemented interface; call once per interface |
| `source_file("Hello.java")` | Source file name metadata, visible in stack traces |
| `field(name, ty, access)` | One field; static or instance by its access flags |
| `field_initial(name, ty, access, initial)` | A static field with an initial value |
| `method(name, signature, access, build)` | One method, built by the closure |
| `constructor(signature, access, build)` | A `<init>` method with the constructor flag set |
| `clinit(build)` | The static initializer, `static ()V` |

Methods route to direct or virtual by the dex rule: static,
private and constructors are direct, everything else is
virtual. You do not choose the table; the access flags
decide, the same as in a dex file.

`Access` flags combine with `|`: `PUBLIC`, `PRIVATE`,
`PROTECTED`, `STATIC`, `FINAL`, `SYNCHRONIZED`, `VOLATILE`,
`TRANSIENT`, `NATIVE`, `INTERFACE`, `ABSTRACT`, `STRICT`,
`SYNTHETIC`, `ANNOTATION`, `ENUM`, plus `BRIDGE`,
`VARARGS`, `CONSTRUCTOR` and `DECLARED_SYNCHRONIZED` where
they apply. The builder checks them per context: a flag
that is not valid on a class, field or method, conflicting
visibility, and contradictory pairs such as `final` with
`abstract` on a class or `abstract` with `static` on a
method all fail by name at `build()`.

Static initial values use the `Initial` enum, the
encoded-value forms a builder can name without interned
references: `Byte`, `Short`, `Char`, `Int`, `Long`,
`Float`, `Double`, `Boolean` and `String`. Only a static
field can have one, and the builder says so if you try
otherwise.

One honest limit: the builder does not emit annotations
yet. Classes, fields and methods built here carry empty
annotation sets. If your guest program needs
runtime-visible annotations, build it through the dex or
smali door, or through the structs, where annotations have
IR homes.

## Building a method: registers

Dalvik is a register machine, and the builder keeps that
visible. Parameters sit at the end of the register file,
the dex convention: locals first, then the receiver (for
instance methods) and parameters in declaration order, wide
parameters taking two registers.

- `method.local()` allocates the next local register and
  returns its number. `method.local_wide()` allocates a
  wide pair and returns the low register.
- `method.locals(count)` declares the local count up front,
  and `method.registers(count)` declares the total,
  locals plus parameters.
- `method.this_reg()` is the receiver register; a static
  method has none and asking fails by name.
- `method.param(index)` is the register of a declared
  parameter, wide-aware, so you never count widths by hand.

Allocate locals before asking for parameter registers,
unless you declared the total with `registers()`: parameter
positions depend on the local count, and the builder fails
by name instead of silently renumbering registers you
already used. That ordering rule is the one builder
surprise worth knowing before it bites.

## Instruction helpers

Helpers are named after the smali mnemonics they replace,
with underscores: `const_string`, `invoke_virtual`,
`sget_object`. Each returns `&mut Self`, so calls chain.
The families:

| Family | Helpers |
| --- | --- |
| Constants | `const_i32`, `const_i64`, `const_string`, `const_class`, `nop` |
| Moves and results | `move_reg`, `move_wide`, `move_object`, `move_result`, `move_result_wide`, `move_result_object`, `move_exception` |
| Returns and throw | `return_void`, `return_reg`, `return_wide`, `return_object`, `throw` |
| Objects and arrays | `new_instance`, `new_array`, `array_length`, `check_cast`, `instance_of`, `filled_new_array`, `fill_array_data` |
| Monitors | `monitor_enter`, `monitor_exit` |
| Branches | `goto`, `if_eq`, `if_ne`, `if_lt`, `if_ge`, `if_gt`, `if_le`, and the zero forms `if_eqz` to `if_lez`, all taking a label |
| Switches | `packed_switch`, `sparse_switch`, taking labels |
| Invokes | `invoke_virtual`, `invoke_super`, `invoke_direct`, `invoke_static`, `invoke_interface`, each with class, name, signature and a register slice |
| Fields | `sget`/`sput` and `iget`/`iput`, each in plain, wide, object, boolean, byte, char and short forms |
| Array elements | `aget`/`aput` in the same seven element forms |
| Unary and conversions | `neg_int`, `not_int`, `neg_long`, `not_long`, `neg_float`, `neg_double`, the `int_to_*`, `long_to_*`, `float_to_*`, `double_to_*` conversions, `int_to_byte`, `int_to_char`, `int_to_short` |
| Binary arithmetic | `add_int` through `rem_double` for int, long, float and double, including shifts and bitwise forms |
| Literal arithmetic | `add_int_lit16`, `rsub_int_lit16` and friends, plus the `lit8` forms including shifts |
| Compares | `cmp_long`, `cmpl_float`, `cmpg_float`, `cmpl_double`, `cmpg_double` |

Invoke register slices list the receiver first for
instance methods, then arguments in order, wide arguments
named by their low register. A `move_result` helper belongs
immediately after the invoke or `filled_new_array` whose
result it reads, the dex rule, and validation enforces it.

## Labels, tries and payloads

The builder tracks labels so you branch to names, not
instruction numbers you counted by hand. `method.label("loop")`
marks the next instruction; `goto` and the branch helpers
take the label name. A duplicate label, or a branch to a
label that was never defined, fails by name at `build()`.

Try ranges are builder state attached to the method:
`method.try_catch(start_label, end_label, handlers)`, where
each handler is an exception type descriptor, or `None` for
catch-all, paired with a handler label. Handler order is
semantics, first match wins, and catch-all must be last.
The handler's first instruction is `move_exception`, the
only instruction-stream trace of a handler, exactly as in
dex and smali.

Switch and fill-array payloads are built through typed
helpers instead of hand-packed tables: `packed_switch`
takes the first key and a label list, `sparse_switch`
takes key and label pairs, and `fill_array_data` takes an
element width (1, 2, 4 or 8) and the raw bytes, failing by
name if the width does not divide the data. All of it
lowers to the same IR payload arena the dex frontend
produces. `method.line(n)` records a debug line marker at
the next instruction.

## Validation is central and early

Descriptors, register counts, branch targets, try ranges
and operand shapes are checked when the program is built,
by one central validator shared by every front door. The
builder is strict by construction: a bad descriptor,
duplicate member, unknown label, conflicting access flags,
code on an abstract or native method, or a return that
disagrees with the signature records the first error by
name and `build()` returns it. Nothing is defaulted
silently except the superclass and the empty annotations
noted above.

An invalid program fails at build time with the problem
named, in the shape `LHello;->main([Ljava/lang/String;)V: ...`.
It does not fail halfway through execution with a corrupted
frame, and the builder does not have its own private idea
of what is legal: the same program through structs or smali
gets the same verdict.

## Raw opcode escape hatch

When a typed helper does not name the shape you need,
`method.raw(opcode, dst, src, aux, regs)` emits by frozen
IR opcode number. Note the numbering: these are the 35 IR
kind numbers, `Op::Nop` is 0 through `Op::ConstMethodType`
at 34, not Dalvik opcode bytes. The mapping from Dalvik
mnemonics to IR kinds is in
[Opcode coverage](opcode-coverage.md).

The source operand is a `RawRef`: `None`, `Reg`, `Lit`,
`WideLit` (only for the const opcode), `Text`, `Type`,
`Field`, `Method`, `MethodPolymorphic`, `Label`, `Proto`,
`HandleField` or `HandleMethod`, with references as text
the builder interns centrally, never pool indexes. The
variant must match the operand shape the central opcode
table assigns that opcode. `regs` is the argument register
list and is only valid for invoke, filled-new-array and
invoke-polymorphic, where `aux` must be 0 because the
builder assigns the register-list entry itself.

This is an escape hatch, not a second IR and not an
unchecked path. The operand shape comes from the same
central table the typed helpers and validation read, the
instruction lands through the same push, and `build()` runs
the same central validation. An unknown opcode, a source
variant that disagrees with the table, a register list on
an opcode that takes none, a bad sub-operation, or an
out-of-range register all fail by name. Payload and
call-site operands have no raw form: switch and
fill-array-data go through their typed helpers, and call
sites are not builder-constructible yet. The raw path says
so instead of guessing.

## Direct structs

The builder wraps plain structs: `Program`, `ClassDef`,
`MethodDef`, instructions with interned ids. Branch targets
are instruction indexes, never byte offsets, and there are
no pool indexes anywhere in the IR. That is the same shape
the dex and smali frontends produce, specified in the
[Canonical IR spec](ir-spec.md), and the `hello_structs`
example builds the same hello that way:

```bash
$ cargo run --release -q --example hello_structs
hello
```

Prefer the builder unless you already hold tables in struct
shape. Structs give you annotations and every metadata home
the IR has, at the cost of interning every string, type,
field and method reference by hand.

## No writers, on purpose

There is no dex writer and no smali printer in dalvikvm.
The VM reads, builds and executes; it does not emit
bytecode. A builder program exists as IR and as the
in-memory `DexFile` converted from it, never as a `.dex`
file on disk. That is different from guest tools such as D8
or apksigner writing files while they run: those writes are
the guest program's, not a VM writer API. If you need dex
bytes out, that is a different tool's job.

## Choosing a front door

| Front door | Use it when |
| --- | --- |
| Dex file or bytes | The program already exists as dex |
| Smali text or macro (dev only) | You want readable guest code in source |
| Fluent builder (dev only) | Rust generates the program |
| Direct structs (dev only) | You want the raw tables, no sugar |
| Raw opcode (dev only) | One instruction has no typed helper yet |

They are not five VMs. They are five ways into one IR and
one interpreter, which is why a builder program and a dex
program behave the same once running.

## Debugging a built program

Validation errors name the class, method and operand
problem at build time. Runtime failures name the guest
throwable or the unimplemented native with its full
signature. Between those two, a generated program rarely
fails silently: either it was never legal, or the missing
surface is named exactly. `method.line(n)` markers and
`source_file` metadata make guest stack traces point at
your generator's lines instead of bare instruction indexes.
