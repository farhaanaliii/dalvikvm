use dalvikvm::dex::DexFile;

#[test]
fn unsupported_dex_magic_names_version_and_supported_set() {
    let mut bytes = vec![0u8; 112];
    bytes[..8].copy_from_slice(b"dex\n999\0");

    let error = DexFile::parse(&bytes).err().unwrap();

    assert!(error.contains("999"), "{error}");
    assert!(error.contains("035, 037, 038, 039"), "{error}");
}

#[test]
fn unsupported_smali_names_directive_and_mnemonic() {
    let directive = dalvikvm::parse_smali(".class public Lx;\n.bogus\n").err().unwrap();
    assert!(directive.contains(".bogus"), "{directive}");

    let mnemonic = dalvikvm::parse_smali(
        ".class public Lx;\n.super Ljava/lang/Object;\n.method public static main()V\n    .registers 1\n    frobnicate v0\n    return-void\n.end method\n",
    )
    .err().unwrap();
    assert!(mnemonic.contains("frobnicate"), "{mnemonic}");
}
