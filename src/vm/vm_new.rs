use super::*;

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

impl Vm {
    pub fn new() -> Self {
        let mut props = HashMap::new();
        props.insert("java.vm.name".to_string(), "Dalvik".to_string());
        props.insert("java.vm.version".to_string(), "2.1.0".to_string());
        props.insert("java.vm.vendor".to_string(), "Farhan Ali".to_string());
        props.insert("java.specification.name".to_string(), "Dalvik Virtual Machine Specification".to_string());
        props.insert("java.specification.vendor".to_string(), "Farhan Ali".to_string());
        props.insert("os.name".to_string(), std::env::consts::OS.to_string());
        props.insert("os.arch".to_string(), std::env::consts::ARCH.to_string());
        props.insert("file.separator".to_string(), std::path::MAIN_SEPARATOR.to_string());
        props.insert("line.separator".to_string(), if cfg!(windows) { "\r\n".to_string() } else { "\n".to_string() });
        props.insert("path.separator".to_string(), if cfg!(windows) { ";".to_string() } else { ":".to_string() });
        props.insert("file.encoding".to_string(), "UTF-8".to_string());
        props.insert("java.version".to_string(), "1.8.0".to_string());
        props.insert("java.specification.version".to_string(), "1.8".to_string());
        props.insert("java.vendor".to_string(), "Farhan Ali".to_string());
        props.insert("java.home".to_string(), ".".to_string());
        props.insert("java.io.tmpdir".to_string(), std::env::temp_dir().to_string_lossy().to_string());
        props.insert("user.home".to_string(), std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".to_string()));
        props.insert("user.name".to_string(), std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string()));
        if let Ok(cwd) = std::env::current_dir() {
            props.insert("user.dir".to_string(), cwd.to_string_lossy().to_string());
        }
        let mut heap = Heap::new();
        let mut static_fields: InternalMap<String, InternalMap<String, u64>> = InternalMap::default();
        let mut enum_values: HashMap<String, Vec<ObjectId>> = HashMap::new();
        let mut set_static = |class: &str, field: &str, val: u64| {
            static_fields.entry(class.to_string()).or_default().insert(field.to_string(), val);
        };

        let empty_list_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
            fields: {
                let mut f = InstanceFields { coll: Some(Box::new(CollState { kind: CollKind::List, ..CollState::default() })), ..InstanceFields::default() };
                f.insert(FIELD_UNMODIFIABLE.to_string(), 1);
                f.insert(FIELD_EMPTY.to_string(), 1);

                f
            },
        });

        set_static("Ljava/util/Collections;", "EMPTY_LIST", empty_list_id as u64);

        let empty_set_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
            fields: {
                let mut f = InstanceFields { coll: Some(Box::new(CollState { kind: CollKind::Set, ..CollState::default() })), ..InstanceFields::default() };
                f.insert(FIELD_UNMODIFIABLE.to_string(), 1);
                f.insert(FIELD_EMPTY.to_string(), 1);

                f
            },
        });

        set_static("Ljava/util/Collections;", "EMPTY_SET", empty_set_id as u64);

        let empty_map_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
            fields: {
                let mut f = InstanceFields { coll: Some(Box::new(CollState { kind: CollKind::Map, ..CollState::default() })), ..InstanceFields::default() };
                f.insert(FIELD_UNMODIFIABLE.to_string(), 1);
                f.insert(FIELD_EMPTY.to_string(), 1);

                f
            },
        });

        set_static("Ljava/util/Collections;", "EMPTY_MAP", empty_map_id as u64);

        let out_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/PrintStream;"),
            fields: crate::hash::InternalMap::default().into(),
        });

        let mut err_fields = crate::hash::InternalMap::default();
        err_fields.insert(FIELD_IS_ERR.to_string(), 1);
        let err_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/PrintStream;"),
            fields: err_fields.into(),
        });

        let mut in_fields = crate::hash::InternalMap::default();
        in_fields.insert("stdin".to_string(), 1);
        let in_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/InputStream;"),
            fields: in_fields.into(),
        });

        {
            let cls = &"Ljava/lang/System;";
            set_static(cls, FIELD_OUT, out_id as u64);
            set_static(cls, "err", err_id as u64);
            set_static(cls, FIELD_IN, in_id as u64);
        }

        let mut bool_true_fields = crate::hash::InternalMap::default();
        bool_true_fields.insert(FIELD_VALUE.to_string(), 1);
        let bool_true_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/lang/Boolean;"),
            fields: bool_true_fields.into(),
        });

        let mut bool_false_fields = crate::hash::InternalMap::default();
        bool_false_fields.insert(FIELD_VALUE.to_string(), 0);
        let bool_false_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/lang/Boolean;"),
            fields: bool_false_fields.into(),
        });

        {
            let cls = &"Ljava/lang/Boolean;";
            set_static(cls, "TRUE", bool_true_id as u64);
            set_static(cls, "FALSE", bool_false_id as u64);
        }

        let case_insensitive_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/lang/String$CaseInsensitiveComparator;"),
            fields: crate::hash::InternalMap::default().into(),
        });
        set_static("Ljava/lang/String;", "CASE_INSENSITIVE_ORDER", case_insensitive_id as u64);

        // Well-known JDK enums referenced by real-world dexes but absent from
        // them (on Android these come from the bootclasspath). Ordinal is the
        // declaration order, matching the JDK.
        let jdk_enums: &[(&str, &[&str])] = &[
            ("Ljava/math/RoundingMode;", &["UP", "DOWN", "CEILING", "FLOOR", "HALF_UP", "HALF_DOWN", "HALF_EVEN", "UNNECESSARY"]),
            ("Ljava/nio/ByteOrder;", &["BIG_ENDIAN", "LITTLE_ENDIAN"]),
            ("Ljava/nio/channels/FileChannel$MapMode;", &["READ_ONLY", "READ_WRITE", "PRIVATE"]),
            ("Ljava/nio/file/FileVisitResult;", &["CONTINUE", "TERMINATE", "SKIP_SUBTREE", "SKIP_SIBLINGS"]),
            ("Ljava/nio/file/StandardOpenOption;", &["READ", "WRITE", "APPEND", "TRUNCATE_EXISTING", "CREATE", "CREATE_NEW", "DELETE_ON_CLOSE", "SPARSE", "SYNC", "DSYNC"]),
            ("Ljava/nio/file/StandardCopyOption;", &["REPLACE_EXISTING", "COPY_ATTRIBUTES", "ATOMIC_MOVE"]),
            ("Ljava/nio/file/attribute/PosixFilePermission;", &["OWNER_READ", "OWNER_WRITE", "OWNER_EXECUTE", "GROUP_READ", "GROUP_WRITE", "GROUP_EXECUTE", "OTHERS_READ", "OTHERS_WRITE", "OTHERS_EXECUTE"]),
            ("Ljava/nio/charset/CodingErrorAction;", &["IGNORE", "REPLACE", "REPORT"]),
            ("Ljava/lang/annotation/RetentionPolicy;", &["SOURCE", "CLASS", "RUNTIME"]),
            ("Ljava/lang/annotation/ElementType;", &["TYPE", "FIELD", "METHOD", "PARAMETER", "CONSTRUCTOR", "LOCAL_VARIABLE", "ANNOTATION_TYPE", "PACKAGE", "TYPE_PARAMETER", "TYPE_USE", "MODULE", "RECORD_COMPONENT"]),
            ("Ljava/security/cert/PKIXRevocationChecker$Option;", &["ONLY_END_ENTITY", "PREFER_CRLS", "NO_FALLBACK", "SOFT_FAIL"]),
            ("Ljava/lang/Thread$State;", &["NEW", "RUNNABLE", "BLOCKED", "WAITING", "TIMED_WAITING", "TERMINATED"]),
            ("Ljava/util/concurrent/TimeUnit;", &["NANOSECONDS", "MICROSECONDS", "MILLISECONDS", "SECONDS", "MINUTES", "HOURS", "DAYS"]),
            ("Ljava/time/DayOfWeek;", &["MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY", "SUNDAY"]),
            ("Ljava/time/Month;", &["JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER"]),
            ("Ljava/time/temporal/ChronoUnit;", &["NANOS", "MICROS", "MILLIS", "SECONDS", "MINUTES", "HOURS", "HALF_DAYS", "DAYS", "WEEKS", "MONTHS", "YEARS", "DECADES", "CENTURIES", "MILLENNIA", "ERAS", "FOREVER"]),
            ("Ljava/time/temporal/ChronoField;", &["NANO_OF_SECOND", "NANO_OF_DAY", "MICRO_OF_SECOND", "MICRO_OF_DAY", "MILLI_OF_SECOND", "MILLI_OF_DAY", "SECOND_OF_MINUTE", "SECOND_OF_DAY", "MINUTE_OF_HOUR", "MINUTE_OF_DAY", "HOUR_OF_AMPM", "CLOCK_HOUR_OF_AMPM", "HOUR_OF_DAY", "CLOCK_HOUR_OF_DAY", "AMPM_OF_DAY", "DAY_OF_WEEK", "ALIGNED_DAY_OF_WEEK_IN_MONTH", "ALIGNED_DAY_OF_WEEK_IN_YEAR", "DAY_OF_MONTH", "DAY_OF_YEAR", "EPOCH_DAY", "ALIGNED_WEEK_OF_MONTH", "ALIGNED_WEEK_OF_YEAR", "MONTH_OF_YEAR", "PROLEPTIC_MONTH", "YEAR_OF_ERA", "YEAR", "ERA", "INSTANT_SECONDS", "OFFSET_SECONDS"]),
            ("Ljava/time/format/ResolverStyle;", &["STRICT", "SMART", "LENIENT"]),
            ("Ljava/util/logging/Level;", &["OFF", "SEVERE", "WARNING", "INFO", "CONFIG", "FINE", "FINER", "FINEST", "ALL"]),
            ("Ljava/net/Proxy$Type;", &["DIRECT", "HTTP", "SOCKS"]),
            ("Ljavax/lang/model/SourceVersion;", &["RELEASE_0", "RELEASE_1", "RELEASE_2", "RELEASE_3", "RELEASE_4", "RELEASE_5", "RELEASE_6", "RELEASE_7", "RELEASE_8", "RELEASE_9", "RELEASE_10", "RELEASE_11", "RELEASE_12", "RELEASE_13", "RELEASE_14", "RELEASE_15", "RELEASE_16", "RELEASE_17"]),
        ];

        for (class, names) in jdk_enums {
            let mut ids = Vec::with_capacity(names.len());
            for (ordinal, name) in names.iter().enumerate() {
                let id = heap.alloc_enum(class, name, ordinal as u32);
                set_static(class, name, id as u64);
                ids.push(id);
            }
            enum_values.insert(class.to_string(), ids);
        }

        {
            let direct_id = enum_values.get("Ljava/net/Proxy$Type;").and_then(|ids| ids.first()).copied().unwrap_or(0);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("type".to_string(), direct_id);
            fields.insert("address".to_string(), 0);
            let no_proxy_id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/Proxy;"),
                fields: fields.into(),
            });
            set_static("Ljava/net/Proxy;", "NO_PROXY", no_proxy_id as u64);
        }

        for (field, val) in [("ZERO", 0i8), ("ONE", 1i8), ("TEN", 10i8)] {
            let arr_id = heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![val]),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("bytes".to_string(), arr_id);
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/math/BigInteger;"),
                fields: fields.into(),
            });
            set_static("Ljava/math/BigInteger;", field, id as u64);
        }

        for (field, val) in [("ZERO", 0i8), ("ONE", 1i8), ("TEN", 10i8)] {
            let arr_id = heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![val]),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("unscaled_bytes".to_string(), arr_id);
            fields.insert("scale".to_string(), 0);
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/math/BigDecimal;"),
                fields: fields.into(),
            });
            set_static("Ljava/math/BigDecimal;", field, id as u64);
        }

        let rounding_modes = enum_values.get("Ljava/math/RoundingMode;").cloned().unwrap_or_default();
        for (field, precision, mode_name) in [("DECIMAL32", 7u32, "HALF_EVEN"), ("DECIMAL64", 16, "HALF_EVEN"), ("DECIMAL128", 34, "HALF_EVEN"), ("UNLIMITED", 0, "HALF_UP")] {
            let mode_id = match mode_name {
                "HALF_UP" => rounding_modes.get(4).copied().unwrap_or(0),
                _ => rounding_modes.get(6).copied().unwrap_or(0),
            };

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("precision".to_string(), precision);
            fields.insert("roundingMode".to_string(), mode_id);
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/math/MathContext;"),
                fields: fields.into(),
            });
            set_static("Ljava/math/MathContext;", field, id as u64);
        }

        let sep_id = heap.alloc_string_owned(std::path::MAIN_SEPARATOR.to_string());
        set_static("Ljava/io/File;", "separator", sep_id as u64);
        set_static("Ljava/io/File;", "separatorChar", std::path::MAIN_SEPARATOR as u64);
        let path_sep_char = if cfg!(windows) { ';' } else { ':' };
        set_static("Ljava/io/File;", "pathSeparatorChar", path_sep_char as u64);

        let path_sep_id = heap.alloc_string_owned(path_sep_char.to_string());
        set_static("Ljava/io/File;", "pathSeparator", path_sep_id as u64);
        // java.vm.name is Dalvik (see README), so programs branch to
        // their Android path and read the API level. Report 34 and
        // provide the small android.* surface that path needs.
        set_static("Landroid/os/Build$VERSION;", "SDK_INT", 34);
        let release_id = heap.alloc_string("14");
        set_static("Landroid/os/Build$VERSION;", "RELEASE", release_id as u64);
        let codename_id = heap.alloc_string("REL");
        set_static("Landroid/os/Build$VERSION;", "CODENAME", codename_id as u64);

        for (field, charset) in [("US_ASCII", "US-ASCII"), ("ISO_8859_1", "ISO-8859-1"), ("UTF_8", "UTF-8"), ("UTF_16BE", "UTF-16BE"), ("UTF_16LE", "UTF-16LE"), ("UTF_16", "UTF-16")] {
            let name_id = heap.alloc_string(charset);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(FIELD_NAME.to_string(), name_id);
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/charset/Charset;"),
                fields: fields.into(),
            });
            set_static("Ljava/nio/charset/StandardCharsets;", field, id as u64);
        }

        for (field, language, country) in [
            ("ENGLISH", "en", ""),
            ("FRENCH", "fr", ""),
            ("GERMAN", "de", ""),
            ("ITALIAN", "it", ""),
            ("JAPANESE", "ja", ""),
            ("KOREAN", "ko", ""),
            ("CHINESE", "zh", ""),
            ("SIMPLIFIED_CHINESE", "zh", "CN"),
            ("TRADITIONAL_CHINESE", "zh", "TW"),
            ("FRANCE", "fr", "FR"),
            ("GERMANY", "de", "DE"),
            ("ITALY", "it", "IT"),
            ("JAPAN", "ja", "JP"),
            ("KOREA", "ko", "KR"),
            ("CHINA", "zh", "CN"),
            ("PRC", "zh", "CN"),
            ("TAIWAN", "zh", "TW"),
            ("UK", "en", "GB"),
            ("US", "en", "US"),
            ("CANADA", "en", "CA"),
            ("CANADA_FRENCH", "fr", "CA"),
            ("ROOT", "", ""),
        ] {
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("language".to_string(), heap.alloc_string(language));
            fields.insert("country".to_string(), heap.alloc_string(country));
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Locale;"),
                fields: fields.into(),
            });
            set_static("Ljava/util/Locale;", field, id as u64);
        }

        // java.time constants. Field names match the time natives:
        // date and time components, epoch seconds low/high, offset
        // seconds, formatter kind and resolver ordinal.
        {
            let date = |y: i32, m: u32, d: u32| vec![("year", y as u32), ("month", m), ("day", d)];
            let time = |h: u32, mi: u32, sec: u32, nano: u32| vec![("hour", h), ("minute", mi), ("second", sec), ("nano", nano)];
            let mut max_dt = date(999999999, 12, 31);
            max_dt.extend(time(23, 59, 59, 999999999));
            let mut min_dt = date(-999999999, 1, 1);
            min_dt.extend(time(0, 0, 0, 0));
            let secs = |sec: i64, nano: u32| vec![("seconds_low", sec as u32), ("seconds_high", (sec >> 32) as u32), ("nano", nano)];
            type EnumConstants = Vec<(&'static str, &'static str, Vec<(&'static str, u32)>)>;
            let constants: EnumConstants = vec![
                ("Ljava/time/LocalDate;", "MAX", date(999999999, 12, 31)),
                ("Ljava/time/LocalDate;", "MIN", date(-999999999, 1, 1)),
                ("Ljava/time/LocalDate;", "EPOCH", date(1970, 1, 1)),
                ("Ljava/time/LocalTime;", "MAX", time(23, 59, 59, 999999999)),
                ("Ljava/time/LocalTime;", "MIN", time(0, 0, 0, 0)),
                ("Ljava/time/LocalTime;", "MIDNIGHT", time(0, 0, 0, 0)),
                ("Ljava/time/LocalTime;", "NOON", time(12, 0, 0, 0)),
                ("Ljava/time/LocalDateTime;", "MAX", max_dt),
                ("Ljava/time/LocalDateTime;", "MIN", min_dt),
                ("Ljava/time/Instant;", "MAX", secs(31556889864403199, 999999999)),
                ("Ljava/time/Instant;", "MIN", secs(-31557014167219200, 0)),
                ("Ljava/time/Instant;", "EPOCH", secs(0, 0)),
                ("Ljava/time/Duration;", "ZERO", secs(0, 0)),
                ("Ljava/time/Period;", "ZERO", vec![("years", 0), ("months", 0), ("days", 0)]),
                ("Ljava/time/temporal/WeekFields;", "ISO", vec![("first_dow", 1), ("min_days", 4)]),
                ("Ljava/time/temporal/WeekFields;", "SUNDAY_START", vec![("first_dow", 7), ("min_days", 1)]),
            ];
            for (class, field, fields) in constants {
                let mut map = crate::hash::InternalMap::default();
                for (name, value) in fields {
                    map.insert(name.to_string(), value);
                }

                let id = heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class), fields: map.into() });
                set_static(class, field, id as u64);
            }

            for (field, offset) in [("UTC", 0i32), ("MIN", -64800), ("MAX", 64800)] {
                let mut map = crate::hash::InternalMap::default();
                map.insert("offset".to_string(), offset as u32);
                map.insert("zone_id".to_string(), heap.alloc_string(if offset == 0 { "Z" } else if offset < 0 { "-18:00" } else { "+18:00" }));
                let id = heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/time/ZoneOffset;"), fields: map.into() });
                set_static("Ljava/time/ZoneOffset;", field, id as u64);
            }

            // Formatter kinds match the time natives; ISO formatters
            // resolve STRICT like the JDK, pattern formatters SMART.
            for (field, kind) in [("ISO_LOCAL_DATE", 1u32), ("ISO_LOCAL_TIME", 2), ("ISO_LOCAL_DATE_TIME", 3), ("ISO_INSTANT", 4), ("ISO_OFFSET_DATE_TIME", 5), ("ISO_ZONED_DATE_TIME", 6), ("ISO_DATE", 7), ("ISO_TIME", 8), ("ISO_DATE_TIME", 9), ("BASIC_ISO_DATE", 10), ("ISO_ORDINAL_DATE", 11), ("ISO_WEEK_DATE", 12), ("RFC_1123_DATE_TIME", 13)] {
                let mut map = crate::hash::InternalMap::default();
                map.insert(FIELD_PATTERN.to_string(), heap.alloc_string(""));
                map.insert("resolver".to_string(), 0);
                map.insert("kind".to_string(), kind);
                let id = heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/time/format/DateTimeFormatter;"), fields: map.into() });
                set_static("Ljava/time/format/DateTimeFormatter;", field, id as u64);
            }

            set_static("Ljava/time/Year;", "MAX_VALUE", 999999999);
            set_static("Ljava/time/Year;", "MIN_VALUE", (-999999999i32) as u32 as u64);
        }

        for (class, field, name) in [
            ("Ljava/util/jar/Attributes$Name;", "MANIFEST_VERSION", "Manifest-Version"),
            ("Ljava/util/jar/Attributes$Name;", "SIGNATURE_VERSION", "Signature-Version"),
        ] {
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(FIELD_NAME.to_string(), heap.alloc_string(name));
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class),
                fields: fields.into(),
            });
            set_static(class, field, id as u64);
        }

        for (class, field) in [
            ("Ljava/math/BigInteger;", "ZERO"),
            ("Ljava/security/spec/MGF1ParameterSpec;", "SHA256"),
            ("Ljava/security/spec/MGF1ParameterSpec;", "SHA512"),
            ("Ljava/security/spec/PSSParameterSpec;", "DEFAULT"),
        ] {
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class),
                fields: crate::hash::InternalMap::default().into(),
            });
            set_static(class, field, id as u64);
        }

        let types = [
            ("Boolean", "Z"),
            ("Byte", "B"),
            ("Character", "C"),
            ("Short", "S"),
            ("Integer", "I"),
            ("Long", "J"),
            ("Float", "F"),
            ("Double", "D"),
            ("Void", "V"),
        ];
        for (wrapper, prim) in types {
            let type_id = heap.alloc(DalvikObject::Class(prim.to_string()));
            heap.class_objects.insert(prim.to_string(), type_id);
            set_static(&format!("Ljava/lang/{};", wrapper), "TYPE", type_id as u64);
        }

        set_static("Landroid/util/Log;", "VERBOSE", 2);
        set_static("Landroid/util/Log;", "DEBUG", 3);
        set_static("Landroid/util/Log;", "INFO", 4);
        set_static("Landroid/util/Log;", "WARN", 5);
        set_static("Landroid/util/Log;", "ERROR", 6);
        set_static("Landroid/util/Log;", "ASSERT", 7);

        Self {
            cache_tag: {
                static NEXT_VM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                (NEXT_VM.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32) | 1
            },
            field_epoch: next_field_epoch(),
            dex_files: Vec::new(),
            dex_runtimes: Vec::new(),
            last_dex_runtime: (0, 0),
            heap,
            static_fields,
            static_slots: Vec::new(),
            static_slot_ids: InternalMap::default(),
            static_resolved_slots: InternalMap::default(),
            return_val: 0,
            caught_exception: None,
            stdout_buffer: None,
            max_stack_depth: 1000,
            max_heap_bytes: DEFAULT_MAX_HEAP_BYTES,
            verbose: VerboseFlags::default(),
            properties: props,
            initialized_classes: InternalSet::default(),
            class_initializing: InternalMap::default(),
            class_init_failed: InternalSet::default(),
            initialized_cache: Box::new(std::array::from_fn(|_| None)),
            enum_values,
            parallel_streams: InternalSet::default(),
            active_map_computes: Vec::new(),
            call_stack: Vec::with_capacity(1024),
            has_synchronized_methods: false,
            sync_method_cache: vec![SyncMethodEntry::default(); 1024],
            exec_owner: 0,
            exec_states: InternalMap::default(),
            exception_traces: InternalMap::default(),
            method_cache: InternalMap::default(),
            mega_cache: InternalMap::default(),
            callback_cache: InternalMap::default(),
            callback_slots: vec![None; 1024],
            coll_meta_cache: InternalMap::default(),
            type_compat_cache: std::cell::RefCell::new(InternalMap::default()),
            receiver_belongs_cache: std::cell::RefCell::new(InternalMap::default()),
            open_files: InternalMap::default(),
            interned_strings: InternalMap::default(),
            interned_overflow: InternalMap::default(),
            unimplemented_natives: crate::hash::InternalMap::default(),
            class_field_layouts: InternalMap::default(),
            class_slot_names: InternalMap::default(),
            class_layouts: InternalMap::default(),
            class_instance_field_counts: InternalMap::default(),
            key_override_cache: InternalMap::default(),
            key_override_by_id: Vec::new(),
            dex_receiver_cache: std::cell::RefCell::new(InternalMap::default()),
            zip_dirs: InternalMap::default(),
            zip_entry_cache: InternalMap::default(),
            zip_entry_cache_bytes: 0,
            zip_fallback_cache: InternalMap::default(),
            zip_fallback_cache_bytes: 0,
            profiling: env_flag("DALVIKVM_PROFILE"),
            report_unimplemented: env_flag("DALVIKVM_REPORT_UNIMPLEMENTED"),
            profiler: VmProfiler::default(),
            monitors: InternalMap::default(),
            monitor_waiters: InternalMap::default(),
            wait_sets: InternalMap::default(),
            reentrant_locks: InternalMap::default(),
            condition_states: InternalMap::default(),
            thread_blockers: InternalMap::default(),
            park_permits: InternalMap::default(),
            executor_pools: InternalMap::default(),
            weak_refs: Vec::new(),
            execution_budget: None,
            budget_steps: 0,
            budget_exceeded: false,
            sandbox: None,
            exit_behavior: ExitBehavior::Process,
            requested_exit_code: None,
            pending_oom: false,
            gc_suppress: 0,
            callback_gc_counter: 1024,
            pinned_roots: Vec::new(),
            gc_mark_buf: Vec::new(),
            gc_stack_buf: Vec::new(),
            shutdown_flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}
