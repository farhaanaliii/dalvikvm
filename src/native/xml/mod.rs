// XML subsystem: parser core, DOM, javax.xml.parsers, SAX and the
// transformer serializer. One native body serves every XML class;
// registration in src/native.rs routes the XML packages here.

pub mod dom;
pub mod parser;
pub mod sax;
pub mod transform;

pub use parser::{parse_xml_bytes, parse_xml_bytes_partial, parse_xml_text, parse_xml_text_partial, ParseOptions, XmlAttribute, XmlError, XmlEvent};

use crate::native::call::NativeCall;
use crate::native::common::set_field;
use crate::vm::{InstanceFields, Vm};

pub struct DomBuildOptions {
    pub ignoring_comments: bool,
    pub ignoring_element_content_whitespace: bool,
    pub expand_entity_references: bool,
    pub coalescing: bool,
    pub document_uri: Option<String>,
    pub input_encoding: Option<String>,
}

// Allocate the exception object with its Java fields set and leave
// it as the caught exception, so the interpreter reuses this exact
// object (with line, column, code and friends) instead of building
// a bare one from the error string.
pub(crate) fn preset_exception(vm: &mut Vm, class_desc: &str, fields: &[(&str, u32)], message: &str) {
    let id = vm.alloc_instance(class_desc, InstanceFields::default());
    for (name, value) in fields {
        set_field(vm, id, name, *value);
    }

    let message_id = vm.heap.alloc_string(message);
    set_field(vm, id, "detailMessage", message_id);
    vm.caught_exception = Some(id);
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    if ctx.class_name().starts_with("org/w3c/dom/") {
        return dom::invoke(ctx);
    }

    if ctx.class_name().starts_with("javax/xml/transform/") {
        return transform::invoke(ctx);
    }

    sax::invoke(ctx)
}
