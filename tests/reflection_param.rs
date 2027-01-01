use std::sync::Arc;

fn run(source: &str, class: &str, method: &str) -> Result<u64, String> {
    let dex = Arc::new(dalvikvm::parse_smali(source)?);
    let mut vm = dalvikvm::vm::Vm::new();
    vm.add_dex(Arc::clone(&dex));
    dalvikvm::interp::ensure_class_initialized(&mut vm, class).map_err(|e| e.to_string())?;
    let def = dex.find_class(class).ok_or("class missing")?;
    let encoded = def.direct_methods.iter().chain(&def.virtual_methods)
        .find(|m| dex.strings[dex.methods[m.method_idx as usize].name_idx as usize] == method)
        .ok_or("method missing")?;
    let proto = dex.protos[dex.methods[encoded.method_idx as usize].proto_idx as usize].clone();
    let code = encoded.code.clone().ok_or("code missing")?;
    dalvikvm::interp::execute_method(&mut vm, &dex, class, method, &proto, &code, &[])
        .map_err(|e| e.to_string())
}

const SOURCE: &str = r#"
.class public interface annotation LMeta;
.super Ljava/lang/Object;
.implements Ljava/lang/annotation/Annotation;
.method public abstract value()I
.end method
.method public abstract label()Ljava/lang/String;
.end method
.class public Lx;
.super Ljava/lang/Object;
.method public constructor <init>(IJ)V
    .registers 4
    .annotation runtime LMeta;
        value = 0x4
        label = "ctor-method"
    .end annotation
    .param p1
    .annotation runtime LMeta;
        value = 0x3
        label = "ctor"
    .end annotation
    .end param
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static f(IJ)I
    .registers 4
    .param p0
    .annotation runtime LMeta;
        value = 0x7
        label = "first"
    .end annotation
    .annotation build LMeta;
        value = 0x8
        label = "build"
    .end annotation
    .end param
    .param p1
    .annotation runtime LMeta;
        value = 0x9
        label = "wide"
    .end annotation
    .end param
    const/4 v0, 0x0
    return v0
.end method
.method public static f(I)I
    .registers 2
    .param p0
    .annotation runtime LMeta;
        value = 0x5
        label = "overload"
    .end annotation
    .end param
    const/4 v0, 0x0
    return v0
.end method
.method public static g(I)I
    .registers 2
    const/4 v0, 0x0
    return v0
.end method
.method public static probe()I
    .registers 8
    const-class v0, Lx;
    const-string v1, "f"
    const/4 v2, 0x2
    new-array v2, v2, [Ljava/lang/Class;
    const-class v3, I
    const/4 v4, 0x0
    aput-object v3, v2, v4
    const-class v3, J
    const/4 v4, 0x1
    aput-object v3, v2, v4
    invoke-virtual {v0, v1, v2}, Ljava/lang/Class;->getDeclaredMethod(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;
    move-result-object v0
    invoke-virtual {v0}, Ljava/lang/reflect/Method;->getParameterAnnotations()[[Ljava/lang/annotation/Annotation;
    move-result-object v0
    array-length v1, v0
    const/4 v2, 0x0
    aget-object v2, v0, v2
    array-length v3, v2
    add-int v1, v1, v3
    const/4 v3, 0x0
    aget-object v3, v2, v3
    invoke-interface {v3}, LMeta;->value()I
    move-result v3
    add-int v1, v1, v3
    const/4 v3, 0x1
    aget-object v3, v2, v3
    invoke-interface {v3}, LMeta;->value()I
    move-result v3
    add-int v1, v1, v3
    const/4 v2, 0x1
    aget-object v2, v0, v2
    const/4 v3, 0x0
    aget-object v3, v2, v3
    invoke-interface {v3}, LMeta;->value()I
    move-result v3
    add-int v1, v1, v3
    return v1
.end method
.method public static probeCtor()I
    .registers 8
    const-class v0, Lx;
    const/4 v2, 0x2
    new-array v2, v2, [Ljava/lang/Class;
    const-class v3, I
    const/4 v4, 0x0
    aput-object v3, v2, v4
    const-class v3, J
    const/4 v4, 0x1
    aput-object v3, v2, v4
    invoke-virtual {v0, v2}, Ljava/lang/Class;->getDeclaredConstructor([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;
    move-result-object v0
    invoke-virtual {v0}, Ljava/lang/reflect/Constructor;->getParameterAnnotations()[[Ljava/lang/annotation/Annotation;
    move-result-object v0
    array-length v1, v0
    const/4 v2, 0x0
    aget-object v2, v0, v2
    const/4 v3, 0x0
    aget-object v3, v2, v3
    invoke-interface {v3}, LMeta;->value()I
    move-result v3
    add-int v1, v1, v3
    const/4 v2, 0x1
    aget-object v2, v0, v2
    array-length v3, v2
    add-int v1, v1, v3
    return v1
.end method
.method public static probeEmpty()I
    .registers 8
    const-class v0, Lx;
    const-string v1, "g"
    const/4 v2, 0x1
    new-array v2, v2, [Ljava/lang/Class;
    const-class v3, I
    const/4 v4, 0x0
    aput-object v3, v2, v4
    invoke-virtual {v0, v1, v2}, Ljava/lang/Class;->getDeclaredMethod(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;
    move-result-object v0
    invoke-virtual {v0}, Ljava/lang/reflect/Method;->getParameterAnnotations()[[Ljava/lang/annotation/Annotation;
    move-result-object v0
    array-length v1, v0
    const/4 v2, 0x0
    aget-object v2, v0, v2
    array-length v3, v2
    add-int v1, v1, v3
    return v1
.end method
.class public Lsub;
.super Lx;
.method public static probeInherited()I
    .registers 8
    const-class v0, Lsub;
    const-string v1, "f"
    const/4 v2, 0x2
    new-array v2, v2, [Ljava/lang/Class;
    const-class v3, I
    const/4 v4, 0x0
    aput-object v3, v2, v4
    const-class v3, J
    const/4 v4, 0x1
    aput-object v3, v2, v4
    invoke-virtual {v0, v1, v2}, Ljava/lang/Class;->getMethod(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;
    move-result-object v0
    invoke-virtual {v0}, Ljava/lang/reflect/Method;->getParameterAnnotations()[[Ljava/lang/annotation/Annotation;
    move-result-object v0
    const/4 v2, 0x1
    aget-object v2, v0, v2
    const/4 v3, 0x0
    aget-object v3, v2, v3
    invoke-interface {v3}, LMeta;->value()I
    move-result v0
    return v0
.end method
.method public static probeCtorAnn()I
    .registers 8
    const-class v0, Lx;
    const/4 v2, 0x2
    new-array v2, v2, [Ljava/lang/Class;
    const-class v3, I
    const/4 v4, 0x0
    aput-object v3, v2, v4
    const-class v3, J
    const/4 v4, 0x1
    aput-object v3, v2, v4
    invoke-virtual {v0, v2}, Ljava/lang/Class;->getDeclaredConstructor([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;
    move-result-object v0
    const-class v1, LMeta;
    invoke-virtual {v0, v1}, Ljava/lang/reflect/Constructor;->getAnnotation(Ljava/lang/Class;)Ljava/lang/annotation/Annotation;
    move-result-object v1
    check-cast v1, LMeta;
    invoke-interface {v1}, LMeta;->value()I
    move-result v1
    invoke-virtual {v0}, Ljava/lang/reflect/Constructor;->getAnnotations()[Ljava/lang/annotation/Annotation;
    move-result-object v2
    array-length v2, v2
    add-int v1, v1, v2
    const-class v2, LMeta;
    invoke-virtual {v0, v2}, Ljava/lang/reflect/Constructor;->isAnnotationPresent(Ljava/lang/Class;)Z
    move-result v2
    add-int v1, v1, v2
    return v1
.end method
.method public static probeBadCtor()I
    .registers 6
    const-class v0, Lx;
    const/4 v2, 0x1
    new-array v2, v2, [Ljava/lang/Class;
    const-class v3, Ljava/lang/String;
    const/4 v4, 0x0
    aput-object v3, v2, v4
    .try_start :try
    invoke-virtual {v0, v2}, Ljava/lang/Class;->getDeclaredConstructor([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;
    .try_end :end
    const/4 v0, 0x0
    return v0
    :handler
    move-exception v0
    const/16 v0, 0x2a
    return v0
    .catch Ljava/lang/NoSuchMethodException; {:try .. :end} :handler
.end method

"#;

#[test]
fn method_parameter_annotations_reach_reflection_exact_overload() {
    // 2 params + 2 annotations on first + 7 + 8 + 9; overload value 5 must not leak in.
    assert_eq!(run(SOURCE, "Lx;", "probe").unwrap(), 28);
}

#[test]
fn constructor_parameter_annotations_reach_reflection() {
    // 2 params + ctor value 3 + 0 on wide slot.
    assert_eq!(run(SOURCE, "Lx;", "probeCtor").unwrap(), 5);
}

#[test]
fn unannotated_parameter_annotations_are_aligned_empty() {
    assert_eq!(run(SOURCE, "Lx;", "probeEmpty").unwrap(), 1);
}

#[test]
fn inherited_method_parameter_annotations_are_not_dropped() {
    assert_eq!(run(SOURCE, "Lsub;", "probeInherited").unwrap(), 9);
}

#[test]
fn constructor_annotations_reach_reflection() {
    // value 4 + one annotation + isAnnotationPresent true.
    assert_eq!(run(SOURCE, "Lsub;", "probeCtorAnn").unwrap(), 6);
}

#[test]
fn missing_constructor_fails_by_name() {
    assert_eq!(run(SOURCE, "Lsub;", "probeBadCtor").unwrap(), 42);
}

#[test]
fn dex_parameter_annotations_reach_reflection() {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ExceptionsBehavior.dex")).unwrap();
    let mut dex = dalvikvm::dex::DexFile::parse(&bytes).unwrap();
    let class = dex.class_defs.iter().position(|def| dex.type_names[def.class_idx as usize] == "LExceptionsBehavior;").unwrap();
    let method_idx = dex.class_defs[class].direct_methods.iter().chain(&dex.class_defs[class].virtual_methods)
        .map(|method| method.method_idx)
        .find(|&idx| dex.strings[dex.methods[idx as usize].name_idx as usize] == "div").unwrap();
    let ann = dalvikvm::dex::EncodedAnnotation {
        visibility: 1,
        type_name: "LMeta;".to_string(),
        elements: [("value".to_string(), dalvikvm::dex::AnnotationValue::Int(11)),
            ("label".to_string(), dalvikvm::dex::AnnotationValue::String("dex".to_string()))].into_iter().collect(),
    };
    dex.class_defs[class].parameter_annotations.insert(method_idx, vec![vec![ann], Vec::new()]);
    let probe = r#"
.class public interface annotation LMeta;
.super Ljava/lang/Object;
.implements Ljava/lang/annotation/Annotation;
.method public abstract value()I
.end method
.method public abstract label()Ljava/lang/String;
.end method
.class public Lprobe;
.super Ljava/lang/Object;
.method public static probe()I
    .registers 8
    const-class v0, LExceptionsBehavior;
    const-string v1, "div"
    const/4 v2, 0x2
    new-array v2, v2, [Ljava/lang/Class;
    const-class v3, I
    const/4 v4, 0x0
    aput-object v3, v2, v4
    const/4 v4, 0x1
    aput-object v3, v2, v4
    invoke-virtual {v0, v1, v2}, Ljava/lang/Class;->getDeclaredMethod(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;
    move-result-object v0
    invoke-virtual {v0}, Ljava/lang/reflect/Method;->getParameterAnnotations()[[Ljava/lang/annotation/Annotation;
    move-result-object v0
    const/4 v2, 0x0
    aget-object v2, v0, v2
    const/4 v3, 0x0
    aget-object v3, v2, v3
    invoke-interface {v3}, LMeta;->value()I
    move-result v0
    return v0
.end method
"#;
    let probe_dex = Arc::new(dalvikvm::parse_smali(probe).unwrap());
    let dex = Arc::new(dex);
    let mut vm = dalvikvm::vm::Vm::new();
    vm.add_dex(Arc::clone(&dex));
    vm.add_dex(Arc::clone(&probe_dex));
    let def = probe_dex.find_class("Lprobe;").unwrap();
    let encoded = &def.direct_methods[0];
    let proto = probe_dex.protos[probe_dex.methods[encoded.method_idx as usize].proto_idx as usize].clone();
    let code = encoded.code.clone().unwrap();
    let value = dalvikvm::interp::execute_method(&mut vm, &probe_dex, "Lprobe;", "probe", &proto, &code, &[]).unwrap();
    assert_eq!(value, 11);
}
