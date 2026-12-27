//! The `smali!` macro is a thin embed form over `parse_smali`:
//! same frontend, same Program validation, same line errors.

#[test]
fn smali_macro_hello() {
    let dex = dalvikvm::smali!(r#"
.class public LHello;
.super Ljava/lang/Object;
.source "Hello.java"

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static main([Ljava/lang/String;)V
    .registers 3
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method
"#).unwrap();
    let class = dex.find_class("LHello;").unwrap();
    assert_eq!(class.direct_methods.len(), 2);
    assert_eq!(dex.program().unwrap().classes.len(), 1);
}

#[test]
fn smali_macro_error_keeps_line() {
    let source = ".class public LBad;\n.super Ljava/lang/Object;\n.bogus\n";
    let error = dalvikvm::smali!(".class public LBad;\n.super Ljava/lang/Object;\n.bogus\n").err().unwrap();
    assert_eq!(error, "smali line 3: unsupported directive .bogus outside method");
    assert_eq!(error, dalvikvm::parse_smali(source).err().unwrap());
}

#[test]
fn smali_macro_uses_program_validation() {
    let source = ".class public LMain;\n.super Ljava/lang/Object;\n.class public LMain;\n.super Ljava/lang/Object;\n";
    let error = dalvikvm::smali!(".class public LMain;\n.super Ljava/lang/Object;\n.class public LMain;\n.super Ljava/lang/Object;\n").err().unwrap();
    assert_eq!(error, "smali line 3: duplicate .class LMain; in this file");
    assert_eq!(error, dalvikvm::parse_smali(source).err().unwrap());
}
