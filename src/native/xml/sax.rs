// javax.xml.parsers and org.xml.sax on the parser core. External
// entities and external DTD subsets are never fetched from the
// network or filesystem: an EntityResolver may supply content, and
// without one external entities are skipped and reported through
// skippedEntity, exactly the secure-processing posture.

use crate::interp::{invoke_instance_method_sig, is_instance_of};
use crate::native::call::NativeCall;
use crate::native::common::{field_u32, get_file_path, set_field, string_arg};
use crate::vm::{intern_class_name, ArrayData, DalvikObject, InstanceFields, Vm};

use super::dom::{build_document, class_of, new_document, set_string_field, string_field};
use super::parser::{decode_with_encoding, parse_xml_bytes_partial, parse_xml_text, parse_xml_text_partial, ParseOptions, XmlAttribute, XmlError, XmlEvent};
use super::{preset_exception, DomBuildOptions};

const F_PUBLIC: &str = "xmlPublicId";
const F_SYSTEM: &str = "xmlSystemId";
const F_LINE: &str = "xmlLine";
const F_COLUMN: &str = "xmlColumn";
const F_BYTE_STREAM: &str = "xmlByteStream";
const F_CHAR_STREAM: &str = "xmlCharStream";
const F_ENCODING: &str = "xmlEncoding";
const F_EXCEPTION: &str = "xmlException";
const F_NS_AWARE: &str = "xmlCfgNamespaceAware";
const F_VALIDATING: &str = "xmlCfgValidating";
const F_IGNORING_COMMENTS: &str = "xmlCfgIgnoringComments";
const F_IGNORING_WS: &str = "xmlCfgIgnoringWhitespace";
const F_EXPAND_ENTITIES: &str = "xmlCfgExpandEntities";
const F_COALESCING: &str = "xmlCfgCoalescing";
const F_XINCLUDE: &str = "xmlCfgXIncludeAware";
const F_ENTITY_RESOLVER: &str = "xmlEntityResolver";
const F_ERROR_HANDLER: &str = "xmlErrorHandler";
const F_CONTENT_HANDLER: &str = "xmlContentHandler";
const F_DTD_HANDLER: &str = "xmlDtdHandler";
const F_LEXICAL_HANDLER: &str = "xmlLexicalHandler";
const F_DECL_HANDLER: &str = "xmlDeclHandler";
const F_PARENT_READER: &str = "xmlParentReader";
const F_READER: &str = "xmlReader";
const F_ATTR_COUNT: &str = "xmlAttrCount";

type NativeResult = Option<Result<Option<u64>, String>>;

fn ret_id(id: u32) -> NativeResult {
    Some(Ok(Some(id as u64)))
}

fn ret_bool(value: bool) -> NativeResult {
    Some(Ok(Some(u64::from(value))))
}

fn ret_int(value: i32) -> NativeResult {
    Some(Ok(Some(value as u32 as u64)))
}

fn ret_string(vm: &mut Vm, value: Option<String>) -> NativeResult {
    match value {
        Some(text) => {
            let id = vm.heap.alloc_string(&text);
            Some(Ok(Some(id as u64)))
        }
        None => Some(Ok(Some(0))),
    }
}

fn arg(args: &[u32], index: usize) -> u32 {
    args.get(index).copied().unwrap_or(0)
}

fn arg_string(vm: &Vm, args: &[u32], index: usize) -> Option<String> {
    if arg(args, index) == 0 {
        None
    } else {
        Some(string_arg(vm, arg(args, index)))
    }
}

fn alloc(vm: &mut Vm, class: &str) -> u32 {
    vm.alloc_instance(&format!("L{};", class), InstanceFields::default())
}

pub(crate) fn sax_parse_exception(vm: &mut Vm, error: &XmlError, public_id: Option<&str>, system_id: Option<&str>) -> String {
    let public = public_id.map(|s| vm.heap.alloc_string(s)).unwrap_or(0);
    let system = system_id.map(|s| vm.heap.alloc_string(s)).unwrap_or(0);
    preset_exception(
        vm,
        "Lorg/xml/sax/SAXParseException;",
        &[(F_PUBLIC, public), (F_SYSTEM, system), (F_LINE, error.line as u32), (F_COLUMN, error.column as u32)],
        &error.message,
    );
    format!("org.xml.sax.SAXParseException: {}", error.message)
}

fn sax_exception(vm: &mut Vm, message: &str) -> String {
    preset_exception(vm, "Lorg/xml/sax/SAXException;", &[], message);
    format!("org.xml.sax.SAXException: {}", message)
}

fn parser_configuration_exception(vm: &mut Vm, message: &str) -> String {
    preset_exception(vm, "Ljavax/xml/parsers/ParserConfigurationException;", &[], message);
    format!("javax.xml.parsers.ParserConfigurationException: {}", message)
}

fn io_exception(message: String) -> String {
    format!("java.io.IOException: {}", message)
}

pub(crate) fn read_input_stream(vm: &mut Vm, stream: u32) -> Result<Vec<u8>, String> {
    if stream == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let buffer = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("B"),
        data: ArrayData::Byte(vec![0; 8192]),
    });

    let mut out = Vec::new();
    loop {
        let read = invoke_instance_method_sig(vm, stream, "read", &[buffer, 0, 8192], Some("([BII)I"))? as u32 as i32;
        if read < 0 {
            break;
        }

        if read == 0 {
            let single = invoke_instance_method_sig(vm, stream, "read", &[], Some("()I"))? as u32 as i32;
            if single < 0 {
                break;
            }

            out.push(single as u8);
            continue;
        }

        match vm.heap.get(buffer) {
            Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                out.extend(bytes[..read as usize].iter().map(|&b| b as u8));
            }
            _ => return Err(io_exception("stream read corrupted its buffer".to_string())),
        }
    }

    Ok(out)
}

pub(crate) fn read_reader(vm: &mut Vm, reader: u32) -> Result<String, String> {
    if reader == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let buffer = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("C"),
        data: ArrayData::Char(vec![0; 8192]),
    });

    let mut units: Vec<u16> = Vec::new();
    loop {
        let read = invoke_instance_method_sig(vm, reader, "read", &[buffer, 0, 8192], Some("([CII)I"))? as u32 as i32;
        if read < 0 {
            break;
        }

        if read == 0 {
            let single = invoke_instance_method_sig(vm, reader, "read", &[], Some("()I"))? as u32 as i32;
            if single < 0 {
                break;
            }

            units.push(single as u16);
            continue;
        }

        match vm.heap.get(buffer) {
            Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                units.extend_from_slice(&chars[..read as usize]);
            }
            _ => return Err(io_exception("reader read corrupted its buffer".to_string())),
        }
    }

    Ok(String::from_utf16_lossy(&units))
}

pub(crate) struct SourceData {
    pub text: Option<String>,
    pub bytes: Option<Vec<u8>>,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
    pub encoding: Option<String>,
}

pub(crate) fn read_system_id(system_id: &str) -> Result<Vec<u8>, String> {
    let path = if let Some(rest) = system_id.strip_prefix("file:") {
        let rest = rest.strip_prefix("//").unwrap_or(rest);
        if rest.starts_with('/') || !rest.contains('/') {
            rest.to_string()
        } else {
            // file://host/path: only the local path is readable.
            match rest.find('/') {
                Some(index) => rest[index..].to_string(),
                None => rest.to_string(),
            }
        }
    } else if system_id.contains("://") {
        return Err(io_exception(format!("external resource '{}' is not fetched", system_id)));
    } else {
        system_id.to_string()
    };

    std::fs::read(&path).map_err(|e| io_exception(format!("{} ({})", path, e)))
}

pub(crate) fn source_from_input_source(vm: &mut Vm, source: u32) -> Result<SourceData, String> {
    if source == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let public_id = string_field(vm, source, F_PUBLIC);
    let system_id = string_field(vm, source, F_SYSTEM);
    let encoding = string_field(vm, source, F_ENCODING);
    let char_stream = field_u32(vm, source, F_CHAR_STREAM);
    let byte_stream = field_u32(vm, source, F_BYTE_STREAM);

    if char_stream != 0 {
        return Ok(SourceData { text: Some(read_reader(vm, char_stream)?), bytes: None, public_id, system_id, encoding });
    }

    if byte_stream != 0 {
        return Ok(SourceData { text: None, bytes: Some(read_input_stream(vm, byte_stream)?), public_id, system_id, encoding });
    }

    match &system_id {
        Some(system_id) => Ok(SourceData {
            text: None,
            bytes: Some(read_system_id(system_id)?),
            public_id,
            system_id: Some(system_id.clone()),
            encoding,
        }),
        None => Err(sax_exception(vm, "InputSource has no stream or system identifier")),
    }
}

fn parse_source_partial(
    source: &SourceData,
    options: ParseOptions,
) -> (Vec<XmlEvent>, Option<XmlError>, Option<String>) {
    if let Some(text) = &source.text {
        let (events, error) = parse_xml_text_partial(text, options);
        return (events, error, source.encoding.clone());
    }

    let bytes = source.bytes.as_deref().unwrap_or(&[]);
    if let Some(encoding) = &source.encoding {
        return match decode_with_encoding(bytes, encoding) {
            Ok(text) => {
                let (events, error) = parse_xml_text_partial(&text, options);
                (events, error, Some(encoding.clone()))
            }
            Err(error) => (Vec::new(), Some(error), Some(encoding.clone())),
        };
    }

    parse_xml_bytes_partial(bytes, options)
}

fn report_fatal(vm: &mut Vm, error_handler: u32, error: &XmlError, public_id: Option<&str>, system_id: Option<&str>) -> String {
    if let Some(encoding) = error.message.strip_prefix("unsupported XML encoding ") {
        return format!("java.io.UnsupportedEncodingException: {}", encoding.trim_matches('\''));
    }

    let message = sax_parse_exception(vm, error, public_id, system_id);
    let exception_id = vm.caught_exception.unwrap_or(0);

    if error_handler != 0 && exception_id != 0 {
        // The handler sees the same exception object; whatever it
        // does, the parse still fails with that exception.
        let _ = invoke_instance_method_sig(
            vm,
            error_handler,
            "fatalError",
            &[exception_id],
            Some("(Lorg/xml/sax/SAXParseException;)V"),
        );
        vm.caught_exception = Some(exception_id);
    } else {
        eprintln!("[Fatal Error] {}:{}:{}: {}", system_id.unwrap_or(""), error.line, error.column, error.message);
    }

    message
}

pub(crate) fn new_attributes(vm: &mut Vm, class: &str, attributes: &[XmlAttribute], namespace_aware: bool) -> u32 {
    let id = alloc(vm, class);
    set_attributes_data(vm, id, attributes, namespace_aware);
    id
}

fn set_attributes_data(vm: &mut Vm, id: u32, attributes: &[XmlAttribute], namespace_aware: bool) {
    set_field(vm, id, F_ATTR_COUNT, attributes.len() as u32);

    for (index, attr) in attributes.iter().enumerate() {
        let (uri, local) = if namespace_aware {
            (attr.namespace_uri.clone().unwrap_or_default(), attr.local_name.clone().unwrap_or_default())
        } else {
            (String::new(), String::new())
        };
        set_string_field(vm, id, &format!("xmlAttr{}Uri", index), Some(&uri));
        set_string_field(vm, id, &format!("xmlAttr{}Local", index), Some(&local));
        set_string_field(vm, id, &format!("xmlAttr{}Qname", index), Some(&attr.qname));
        set_string_field(vm, id, &format!("xmlAttr{}Type", index), Some(&attr.attr_type));
        set_string_field(vm, id, &format!("xmlAttr{}Value", index), Some(&attr.value));
        set_field(vm, id, &format!("xmlAttr{}Specified", index), u32::from(attr.specified));
    }
}

fn attributes_data(vm: &Vm, id: u32) -> Vec<XmlAttribute> {
    let count = field_u32(vm, id, F_ATTR_COUNT) as usize;
    (0..count).map(|index| {
        let qname = string_field(vm, id, &format!("xmlAttr{}Qname", index)).unwrap_or_default();
        let (prefix, _) = super::parser::split_qname(&qname);
        XmlAttribute {
            qname,
            prefix,
            local_name: string_field(vm, id, &format!("xmlAttr{}Local", index)),
            namespace_uri: string_field(vm, id, &format!("xmlAttr{}Uri", index)),
            value: string_field(vm, id, &format!("xmlAttr{}Value", index)).unwrap_or_default(),
            specified: field_u32(vm, id, &format!("xmlAttr{}Specified", index)) != 0,
            is_id: false,
            attr_type: string_field(vm, id, &format!("xmlAttr{}Type", index)).unwrap_or_else(|| "CDATA".to_string()),
        }
    }).collect()
}

fn invoke_attributes(ctx: &mut NativeCall, this: u32, method: &str) -> NativeResult {
    let args: Vec<u32> = ctx.args.to_vec();
    let sig = ctx.sig.map(|s| s.to_string());
    let vm = &mut *ctx.vm;
    let count = field_u32(vm, this, F_ATTR_COUNT) as usize;

    let index_of_qname = |vm: &Vm, qname: &str| -> Option<usize> {
        (0..count).find(|&i| string_field(vm, this, &format!("xmlAttr{}Qname", i)).as_deref() == Some(qname))
    };
    let index_of_ns = |vm: &Vm, uri: &str, local: &str| -> Option<usize> {
        (0..count).find(|&i| {
            string_field(vm, this, &format!("xmlAttr{}Uri", i)).as_deref() == Some(uri)
                && string_field(vm, this, &format!("xmlAttr{}Local", i)).as_deref() == Some(local)
        })
    };

    match method {
        "getLength" => ret_int(count as i32),
        "getURI" | "getLocalName" | "getQName" | "getType" | "getValue" if args.len() == 2 => {
            let index = arg(&args, 1) as i32;
            if index < 0 || index as usize >= count {
                return ret_string(vm, None);
            }

            let field = match method {
                "getURI" => "Uri",
                "getLocalName" => "Local",
                "getQName" => "Qname",
                "getType" => "Type",
                _ => "Value",
            };
            ret_string(vm, string_field(vm, this, &format!("xmlAttr{}{}", index, field)))
        }
        "getIndex" if args.len() == 2 => {
            let qname = arg_string(vm, &args, 1).unwrap_or_default();
            ret_int(index_of_qname(vm, &qname).map(|i| i as i32).unwrap_or(-1))
        }
        "getIndex" => {
            let uri = arg_string(vm, &args, 1).unwrap_or_default();
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            ret_int(index_of_ns(vm, &uri, &local).map(|i| i as i32).unwrap_or(-1))
        }
        "getType" if args.len() == 2 => {
            let qname = arg_string(vm, &args, 1).unwrap_or_default();
            match index_of_qname(vm, &qname) {
                Some(index) => ret_string(vm, string_field(vm, this, &format!("xmlAttr{}Type", index))),
                None => ret_string(vm, None),
            }
        }
        "getType" => {
            let uri = arg_string(vm, &args, 1).unwrap_or_default();
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            match index_of_ns(vm, &uri, &local) {
                Some(index) => ret_string(vm, string_field(vm, this, &format!("xmlAttr{}Type", index))),
                None => ret_string(vm, None),
            }
        }
        "getValue" if args.len() == 2 => {
            let qname = arg_string(vm, &args, 1).unwrap_or_default();
            match index_of_qname(vm, &qname) {
                Some(index) => ret_string(vm, string_field(vm, this, &format!("xmlAttr{}Value", index))),
                None => ret_string(vm, None),
            }
        }
        "getValue" => {
            let uri = arg_string(vm, &args, 1).unwrap_or_default();
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            match index_of_ns(vm, &uri, &local) {
                Some(index) => ret_string(vm, string_field(vm, this, &format!("xmlAttr{}Value", index))),
                None => ret_string(vm, None),
            }
        }
        "isSpecified" => {
            let index = if args.len() == 2 && sig.as_deref() == Some("(I)Z") {
                arg(&args, 1) as i32
            } else if args.len() == 2 {
                let qname = arg_string(vm, &args, 1).unwrap_or_default();
                index_of_qname(vm, &qname).map(|i| i as i32).unwrap_or(-1)
            } else {
                let uri = arg_string(vm, &args, 1).unwrap_or_default();
                let local = arg_string(vm, &args, 2).unwrap_or_default();
                index_of_ns(vm, &uri, &local).map(|i| i as i32).unwrap_or(-1)
            };

            ret_bool(index >= 0 && field_u32(vm, this, &format!("xmlAttr{}Specified", index)) != 0)
        }
        "isDeclared" => ret_bool(false),
        "<init>" => {
            if args.len() >= 2 && arg(&args, 1) != 0 {
                let data = attributes_data(vm, arg(&args, 1));
                set_attributes_data(vm, this, &data, true);
            } else {
                set_field(vm, this, F_ATTR_COUNT, 0);
            }

            Some(Ok(None))
        }
        "clear" => {
            set_field(vm, this, F_ATTR_COUNT, 0);
            Some(Ok(None))
        }
        "setAttributes" => {
            let data = attributes_data(vm, arg(&args, 1));
            set_attributes_data(vm, this, &data, true);
            Some(Ok(None))
        }
        "addAttribute" => {
            let mut data = attributes_data(vm, this);
            let qname = arg_string(vm, &args, 3).unwrap_or_default();
            let (prefix, _) = super::parser::split_qname(&qname);
            data.push(XmlAttribute {
                qname,
                prefix,
                local_name: arg_string(vm, &args, 2),
                namespace_uri: arg_string(vm, &args, 1),
                value: arg_string(vm, &args, 5).unwrap_or_default(),
                specified: true,
                is_id: false,
                attr_type: arg_string(vm, &args, 4).unwrap_or_else(|| "CDATA".to_string()),
            });
            set_attributes_data(vm, this, &data, true);
            Some(Ok(None))
        }
        "setAttribute" => {
            let index = arg(&args, 1) as usize;
            let mut data = attributes_data(vm, this);
            if index >= data.len() {
                return Some(Err("java.lang.ArrayIndexOutOfBoundsException".to_string()));
            }

            let qname = arg_string(vm, &args, 4).unwrap_or_default();
            let (prefix, _) = super::parser::split_qname(&qname);
            data[index] = XmlAttribute {
                qname,
                prefix,
                local_name: arg_string(vm, &args, 3),
                namespace_uri: arg_string(vm, &args, 2),
                value: arg_string(vm, &args, 6).unwrap_or_default(),
                specified: true,
                is_id: false,
                attr_type: arg_string(vm, &args, 5).unwrap_or_else(|| "CDATA".to_string()),
            };
            set_attributes_data(vm, this, &data, true);
            Some(Ok(None))
        }
        "removeAttribute" => {
            let index = arg(&args, 1) as usize;
            let mut data = attributes_data(vm, this);
            if index >= data.len() {
                return Some(Err("java.lang.ArrayIndexOutOfBoundsException".to_string()));
            }

            data.remove(index);
            set_attributes_data(vm, this, &data, true);
            Some(Ok(None))
        }
        "setURI" | "setLocalName" | "setQName" | "setType" | "setValue" => {
            let index = arg(&args, 1) as usize;
            if index >= count {
                return Some(Err("java.lang.ArrayIndexOutOfBoundsException".to_string()));
            }

            let field = match method {
                "setURI" => "Uri",
                "setLocalName" => "Local",
                "setQName" => "Qname",
                "setType" => "Type",
                _ => "Value",
            };
            let value = arg_string(vm, &args, 2);
            set_string_field(vm, this, &format!("xmlAttr{}{}", index, field), value.as_deref());
            Some(Ok(None))
        }
        _ => None,
    }
}

const KNOWN_FEATURES: &[&str] = &[
    "namespaces",
    "namespace-prefixes",
    "validation",
    "external-general-entities",
    "external-parameter-entities",
    "is-standalone",
    "lexical-handler/parameter-entities",
    "unicode-normalization-checking",
    "xmlns-uris",
    "resolve-dtd-uris",
    "string-interning",
    "use-entity-resolver2",
    "use-locator2",
    "use-attributes2",
    "disallow-doctype-decl",
    "load-external-dtd",
];

fn feature_key(name: &str) -> Option<String> {
    let short = name.strip_prefix("http://xml.org/sax/features/")
        .or_else(|| name.strip_prefix("http://apache.org/xml/features/"))
        .map(|rest| rest.strip_prefix("nonvalidating/").unwrap_or(rest))
        .unwrap_or(name);
    if KNOWN_FEATURES.contains(&short) {
        Some(short.to_string())
    } else {
        None
    }
}

fn get_feature(vm: &Vm, owner: u32, name: &str) -> Option<bool> {
    let key = feature_key(name)?;
    if key == "namespaces" {
        return Some(field_u32(vm, owner, F_NS_AWARE) != 0);
    }

    if key == "validation" {
        return Some(field_u32(vm, owner, F_VALIDATING) != 0);
    }

    if field_u32(vm, owner, &format!("xmlFeatureSet:{}", key)) != 0 {
        return Some(field_u32(vm, owner, &format!("xmlFeature:{}", key)) != 0);
    }

    Some(matches!(key.as_str(), "resolve-dtd-uris" | "string-interning" | "external-general-entities" | "external-parameter-entities" | "load-external-dtd"))
}

fn set_feature(vm: &mut Vm, owner: u32, name: &str, value: bool) -> Result<(), String> {
    let Some(key) = feature_key(name) else {
        preset_exception(vm, "Lorg/xml/sax/SAXNotRecognizedException;", &[], &format!("Feature '{}' is not recognized.", name));
        return Err(format!("org.xml.sax.SAXNotRecognizedException: Feature '{}' is not recognized.", name));
    };

    match key.as_str() {
        "namespaces" => set_field(vm, owner, F_NS_AWARE, u32::from(value)),
        "validation" => set_field(vm, owner, F_VALIDATING, u32::from(value)),
        "is-standalone" => {
            preset_exception(vm, "Lorg/xml/sax/SAXNotSupportedException;", &[], "Feature 'is-standalone' is read-only.");
            return Err("org.xml.sax.SAXNotSupportedException: Feature 'is-standalone' is read-only.".to_string());
        }
        _ => {
            set_field(vm, owner, &format!("xmlFeatureSet:{}", key), 1);
            set_field(vm, owner, &format!("xmlFeature:{}", key), u32::from(value));
        }
    }

    Ok(())
}

fn property_key(name: &str) -> Option<&'static str> {
    match name {
        "http://xml.org/sax/properties/lexical-handler" => Some("lexical-handler"),
        "http://xml.org/sax/properties/declaration-handler" => Some("declaration-handler"),
        "http://xml.org/sax/properties/document-xml-version" => Some("document-xml-version"),
        "http://xml.org/sax/properties/xml-string" => Some("xml-string"),
        "http://xml.org/sax/properties/dom-node" => Some("dom-node"),
        _ => None,
    }
}

fn call_handler(vm: &mut Vm, handler: u32, method: &str, args: &[u32], sig: &str) -> Result<(), String> {
    if handler == 0 {
        return Ok(());
    }

    invoke_instance_method_sig(vm, handler, method, args, Some(sig))?;
    Ok(())
}

fn char_array(vm: &mut Vm, text: &str) -> (u32, u32) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let length = units.len() as u32;
    let id = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("C"),
        data: ArrayData::Char(units),
    });
    (id, length)
}

fn string_id(vm: &mut Vm, value: Option<&str>) -> u32 {
    value.map(|text| vm.heap.alloc_string(text)).unwrap_or(0)
}

fn resolve_external_entity(vm: &mut Vm, resolver: u32, public_id: Option<&str>, system_id: Option<&str>, name: &str) -> Result<Option<SourceData>, String> {
    if resolver == 0 {
        return Ok(None);
    }

    let public = string_id(vm, public_id);
    let system = string_id(vm, system_id);
    let name_id = string_id(vm, Some(name));

    // EntityResolver2 resolvers get the four-argument call, like
    // the JDK; plain EntityResolver implementations only have the
    // two-argument method. Decide by type, not by catching a
    // missing-method error: the four-argument default on a plain
    // resolver is not an implemented native.
    let result = if is_instance_of(vm, resolver, "Lorg/xml/sax/ext/EntityResolver2;") {
        invoke_instance_method_sig(
            vm,
            resolver,
            "resolveEntity",
            &[name_id, public, 0, system],
            Some("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Lorg/xml/sax/InputSource;"),
        )? as u32
    } else {
        invoke_instance_method_sig(
            vm,
            resolver,
            "resolveEntity",
            &[public, system],
            Some("(Ljava/lang/String;Ljava/lang/String;)Lorg/xml/sax/InputSource;"),
        )? as u32
    };

    if result == 0 {
        return Ok(None);
    }

    Ok(Some(source_from_input_source(vm, result)?))
}

fn fragment_events(source: &SourceData, options: ParseOptions) -> Result<Vec<XmlEvent>, XmlError> {
    let text = match &source.text {
        Some(text) => text.clone(),
        None => {
            let bytes = source.bytes.as_deref().unwrap_or(&[]);
            if let Some(encoding) = &source.encoding {
                decode_with_encoding(bytes, encoding)?
            } else {
                super::parser::decode_xml_bytes(bytes)?.0
            }
        }
    };

    if text.trim().is_empty() {
        return Ok(Vec::new());
    }

    let wrapped = format!("<xml-fragment-wrapper>{}</xml-fragment-wrapper>", text);
    let events = parse_xml_text(&wrapped, options)?;
    let inner: Vec<XmlEvent> = events.into_iter()
        .filter(|event| !matches!(event, XmlEvent::StartDocument { .. } | XmlEvent::EndDocument))
        .collect();
    let inner = inner[1..inner.len().saturating_sub(1)].to_vec();

    Ok(inner)
}

fn expand_external_entities(
    vm: &mut Vm,
    events: Vec<XmlEvent>,
    resolver: u32,
    options: ParseOptions,
    depth: usize,
) -> Result<Vec<XmlEvent>, String> {
    if resolver == 0 || depth > 16 {
        return Ok(events);
    }

    let mut out = Vec::new();
    for event in events {
        if let XmlEvent::EntityReference { name, external: true, .. } = &event {
            match resolve_external_entity(vm, resolver, None, Some(name), name)? {
                Some(source) => {
                    let fragment = fragment_events(&source, options)
                        .map_err(|e| sax_parse_exception(vm, &e, None, Some(name)))?;
                    out.extend(expand_external_entities(vm, fragment, resolver, options, depth + 1)?);
                }
                None => out.push(event),
            }
        } else {
            out.push(event);
        }
    }

    Ok(out)
}

struct SaxRun {
    namespace_aware: bool,
    namespace_prefixes: bool,
    content_handler: u32,
    error_handler: u32,
    dtd_handler: u32,
    lexical_handler: u32,
    decl_handler: u32,
    entity_resolver: u32,
    locator: u32,
    public_id: Option<String>,
    system_id: Option<String>,
}

fn set_locator(vm: &mut Vm, run: &SaxRun, line: i32, column: i32) {
    set_field(vm, run.locator, F_LINE, line as u32);
    set_field(vm, run.locator, F_COLUMN, column as u32);
}

fn dispatch_events(vm: &mut Vm, run: &SaxRun, events: &[XmlEvent], options: ParseOptions) -> Result<(), String> {
    let mut element_stack: Vec<String> = Vec::new();
    let mut decl_stack: Vec<Vec<String>> = Vec::new();
    let mut element_decls: Vec<(String, String)> = Vec::new();

    for event in events {
        match event {
            XmlEvent::StartDocument { .. } => {
                set_locator(vm, run, 1, 1);
                call_handler(vm, run.content_handler, "setDocumentLocator", &[run.locator], "(Lorg/xml/sax/Locator;)V")?;
                call_handler(vm, run.content_handler, "startDocument", &[], "()V")?;
            }
            XmlEvent::Doctype { name, public_id, system_id, element_decls: decls, entities, notations, .. } => {
                element_decls = decls.clone();

                if run.lexical_handler != 0 {
                    let name_id = string_id(vm, Some(name));
                    let public = string_id(vm, public_id.as_deref());
                    let system = string_id(vm, system_id.as_deref());
                    call_handler(vm, run.lexical_handler, "startDTD", &[name_id, public, system],
                        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V")?;
                }

                for (element, model) in decls {
                    if run.decl_handler != 0 {
                        let element_id = string_id(vm, Some(element));
                        let model_id = string_id(vm, Some(model));
                        call_handler(vm, run.decl_handler, "elementDecl", &[element_id, model_id],
                            "(Ljava/lang/String;Ljava/lang/String;)V")?;
                    }
                }

                for entity in entities {
                    if let Some(notation) = &entity.notation_name {
                        if run.dtd_handler != 0 {
                            let name_id = string_id(vm, Some(&entity.name));
                            let public = string_id(vm, entity.public_id.as_deref());
                            let system = string_id(vm, entity.system_id.as_deref());
                            let notation_id = string_id(vm, Some(notation));
                            call_handler(vm, run.dtd_handler, "unparsedEntityDecl", &[name_id, public, system, notation_id],
                                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V")?;
                        }
                    } else if run.decl_handler != 0 {
                        if entity.system_id.is_some() {
                            let name_id = string_id(vm, Some(&entity.name));
                            let public = string_id(vm, entity.public_id.as_deref());
                            let system = string_id(vm, entity.system_id.as_deref());
                            call_handler(vm, run.decl_handler, "externalEntityDecl", &[name_id, public, system],
                                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V")?;
                        } else {
                            let name_id = string_id(vm, Some(&entity.name));
                            let empty = string_id(vm, Some(""));
                            call_handler(vm, run.decl_handler, "internalEntityDecl", &[name_id, empty],
                                "(Ljava/lang/String;Ljava/lang/String;)V")?;
                        }
                    }
                }

                for notation in notations {
                    if run.dtd_handler != 0 {
                        let name_id = string_id(vm, Some(&notation.name));
                        let public = string_id(vm, notation.public_id.as_deref());
                        let system = string_id(vm, notation.system_id.as_deref());
                        call_handler(vm, run.dtd_handler, "notationDecl", &[name_id, public, system],
                            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V")?;
                    }
                }

                if run.lexical_handler != 0 {
                    call_handler(vm, run.lexical_handler, "endDTD", &[], "()V")?;
                }
            }
            XmlEvent::StartElement { qname, local_name, namespace_uri, attributes, line, column, .. } => {
                set_locator(vm, run, *line, *column);

                let mut decls: Vec<String> = Vec::new();
                if run.namespace_aware {
                    for attr in attributes {
                        let prefix = if attr.qname == "xmlns" {
                            Some(String::new())
                        } else {
                            attr.qname.strip_prefix("xmlns:").map(|p| p.to_string())
                        };

                        if let Some(prefix) = prefix {
                            let prefix_id = string_id(vm, Some(&prefix));
                            let uri_id = string_id(vm, Some(&attr.value));
                            call_handler(vm, run.content_handler, "startPrefixMapping", &[prefix_id, uri_id],
                                "(Ljava/lang/String;Ljava/lang/String;)V")?;
                            decls.push(prefix);
                        }
                    }
                }

                let visible: Vec<XmlAttribute> = if run.namespace_aware && !run.namespace_prefixes {
                    attributes.iter()
                        .filter(|attr| attr.qname != "xmlns" && !attr.qname.starts_with("xmlns:"))
                        .cloned()
                        .collect()
                } else {
                    attributes.clone()
                };

                let attributes_id = new_attributes(vm, "org/xml/sax/helpers/Attributes2Impl", &visible, run.namespace_aware);
                let uri = string_id(vm, Some(namespace_uri.as_deref().unwrap_or("")));
                let local = string_id(vm, Some(local_name.as_deref().unwrap_or("")));
                let qname_id = string_id(vm, Some(qname));
                call_handler(vm, run.content_handler, "startElement", &[uri, local, qname_id, attributes_id],
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Lorg/xml/sax/Attributes;)V")?;

                element_stack.push(qname.clone());
                decl_stack.push(decls);
            }
            XmlEvent::EndElement { qname, local_name, namespace_uri, line, column, .. } => {
                set_locator(vm, run, *line, *column);
                let uri = string_id(vm, Some(namespace_uri.as_deref().unwrap_or("")));
                let local = string_id(vm, Some(local_name.as_deref().unwrap_or("")));
                let qname_id = string_id(vm, Some(qname));
                call_handler(vm, run.content_handler, "endElement", &[uri, local, qname_id],
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V")?;

                element_stack.pop();
                if let Some(decls) = decl_stack.pop() {
                    for prefix in decls.iter().rev() {
                        let prefix_id = string_id(vm, Some(prefix));
                        call_handler(vm, run.content_handler, "endPrefixMapping", &[prefix_id],
                            "(Ljava/lang/String;)V")?;
                    }
                }
            }
            XmlEvent::Text { data, cdata, line, column } => {
                set_locator(vm, run, *line, *column);
                let whitespace_only = data.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
                let parent_element_only = element_stack.last().is_some_and(|parent| {
                    element_decls.iter().any(|(name, model)| name == parent && model.contains('(') && !model.contains("#PCDATA"))
                });

                if *cdata && run.lexical_handler != 0 {
                    call_handler(vm, run.lexical_handler, "startCDATA", &[], "()V")?;
                }

                let (chars, length) = char_array(vm, data);
                if whitespace_only && parent_element_only && !cdata {
                    call_handler(vm, run.content_handler, "ignorableWhitespace", &[chars, 0, length], "([CII)V")?;
                } else {
                    call_handler(vm, run.content_handler, "characters", &[chars, 0, length], "([CII)V")?;
                }

                if *cdata && run.lexical_handler != 0 {
                    call_handler(vm, run.lexical_handler, "endCDATA", &[], "()V")?;
                }
            }
            XmlEvent::Comment { data, line, column } => {
                set_locator(vm, run, *line, *column);
                if run.lexical_handler != 0 {
                    let (chars, length) = char_array(vm, data);
                    call_handler(vm, run.lexical_handler, "comment", &[chars, 0, length], "([CII)V")?;
                }
            }
            XmlEvent::ProcessingInstruction { target, data, line, column } => {
                set_locator(vm, run, *line, *column);
                let target_id = string_id(vm, Some(target));
                let data_id = string_id(vm, Some(data));
                call_handler(vm, run.content_handler, "processingInstruction", &[target_id, data_id],
                    "(Ljava/lang/String;Ljava/lang/String;)V")?;
            }
            XmlEvent::EntityReference { name, external, line, column } => {
                set_locator(vm, run, *line, *column);
                if *external {
                    match resolve_external_entity(vm, run.entity_resolver, None, Some(name), name)? {
                        Some(source) => {
                            let fragment = fragment_events(&source, options)
                                .map_err(|e| sax_parse_exception(vm, &e, run.public_id.as_deref(), run.system_id.as_deref()))?;
                            dispatch_events(vm, run, &fragment, options)?;
                        }
                        None => {
                            let name_id = string_id(vm, Some(name));
                            call_handler(vm, run.content_handler, "skippedEntity", &[name_id],
                                "(Ljava/lang/String;)V")?;
                        }
                    }
                }
            }
            XmlEvent::EndDocument => {
                call_handler(vm, run.content_handler, "endDocument", &[], "()V")?;
            }
        }
    }

    Ok(())
}

fn run_sax_parse(vm: &mut Vm, owner: u32, source: &SourceData) -> Result<(), String> {
    let namespace_aware = field_u32(vm, owner, F_NS_AWARE) != 0;
    let options = ParseOptions { namespace_aware, expand_entity_references: true };

    let locator = alloc(vm, "org/xml/sax/Locator");
    set_string_field(vm, locator, F_PUBLIC, source.public_id.as_deref());
    set_string_field(vm, locator, F_SYSTEM, source.system_id.as_deref());
    set_field(vm, locator, F_LINE, (-1i32) as u32);
    set_field(vm, locator, F_COLUMN, (-1i32) as u32);

    let run = SaxRun {
        namespace_aware,
        namespace_prefixes: get_feature(vm, owner, "namespace-prefixes").unwrap_or(false),
        content_handler: field_u32(vm, owner, F_CONTENT_HANDLER),
        error_handler: field_u32(vm, owner, F_ERROR_HANDLER),
        dtd_handler: field_u32(vm, owner, F_DTD_HANDLER),
        lexical_handler: field_u32(vm, owner, F_LEXICAL_HANDLER),
        decl_handler: field_u32(vm, owner, F_DECL_HANDLER),
        entity_resolver: field_u32(vm, owner, F_ENTITY_RESOLVER),
        locator,
        public_id: source.public_id.clone(),
        system_id: source.system_id.clone(),
    };

    let (events, error, _) = parse_source_partial(source, options);

    if get_feature(vm, owner, "disallow-doctype-decl").unwrap_or(false) {
        for event in &events {
            if let XmlEvent::Doctype { line, column, .. } = event {
                let doctype_error = XmlError {
                    message: "DOCTYPE is disallowed when the feature \"http://apache.org/xml/features/disallow-doctype-decl\" set to true.".to_string(),
                    line: *line,
                    column: *column,
                };
                return Err(report_fatal(vm, run.error_handler, &doctype_error, source.public_id.as_deref(), source.system_id.as_deref()));
            }
        }
    }

    dispatch_events(vm, &run, &events, options)?;

    match error {
        Some(error) => Err(report_fatal(vm, run.error_handler, &error, source.public_id.as_deref(), source.system_id.as_deref())),
        None => Ok(()),
    }
}

fn copy_config(vm: &mut Vm, from: u32, to: u32) {
    for field in [F_NS_AWARE, F_VALIDATING, F_IGNORING_COMMENTS, F_IGNORING_WS, F_EXPAND_ENTITIES, F_COALESCING, F_XINCLUDE] {
        set_field(vm, to, field, field_u32(vm, from, field));
    }

    for feature in KNOWN_FEATURES {
        for prefix in ["xmlFeatureSet:", "xmlFeature:"] {
            let field = format!("{}{}", prefix, feature);
            let value = field_u32(vm, from, &field);
            set_field(vm, to, &field, value);
        }
    }
}

fn new_factory(vm: &mut Vm, class: &str) -> u32 {
    let id = alloc(vm, class);
    set_field(vm, id, F_EXPAND_ENTITIES, 1);
    id
}

pub(crate) fn invoke(ctx: &mut NativeCall) -> NativeResult {
    let class = ctx.class_name().to_string();
    let method = ctx.method.to_string();
    let is_static = ctx.is_static;
    let this = ctx.this();
    let args: Vec<u32> = ctx.args.to_vec();
    let sig = ctx.sig.map(|s| s.to_string());
    let vm = &mut *ctx.vm;

    match (class.as_str(), method.as_str()) {
        ("javax/xml/parsers/DocumentBuilderFactory", "newInstance") => {
            if args.len() > 1 {
                return Some(Err(parser_configuration_exception(vm, "provider class loading is not supported")));
            }

            ret_id(new_factory(vm, "javax/xml/parsers/DocumentBuilderFactory"))
        }
        ("javax/xml/parsers/SAXParserFactory", "newInstance") => {
            if args.len() > 1 {
                return Some(Err(parser_configuration_exception(vm, "provider class loading is not supported")));
            }

            ret_id(new_factory(vm, "javax/xml/parsers/SAXParserFactory"))
        }
        ("org/xml/sax/helpers/XMLReaderFactory", "createXMLReader") => {
            if !args.is_empty() {
                return Some(Err(sax_exception(vm, "provider class loading is not supported")));
            }

            ret_id(alloc(vm, "org/xml/sax/XMLReader"))
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "newDocumentBuilder") => {
            let builder = alloc(vm, "javax/xml/parsers/DocumentBuilder");
            copy_config(vm, this, builder);
            ret_id(builder)
        }
        ("javax/xml/parsers/SAXParserFactory", "newSAXParser") => {
            let parser = alloc(vm, "javax/xml/parsers/SAXParser");
            copy_config(vm, this, parser);
            let reader = alloc(vm, "org/xml/sax/XMLReader");
            copy_config(vm, this, reader);
            set_field(vm, parser, F_READER, reader);
            ret_id(parser)
        }
        (_, "setNamespaceAware") if class.contains("Factory") => {
            set_field(vm, this, F_NS_AWARE, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        (_, "isNamespaceAware") => ret_bool(field_u32(vm, this, F_NS_AWARE) != 0),
        (_, "setValidating") if class.contains("Factory") => {
            set_field(vm, this, F_VALIDATING, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        (_, "isValidating") => ret_bool(field_u32(vm, this, F_VALIDATING) != 0),
        ("javax/xml/parsers/DocumentBuilderFactory", "setIgnoringElementContentWhitespace") => {
            set_field(vm, this, F_IGNORING_WS, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "isIgnoringElementContentWhitespace") => {
            ret_bool(field_u32(vm, this, F_IGNORING_WS) != 0)
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "setExpandEntityReferences") => {
            set_field(vm, this, F_EXPAND_ENTITIES, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "isExpandEntityReferences") => {
            ret_bool(field_u32(vm, this, F_EXPAND_ENTITIES) != 0)
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "setIgnoringComments") => {
            set_field(vm, this, F_IGNORING_COMMENTS, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "isIgnoringComments") => {
            ret_bool(field_u32(vm, this, F_IGNORING_COMMENTS) != 0)
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "setCoalescing") => {
            set_field(vm, this, F_COALESCING, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "isCoalescing") => {
            ret_bool(field_u32(vm, this, F_COALESCING) != 0)
        }
        (_, "setXIncludeAware") if class.contains("Factory") => {
            set_field(vm, this, F_XINCLUDE, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        (_, "isXIncludeAware") => ret_bool(field_u32(vm, this, F_XINCLUDE) != 0),
        (_, "setSchema") if class.contains("Factory") => {
            if arg(&args, 1) != 0 {
                Some(Err("java.lang.UnsupportedOperationException: schema validation is not supported".to_string()))
            } else {
                Some(Ok(None))
            }
        }
        (_, "getSchema") if class.contains("Factory") => ret_id(0),
        (_, "setFeature") if class.contains("Factory") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let value = arg(&args, 2) != 0;
            if name == "http://javax.xml.XMLConstants/feature/secure-processing" {
                return Some(Ok(None));
            }

            match set_feature(vm, this, &name, value) {
                Ok(()) => Some(Ok(None)),
                Err(_) => Some(Err(parser_configuration_exception(vm, &format!("Feature '{}' is not recognized.", name)))),
            }
        }
        (_, "getFeature") if class.contains("Factory") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            if name == "http://javax.xml.XMLConstants/feature/secure-processing" {
                return ret_bool(true);
            }

            match get_feature(vm, this, &name) {
                Some(value) => ret_bool(value),
                None => Some(Err(parser_configuration_exception(vm, &format!("Feature '{}' is not recognized.", name)))),
            }
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "setAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            if is_known_jaxp_attribute(&name) {
                set_field(vm, this, &format!("xmlJaxpAttr:{}", name), arg(&args, 2));
                Some(Ok(None))
            } else {
                Some(Err(format!("java.lang.IllegalArgumentException: Property '{}' is not recognized.", name)))
            }
        }
        ("javax/xml/parsers/DocumentBuilderFactory", "getAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            if is_known_jaxp_attribute(&name) {
                ret_id(field_u32(vm, this, &format!("xmlJaxpAttr:{}", name)))
            } else {
                Some(Err(format!("java.lang.IllegalArgumentException: Property '{}' is not recognized.", name)))
            }
        }
        ("javax/xml/parsers/DocumentBuilder", "newDocument") => ret_id(new_document(vm)),
        ("javax/xml/parsers/DocumentBuilder", "getDOMImplementation") => {
            let doc = new_document(vm);
            let impl_id = invoke_instance_method_sig(vm, doc, "getImplementation", &[], Some("()Lorg/w3c/dom/DOMImplementation;"))
                .unwrap_or(0) as u32;
            ret_id(impl_id)
        }
        ("javax/xml/parsers/DocumentBuilder", "setEntityResolver") => {
            set_field(vm, this, F_ENTITY_RESOLVER, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/parsers/DocumentBuilder", "setErrorHandler") => {
            set_field(vm, this, F_ERROR_HANDLER, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/parsers/DocumentBuilder", "reset") => {
            set_field(vm, this, F_ENTITY_RESOLVER, 0);
            set_field(vm, this, F_ERROR_HANDLER, 0);
            Some(Ok(None))
        }
        ("javax/xml/parsers/DocumentBuilder", "parse") => {
            let source = match builder_source(vm, &args, sig.as_deref()) {
                Ok(source) => source,
                Err(e) => return Some(Err(e)),
            };

            let namespace_aware = field_u32(vm, this, F_NS_AWARE) != 0;
            let expand = field_u32(vm, this, F_EXPAND_ENTITIES) != 0;
            let options = ParseOptions { namespace_aware, expand_entity_references: expand };
            let error_handler = field_u32(vm, this, F_ERROR_HANDLER);

            let (events, parse_error, input_encoding) = parse_source_partial(&source, options);
            match parse_error {
                None => {
                    let resolver = field_u32(vm, this, F_ENTITY_RESOLVER);
                    let events = match expand_external_entities(vm, events, resolver, options, 0) {
                        Ok(events) => events,
                        Err(e) => return Some(Err(e)),
                    };

                    let doc = build_document(vm, &events, &DomBuildOptions {
                        ignoring_comments: field_u32(vm, this, F_IGNORING_COMMENTS) != 0,
                        ignoring_element_content_whitespace: field_u32(vm, this, F_IGNORING_WS) != 0,
                        expand_entity_references: expand,
                        coalescing: field_u32(vm, this, F_COALESCING) != 0,
                        document_uri: source.system_id.clone(),
                        input_encoding,
                    });
                    ret_id(doc)
                }
                Some(error) => Some(Err(report_fatal(vm, error_handler, &error, source.public_id.as_deref(), source.system_id.as_deref()))),
            }
        }
        ("javax/xml/parsers/SAXParser", "getXMLReader") => ret_id(field_u32(vm, this, F_READER)),
        ("javax/xml/parsers/SAXParser", "reset") => {
            let reader = field_u32(vm, this, F_READER);
            for field in [F_CONTENT_HANDLER, F_ERROR_HANDLER, F_DTD_HANDLER, F_LEXICAL_HANDLER, F_DECL_HANDLER, F_ENTITY_RESOLVER] {
                set_field(vm, reader, field, 0);
            }

            Some(Ok(None))
        }
        ("javax/xml/parsers/SAXParser", "setProperty") => {
            let reader = field_u32(vm, this, F_READER);
            set_reader_property(vm, reader, &args)
        }
        ("javax/xml/parsers/SAXParser", "getProperty") => {
            let reader = field_u32(vm, this, F_READER);
            get_reader_property(vm, reader, &args)
        }
        ("javax/xml/parsers/SAXParser", "parse") => {
            let reader = field_u32(vm, this, F_READER);
            let handler = sax_parse_handler(&args, sig.as_deref());
            let source = match sax_parse_source(vm, &args, sig.as_deref()) {
                Ok(source) => source,
                Err(e) => return Some(Err(e)),
            };

            set_field(vm, reader, F_CONTENT_HANDLER, handler);
            set_field(vm, reader, F_ERROR_HANDLER, handler);
            set_field(vm, reader, F_DTD_HANDLER, handler);
            set_field(vm, reader, F_ENTITY_RESOLVER, handler);
            match run_sax_parse(vm, reader, &source) {
                Ok(()) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }
        ("org/xml/sax/XMLReader", _) | ("org/xml/sax/XMLFilter", _) => {
            invoke_xml_reader(ctx, this, &method, &args)
        }
        ("org/xml/sax/InputSource", _) => invoke_input_source(ctx, this, &method, &args),
        ("org/xml/sax/Locator", _) | ("org/xml/sax/ext/Locator2", _) => match method.as_str() {
            "getPublicId" => ret_string(vm, string_field(vm, this, F_PUBLIC)),
            "getSystemId" => ret_string(vm, string_field(vm, this, F_SYSTEM)),
            "getLineNumber" => ret_int(field_u32(vm, this, F_LINE) as i32),
            "getColumnNumber" => ret_int(field_u32(vm, this, F_COLUMN) as i32),
            "getEncoding" => ret_string(vm, string_field(vm, this, F_ENCODING)),
            "getXMLVersion" => ret_string(vm, Some("1.0".to_string())),
            _ => None,
        },
        ("org/xml/sax/SAXException", "<init>") | ("org/xml/sax/SAXNotRecognizedException", "<init>")
        | ("org/xml/sax/SAXNotSupportedException", "<init>")
        | ("javax/xml/parsers/ParserConfigurationException", "<init>") => {
            init_exception(vm, this, &args, sig.as_deref());
            Some(Ok(None))
        }
        ("org/xml/sax/SAXParseException", "<init>") => {
            init_sax_parse_exception(vm, this, &args, sig.as_deref());
            Some(Ok(None))
        }
        ("org/xml/sax/SAXException", "getException") => ret_id(field_u32(vm, this, F_EXCEPTION)),
        ("org/xml/sax/SAXParseException", "getPublicId") => ret_string(vm, string_field(vm, this, F_PUBLIC)),
        ("org/xml/sax/SAXParseException", "getSystemId") => ret_string(vm, string_field(vm, this, F_SYSTEM)),
        ("org/xml/sax/SAXParseException", "getLineNumber") => ret_int(field_u32(vm, this, F_LINE) as i32),
        ("org/xml/sax/SAXParseException", "getColumnNumber") => ret_int(field_u32(vm, this, F_COLUMN) as i32),
        ("javax/xml/parsers/FactoryConfigurationError", "<init>") => {
            init_exception(vm, this, &args, sig.as_deref());
            Some(Ok(None))
        }
        ("javax/xml/parsers/FactoryConfigurationError", "getException") => ret_id(field_u32(vm, this, F_EXCEPTION)),
        ("org/xml/sax/helpers/DefaultHandler", _) | ("org/xml/sax/ext/DefaultHandler2", _) => {
            invoke_default_handler(ctx, this, &method, &args)
        }
        ("org/xml/sax/helpers/AttributesImpl", _) | ("org/xml/sax/helpers/Attributes2Impl", _)
        | ("org/xml/sax/Attributes", _) | ("org/xml/sax/ext/Attributes2", _) => {
            invoke_attributes(ctx, this, &method)
        }
        ("org/xml/sax/helpers/NamespaceSupport", _) => invoke_namespace_support(ctx, this, &method, &args),
        ("org/xml/sax/helpers/XMLFilterImpl", _) => invoke_xml_filter(ctx, this, &method, &args),
        ("javax/xml/namespace/QName", _) => invoke_qname(ctx, this, &method, &args, is_static),
        ("javax/xml/XMLConstants", _) => None,
        _ => None,
    }
}

fn is_known_jaxp_attribute(name: &str) -> bool {
    matches!(name,
        "http://java.sun.com/xml/jaxp/properties/schemaLanguage"
        | "http://java.sun.com/xml/jaxp/properties/schemaSource"
        | "http://javax.xml.XMLConstants/property/accessExternalDTD"
        | "http://javax.xml.XMLConstants/property/accessExternalSchema"
        | "http://javax.xml.XMLConstants/property/accessExternalStylesheet")
}

fn builder_source(vm: &mut Vm, args: &[u32], sig: Option<&str>) -> Result<SourceData, String> {
    let first = arg(args, 1);
    match sig {
        Some("(Ljava/io/InputStream;)Lorg/w3c/dom/Document;") => Ok(SourceData {
            text: None, bytes: Some(read_input_stream(vm, first)?),
            public_id: None, system_id: None, encoding: None,
        }),
        Some("(Ljava/io/InputStream;Ljava/lang/String;)Lorg/w3c/dom/Document;") => Ok(SourceData {
            text: None, bytes: Some(read_input_stream(vm, first)?),
            public_id: None, system_id: arg_string(vm, args, 2), encoding: None,
        }),
        Some("(Ljava/io/File;)Lorg/w3c/dom/Document;") => {
            let path = get_file_path(vm, first).ok_or_else(|| "java.lang.NullPointerException".to_string())?;
            Ok(SourceData {
                text: None, bytes: Some(read_system_id(&path)?),
                public_id: None, system_id: Some(format!("file:{}", path)), encoding: None,
            })
        }
        Some("(Ljava/lang/String;)Lorg/w3c/dom/Document;") => {
            let uri = arg_string(vm, args, 1).unwrap_or_default();
            Ok(SourceData {
                text: None, bytes: Some(read_system_id(&uri)?),
                public_id: None, system_id: Some(uri), encoding: None,
            })
        }
        Some("(Lorg/xml/sax/InputSource;)Lorg/w3c/dom/Document;") => source_from_input_source(vm, first),
        _ => {
            // Direct-call path without a signature: treat the first
            // argument as an InputSource when it is one.
            if class_of(vm, first) == "org/xml/sax/InputSource" {
                source_from_input_source(vm, first)
            } else {
                Ok(SourceData {
                    text: None, bytes: Some(read_input_stream(vm, first)?),
                    public_id: None, system_id: arg_string(vm, args, 2), encoding: None,
                })
            }
        }
    }
}

fn sax_parse_handler(args: &[u32], sig: Option<&str>) -> u32 {
    match sig {
        Some("(Ljava/io/InputStream;Lorg/xml/sax/helpers/DefaultHandler;Ljava/lang/String;)V") => arg(args, 2),
        _ => arg(args, 2),
    }
}

fn sax_parse_source(vm: &mut Vm, args: &[u32], sig: Option<&str>) -> Result<SourceData, String> {
    let first = arg(args, 1);
    match sig {
        Some("(Ljava/io/File;Lorg/xml/sax/helpers/DefaultHandler;)V") => {
            let path = get_file_path(vm, first).ok_or_else(|| "java.lang.NullPointerException".to_string())?;
            Ok(SourceData {
                text: None, bytes: Some(read_system_id(&path)?),
                public_id: None, system_id: Some(format!("file:{}", path)), encoding: None,
            })
        }
        Some("(Ljava/lang/String;Lorg/xml/sax/helpers/DefaultHandler;)V") => {
            let uri = arg_string(vm, args, 1).unwrap_or_default();
            Ok(SourceData {
                text: None, bytes: Some(read_system_id(&uri)?),
                public_id: None, system_id: Some(uri), encoding: None,
            })
        }
        Some("(Lorg/xml/sax/InputSource;Lorg/xml/sax/helpers/DefaultHandler;)V") => {
            source_from_input_source(vm, first)
        }
        Some("(Ljava/io/InputStream;Lorg/xml/sax/helpers/DefaultHandler;Ljava/lang/String;)V") => Ok(SourceData {
            text: None, bytes: Some(read_input_stream(vm, first)?),
            public_id: None, system_id: arg_string(vm, args, 3), encoding: None,
        }),
        _ => Ok(SourceData {
            text: None, bytes: Some(read_input_stream(vm, first)?),
            public_id: None, system_id: None, encoding: None,
        }),
    }
}

fn set_reader_property(vm: &mut Vm, reader: u32, args: &[u32]) -> NativeResult {
    let name = arg_string(vm, args, 1).unwrap_or_default();
    match property_key(&name) {
        Some("lexical-handler") => {
            set_field(vm, reader, F_LEXICAL_HANDLER, arg(args, 2));
            Some(Ok(None))
        }
        Some("declaration-handler") => {
            set_field(vm, reader, F_DECL_HANDLER, arg(args, 2));
            Some(Ok(None))
        }
        Some(_) => {
            preset_exception(vm, "Lorg/xml/sax/SAXNotSupportedException;", &[], &format!("Property '{}' is not supported.", name));
            Some(Err(format!("org.xml.sax.SAXNotSupportedException: Property '{}' is not supported.", name)))
        }
        None => {
            preset_exception(vm, "Lorg/xml/sax/SAXNotRecognizedException;", &[], &format!("Property '{}' is not recognized.", name));
            Some(Err(format!("org.xml.sax.SAXNotRecognizedException: Property '{}' is not recognized.", name)))
        }
    }
}

fn get_reader_property(vm: &mut Vm, reader: u32, args: &[u32]) -> NativeResult {
    let name = arg_string(vm, args, 1).unwrap_or_default();
    match property_key(&name) {
        Some("lexical-handler") => ret_id(field_u32(vm, reader, F_LEXICAL_HANDLER)),
        Some("declaration-handler") => ret_id(field_u32(vm, reader, F_DECL_HANDLER)),
        Some("document-xml-version") => ret_string(vm, Some("1.0".to_string())),
        Some(_) => {
            preset_exception(vm, "Lorg/xml/sax/SAXNotSupportedException;", &[], &format!("Property '{}' is not supported.", name));
            Some(Err(format!("org.xml.sax.SAXNotSupportedException: Property '{}' is not supported.", name)))
        }
        None => {
            preset_exception(vm, "Lorg/xml/sax/SAXNotRecognizedException;", &[], &format!("Property '{}' is not recognized.", name));
            Some(Err(format!("org.xml.sax.SAXNotRecognizedException: Property '{}' is not recognized.", name)))
        }
    }
}

fn invoke_xml_reader(ctx: &mut NativeCall, this: u32, method: &str, args: &[u32]) -> NativeResult {
    let sig = ctx.sig.map(|s| s.to_string());
    let vm = &mut *ctx.vm;

    match method {
        "getFeature" => {
            let name = arg_string(vm, args, 1).unwrap_or_default();
            match get_feature(vm, this, &name) {
                Some(value) => ret_bool(value),
                None => {
                    preset_exception(vm, "Lorg/xml/sax/SAXNotRecognizedException;", &[], &format!("Feature '{}' is not recognized.", name));
                    Some(Err(format!("org.xml.sax.SAXNotRecognizedException: Feature '{}' is not recognized.", name)))
                }
            }
        }
        "setFeature" => {
            let name = arg_string(vm, args, 1).unwrap_or_default();
            match set_feature(vm, this, &name, arg(args, 2) != 0) {
                Ok(()) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }
        "getProperty" => get_reader_property(vm, this, args),
        "setProperty" => set_reader_property(vm, this, args),
        "setEntityResolver" => {
            set_field(vm, this, F_ENTITY_RESOLVER, arg(args, 1));
            Some(Ok(None))
        }
        "getEntityResolver" => ret_id(field_u32(vm, this, F_ENTITY_RESOLVER)),
        "setDTDHandler" => {
            set_field(vm, this, F_DTD_HANDLER, arg(args, 1));
            Some(Ok(None))
        }
        "getDTDHandler" => ret_id(field_u32(vm, this, F_DTD_HANDLER)),
        "setContentHandler" => {
            set_field(vm, this, F_CONTENT_HANDLER, arg(args, 1));
            Some(Ok(None))
        }
        "getContentHandler" => ret_id(field_u32(vm, this, F_CONTENT_HANDLER)),
        "setErrorHandler" => {
            set_field(vm, this, F_ERROR_HANDLER, arg(args, 1));
            Some(Ok(None))
        }
        "getErrorHandler" => ret_id(field_u32(vm, this, F_ERROR_HANDLER)),
        "parse" => {
            let source = if sig.as_deref() == Some("(Ljava/lang/String;)V") {
                let uri = arg_string(vm, args, 1).unwrap_or_default();
                match read_system_id(&uri) {
                    Ok(bytes) => SourceData { text: None, bytes: Some(bytes), public_id: None, system_id: Some(uri), encoding: None },
                    Err(e) => return Some(Err(e)),
                }
            } else {
                match source_from_input_source(vm, arg(args, 1)) {
                    Ok(source) => source,
                    Err(e) => return Some(Err(e)),
                }
            };

            match run_sax_parse(vm, this, &source) {
                Ok(()) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }
        _ => None,
    }
}

fn invoke_input_source(ctx: &mut NativeCall, this: u32, method: &str, args: &[u32]) -> NativeResult {
    let sig = ctx.sig.map(|s| s.to_string());
    let vm = &mut *ctx.vm;

    match method {
        "<init>" => {
            match sig.as_deref() {
                Some("(Ljava/lang/String;)V") => {
                    let system = arg_string(vm, args, 1);
                    set_string_field(vm, this, F_SYSTEM, system.as_deref());
                }
                Some("(Ljava/io/InputStream;)V") => set_field(vm, this, F_BYTE_STREAM, arg(args, 1)),
                Some("(Ljava/io/Reader;)V") => set_field(vm, this, F_CHAR_STREAM, arg(args, 1)),
                _ => {}
            }

            Some(Ok(None))
        }
        "setPublicId" => {
            let value = arg_string(vm, args, 1);
            set_string_field(vm, this, F_PUBLIC, value.as_deref());
            Some(Ok(None))
        }
        "getPublicId" => ret_string(vm, string_field(vm, this, F_PUBLIC)),
        "setSystemId" => {
            let value = arg_string(vm, args, 1);
            set_string_field(vm, this, F_SYSTEM, value.as_deref());
            Some(Ok(None))
        }
        "getSystemId" => ret_string(vm, string_field(vm, this, F_SYSTEM)),
        "setByteStream" => {
            set_field(vm, this, F_BYTE_STREAM, arg(args, 1));
            Some(Ok(None))
        }
        "getByteStream" => ret_id(field_u32(vm, this, F_BYTE_STREAM)),
        "setCharacterStream" => {
            set_field(vm, this, F_CHAR_STREAM, arg(args, 1));
            Some(Ok(None))
        }
        "getCharacterStream" => ret_id(field_u32(vm, this, F_CHAR_STREAM)),
        "setEncoding" => {
            let value = arg_string(vm, args, 1);
            set_string_field(vm, this, F_ENCODING, value.as_deref());
            Some(Ok(None))
        }
        "getEncoding" => ret_string(vm, string_field(vm, this, F_ENCODING)),
        _ => None,
    }
}

fn init_exception(vm: &mut Vm, this: u32, args: &[u32], sig: Option<&str>) {
    match sig {
        Some("(Ljava/lang/String;)V") => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
        }
        Some("(Ljava/lang/Exception;)V") | Some("(Ljava/lang/Throwable;)V") => {
            set_field(vm, this, F_EXCEPTION, arg(args, 1));
            let wrapped_class = class_of(vm, arg(args, 1)).replace('/', ".");
            let message = match string_field(vm, arg(args, 1), "detailMessage") {
                Some(text) => format!("{}: {}", wrapped_class, text),
                None => wrapped_class,
            };
            set_string_field(vm, this, "detailMessage", Some(&message));
        }
        Some("(Ljava/lang/String;Ljava/lang/Exception;)V") | Some("(Ljava/lang/String;Ljava/lang/Throwable;)V") => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
            set_field(vm, this, F_EXCEPTION, arg(args, 2));
        }
        _ => {
            if args.len() >= 2 && arg(args, 1) != 0 {
                if vm.heap.get_string(arg(args, 1)).is_some() {
                    let message = arg_string(vm, args, 1).unwrap_or_default();
                    set_string_field(vm, this, "detailMessage", Some(&message));
                } else {
                    set_field(vm, this, F_EXCEPTION, arg(args, 1));
                }
            }
        }
    }
}

fn init_sax_parse_exception(vm: &mut Vm, this: u32, args: &[u32], sig: Option<&str>) {
    match sig {
        Some("(Ljava/lang/String;Lorg/xml/sax/Locator;)V") => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
            let locator = arg(args, 2);
            if locator != 0 {
                set_field(vm, this, F_PUBLIC, field_u32(vm, locator, F_PUBLIC));
                set_field(vm, this, F_SYSTEM, field_u32(vm, locator, F_SYSTEM));
                set_field(vm, this, F_LINE, field_u32(vm, locator, F_LINE));
                set_field(vm, this, F_COLUMN, field_u32(vm, locator, F_COLUMN));
            }
        }
        Some("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;II)V") => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
            let public = arg_string(vm, args, 2);
            let system = arg_string(vm, args, 3);
            set_string_field(vm, this, F_PUBLIC, public.as_deref());
            set_string_field(vm, this, F_SYSTEM, system.as_deref());
            set_field(vm, this, F_LINE, arg(args, 4));
            set_field(vm, this, F_COLUMN, arg(args, 5));
        }
        Some("(Ljava/lang/String;Lorg/xml/sax/Locator;Ljava/lang/Exception;)V") => {
            init_sax_parse_exception(vm, this, args, Some("(Ljava/lang/String;Lorg/xml/sax/Locator;)V"));
            set_field(vm, this, F_EXCEPTION, arg(args, 3));
        }
        Some("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;IILjava/lang/Exception;)V") => {
            init_sax_parse_exception(vm, this, args, Some("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;II)V"));
            set_field(vm, this, F_EXCEPTION, arg(args, 6));
        }
        _ => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
            set_field(vm, this, F_LINE, (-1i32) as u32);
            set_field(vm, this, F_COLUMN, (-1i32) as u32);
        }
    }
}

fn invoke_default_handler(ctx: &mut NativeCall, this: u32, method: &str, args: &[u32]) -> NativeResult {
    let vm = &mut *ctx.vm;
    let _ = this;

    match method {
        "<init>" => Some(Ok(None)),
        "resolveEntity" => ret_id(0),
        "getExternalSubset" => ret_id(0),
        "fatalError" => {
            let exception = arg(args, 1);
            vm.caught_exception = Some(exception);
            let class = class_of(vm, exception).replace('/', ".");
            let message = string_field(vm, exception, "detailMessage").unwrap_or_default();
            Some(Err(format!("{}: {}", class, message)))
        }
        "notationDecl" | "unparsedEntityDecl" | "setDocumentLocator" | "startDocument" | "endDocument"
        | "startPrefixMapping" | "endPrefixMapping" | "startElement" | "endElement" | "characters"
        | "ignorableWhitespace" | "processingInstruction" | "skippedEntity" | "warning" | "error"
        | "startDTD" | "endDTD" | "startEntity" | "endEntity" | "startCDATA" | "endCDATA" | "comment"
        | "elementDecl" | "attributeDecl" | "internalEntityDecl" | "externalEntityDecl" => Some(Ok(None)),
        _ => None,
    }
}

fn invoke_namespace_support(ctx: &mut NativeCall, this: u32, method: &str, args: &[u32]) -> NativeResult {
    let vm = &mut *ctx.vm;

    match method {
        "<init>" => {
            set_field(vm, this, "xmlNsCount", 0);
            set_field(vm, this, "xmlNsContextCount", 0);
            Some(Ok(None))
        }
        "reset" => {
            set_field(vm, this, "xmlNsCount", 0);
            set_field(vm, this, "xmlNsContextCount", 0);
            Some(Ok(None))
        }
        "pushContext" => {
            let contexts = field_u32(vm, this, "xmlNsContextCount");
            set_field(vm, this, &format!("xmlNsContext{}", contexts), field_u32(vm, this, "xmlNsCount"));
            set_field(vm, this, "xmlNsContextCount", contexts + 1);
            Some(Ok(None))
        }
        "popContext" => {
            let contexts = field_u32(vm, this, "xmlNsContextCount");
            if contexts == 0 {
                return Some(Err("java.lang.EmptyStackException".to_string()));
            }

            let count = field_u32(vm, this, &format!("xmlNsContext{}", contexts - 1));
            set_field(vm, this, "xmlNsCount", count);
            set_field(vm, this, "xmlNsContextCount", contexts - 1);
            Some(Ok(None))
        }
        "declarePrefix" => {
            let prefix = arg_string(vm, args, 1).unwrap_or_default();
            let uri = arg_string(vm, args, 2).unwrap_or_default();
            if prefix == "xml" || prefix == "xmlns" {
                return ret_bool(false);
            }

            let count = field_u32(vm, this, "xmlNsCount");
            set_string_field(vm, this, &format!("xmlNs{}Prefix", count), Some(&prefix));
            set_string_field(vm, this, &format!("xmlNs{}Uri", count), Some(&uri));
            set_field(vm, this, "xmlNsCount", count + 1);
            ret_bool(true)
        }
        "getURI" => {
            let prefix = arg_string(vm, args, 1).unwrap_or_default();
            if prefix == "xml" {
                return ret_string(vm, Some(super::parser::XML_NAMESPACE.to_string()));
            }

            let count = field_u32(vm, this, "xmlNsCount");
            for index in (0..count).rev() {
                if string_field(vm, this, &format!("xmlNs{}Prefix", index)).as_deref() == Some(prefix.as_str()) {
                    return ret_string(vm, string_field(vm, this, &format!("xmlNs{}Uri", index)));
                }
            }

            ret_string(vm, None)
        }
        "getPrefix" => {
            let uri = arg_string(vm, args, 1).unwrap_or_default();
            let count = field_u32(vm, this, "xmlNsCount");
            for index in (0..count).rev() {
                if string_field(vm, this, &format!("xmlNs{}Uri", index)).as_deref() == Some(uri.as_str()) {
                    let prefix = string_field(vm, this, &format!("xmlNs{}Prefix", index)).unwrap_or_default();
                    if !prefix.is_empty() {
                        return ret_string(vm, Some(prefix));
                    }
                }
            }

            ret_string(vm, None)
        }
        "getPrefixes" => {
            // java.util.Enumeration over declared prefixes.
            let count = field_u32(vm, this, "xmlNsCount");
            let mut seen: Vec<String> = Vec::new();
            for index in 0..count {
                if let Some(prefix) = string_field(vm, this, &format!("xmlNs{}Prefix", index))
                    && !seen.contains(&prefix)
                {
                    seen.push(prefix);
                }
            }

            let ids: Vec<u32> = seen.iter().map(|prefix| vm.heap.alloc_string(prefix)).collect();
            ret_id(vm.heap.alloc_list("Ljava/util/ArrayList;", &ids))
        }
        "processName" => {
            let qname = arg_string(vm, args, 1).unwrap_or_default();
            let parts = arg(args, 2);
            let is_attribute = arg(args, 3) != 0;
            let (prefix, local) = super::parser::split_qname(&qname);

            let uri = match &prefix {
                Some(prefix) => {
                    let count = field_u32(vm, this, "xmlNsCount");
                    let mut found = None;
                    for index in (0..count).rev() {
                        if string_field(vm, this, &format!("xmlNs{}Prefix", index)).as_deref() == Some(prefix.as_str()) {
                            found = string_field(vm, this, &format!("xmlNs{}Uri", index));
                            break;
                        }
                    }

                    match found {
                        Some(uri) => uri,
                        None => return ret_id(0),
                    }
                }
                None => {
                    if is_attribute {
                        String::new()
                    } else {
                        let count = field_u32(vm, this, "xmlNsCount");
                        let mut found = String::new();
                        for index in (0..count).rev() {
                            if string_field(vm, this, &format!("xmlNs{}Prefix", index)).as_deref() == Some("") {
                                found = string_field(vm, this, &format!("xmlNs{}Uri", index)).unwrap_or_default();
                                break;
                            }
                        }

                        found
                    }
                }
            };

            let values = [uri, local, qname];
            if let Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) = vm.heap.get_mut(parts) {
                for (index, value) in values.iter().enumerate() {
                    if index < ids.len() {
                        ids[index] = 0;
                        let _ = value;
                    }
                }
            }

            for (index, value) in values.iter().enumerate() {
                let id = vm.heap.alloc_string(value);
                if let Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) = vm.heap.get_mut(parts)
                    && index < ids.len()
                {
                    ids[index] = id;
                }
            }

            ret_id(parts)
        }
        "setNamespaceDeclUris" => {
            set_field(vm, this, "xmlNsDeclUris", u32::from(arg(args, 1) != 0));
            Some(Ok(None))
        }
        "isNamespaceDeclUris" => ret_bool(field_u32(vm, this, "xmlNsDeclUris") != 0),
        _ => None,
    }
}

fn invoke_xml_filter(ctx: &mut NativeCall, this: u32, method: &str, args: &[u32]) -> NativeResult {
    let sig = ctx.sig.map(|s| s.to_string());
    let vm = &mut *ctx.vm;

    match method {
        "<init>" => {
            if args.len() >= 2 {
                set_field(vm, this, F_PARENT_READER, arg(args, 1));
            }

            Some(Ok(None))
        }
        "setParent" => {
            set_field(vm, this, F_PARENT_READER, arg(args, 1));
            Some(Ok(None))
        }
        "getParent" => ret_id(field_u32(vm, this, F_PARENT_READER)),
        "parse" => {
            let parent = field_u32(vm, this, F_PARENT_READER);
            if parent == 0 {
                return Some(Err(sax_exception(vm, "no parent for filter")));
            }

            for (setter, sig) in [
                ("setContentHandler", "(Lorg/xml/sax/ContentHandler;)V"),
                ("setErrorHandler", "(Lorg/xml/sax/ErrorHandler;)V"),
                ("setDTDHandler", "(Lorg/xml/sax/DTDHandler;)V"),
                ("setEntityResolver", "(Lorg/xml/sax/EntityResolver;)V"),
            ] {
                if let Err(e) = invoke_instance_method_sig(vm, parent, setter, &[this], Some(sig)) {
                    return Some(Err(e));
                }
            }

            let result = if sig.as_deref() == Some("(Ljava/lang/String;)V") {
                invoke_instance_method_sig(vm, parent, "parse", &[arg(args, 1)], Some("(Ljava/lang/String;)V"))
            } else {
                invoke_instance_method_sig(vm, parent, "parse", &[arg(args, 1)], Some("(Lorg/xml/sax/InputSource;)V"))
            };

            match result {
                Ok(_) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }
        "setContentHandler" => {
            set_field(vm, this, F_CONTENT_HANDLER, arg(args, 1));
            Some(Ok(None))
        }
        "getContentHandler" => ret_id(field_u32(vm, this, F_CONTENT_HANDLER)),
        "setErrorHandler" => {
            set_field(vm, this, F_ERROR_HANDLER, arg(args, 1));
            Some(Ok(None))
        }
        "getErrorHandler" => ret_id(field_u32(vm, this, F_ERROR_HANDLER)),
        "setDTDHandler" => {
            set_field(vm, this, F_DTD_HANDLER, arg(args, 1));
            Some(Ok(None))
        }
        "getDTDHandler" => ret_id(field_u32(vm, this, F_DTD_HANDLER)),
        "setEntityResolver" => {
            set_field(vm, this, F_ENTITY_RESOLVER, arg(args, 1));
            Some(Ok(None))
        }
        "getEntityResolver" => ret_id(field_u32(vm, this, F_ENTITY_RESOLVER)),
        "getFeature" => {
            let parent = field_u32(vm, this, F_PARENT_READER);
            if parent == 0 {
                return Some(Err(sax_exception(vm, "no parent for filter")));
            }

            match invoke_instance_method_sig(vm, parent, "getFeature", &[arg(args, 1)], Some("(Ljava/lang/String;)Z")) {
                Ok(value) => ret_bool(value != 0),
                Err(e) => Some(Err(e)),
            }
        }
        "setFeature" => {
            let parent = field_u32(vm, this, F_PARENT_READER);
            if parent == 0 {
                return Some(Err(sax_exception(vm, "no parent for filter")));
            }

            match invoke_instance_method_sig(vm, parent, "setFeature", &[arg(args, 1), arg(args, 2)], Some("(Ljava/lang/String;Z)V")) {
                Ok(_) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }
        "getProperty" => {
            let parent = field_u32(vm, this, F_PARENT_READER);
            if parent == 0 {
                return Some(Err(sax_exception(vm, "no parent for filter")));
            }

            match invoke_instance_method_sig(vm, parent, "getProperty", &[arg(args, 1)], Some("(Ljava/lang/String;)Ljava/lang/Object;")) {
                Ok(value) => ret_id(value as u32),
                Err(e) => Some(Err(e)),
            }
        }
        "setProperty" => {
            let parent = field_u32(vm, this, F_PARENT_READER);
            if parent == 0 {
                return Some(Err(sax_exception(vm, "no parent for filter")));
            }

            match invoke_instance_method_sig(vm, parent, "setProperty", &[arg(args, 1), arg(args, 2)], Some("(Ljava/lang/String;Ljava/lang/Object;)V")) {
                Ok(_) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }
        "resolveEntity" => {
            let resolver = field_u32(vm, this, F_ENTITY_RESOLVER);
            if resolver == 0 {
                return ret_id(0);
            }

            match invoke_instance_method_sig(vm, resolver, "resolveEntity", &[arg(args, 1), arg(args, 2)],
                Some("(Ljava/lang/String;Ljava/lang/String;)Lorg/xml/sax/InputSource;")) {
                Ok(value) => ret_id(value as u32),
                Err(e) => Some(Err(e)),
            }
        }
        "notationDecl" | "unparsedEntityDecl" => {
            let handler = field_u32(vm, this, F_DTD_HANDLER);
            if handler != 0 {
                let sig = if method == "notationDecl" {
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"
                } else {
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"
                };
                if let Err(e) = invoke_instance_method_sig(vm, handler, method, &args[1..], Some(sig)) {
                    return Some(Err(e));
                }
            }

            Some(Ok(None))
        }
        "warning" | "error" | "fatalError" => {
            let handler = field_u32(vm, this, F_ERROR_HANDLER);
            if handler != 0 {
                if let Err(e) = invoke_instance_method_sig(vm, handler, method, &[arg(args, 1)],
                    Some("(Lorg/xml/sax/SAXParseException;)V")) {
                    return Some(Err(e));
                }
            } else if method == "fatalError" {
                let exception = arg(args, 1);
                vm.caught_exception = Some(exception);
                let class = class_of(vm, exception).replace('/', ".");
                let message = string_field(vm, exception, "detailMessage").unwrap_or_default();
                return Some(Err(format!("{}: {}", class, message)));
            }

            Some(Ok(None))
        }
        "setDocumentLocator" | "startDocument" | "endDocument" | "startPrefixMapping" | "endPrefixMapping"
        | "startElement" | "endElement" | "characters" | "ignorableWhitespace" | "processingInstruction"
        | "skippedEntity" => {
            let handler = field_u32(vm, this, F_CONTENT_HANDLER);
            if handler != 0 {
                let sig = match method {
                    "setDocumentLocator" => "(Lorg/xml/sax/Locator;)V",
                    "startDocument" | "endDocument" => "()V",
                    "startPrefixMapping" => "(Ljava/lang/String;Ljava/lang/String;)V",
                    "endPrefixMapping" | "skippedEntity" => "(Ljava/lang/String;)V",
                    "startElement" => "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Lorg/xml/sax/Attributes;)V",
                    "endElement" => "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                    "characters" | "ignorableWhitespace" => "([CII)V",
                    _ => "(Ljava/lang/String;Ljava/lang/String;)V",
                };
                if let Err(e) = invoke_instance_method_sig(vm, handler, method, &args[1..], Some(sig)) {
                    return Some(Err(e));
                }
            }

            Some(Ok(None))
        }
        _ => None,
    }
}

fn invoke_qname(ctx: &mut NativeCall, this: u32, method: &str, args: &[u32], is_static: bool) -> NativeResult {
    let vm = &mut *ctx.vm;

    match method {
        "<init>" => {
            let (namespace, local, prefix) = match args.len() {
                2 => (String::new(), arg_string(vm, args, 1).unwrap_or_default(), String::new()),
                3 => (arg_string(vm, args, 1).unwrap_or_default(), arg_string(vm, args, 2).unwrap_or_default(), String::new()),
                _ => (
                    arg_string(vm, args, 1).unwrap_or_default(),
                    arg_string(vm, args, 2).unwrap_or_default(),
                    arg_string(vm, args, 3).unwrap_or_default(),
                ),
            };

            if local.is_empty() {
                return Some(Err("java.lang.IllegalArgumentException: local part cannot be null or empty".to_string()));
            }

            set_string_field(vm, this, "xmlQNameNamespace", Some(&namespace));
            set_string_field(vm, this, "xmlQNameLocal", Some(&local));
            set_string_field(vm, this, "xmlQNamePrefix", Some(&prefix));
            Some(Ok(None))
        }
        "getNamespaceURI" => ret_string(vm, string_field(vm, this, "xmlQNameNamespace")),
        "getLocalPart" => ret_string(vm, string_field(vm, this, "xmlQNameLocal")),
        "getPrefix" => ret_string(vm, string_field(vm, this, "xmlQNamePrefix")),
        "toString" => {
            let namespace = string_field(vm, this, "xmlQNameNamespace").unwrap_or_default();
            let local = string_field(vm, this, "xmlQNameLocal").unwrap_or_default();
            ret_string(vm, Some(if namespace.is_empty() { local } else { format!("{{{}}}{}", namespace, local) }))
        }
        "equals" => {
            let other = arg(args, 1);
            if other == 0 || class_of(vm, other) != "javax/xml/namespace/QName" {
                return ret_bool(false);
            }

            ret_bool(
                string_field(vm, this, "xmlQNameNamespace") == string_field(vm, other, "xmlQNameNamespace")
                    && string_field(vm, this, "xmlQNameLocal") == string_field(vm, other, "xmlQNameLocal"),
            )
        }
        "hashCode" => {
            let namespace = string_field(vm, this, "xmlQNameNamespace").unwrap_or_default();
            let local = string_field(vm, this, "xmlQNameLocal").unwrap_or_default();
            ret_int(crate::native::common::java_string_hash(&namespace) ^ crate::native::common::java_string_hash(&local))
        }
        "valueOf" if is_static => {
            let text = arg_string(vm, args, 1).unwrap_or_default();
            let (namespace, local) = if let Some(rest) = text.strip_prefix('{') {
                match rest.split_once('}') {
                    Some((namespace, local)) => (namespace.to_string(), local.to_string()),
                    None => return Some(Err("java.lang.IllegalArgumentException: invalid QName".to_string())),
                }
            } else {
                (String::new(), text)
            };

            let id = alloc(vm, "javax/xml/namespace/QName");
            set_string_field(vm, id, "xmlQNameNamespace", Some(&namespace));
            set_string_field(vm, id, "xmlQNameLocal", Some(&local));
            set_string_field(vm, id, "xmlQNamePrefix", Some(""));
            ret_id(id)
        }
        _ => None,
    }
}
