use std::env;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process;
use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::execute_method;
use dalvikvm::vm::{split_paths, ArrayData, DalvikObject, Vm};

const HELP_TEXT: &str = r#"dalvikvm: [options] class [argument ...]

The following standard options are supported:
  -classpath classpath (-cp classpath)
  -Dproperty=value
  -verbose:tag ('gc', 'jit', 'jni', or 'class')
  -showversion
  -help
  -agentlib:jdwp=options
  -agentpath:library_path=options (Experimental feature, requires -Xexperimental:agent, some features might not be supported)

The following extended options are supported:
  -Xrunjdwp:<options>
  -Xbootclasspath:bootclasspath
  -Xcheck:tag  (e.g. 'jni')
  -XmsN (min heap, must be multiple of 1K, >= 1MB)
  -XmxN (max heap, must be multiple of 1K, >= 2MB)
  -XssN (stack size)
  -Xint

The following Dalvik options are supported:
  -Xzygote
  -Xjnitrace:substring (eg NativeClass or nativeMethod)
  -Xstacktracefile:<filename>
  -Xgc:[no]preverify
  -Xgc:[no]postverify
  -XX:HeapGrowthLimit=N
  -XX:HeapMinFree=N
  -XX:HeapMaxFree=N
  -XX:NonMovingSpaceCapacity=N
  -XX:HeapTargetUtilization=doublevalue
  -XX:ForegroundHeapGrowthMultiplier=doublevalue
  -XX:LowMemoryMode
  -Xprofile:{threadcpuclock,wallclock,dualclock}
  -Xjitthreshold:integervalue

The following unique to ART options are supported:
  -Xgc:[no]preverify_rosalloc
  -Xgc:[no]postsweepingverify_rosalloc
  -Xgc:[no]postverify_rosalloc
  -Xgc:[no]presweepingverify
  -Ximage:filename
  -Xbootclasspath-locations:bootclasspath
     (override the dex locations of the -Xbootclasspath files)
  -XX:+DisableExplicitGC
  -XX:ParallelGCThreads=integervalue
  -XX:ConcGCThreads=integervalue
  -XX:MaxSpinsBeforeThinLockInflation=integervalue
  -XX:LongPauseLogThreshold=integervalue
  -XX:LongGCLogThreshold=integervalue
  -XX:ThreadSuspendTimeout=integervalue
  -XX:DumpGCPerformanceOnShutdown
  -XX:DumpJITInfoOnShutdown
  -XX:IgnoreMaxFootprint
  -XX:UseTLAB
  -XX:BackgroundGC=none
  -XX:LargeObjectSpace={disabled,map,freelist}
  -XX:LargeObjectThreshold=N
  -XX:DumpNativeStackOnSigQuit=booleanvalue
  -XX:MadviseRandomAccess:booleanvalue
  -XX:SlowDebug={false,true}
  -Xmethod-trace
  -Xmethod-trace-file:filename  -Xmethod-trace-file-size:integervalue
  -Xps-min-save-period-ms:integervalue
  -Xps-save-resolved-classes-delay-ms:integervalue
  -Xps-hot-startup-method-samples:integervalue
  -Xps-min-methods-to-save:integervalue
  -Xps-min-classes-to-save:integervalue
  -Xps-min-notification-before-wake:integervalue
  -Xps-max-notification-before-wake:integervalue
  -Xps-profile-path:file-path
  -Xcompiler:filename
  -Xcompiler-option dex2oat-option
  -Ximage-compiler-option dex2oat-option
  -Xpatchoat:filename
  -Xusejit:booleanvalue
  -Xjitinitialsize:N
  -Xjitmaxsize:N
  -Xjitwarmupthreshold:integervalue
  -Xjitosrthreshold:integervalue
  -Xjitprithreadweight:integervalue
  -X[no]relocate
  -X[no]dex2oat (Whether to invoke dex2oat on the application)
  -X[no]image-dex2oat (Whether to create and use a boot image)
  -Xno-dex-file-fallback (Don't fall back to dex files without oat files)
  -Xplugin:<library.so> (Load a runtime plugin, requires -Xexperimental:runtime-plugins)
  -Xexperimental:runtime-plugins(Enable new and experimental agent support)
  -Xexperimental:agents(Enable new and experimental agent support)
"#;

fn parse_size(s: &str) -> Option<usize> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (num_part, unit) = if let Some(last) = s.chars().last() {
        if last.is_alphabetic() {
            (&s[..s.len() - 1], last.to_ascii_lowercase())
        } else {
            (s, 'b')
        }
    } else {
        return None;
    };

    let base: usize = num_part.parse().ok()?;
    match unit {
        'k' => Some(base * 1024),
        'm' => Some(base * 1024 * 1024),
        'g' => Some(base * 1024 * 1024 * 1024),
        'b' => Some(base),
        _ => None,
    }
}

fn load_dex_from_path(path_str: &str, verbose: bool) -> Result<Vec<Arc<DexFile>>, String> {
    let path = Path::new(path_str);
    if !path.exists() {
        return Err(format!("Classpath entry not found: '{}'", path_str));
    }

    let mut result = Vec::new();

    if path.is_file() {
        let data = fs::read(path).map_err(|e| format!("Failed to read '{}': {}", path_str, e))?;
        if data.starts_with(b"PK\x03\x04") {
            let cursor = std::io::Cursor::new(&data);
            let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("Invalid zip archive '{}': {}", path_str, e))?;
            let mut dex_names = Vec::new();
            for i in 0..archive.len() {
                let zip_file = archive.by_index(i).map_err(|e| format!("Zip entry error: {}", e))?;
                let name = zip_file.name().to_string();
                if name.ends_with(".dex") {
                    dex_names.push(name);
                }
            }
            dex_names.sort();
            if dex_names.is_empty() {
                return Err(format!("No .dex files found inside archive '{}'", path_str));
            }
            for name in dex_names {
                let mut zip_file = archive.by_name(&name).map_err(|e| format!("Zip entry error: {}", e))?;
                let mut buf = Vec::new();
                zip_file.read_to_end(&mut buf).map_err(|e| format!("Failed to read '{}' in '{}': {}", name, path_str, e))?;
                let dex = DexFile::parse(&buf)?;
                if verbose {
                    eprintln!("[Loaded {}!/{}]", path.display(), name);
                }
                result.push(Arc::new(dex));
            }
        } else {
            let dex = DexFile::parse(&data)?;
            if verbose {
                eprintln!("[Loaded {}]", path.display());
            }
            result.push(Arc::new(dex));
        }
    } else if path.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| format!("Failed to read directory '{}': {}", path_str, e))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let p = entry.path();
            if p.is_file() && p.extension().map_or(false, |ext| ext.eq_ignore_ascii_case("dex")) {
                let data = fs::read(&p).map_err(|e| format!("Failed to read '{}': {}", p.display(), e))?;
                let dex = DexFile::parse(&data)?;
                if verbose {
                    eprintln!("[Loaded {}]", p.display());
                }
                result.push(Arc::new(dex));
            }
        }
    }

    Ok(result)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() <= 1 {
        eprintln!("{}", HELP_TEXT);
        process::exit(1);
    }

    let mut classpath = String::new();
    let mut bootclasspath = String::new();
    let mut main_class = None;
    let mut program_args = Vec::new();
    let mut show_version = false;
    let mut vm = Vm::new();

    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];

        if arg == "--" {
            i += 1;
            if i < args.len() {
                main_class = Some(args[i].clone());
                for rem in &args[i + 1..] {
                    program_args.push(rem.clone());
                }
            }
            break;
        } else if arg == "-help" || arg == "--help" || arg == "-h" {
            println!("{}", HELP_TEXT);
            return;
        } else if arg == "-version" || arg == "--version" {
            println!("ART version 2.1.0 {}", env::consts::ARCH);
            return;
        } else if arg == "-showversion" {
            show_version = true;
        } else if arg == "-cp" || arg == "-classpath" {
            i += 1;
            if i < args.len() {
                classpath = args[i].clone();
            }
        } else if let Some(bcp) = arg.strip_prefix("-Xbootclasspath:") {
            bootclasspath = bcp.to_string();
        } else if let Some(prop) = arg.strip_prefix("-D") {
            if let Some((k, v)) = prop.split_once('=') {
                vm.properties.insert(k.to_string(), v.to_string());
            } else {
                vm.properties.insert(prop.to_string(), "true".to_string());
            }
        } else if let Some(tags) = arg.strip_prefix("-verbose:") {
            for tag in tags.split(',') {
                match tag {
                    "class" => vm.verbose.class = true,
                    "jni" => vm.verbose.jni = true,
                    "gc" => vm.verbose.gc = true,
                    "jit" => vm.verbose.jit = true,
                    _ => {}
                }
            }
        } else if arg == "-verbose" {
            vm.verbose.class = true;
            vm.verbose.jni = true;
            vm.verbose.gc = true;
            vm.verbose.jit = true;
        } else if let Some(mx) = arg.strip_prefix("-Xmx") {
            if let Some(bytes) = parse_size(mx) {
                vm.max_heap_bytes = bytes;
            }
        } else if let Some(ms) = arg.strip_prefix("-Xms") {
            let _ = parse_size(ms);
        } else if let Some(ss) = arg.strip_prefix("-Xss") {
            if let Some(bytes) = parse_size(ss) {
                vm.max_stack_depth = (bytes / 1024).max(100);
            }
        } else if arg == "-Xint"
            || arg.starts_with("-Xcheck:")
            || arg.starts_with("-XX:")
            || arg.starts_with("-Xgc:")
            || arg.starts_with("-agent")
            || arg == "-ea"
            || arg == "-da"
            || arg == "-esa"
            || arg == "-dsa"
        {
            // Accepted standard options
        } else if !arg.starts_with('-') {
            main_class = Some(arg.clone());
            for rem in &args[i + 1..] {
                program_args.push(rem.clone());
            }
            break;
        } else {
            eprintln!("dalvikvm: unrecognized option '{}'", arg);
            eprintln!("{}", HELP_TEXT);
            process::exit(1);
        }

        i += 1;
    }

    if show_version {
        println!("ART version 2.1.0 {}", env::consts::ARCH);
    }

    let class_name = match main_class {
        Some(name) => name,
        None => {
            if !show_version {
                eprintln!("{}", HELP_TEXT);
                process::exit(1);
            }
            return;
        }
    };

    if classpath.is_empty() {
        classpath = "classes.dex".to_string();
    }
    vm.properties.insert("java.class.path".to_string(), classpath.clone());

    if bootclasspath.is_empty() {
        if let Err(err) = vm.load_default_bootclasspath() {
            eprintln!("dalvikvm: Failed to load default bootclasspath: {}", err);
            process::exit(1);
        }
    } else {
        for entry in split_paths(&bootclasspath) {
            match load_dex_from_path(entry, vm.verbose.class) {
                Ok(dex_list) => {
                    for dex in dex_list {
                        vm.add_dex(dex);
                    }
                }
                Err(err) => {
                    eprintln!("dalvikvm: Bootclasspath error: {}", err);
                    process::exit(1);
                }
            }
        }
    }

    for entry in split_paths(&classpath) {
        match load_dex_from_path(entry, vm.verbose.class) {
            Ok(dex_list) => {
                for dex in dex_list {
                    vm.add_dex(dex);
                }
            }
            Err(err) => {
                eprintln!("dalvikvm: Failed to read classpath entry '{}': {}", entry, err);
                process::exit(1);
            }
        }
    }

    let mut arg_ids = Vec::with_capacity(program_args.len());
    for s in &program_args {
        let id = vm.heap.alloc_string(s);
        arg_ids.push(id);
    }
    let args_arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: "Ljava/lang/String;".to_string(),
        data: ArrayData::Object(arg_ids),
    });

    let target_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
        class_name.clone()
    } else {
        format!("L{};", class_name.replace('.', "/"))
    };

    let mut found_main = None;
    for dex in &vm.dex_files {
        if let Some(def) = dex.find_class(&target_desc) {
            for m in &def.direct_methods {
                if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
                    if name == "main" {
                        if let Some(code) = &m.code {
                            found_main = Some((Arc::clone(dex), proto.clone(), code.clone()));
                            break;
                        }
                    }
                }
            }
        }
        if found_main.is_some() {
            break;
        }
    }

    let (dex, proto, code) = match found_main {
        Some(res) => res,
        None => {
            eprintln!("dalvikvm: Class '{}' does not contain public static void main(String[] args)", class_name);
            process::exit(1);
        }
    };

    let _ = dalvikvm::interp::ensure_class_initialized(&mut vm, &target_desc);
    if let Err(err) = execute_method(
        &mut vm,
        &dex,
        &target_desc,
        "main",
        &proto,
        code,
        &[args_arr_id],
    ) {
        if err.starts_with("Exception in thread \"main\"") {
            eprintln!("{}", err);
        } else {
            eprintln!("Exception in thread \"main\" {}", err);
        }
        vm.print_unimplemented_natives_summary();
        vm.print_profile();
        process::exit(1);
    }

    vm.print_unimplemented_natives_summary();
    vm.print_profile();
}
