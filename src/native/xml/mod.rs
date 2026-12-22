// XML subsystem: parser core, DOM, javax.xml.parsers, SAX and the
// transformer serializer. One native body serves every XML class;
// registration in src/native.rs routes the XML packages here.

pub mod dom;
pub mod parser;
pub mod sax;
pub mod transform;

pub use parser::{parse_xml_bytes, parse_xml_bytes_partial, parse_xml_text, parse_xml_text_partial, ParseOptions, XmlAttribute, XmlError, XmlEvent};

use crate::native::call::NativeCall;
use crate::native::common::{set_field, string_arg};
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


// Shared result and argument helpers for the XML package bodies.
pub(crate) type NativeResult = Option<Result<Option<u64>, String>>;

pub(crate) fn ret_id(id: u32) -> NativeResult {
    Some(Ok(Some(id as u64)))
}

pub(crate) fn ret_bool(value: bool) -> NativeResult {
    Some(Ok(Some(u64::from(value))))
}

pub(crate) fn ret_int(value: i32) -> NativeResult {
    Some(Ok(Some(value as u32 as u64)))
}

pub(crate) fn ret_string(vm: &mut Vm, value: Option<String>) -> NativeResult {
    match value {
        Some(text) => {
            let id = vm.heap.alloc_string(&text);
            Some(Ok(Some(id as u64)))
        }
        None => Some(Ok(Some(0))),
    }
}

pub(crate) fn arg(args: &[u32], index: usize) -> u32 {
    args.get(index).copied().unwrap_or(0)
}

pub(crate) fn arg_string(vm: &Vm, args: &[u32], index: usize) -> Option<String> {
    if arg(args, index) == 0 {
        None
    } else {
        Some(string_arg(vm, arg(args, index)))
    }
}

pub(crate) fn alloc(vm: &mut Vm, class: &str) -> u32 {
    vm.alloc_instance(&format!("L{};", class), InstanceFields::default())
}

const EXCEPTION_CLASSES: &[&str] = &[
    "org/xml/sax/SAXException",
    "org/xml/sax/SAXParseException",
    "org/xml/sax/SAXNotRecognizedException",
    "org/xml/sax/SAXNotSupportedException",
    "javax/xml/parsers/ParserConfigurationException",
    "javax/xml/parsers/FactoryConfigurationError",
    "javax/xml/transform/TransformerException",
    "javax/xml/transform/TransformerConfigurationException",
    "org/w3c/dom/DOMException",
];

// Throwable message access for the XML exception classes. The dex
// method reference names the XML subclass, so the java.lang body
// never sees these calls; without this arm getMessage fell through
// to the unimplemented null return and masked the real failure.
fn invoke_exception_message(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    if !EXCEPTION_CLASSES.contains(&ctx.class_name()) {
        return None;
    }

    let this = ctx.this();
    let message = dom::string_field(ctx.vm, this, "detailMessage");

    match ctx.method {
        "getMessage" | "getLocalizedMessage" => {
            let id = message.map(|text| ctx.vm.heap.alloc_string(&text)).unwrap_or(0);
            Some(Ok(Some(id as u64)))
        }
        "toString" => {
            let class = dom::class_of(ctx.vm, this).replace('/', ".");
            let text = if class == "org.xml.sax.SAXParseException" {
                let system = dom::string_field(ctx.vm, this, "xmlSystemId").unwrap_or_default();
                let line = crate::native::common::field_u32(ctx.vm, this, "xmlLine") as i32;
                let column = crate::native::common::field_u32(ctx.vm, this, "xmlColumn") as i32;
                format!("{}; systemId: {}; lineNumber: {}; columnNumber: {}; {}", class, system, line, column, message.unwrap_or_default())
            } else {
                let base = match message {
                    Some(text) => format!("{}: {}", class, text),
                    None => class.clone(),
                };

                // SAXException.toString appends the wrapped exception
                // on its own line when one is present.
                let wrapped = crate::native::common::field_u32(ctx.vm, this, "xmlException");
                if wrapped != 0 && class.starts_with("org.xml.sax.") {
                    let wrapped_class = dom::class_of(ctx.vm, wrapped).replace('/', ".");
                    let wrapped_text = match dom::string_field(ctx.vm, wrapped, "detailMessage") {
                        Some(text) => format!("{}: {}", wrapped_class, text),
                        None => wrapped_class,
                    };
                    format!("{}\n{}", base, wrapped_text)
                } else {
                    base
                }
            };
            let id = ctx.vm.heap.alloc_string(&text);
            Some(Ok(Some(id as u64)))
        }
        _ => None,
    }
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    if let Some(result) = invoke_exception_message(ctx) {
        return Some(result);
    }

    if ctx.class_name().starts_with("org/w3c/dom/") {
        return dom::invoke(ctx);
    }

    if ctx.class_name().starts_with("javax/xml/transform/") {
        return transform::invoke(ctx);
    }

    sax::invoke(ctx)
}
