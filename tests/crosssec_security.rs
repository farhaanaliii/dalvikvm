use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::native::invoke_native;
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};

fn crosssec_instance(vm: &mut Vm, class_name: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = dalvikvm::fast_hash::FastHashMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_name),
        fields: map.into(),
    })
}

fn crosssec_run_main(vm: &mut Vm, dex: &Arc<DexFile>, class_desc: &str) -> String {
    vm.stdout_buffer = Some(String::new());
    let def = dex.find_class(class_desc).unwrap();
    let mut found = None;
    for method in &def.direct_methods {
        if let Some((_, name, proto)) = dex.get_method(method.method_idx) {
            if name == "main" {
                found = Some((proto.clone(), Arc::clone(method.code.as_ref().unwrap())));
            }
        }
    }

    let (proto, code) = found.unwrap();
    let args_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });

    ensure_class_initialized(vm, class_desc).unwrap();
    execute_method(vm, dex, class_desc, "main", &proto, &code, &[args_id]).unwrap();
    vm.stdout_buffer.take().unwrap()
}

#[test]
fn crosssec_shared_dex_caches_keyed_by_vm() {
    let bytes = std::fs::read("tests/fixtures/ArrayInstanceofBehavior.dex").unwrap();
    let expected = std::fs::read_to_string("tests/fixtures/ArrayInstanceofBehavior.expected").unwrap();
    let dex = Arc::new(DexFile::parse(&bytes).unwrap());

    let mut vm1 = Vm::new();
    vm1.add_dex(Arc::clone(&dex));
    assert_eq!(crosssec_run_main(&mut vm1, &dex, "LArrayInstanceofBehavior;"), expected);

    let mut vm2 = Vm::new();
    for i in 0..64 {
        vm2.heap.alloc_string(&format!("crosssec-filler-{}", i));
    }

    vm2.add_dex(Arc::clone(&dex));
    assert_eq!(crosssec_run_main(&mut vm2, &dex, "LArrayInstanceofBehavior;"), expected);
    assert_eq!(crosssec_run_main(&mut vm1, &dex, "LArrayInstanceofBehavior;"), expected);
    assert_eq!(crosssec_run_main(&mut vm2, &dex, "LArrayInstanceofBehavior;"), expected);
}

#[test]
fn crosssec_native_dispatch_rejects_forged_signature() {
    let mut vm = Vm::new();
    let name_id = vm.heap.alloc_string("PATH");
    let extra_id = vm.heap.alloc_string("extra");

    let forged = invoke_native(
        &mut vm,
        "java/lang/System",
        "getenv",
        "LLL",
        Some("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
        true,
        &[name_id, extra_id],
    );
    assert!(forged.unwrap_err().contains("NoSuchMethodError"), "2-arg getenv spoof must not reach the native");

    let legit = invoke_native(
        &mut vm,
        "java/lang/System",
        "getenv",
        "LL",
        Some("(Ljava/lang/String;)Ljava/lang/String;"),
        true,
        &[name_id],
    );
    assert_eq!(legit.unwrap(), Some(0), "legit getenv keeps its existing null result");
}

#[test]
fn crosssec_native_dispatch_rejects_wrong_receiver_and_arity() {
    let mut vm = Vm::new();
    let name_id = vm.heap.alloc_string("PATH");
    let extra_id = vm.heap.alloc_string("extra");

    let wrong_receiver = invoke_native(
        &mut vm,
        "java/lang/System",
        "getenv",
        "LL",
        Some("(Ljava/lang/String;)Ljava/lang/String;"),
        false,
        &[name_id, extra_id],
    );
    assert!(wrong_receiver.is_err(), "instance dispatch of a static native on a String receiver must fail");

    let socket_id = crosssec_instance(&mut vm, "Ljava/net/Socket;", &[]);
    let wrong_class = invoke_native(
        &mut vm,
        "java/net/Socket",
        "close",
        "V",
        Some("()V"),
        false,
        &[name_id],
    );
    assert!(wrong_class.is_err(), "String receiver must not dispatch Socket.close");
    let _ = socket_id;

    let bad_arity = invoke_native(
        &mut vm,
        "java/lang/String",
        "length",
        "I",
        Some("()I"),
        false,
        &[name_id, extra_id],
    );
    assert!(bad_arity.unwrap_err().contains("NoSuchMethodError"), "args must match the declared signature");

    let ok = invoke_native(
        &mut vm,
        "java/lang/String",
        "length",
        "I",
        Some("()I"),
        false,
        &[name_id],
    );
    assert_eq!(ok.unwrap(), Some(4));
}

fn crosssec_inet(vm: &mut Vm, ip: &str) -> u32 {
    let host_id = vm.heap.alloc_string(ip);
    invoke_native(vm, "java/net/InetAddress", "getByName", "L", Some("(Ljava/lang/String;)Ljava/net/InetAddress;"), true, &[host_id])
        .unwrap()
        .unwrap() as u32
}

fn crosssec_inet_check(vm: &mut Vm, addr_id: u32, method: &str) -> bool {
    invoke_native(vm, "java/net/InetAddress", method, "Z", Some("()Z"), false, &[addr_id])
        .unwrap()
        .unwrap()
        != 0
}

#[test]
fn crosssec_inet_address_classification() {
    let mut vm = Vm::new();
    let cases: &[(&str, &str, bool)] = &[
        ("10.0.0.1", "isSiteLocalAddress", true),
        ("172.16.0.1", "isSiteLocalAddress", true),
        ("172.31.255.1", "isSiteLocalAddress", true),
        ("172.32.0.1", "isSiteLocalAddress", false),
        ("192.168.1.1", "isSiteLocalAddress", true),
        ("8.8.8.8", "isSiteLocalAddress", false),
        ("127.0.0.1", "isLoopbackAddress", true),
        ("127.5.0.1", "isLoopbackAddress", true),
        ("::1", "isLoopbackAddress", true),
        ("169.254.1.1", "isLinkLocalAddress", true),
        ("fe80::1", "isLinkLocalAddress", true),
        ("8.8.8.8", "isLinkLocalAddress", false),
        ("0.0.0.0", "isAnyLocalAddress", true),
        ("::", "isAnyLocalAddress", true),
        ("8.8.8.8", "isAnyLocalAddress", false),
        ("224.0.0.1", "isMulticastAddress", true),
        ("ff02::1", "isMulticastAddress", true),
        ("8.8.8.8", "isMulticastAddress", false),
        ("fec0::1", "isSiteLocalAddress", true),
        ("::ffff:10.0.0.1", "isSiteLocalAddress", true),
        ("::ffff:127.0.0.1", "isLoopbackAddress", true),
        ("ff01::1", "isMCNodeLocal", true),
        ("ff02::1", "isMCLinkLocal", true),
        ("ff05::1", "isMCSiteLocal", true),
        ("ff08::1", "isMCOrgLocal", true),
        ("ff0e::1", "isMCGlobal", true),
        ("224.0.0.1", "isMCLinkLocal", true),
        ("239.255.0.1", "isMCSiteLocal", true),
        ("239.192.0.1", "isMCOrgLocal", true),
        ("233.0.0.1", "isMCGlobal", true),
        ("8.8.8.8", "isMCGlobal", false),
    ];

    for (ip, method, want) in cases {
        let addr_id = crosssec_inet(&mut vm, ip);
        assert_eq!(crosssec_inet_check(&mut vm, addr_id, method), *want, "{}.{}()", ip, method);
    }
}

#[test]
fn crosssec_inet_address_unknown_receiver_fails_closed() {
    let mut vm = Vm::new();
    let forged_id = crosssec_instance(&mut vm, "Ljava/net/InetAddress;", &[]);
    assert!(crosssec_inet_check(&mut vm, forged_id, "isSiteLocalAddress"));
    assert!(crosssec_inet_check(&mut vm, forged_id, "isLoopbackAddress"));
    assert!(crosssec_inet_check(&mut vm, forged_id, "isLinkLocalAddress"));
    assert!(crosssec_inet_check(&mut vm, forged_id, "isAnyLocalAddress"));
}
