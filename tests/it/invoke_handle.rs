use std::sync::Arc;

fn run(source: &str, class: &str, method: &str, args: &[u32]) -> Result<u64, String> {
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
    dalvikvm::interp::execute_method(&mut vm, &dex, class, method, &proto, &code, args)
        .map_err(|e| e.to_string())
}

const ADD: &str = r#"
.class public Lx;
.super Ljava/lang/Object;
.method public static add(I)I
    .registers 2
    add-int/lit8 v0, p0, 0x7
    return v0
.end method
"#;

#[test]
fn const_handle_invoke_polymorphic_runs() {
    let source = format!("{ADD}
.method public static f(I)I
    .registers 4
    const-method-handle v0, invoke-static@Lx;->add(I)I
    invoke-polymorphic {{v0, p0}}, Ljava/lang/invoke/MethodHandle;->invokeExact(I)I, (I)I
    move-result v1
    return v1
.end method
");
    assert_eq!(run(&source, "Lx;", "f", &[35]).unwrap(), 42);
}

#[test]
fn lookup_find_static_and_const_type_run() {
    let source = format!("{ADD}
.method public static f(I)I
    .registers 6
    invoke-static {{}}, Ljava/lang/invoke/MethodHandles;->lookup()Ljava/lang/invoke/MethodHandles$Lookup;
    move-result-object v0
    const-class v1, Lx;
    const-string v2, \"add\"
    const-method-type v3, (I)I
    invoke-virtual {{v0, v1, v2, v3}}, Ljava/lang/invoke/MethodHandles$Lookup;->findStatic(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/MethodHandle;
    move-result-object v0
    invoke-polymorphic {{v0, p0}}, Ljava/lang/invoke/MethodHandle;->invoke(I)I, (I)I
    move-result v1
    return v1
.end method
");
    assert_eq!(run(&source, "Lx;", "f", &[35]).unwrap(), 42);
}

#[test]
fn invoke_custom_bootstrap_runs() {
    let source = format!("{ADD}
.method public static boot(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;
    .registers 5
    new-instance v0, Ljava/lang/invoke/ConstantCallSite;
    const-method-handle v1, invoke-static@Lx;->add(I)I
    invoke-direct {{v0, v1}}, Ljava/lang/invoke/ConstantCallSite;-><init>(Ljava/lang/invoke/MethodHandle;)V
    return-object v0
.end method
.method public static f(I)I
    .registers 3
    invoke-custom {{p0}}, site(I)I, invoke-static@Lx;->boot(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;
    move-result v0
    return v0
.end method
");
    assert_eq!(run(&source, "Lx;", "f", &[35]).unwrap(), 42);
}

#[test]
fn lambda_metafactory_site_runs_with_capture() {
    let source = r#"
.class public Lx;
.super Ljava/lang/Object;
.method public static add(II)I
    .registers 3
    add-int v0, p0, p1
    return v0
.end method
.method public static f(I)I
    .registers 4
    const/4 v0, 0x7
    invoke-custom {v0}, applyAsInt(I)Ljava/util/function/IntUnaryOperator;, invoke-static@Ljava/lang/invoke/LambdaMetafactory;->metafactory(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/invoke/MethodType;Ljava/lang/invoke/MethodHandle;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;, (I)I, invoke-static@Lx;->add(II)I, (I)I
    move-result-object v1
    invoke-interface {v1, p0}, Ljava/util/function/IntUnaryOperator;->applyAsInt(I)I
    move-result v2
    return v2
.end method
"#;
    assert_eq!(run(source, "Lx;", "f", &[35]).unwrap(), 42);
}

#[test]
fn static_initial_handle_and_type_homes_run() {
    let source = r#"
.class public Lx;
.super Ljava/lang/Object;
.field public static final H:Ljava/lang/invoke/MethodHandle; = invoke-static@Lx;->add(I)I
.field public static final T:Ljava/lang/invoke/MethodType; = (I)I
.method public static add(I)I
    .registers 2
    add-int/lit8 v0, p0, 0x7
    return v0
.end method
.method public static f(I)I
    .registers 4
    sget-object v0, Lx;->H:Ljava/lang/invoke/MethodHandle;
    invoke-polymorphic {v0, p0}, Ljava/lang/invoke/MethodHandle;->invokeExact(I)I, (I)I
    move-result v1
    sget-object v2, Lx;->T:Ljava/lang/invoke/MethodType;
    invoke-virtual {v2}, Ljava/lang/invoke/MethodType;->parameterCount()I
    move-result v3
    add-int v1, v1, v3
    return v1
.end method
"#;
    assert_eq!(run(source, "Lx;", "f", &[34]).unwrap(), 42);
}

#[test]
fn invoke_polymorphic_null_handle_fails_by_name() {
    let source = r#"
.class public Lx;
.super Ljava/lang/Object;
.method public static f()I
    .registers 3
    const/4 v0, 0x0
    const/4 v1, 0x1
    invoke-polymorphic {v0, v1}, Ljava/lang/invoke/MethodHandle;->invokeExact(I)I, (I)I
    move-result v2
    return v2
.end method
"#;
    let error = run(source, "Lx;", "f", &[]).unwrap_err();
    assert!(error.contains("NullPointerException"), "{error}");
    assert!(error.contains("invoke-polymorphic"), "{error}");
}
