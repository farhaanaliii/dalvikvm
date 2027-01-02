use std::path::PathBuf;
use std::process::Command;

fn check(name: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests").join("fixtures");
    let expected = std::fs::read_to_string(dir.join(format!("{name}.expected"))).unwrap();

    // Fixtures that write relative files must not write into the repo
    // root: run every fixture with a private temp dir as cwd.
    let work = std::env::temp_dir().join(format!("dalvikvm-behavior-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dalvikvm")).current_dir(&work).arg("-cp").arg(dir.join(format!("{name}.dex"))).arg(name).output().unwrap();
    let _ = std::fs::remove_dir_all(&work);
    assert!(output.status.success(), "{name} exited with {}", output.status);

    let actual = String::from_utf8(output.stdout).unwrap().replace("\r\n", "\n");
    // FileNotFoundException messages embed the OS error text, which the
    // JDK also takes from the host: Windows says "The system cannot find
    // the file/path specified." where Linux says "No such file or
    // directory". Normalize the Windows wording to the fixture wording.
    let actual = actual.replace("The system cannot find the file specified.", "No such file or directory").replace("The system cannot find the path specified.", "No such file or directory");
    let expected = expected.replace("\r\n", "\n");
    assert_eq!(actual, expected, "{name} output diverged from the JDK");
}

#[test]
fn numbers_behavior() {
    check("NumbersBehavior");
}

#[test]
fn strings_behavior() {
    check("StringsBehavior");
}

#[test]
fn collections_behavior() {
    check("CollectionsBehavior");
}

#[test]
fn misc_behavior() {
    check("MiscBehavior");
}

#[test]
fn array_access_behavior() {
    check("ArrayAccessBehavior");
}

#[test]
fn array_store_behavior() {
    check("ArrayStoreBehavior");
}

#[test]
fn wrappers_behavior() {
    check("WrappersBehavior");
}

#[test]
fn views_behavior() {
    check("ViewsBehavior");
}

#[test]
fn map_wrapper_key_behavior() {
    check("MapWrapperKeyBehavior");
}

#[test]
fn big_math_behavior() {
    check("BigMathBehavior");
}

#[test]
fn big_edge_behavior() {
    check("BigEdgeBehavior");
}

#[test]
fn big_edge2_behavior() {
    check("BigEdge2Behavior");
}

#[test]
fn buffer_math_behavior() {
    check("BufferMathBehavior");
}

#[test]
fn io_behavior() {
    check("IOBehavior");
}

#[test]
fn writer_append_behavior() {
    check("WriterAppendBehavior");
}

#[test]
fn console_behavior() {
    check("ConsoleBehavior");
}

#[test]
fn map_compute_behavior() {
    check("MapComputeBehavior");
}

#[test]
fn identity_resolution_behavior() {
    check("IdentityResolutionBehavior");
}

#[test]
fn zip_stream_behavior() {
    check("ZipStreamBehavior");
}

#[test]
fn io_buffer_behavior() {
    check("IoBufferBehavior");
}

#[test]
fn enum_behavior() {
    check("EnumBehavior");
}

#[test]
fn throwable_behavior() {
    check("ThrowableBehavior");
}

#[test]
fn text_grouping_behavior() {
    check("TextGroupingBehavior");
}

#[test]
fn util_legacy_behavior() {
    check("UtilLegacyBehavior");
}

#[test]
fn stream_primitive_behavior() {
    check("StreamPrimitiveBehavior");
}

#[test]
fn prim_stream_consolidation_behavior() {
    check("PrimStreamConsolidationBehavior");
}

#[test]
fn atomics_consolidation_behavior() {
    check("AtomicsConsolidationBehavior");
}

#[test]
fn arrays_consolidation_behavior() {
    check("ArraysConsolidationBehavior");
}

#[test]
fn regex_matcher_consolidation_behavior() {
    check("RegexMatcherConsolidationBehavior");
}

#[test]
fn zip_consolidation_behavior() {
    check("ZipConsolidationBehavior");
}

#[test]
fn concurrent_behavior() {
    check("ConcurrentBehavior");
}

#[test]
fn security_provider_behavior() {
    check("SecurityProviderBehavior");
}

#[test]
fn override_callback_behavior() {
    check("OverrideCallbackBehavior");
}

#[test]
fn regex_behavior() {
    check("RegexBehavior");
}

#[test]
fn text_behavior() {
    check("TextBehavior");
}

#[test]
fn exceptions_behavior() {
    check("ExceptionsBehavior");
}

#[test]
fn dispatch_behavior() {
    check("DispatchBehavior");
}

#[test]
fn enums_switch_behavior() {
    check("EnumsSwitchBehavior");
}

#[test]
fn reflection_behavior() {
    check("ReflectionBehavior");
}

#[test]
fn crypto_behavior() {
    check("CryptoBehavior");
}

#[test]
fn files_nio_behavior() {
    check("FilesNioBehavior");
}

#[test]
fn nio_behavior() {
    check("NioBehavior");
}

#[test]
fn concurrency_behavior() {
    check("ConcurrencyBehavior");
}

#[test]
fn streams_behavior() {
    check("StreamsBehavior");
}

#[test]
fn known_thread_double() {
    check("KnownThreadDouble");
}

#[test]
fn known_aget_bounds() {
    check("KnownAgetBounds");
}

#[test]
fn known_stream_factories() {
    check("KnownStreamFactories");
}

#[test]
fn known_files_write_iterable() {
    check("KnownFilesWriteIterable");
}

#[test]
fn known_reflection_basics() {
    check("KnownReflectionBasics");
}

#[test]
fn format_float_behavior() {
    check("FormatFloatBehavior");
}

#[test]
fn calendar_weeks_behavior() {
    check("CalendarWeeksBehavior");
}

#[test]
fn sdf_week_behavior() {
    check("SdfWeekBehavior");
}

#[test]
fn array_copy_store_behavior() {
    check("ArrayCopyStoreBehavior");
}

#[test]
fn big_prime_behavior() {
    check("BigPrimeBehavior");
}

#[test]
fn reflect_overload_behavior() {
    check("ReflectOverloadBehavior");
}

#[test]
fn collection_and_field_behavior() {
    check("CollectionAndFieldBehavior");
}

#[test]
fn abstract_collection_add_all_behavior() {
    check("AbstractCollectionAddAllBehavior");
}

#[test]
fn unmodifiable_custom_list_view_behavior() {
    check("UnmodifiableCustomListViewBehavior");
}

#[test]
fn thread_coordination_behavior() {
    check("ThreadCoordinationBehavior");
}

#[test]
fn array_instanceof_behavior() {
    check("ArrayInstanceofBehavior");
}

#[test]
fn garbage_collection_behavior() {
    check("GarbageCollectionBehavior");
}

#[test]
fn tree_set_poll_behavior() {
    check("TreeSetPollBehavior");
}

#[test]
fn weak_reference_behavior() {
    check("WeakReferenceBehavior");
}

#[test]
fn arrays_fill_range_behavior() {
    check("ArraysFillRangeBehavior");
}

#[test]
fn custom_map_behavior() {
    check("CustomMapBehavior");
}

#[test]
fn map_copy_behavior() {
    check("MapCopyBehavior");
}

#[test]
fn boxed_type_behavior() {
    check("BoxedTypeBehavior");
}

#[test]
fn delegate_invoke_behavior() {
    check("DelegateInvokeBehavior");
}

#[test]
fn new_throw_behavior() {
    check("NewThrowBehavior");
}

#[test]
fn concurrent_key_set_behavior() {
    check("ConcurrentKeySetBehavior");
}

#[test]
fn input_stream_read_all_bytes_behavior() {
    check("InputStreamReadAllBytesBehavior");
}

#[test]
fn system_line_separator_behavior() {
    check("SystemLineSeparatorBehavior");
}

#[test]
fn string_join_behavior() {
    check("StringJoinBehavior");
}

#[test]
fn integer_min_max_behavior() {
    check("IntegerMinMaxBehavior");
}

#[test]
fn source_version_behavior() {
    check("SourceVersionBehavior");
}

#[test]
fn map_replace_all_behavior() {
    check("MapReplaceAllBehavior");
}

#[test]
fn collectors_to_collection_behavior() {
    check("CollectorsToCollectionBehavior");
}

#[test]
fn concurrent_skip_list_set_behavior() {
    check("ConcurrentSkipListSetBehavior");
}

#[test]
fn buffer_and_stream_behavior() {
    check("BufferAndStreamBehavior");
}

#[test]
fn charset_behavior() {
    check("CharsetBehavior");
}

#[test]
fn collection_equals_behavior() {
    check("CollectionEqualsBehavior");
}

#[test]
fn collection_key_behavior() {
    check("CollectionKeyBehavior");
}

#[test]
fn concurrent_future_behavior() {
    check("ConcurrentFutureBehavior");
}

#[test]
fn descending_iterator_behavior() {
    check("DescendingIteratorBehavior");
}

#[test]
fn files_path_behavior() {
    check("FilesPathBehavior");
}

#[test]
fn identity_set_from_map_behavior() {
    check("IdentitySetFromMapBehavior");
}

#[test]
fn interface_default_behavior() {
    check("InterfaceDefaultBehavior");
}

#[test]
fn navigable_collections_behavior() {
    check("NavigableCollectionsBehavior");
}

#[test]
fn string_character_behavior() {
    check("StringCharacterBehavior");
}

#[test]
fn iterable_for_each_behavior() {
    check("IterableForEachBehavior");
}

#[test]
fn manifest_attributes_behavior() {
    check("ManifestAttributesBehavior");
}

#[test]
fn dex_collection_delegation_behavior() {
    check("DexCollectionDelegationBehavior");
}

#[test]
fn xml_parse_behavior() {
    check("XmlParseBehavior");
}

#[test]
fn xml_mutation_behavior() {
    check("XmlMutationBehavior");
}

#[test]
fn xml_sax_behavior() {
    check("XmlSaxBehavior");
}

#[test]
fn xml_serialize_behavior() {
    check("XmlSerializeBehavior");
}

#[test]
fn xml_error_behavior() {
    check("XmlErrorBehavior");
}

#[test]
fn xml_factory_behavior() {
    check("XmlFactoryBehavior");
}

#[test]
fn executor_dispatch_behavior() {
    check("ExecutorDispatchBehavior");
}

#[test]
fn executor_pool_behavior() {
    check("ExecutorPoolBehavior");
}

#[test]
fn executor_gate_fix_behavior() {
    check("ExecutorGateFixBehavior");
}

#[test]
fn lock_dispatch_behavior() {
    check("LockDispatchBehavior");
}

#[test]
fn entry_stream_dispatch_behavior() {
    check("EntryStreamDispatchBehavior");
}

#[test]
fn navigable_dispatch_behavior() {
    check("NavigableDispatchBehavior");
}

#[test]
fn comparator_dispatch_behavior() {
    check("ComparatorDispatchBehavior");
}

#[test]
fn collection_map_to_string_behavior() {
    check("CollectionMapToStringBehavior");
}

#[test]
fn map_clear_dispatch_behavior() {
    check("MapClearDispatchBehavior");
}

#[test]
fn inet_address_dispatch_behavior() {
    check("InetAddressDispatchBehavior");
}

#[test]
fn url_connection_dispatch_behavior() {
    check("UrlConnectionDispatchBehavior");
}

#[test]
fn reference_dispatch_behavior() {
    check("ReferenceDispatchBehavior");
}

#[test]
fn security_dispatch_behavior() {
    check("SecurityDispatchBehavior");
}

#[test]
fn no_such_file_dispatch_behavior() {
    check("NoSuchFileDispatchBehavior");
}

#[test]
fn attributes_dispatch_behavior() {
    check("AttributesDispatchBehavior");
}

#[test]
fn net_field_getter_behavior() {
    check("NetFieldGetterBehavior");
}

#[test]
fn reflect_field_getter_behavior() {
    check("ReflectFieldGetterBehavior");
}

#[test]
fn security_field_getter_behavior() {
    check("SecurityFieldGetterBehavior");
}

#[test]
fn lang_field_getter_behavior() {
    check("LangFieldGetterBehavior");
}

#[test]
fn io_field_getter_behavior() {
    check("IoFieldGetterBehavior");
}

#[test]
fn math_field_getter_behavior() {
    check("MathFieldGetterBehavior");
}

#[test]
fn util_field_access_behavior() {
    check("UtilFieldAccessBehavior");
}

#[test]
fn sub_list_view_behavior() {
    check("SubListViewBehavior");
}

#[test]
fn throwable_message_behavior() {
    check("ThrowableMessageBehavior");
}

#[test]
fn arrays_range_behavior() {
    check("ArraysRangeBehavior");
}

#[test]
fn enum_declaring_behavior() {
    check("EnumDeclaringBehavior");
}

#[test]
fn class_name_method_behavior() {
    check("ClassNameMethodBehavior");
}

#[test]
fn file_not_found_behavior() {
    check("FileNotFoundBehavior");
}

#[test]
fn hash_set_dedupe_behavior() {
    check("HashSetDedupeBehavior");
}

#[test]
fn dates_behavior() {
    check("DatesBehavior");
}

#[test]
fn regex_spliterator_behavior() {
    check("RegexSpliteratorBehavior");
}

#[test]
fn generic_reflect_behavior() {
    check("GenericReflectBehavior");
}

#[test]
fn atomic_unsafe_behavior() {
    check("AtomicUnsafeBehavior");
}

#[test]
fn calendar_reflect_behavior() {
    check("CalendarReflectBehavior");
}

#[test]
fn reflect_calendar_map_behavior() {
    check("ReflectCalendarMapBehavior");
}

#[test]
fn park_permit_behavior() {
    check("ParkPermitBehavior");
}
