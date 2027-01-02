//! One integration-test binary for the root package. Every former
//! tests/*.rs suite is a module here, unchanged in body, so the
//! workspace links the runtime once instead of once per suite.
//! Test names gain the module prefix; the count is unchanged.

#[path = "../common/mod.rs"]
mod common;

mod asec_security;
mod crosssec_security;
mod dex_corpus_fuzz;
mod dexfile_boundary;
mod error_names;
mod esec_locks;
#[cfg(feature = "smali")]
mod facade;
mod interp_security;
mod invoke_handle;
mod ir_builder;
mod ir_structs;
mod math_zip_base64_differential;
mod native_body_differential;
mod native_fixes;
mod native_registration;
mod native_tables;
mod native_test;
mod public_api_safety;
mod reflection_param;
mod remsec_clone;
mod remsec_dispatch;
mod remsec_security;
mod riosec_io;
mod riosec_nio;
mod riosec_util;
mod sandbox;
mod smali_macro;
mod thrsec2_security;
mod unimplemented_native_test;
mod validate_width_pins;
mod vm_test;
mod wide_proto_pins;
mod zip_streaming;
