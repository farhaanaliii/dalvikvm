// javax.xml.transform identity serializer. DOM, stream and SAX
// sources transform to stream, DOM and SAX results. XSLT
// stylesheet compilation is not implemented and fails with
// TransformerConfigurationException instead of pretending.

use std::collections::HashMap;

use crate::interp::invoke_instance_method_sig;
use crate::native::call::NativeCall;
use crate::native::common::{field_u32, get_file_path, set_field, string_arg};
use crate::vm::{intern_class_name, ArrayData, DalvikObject, InstanceFields, Vm};

use super::dom::{
    attributes, build_document, children, class_of, clone_node, document_element, new_document, node_type,
    parent_of, set_string_field, string_field, ATTRIBUTE_NODE, CDATA_NODE, COMMENT_NODE,
    DOCUMENT_FRAGMENT_NODE, DOCUMENT_NODE, DOCUMENT_TYPE_NODE, ELEMENT_NODE,
    ENTITY_REFERENCE_NODE, PROCESSING_INSTRUCTION_NODE, TEXT_NODE,
};
use super::parser::{parse_xml_bytes, parse_xml_text, ParseOptions, XmlEvent};
use super::sax::{sax_parse_exception, SourceData};
use super::{preset_exception, DomBuildOptions};

const F_NODE: &str = "xmlTransformNode";
const F_SYSTEM: &str = "xmlSystemId";
const F_PUBLIC: &str = "xmlPublicId";
const F_STREAM: &str = "xmlStream";
const F_READER: &str = "xmlReader";
const F_HANDLER: &str = "xmlHandler";
const F_LEXICAL: &str = "xmlLexicalHandler";
const F_INPUT_SOURCE: &str = "xmlInputSource";
const F_ERROR_LISTENER: &str = "xmlErrorListener";
const F_URI_RESOLVER: &str = "xmlUriResolver";
const F_LOCATOR: &str = "xmlLocator";

type NativeResult = Option<Result<Option<u64>, String>>;

fn ret_id(id: u32) -> NativeResult {
    Some(Ok(Some(id as u64)))
}

fn ret_bool(value: bool) -> NativeResult {
    Some(Ok(Some(u64::from(value))))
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

fn transformer_exception(vm: &mut Vm, message: &str) -> String {
    preset_exception(vm, "Ljavax/xml/transform/TransformerException;", &[], message);
    format!("javax.xml.transform.TransformerException: {}", message)
}

fn transformer_configuration_exception(vm: &mut Vm, message: &str) -> String {
    preset_exception(vm, "Ljavax/xml/transform/TransformerConfigurationException;", &[], message);
    format!("javax.xml.transform.TransformerConfigurationException: {}", message)
}

const OUTPUT_DEFAULTS: &[(&str, &str)] = &[
    ("method", "xml"),
    ("version", "1.0"),
    ("encoding", "UTF-8"),
    ("omit-xml-declaration", "no"),
    ("standalone", "no"),
    ("indent", "no"),
    ("media-type", "text/xml"),
];

fn output_properties(vm: &Vm, transformer: u32) -> HashMap<String, String> {
    let mut props: HashMap<String, String> = OUTPUT_DEFAULTS.iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();

    for key in ["method", "version", "encoding", "omit-xml-declaration", "standalone", "doctype-public",
                "doctype-system", "cdata-section-elements", "indent", "media-type",
                "{http://xml.apache.org/xslt}indent-amount"] {
        if let Some(value) = string_field(vm, transformer, &format!("xmlOut:{}", key)) {
            if key == "standalone" {
                props.insert("standalone-explicit".to_string(), "yes".to_string());
            }

            props.insert(key.to_string(), value);
        }
    }

    props
}

fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
}

fn escape_attribute(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
}

struct Serializer<'a> {
    vm: &'a Vm,
    props: &'a HashMap<String, String>,
    indent: bool,
    indent_amount: usize,
    cdata_elements: Vec<String>,
    out: String,
}

impl Serializer<'_> {
    fn prop(&self, key: &str) -> Option<&str> {
        self.props.get(key).map(|value| value.as_str())
    }

    fn serialize_document(&mut self, doc: u32) {
        let method = self.prop("method").unwrap_or("xml").to_string();

        if method == "text" {
            if let Some(text) = super::dom::text_content(self.vm, document_element(self.vm, doc)) {
                self.out.push_str(&text);
            }

            return;
        }

        if method != "html" && self.prop("omit-xml-declaration") != Some("yes") {
            let version = self.prop("version").unwrap_or("1.0");
            let encoding = self.prop("encoding").unwrap_or("UTF-8");
            self.out.push_str(&format!("<?xml version=\"{}\" encoding=\"{}\"", version, encoding));

            let doc_standalone = field_u32(self.vm, doc, "xmlStandalone") != 0;
            let standalone_explicit = self.prop("standalone-explicit") == Some("yes");
            match self.prop("standalone") {
                Some("yes") => self.out.push_str(" standalone=\"yes\""),
                Some("no") if standalone_explicit || !doc_standalone => self.out.push_str(" standalone=\"no\""),
                _ => {}
            }

            self.out.push_str("?>");
            if self.indent {
                self.out.push('\n');
            }
        }

        let doctype = field_u32(self.vm, doc, "xmlDoctype");
        let root = document_element(self.vm, doc);
        let root_name = string_field(self.vm, root, "xmlNodeName").unwrap_or_default();
        let subset = if doctype != 0 { string_field(self.vm, doctype, "xmlInternalSubset") } else { None };
        let has_entity_refs = self.tree_has_entity_reference(doc);

        if self.prop("doctype-public").is_some() || self.prop("doctype-system").is_some() {
            self.out.push_str(&format!("<!DOCTYPE {}", root_name));
            if let Some(public) = self.prop("doctype-public") {
                self.out.push_str(&format!(" PUBLIC \"{}\" \"{}\"", public, self.prop("doctype-system").unwrap_or("")));
            } else if let Some(system) = self.prop("doctype-system") {
                self.out.push_str(&format!(" SYSTEM \"{}\"", system));
            }

            if let Some(subset) = &subset {
                self.out.push_str(&format!(" [{}]", subset));
            }

            self.out.push_str(">\n");
        } else if doctype != 0 && (subset.is_some() || has_entity_refs) {
            // Keep the subset when entity references need it to stay
            // valid; a bare doctype is dropped like the JDK identity
            // transform drops it.
            let name = string_field(self.vm, doctype, "xmlNodeName").unwrap_or_default();
            self.out.push_str(&format!("<!DOCTYPE {}", name));
            if let Some(public) = string_field(self.vm, doctype, F_PUBLIC) {
                let system = string_field(self.vm, doctype, F_SYSTEM).unwrap_or_default();
                self.out.push_str(&format!(" PUBLIC \"{}\" \"{}\"", public, system));
            } else if let Some(system) = string_field(self.vm, doctype, F_SYSTEM) {
                self.out.push_str(&format!(" SYSTEM \"{}\"", system));
            }

            if let Some(subset) = &subset {
                self.out.push_str(&format!(" [{}]", subset));
            }

            self.out.push('>');
            if self.indent {
                self.out.push('\n');
            }
        }

        for child in children(self.vm, doc) {
            if node_type(self.vm, child) != DOCUMENT_TYPE_NODE {
                self.serialize_node(child, 0, &mut Vec::new());
            }
        }

        if self.indent {
            self.out.push('\n');
        }
    }

    fn tree_has_entity_reference(&self, node: u32) -> bool {
        let mut stack = vec![node];
        while let Some(current) = stack.pop() {
            if node_type(self.vm, current) == ENTITY_REFERENCE_NODE {
                return true;
            }

            stack.extend(children(self.vm, current));
        }

        false
    }

    fn serialize_node(&mut self, node: u32, depth: usize, scope: &mut Vec<(String, String)>) {
        match node_type(self.vm, node) {
            DOCUMENT_NODE => self.serialize_document(node),
            ELEMENT_NODE => self.serialize_element(node, depth, scope),
            TEXT_NODE => {
                let data = string_field(self.vm, node, "xmlNodeValue").unwrap_or_default();
                escape_text(&data, &mut self.out);
            }
            CDATA_NODE => {
                let data = string_field(self.vm, node, "xmlNodeValue").unwrap_or_default();
                self.out.push_str("<![CDATA[");
                self.out.push_str(&data.replace("]]>", "]]]]><![CDATA[>"));
                self.out.push_str("]]>");
            }
            COMMENT_NODE => {
                let data = string_field(self.vm, node, "xmlNodeValue").unwrap_or_default();
                self.out.push_str(&format!("<!--{}-->", data));
            }
            PROCESSING_INSTRUCTION_NODE => {
                let target = string_field(self.vm, node, "xmlNodeName").unwrap_or_default();
                let data = string_field(self.vm, node, "xmlNodeValue").unwrap_or_default();
                if data.is_empty() {
                    self.out.push_str(&format!("<?{}?>", target));
                } else {
                    self.out.push_str(&format!("<?{} {}?>", target, data));
                }
            }
            ENTITY_REFERENCE_NODE => {
                let name = string_field(self.vm, node, "xmlNodeName").unwrap_or_default();
                self.out.push_str(&format!("&{};", name));
            }
            DOCUMENT_FRAGMENT_NODE => {
                for child in children(self.vm, node) {
                    self.serialize_node(child, depth, scope);
                }
            }
            ATTRIBUTE_NODE => {}
            DOCUMENT_TYPE_NODE => {}
            _ => {}
        }
    }

    fn serialize_element(&mut self, element: u32, depth: usize, scope: &mut Vec<(String, String)>) {
        let qname = string_field(self.vm, element, "xmlNodeName").unwrap_or_default();
        let prefix = string_field(self.vm, element, "xmlPrefix");
        let namespace = string_field(self.vm, element, "xmlNamespaceUri");
        let attrs = attributes(self.vm, element);
        let method = self.prop("method").unwrap_or("xml").to_string();

        // Namespace declarations already present as attributes, plus
        // synthesized ones for prefixes in use but not declared in
        // scope, so a serialized subtree stays valid standalone.
        let mut declared_here: Vec<(String, String)> = Vec::new();
        for &attr in &attrs {
            let attr_name = string_field(self.vm, attr, "xmlNodeName").unwrap_or_default();
            if attr_name == "xmlns" {
                declared_here.push((String::new(), string_field(self.vm, attr, "xmlNodeValue").unwrap_or_default()));
            } else if let Some(prefix) = attr_name.strip_prefix("xmlns:") {
                declared_here.push((prefix.to_string(), string_field(self.vm, attr, "xmlNodeValue").unwrap_or_default()));
            }
        }

        let mut synthesized: Vec<(String, String)> = Vec::new();
        let mut needed: Vec<(String, String)> = Vec::new();
        if let Some(uri) = &namespace {
            needed.push((prefix.clone().unwrap_or_default(), uri.clone()));
        }

        for &attr in &attrs {
            if let (Some(attr_prefix), Some(attr_uri)) = (
                string_field(self.vm, attr, "xmlPrefix"),
                string_field(self.vm, attr, "xmlNamespaceUri"),
            ) && attr_prefix != "xmlns" && attr_prefix != "xml"
            {
                needed.push((attr_prefix, attr_uri));
            }
        }

        for (need_prefix, need_uri) in needed {
            let in_scope = declared_here.iter().chain(scope.iter().rev())
                .find(|(prefix, _)| prefix == &need_prefix)
                .map(|(_, uri)| uri.clone());
            if in_scope.as_deref() != Some(need_uri.as_str())
                && !synthesized.iter().any(|(prefix, _)| prefix == &need_prefix)
            {
                synthesized.push((need_prefix, need_uri));
            }
        }

        self.out.push('<');
        self.out.push_str(&qname);

        for (prefix, uri) in &synthesized {
            if prefix.is_empty() {
                self.out.push_str(&format!(" xmlns=\"{}\"", escape_attribute_value(uri)));
            } else {
                self.out.push_str(&format!(" xmlns:{}=\"{}\"", prefix, escape_attribute_value(uri)));
            }
        }

        for &attr in &attrs {
            let attr_name = string_field(self.vm, attr, "xmlNodeName").unwrap_or_default();
            let value = string_field(self.vm, attr, "xmlNodeValue").unwrap_or_default();
            self.out.push(' ');
            self.out.push_str(&attr_name);
            self.out.push_str("=\"");
            escape_attribute(&value, &mut self.out);
            self.out.push('"');
        }

        let kids = children(self.vm, element);
        let has_content = kids.iter().any(|&kid| {
            node_type(self.vm, kid) != TEXT_NODE
                || !string_field(self.vm, kid, "xmlNodeValue").unwrap_or_default().is_empty()
        });

        let void_html = method == "html" && matches!(qname.as_str(),
            "area" | "base" | "br" | "col" | "hr" | "img" | "input" | "link" | "meta" | "wbr");

        if !has_content {
            if void_html {
                self.out.push('>');
            } else if method == "html" {
                self.out.push_str(&format!("></{}>", qname));
            } else {
                self.out.push_str("/>");
            }

            return;
        }

        self.out.push('>');

        let scope_len = scope.len();
        scope.extend(declared_here);
        scope.extend(synthesized);

        let has_element_children = kids.iter().any(|&kid| node_type(self.vm, kid) == ELEMENT_NODE);
        let cdata_element = self.cdata_elements.iter().any(|name| name == &qname);

        for &kid in &kids {
            if self.indent && has_element_children {
                self.out.push('\n');
                self.out.push_str(&" ".repeat(self.indent_amount * (depth + 1)));
            }

            if cdata_element && node_type(self.vm, kid) == TEXT_NODE {
                let data = string_field(self.vm, kid, "xmlNodeValue").unwrap_or_default();
                self.out.push_str("<![CDATA[");
                self.out.push_str(&data.replace("]]>", "]]]]><![CDATA[>"));
                self.out.push_str("]]>");
            } else {
                self.serialize_node(kid, depth + 1, scope);
            }
        }

        scope.truncate(scope_len);

        if self.indent && has_element_children {
            self.out.push('\n');
            self.out.push_str(&" ".repeat(self.indent_amount * depth));
        }

        self.out.push_str(&format!("</{}>", qname));
    }
}

fn escape_attribute_value(value: &str) -> String {
    let mut out = String::new();
    escape_attribute(value, &mut out);
    out
}

pub(crate) fn serialize(vm: &Vm, node: u32, props: &HashMap<String, String>) -> String {
    let indent = props.get("indent").map(|value| value == "yes").unwrap_or(false);
    let indent_amount = props.get("{http://xml.apache.org/xslt}indent-amount")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(4);
    let cdata_elements = props.get("cdata-section-elements")
        .map(|value| value.split_whitespace().map(|name| name.to_string()).collect())
        .unwrap_or_default();

    let mut serializer = Serializer { vm, props, indent, indent_amount, cdata_elements, out: String::new() };

    if node_type(vm, node) == DOCUMENT_NODE {
        serializer.serialize_document(node);
    } else if props.get("method").map(|value| value.as_str()) == Some("text") {
        if let Some(text) = super::dom::text_content(vm, node) {
            serializer.out.push_str(&text);
        }
    } else {
        if props.get("omit-xml-declaration").map(|value| value.as_str()) != Some("yes")
            && props.get("method").map(|value| value.as_str()) != Some("html")
        {
            let version = props.get("version").map(|value| value.as_str()).unwrap_or("1.0");
            let encoding = props.get("encoding").map(|value| value.as_str()).unwrap_or("UTF-8");
            let standalone = if props.get("standalone").map(|value| value.as_str()) == Some("yes") {
                " standalone=\"yes\""
            } else {
                ""
            };
            serializer.out.push_str(&format!("<?xml version=\"{}\" encoding=\"{}\"{}?>", version, encoding, standalone));
            if indent {
                serializer.out.push('\n');
            }
        }

        // Seed namespace scope from DOM ancestors so a subtree does
        // not redeclare what an ancestor already declares, while
        // still declaring prefixes whose declaration sits outside
        // the serialized subtree when they are not in scope there.
        let mut scope: Vec<(String, String)> = Vec::new();
        let mut ancestors: Vec<u32> = Vec::new();
        let mut current = parent_of(vm, node);
        while current != 0 {
            ancestors.push(current);
            current = parent_of(vm, current);
        }

        for ancestor in ancestors.iter().rev() {
            if node_type(vm, *ancestor) == ELEMENT_NODE {
                for attr in attributes(vm, *ancestor) {
                    let attr_name = string_field(vm, attr, "xmlNodeName").unwrap_or_default();
                    if attr_name == "xmlns" {
                        scope.push((String::new(), string_field(vm, attr, "xmlNodeValue").unwrap_or_default()));
                    } else if let Some(prefix) = attr_name.strip_prefix("xmlns:") {
                        scope.push((prefix.to_string(), string_field(vm, attr, "xmlNodeValue").unwrap_or_default()));
                    }
                }
            }
        }

        serializer.serialize_node(node, 0, &mut scope);
    }

    serializer.out
}

fn encode_output(text: &str, encoding: &str) -> Vec<u8> {
    let upper = encoding.to_ascii_uppercase().replace('_', "-");
    match upper.as_str() {
        "UTF-16" | "UTF-16LE" => {
            let mut out = vec![0xff, 0xfe];
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }

            out
        }
        "UTF-16BE" => {
            let mut out = vec![0xfe, 0xff];
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }

            out
        }
        "ISO-8859-1" | "ISO8859-1" | "LATIN1" | "US-ASCII" | "ASCII" | "WINDOWS-1252" => {
            let limit = if upper.contains("ASCII") { 0x80 } else { 0x100 };
            let mut out = Vec::new();
            for c in text.chars() {
                if (c as u32) < limit {
                    out.push(c as u8);
                } else {
                    out.extend_from_slice(format!("&#{};", c as u32).as_bytes());
                }
            }

            out
        }
        _ => text.as_bytes().to_vec(),
    }
}

fn write_to_stream(vm: &mut Vm, stream: u32, bytes: &[u8]) -> Result<(), String> {
    let array = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("B"),
        data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()),
    });
    invoke_instance_method_sig(vm, stream, "write", &[array], Some("([B)V"))?;
    invoke_instance_method_sig(vm, stream, "flush", &[], Some("()V"))?;
    Ok(())
}

fn write_to_writer(vm: &mut Vm, writer: u32, text: &str) -> Result<(), String> {
    let text_id = vm.heap.alloc_string(text);
    invoke_instance_method_sig(vm, writer, "write", &[text_id], Some("(Ljava/lang/String;)V"))?;
    invoke_instance_method_sig(vm, writer, "flush", &[], Some("()V"))?;
    Ok(())
}

fn source_document(vm: &mut Vm, source: u32) -> Result<u32, String> {
    let class = class_of(vm, source);
    match class.as_str() {
        "javax/xml/transform/dom/DOMSource" => {
            let node = field_u32(vm, source, F_NODE);
            if node == 0 {
                return Err(transformer_exception(vm, "DOMSource has no node"));
            }

            Ok(node)
        }
        "javax/xml/transform/stream/StreamSource" => {
            let data = stream_source_data(vm, source)?;
            parse_to_document(vm, &data)
        }
        "javax/xml/transform/sax/SAXSource" => {
            let input_source = field_u32(vm, source, F_INPUT_SOURCE);
            if input_source == 0 {
                return Err(transformer_exception(vm, "SAXSource has no InputSource"));
            }

            let data = super::sax::source_from_input_source(vm, input_source)?;
            parse_to_document(vm, &data)
        }
        _ => Err(transformer_exception(vm, &format!("unsupported Source type {}", class.replace('/', ".")))),
    }
}

fn stream_source_data(vm: &mut Vm, source: u32) -> Result<SourceData, String> {
    let stream = field_u32(vm, source, F_STREAM);
    let reader = field_u32(vm, source, F_READER);
    let system_id = string_field(vm, source, F_SYSTEM);
    let public_id = string_field(vm, source, F_PUBLIC);

    if reader != 0 {
        return Ok(SourceData {
            text: Some(super::sax::read_reader(vm, reader)?),
            bytes: None, public_id, system_id, encoding: None,
        });
    }

    if stream != 0 {
        return Ok(SourceData {
            text: None,
            bytes: Some(super::sax::read_input_stream(vm, stream)?),
            public_id, system_id, encoding: None,
        });
    }

    match &system_id {
        Some(system_id) => Ok(SourceData {
            text: None,
            bytes: Some(super::sax::read_system_id(system_id)?),
            public_id,
            system_id: Some(system_id.clone()),
            encoding: None,
        }),
        None => Err(transformer_exception(vm, "StreamSource has no stream, reader or system identifier")),
    }
}

fn parse_to_document(vm: &mut Vm, data: &SourceData) -> Result<u32, String> {
    let options = ParseOptions { namespace_aware: true, expand_entity_references: true };
    let parsed = if let Some(text) = &data.text {
        parse_xml_text(text, options).map(|events| (events, data.encoding.clone()))
    } else {
        parse_xml_bytes(data.bytes.as_deref().unwrap_or(&[]), options)
    };

    match parsed {
        Ok((events, input_encoding)) => Ok(build_document(vm, &events, &DomBuildOptions {
            ignoring_comments: false,
            ignoring_element_content_whitespace: false,
            expand_entity_references: true,
            coalescing: false,
            document_uri: data.system_id.clone(),
            input_encoding,
        })),
        Err(error) => {
            if let Some(encoding) = error.message.strip_prefix("unsupported XML encoding ") {
                Err(format!("java.io.UnsupportedEncodingException: {}", encoding.trim_matches('\'')))
            } else {
                Err(sax_parse_exception(vm, &error, data.public_id.as_deref(), data.system_id.as_deref()))
            }
        }
    }
}

fn dispatch_dom_to_sax(vm: &mut Vm, node: u32, handler: u32, lexical: u32) -> Result<(), String> {
    fn call(vm: &mut Vm, handler: u32, method: &str, args: &[u32], sig: &str) -> Result<(), String> {
        if handler == 0 {
            return Ok(());
        }

        invoke_instance_method_sig(vm, handler, method, args, Some(sig))?;
        Ok(())
    }

    fn walk(vm: &mut Vm, node: u32, handler: u32, lexical: u32) -> Result<(), String> {
        match node_type(vm, node) {
            DOCUMENT_NODE | DOCUMENT_FRAGMENT_NODE => {
                for child in children(vm, node) {
                    walk(vm, child, handler, lexical)?;
                }
            }
            ELEMENT_NODE => {
                let attrs: Vec<super::parser::XmlAttribute> = attributes(vm, node).iter().map(|&attr| {
                    let qname = string_field(vm, attr, "xmlNodeName").unwrap_or_default();
                    let (prefix, _) = super::parser::split_qname(&qname);
                    super::parser::XmlAttribute {
                        qname,
                        prefix,
                        local_name: string_field(vm, attr, "xmlLocalName"),
                        namespace_uri: string_field(vm, attr, "xmlNamespaceUri"),
                        value: string_field(vm, attr, "xmlNodeValue").unwrap_or_default(),
                        specified: field_u32(vm, attr, "xmlSpecified") != 0,
                        is_id: field_u32(vm, attr, "xmlIsId") != 0,
                        attr_type: "CDATA".to_string(),
                    }
                }).collect();

                let mut decls: Vec<String> = Vec::new();
                for attr in &attrs {
                    let prefix = if attr.qname == "xmlns" {
                        Some(String::new())
                    } else {
                        attr.qname.strip_prefix("xmlns:").map(|p| p.to_string())
                    };

                    if let Some(prefix) = prefix {
                        let prefix_id = vm.heap.alloc_string(&prefix);
                        let uri_id = vm.heap.alloc_string(&attr.value);
                        call(vm, handler, "startPrefixMapping", &[prefix_id, uri_id],
                            "(Ljava/lang/String;Ljava/lang/String;)V")?;
                        decls.push(prefix);
                    }
                }

                let visible: Vec<super::parser::XmlAttribute> = attrs.into_iter()
                    .filter(|attr| attr.qname != "xmlns" && !attr.qname.starts_with("xmlns:"))
                    .collect();
                let attributes_id = super::sax::new_attributes(vm, "org/xml/sax/helpers/Attributes2Impl", &visible, true);
                let uri = vm.heap.alloc_string(string_field(vm, node, "xmlNamespaceUri").as_deref().unwrap_or(""));
                let local = vm.heap.alloc_string(string_field(vm, node, "xmlLocalName").as_deref().unwrap_or(""));
                let qname = vm.heap.alloc_string(string_field(vm, node, "xmlNodeName").as_deref().unwrap_or(""));
                call(vm, handler, "startElement", &[uri, local, qname, attributes_id],
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Lorg/xml/sax/Attributes;)V")?;

                for child in children(vm, node) {
                    walk(vm, child, handler, lexical)?;
                }

                call(vm, handler, "endElement", &[uri, local, qname],
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V")?;

                for prefix in decls.iter().rev() {
                    let prefix_id = vm.heap.alloc_string(prefix);
                    call(vm, handler, "endPrefixMapping", &[prefix_id], "(Ljava/lang/String;)V")?;
                }
            }
            TEXT_NODE | CDATA_NODE => {
                let data = string_field(vm, node, "xmlNodeValue").unwrap_or_default();
                if node_type(vm, node) == CDATA_NODE && lexical != 0 {
                    call(vm, lexical, "startCDATA", &[], "()V")?;
                }

                let units: Vec<u16> = data.encode_utf16().collect();
                let length = units.len() as u32;
                let chars = vm.heap.alloc(DalvikObject::Array {
                    element_type: intern_class_name("C"),
                    data: ArrayData::Char(units),
                });
                call(vm, handler, "characters", &[chars, 0, length], "([CII)V")?;

                if node_type(vm, node) == CDATA_NODE && lexical != 0 {
                    call(vm, lexical, "endCDATA", &[], "()V")?;
                }
            }
            COMMENT_NODE => {
                if lexical != 0 {
                    let data = string_field(vm, node, "xmlNodeValue").unwrap_or_default();
                    let units: Vec<u16> = data.encode_utf16().collect();
                    let length = units.len() as u32;
                    let chars = vm.heap.alloc(DalvikObject::Array {
                        element_type: intern_class_name("C"),
                        data: ArrayData::Char(units),
                    });
                    call(vm, lexical, "comment", &[chars, 0, length], "([CII)V")?;
                }
            }
            PROCESSING_INSTRUCTION_NODE => {
                let target = vm.heap.alloc_string(string_field(vm, node, "xmlNodeName").as_deref().unwrap_or(""));
                let data = vm.heap.alloc_string(string_field(vm, node, "xmlNodeValue").as_deref().unwrap_or(""));
                call(vm, handler, "processingInstruction", &[target, data],
                    "(Ljava/lang/String;Ljava/lang/String;)V")?;
            }
            ENTITY_REFERENCE_NODE => {
                let name = vm.heap.alloc_string(string_field(vm, node, "xmlNodeName").as_deref().unwrap_or(""));
                call(vm, handler, "skippedEntity", &[name], "(Ljava/lang/String;)V")?;
            }
            _ => {}
        }

        Ok(())
    }

    call(vm, handler, "startDocument", &[], "()V")?;
    walk(vm, node, handler, lexical)?;
    call(vm, handler, "endDocument", &[], "()V")?;

    Ok(())
}

fn do_transform(vm: &mut Vm, transformer: u32, source: u32, result: u32) -> Result<(), String> {
    if source == 0 || result == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let source_class = class_of(vm, source);
    let node = source_document(vm, source)?;
    let result_class = class_of(vm, result);
    let mut props = output_properties(vm, transformer);
    if source_class != "javax/xml/transform/dom/DOMSource"
        && props.get("standalone-explicit").map(|value| value.as_str()) != Some("yes")
    {
        props.insert("standalone".to_string(), "omit".to_string());
    }

    match result_class.as_str() {
        "javax/xml/transform/stream/StreamResult" => {
            let text = serialize(vm, node, &props);
            let stream = field_u32(vm, result, F_STREAM);
            let writer = field_u32(vm, result, F_READER);
            let system_id = string_field(vm, result, F_SYSTEM);

            if writer != 0 {
                write_to_writer(vm, writer, &text)
            } else if stream != 0 {
                let encoding = props.get("encoding").map(|value| value.as_str()).unwrap_or("UTF-8");
                write_to_stream(vm, stream, &encode_output(&text, encoding))
            } else if let Some(system_id) = system_id {
                let path = system_id.strip_prefix("file:").unwrap_or(&system_id).to_string();
                let encoding = props.get("encoding").map(|value| value.as_str()).unwrap_or("UTF-8");
                std::fs::write(&path, encode_output(&text, encoding))
                    .map_err(|e| format!("java.io.IOException: {} ({})", path, e))
            } else {
                Err(transformer_exception(vm, "StreamResult has no stream, writer or system identifier"))
            }
        }
        "javax/xml/transform/dom/DOMResult" => {
            let target = field_u32(vm, result, F_NODE);
            if target == 0 {
                let doc = new_document(vm);
                if node_type(vm, node) == DOCUMENT_NODE {
                    for child in children(vm, node) {
                        if node_type(vm, child) != DOCUMENT_TYPE_NODE {
                            let copy = clone_node(vm, child, true, Some(doc));
                            super::dom::append_child(vm, doc, copy)?;
                        }
                    }
                } else {
                    let copy = clone_node(vm, node, true, Some(doc));
                    super::dom::append_child(vm, doc, copy)?;
                }

                set_field(vm, result, F_NODE, doc);
                Ok(())
            } else {
                let owner = if node_type(vm, target) == DOCUMENT_NODE {
                    target
                } else {
                    super::dom::owner_document(vm, target)
                };

                if node_type(vm, node) == DOCUMENT_NODE {
                    for child in children(vm, node) {
                        if node_type(vm, child) != DOCUMENT_TYPE_NODE {
                            let copy = clone_node(vm, child, true, Some(owner));
                            super::dom::append_child(vm, target, copy)?;
                        }
                    }
                } else {
                    let copy = clone_node(vm, node, true, Some(owner));
                    super::dom::append_child(vm, target, copy)?;
                }

                Ok(())
            }
        }
        "javax/xml/transform/sax/SAXResult" => {
            let handler = field_u32(vm, result, F_HANDLER);
            let lexical = field_u32(vm, result, F_LEXICAL);
            dispatch_dom_to_sax(vm, node, handler, lexical)
        }
        _ => Err(transformer_exception(vm, &format!("unsupported Result type {}", result_class.replace('/', ".")))),
    }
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
        ("javax/xml/transform/TransformerFactory", "newInstance") => {
            if !args.is_empty() {
                return Some(Err(transformer_configuration_exception(vm, "provider class loading is not supported")));
            }

            ret_id(alloc(vm, "javax/xml/transform/TransformerFactory"))
        }
        ("javax/xml/transform/TransformerFactory", "newTransformer") => {
            if args.len() <= 1 {
                ret_id(alloc(vm, "javax/xml/transform/Transformer"))
            } else {
                Some(Err(transformer_configuration_exception(vm, "XSLT stylesheet compilation is not supported")))
            }
        }
        ("javax/xml/transform/TransformerFactory", "newTemplates") => {
            Some(Err(transformer_configuration_exception(vm, "XSLT stylesheet compilation is not supported")))
        }
        ("javax/xml/transform/TransformerFactory", "getFeature") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            ret_bool(matches!(name.as_str(),
                "http://javax.xml.transform.dom.DOMSource/feature"
                | "http://javax.xml.transform.dom.DOMResult/feature"
                | "http://javax.xml.transform.sax.SAXSource/feature"
                | "http://javax.xml.transform.sax.SAXResult/feature"
                | "http://javax.xml.transform.stream.StreamSource/feature"
                | "http://javax.xml.transform.stream.StreamResult/feature"))
        }
        ("javax/xml/transform/TransformerFactory", "setFeature") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            if name == "http://javax.xml.XMLConstants/feature/secure-processing" {
                Some(Ok(None))
            } else {
                Some(Err(transformer_configuration_exception(vm, &format!("Feature '{}' is not recognized.", name))))
            }
        }
        ("javax/xml/transform/TransformerFactory", "setAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            if is_known_factory_attribute(&name) {
                set_field(vm, this, &format!("xmlFactoryAttr:{}", name), arg(&args, 2));
                Some(Ok(None))
            } else {
                Some(Err(format!("java.lang.IllegalArgumentException: Property '{}' is not recognized.", name)))
            }
        }
        ("javax/xml/transform/TransformerFactory", "getAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            if is_known_factory_attribute(&name) {
                ret_id(field_u32(vm, this, &format!("xmlFactoryAttr:{}", name)))
            } else {
                Some(Err(format!("java.lang.IllegalArgumentException: Property '{}' is not recognized.", name)))
            }
        }
        (_, "setErrorListener") => {
            set_field(vm, this, F_ERROR_LISTENER, arg(&args, 1));
            Some(Ok(None))
        }
        (_, "getErrorListener") => ret_id(field_u32(vm, this, F_ERROR_LISTENER)),
        (_, "setURIResolver") => {
            set_field(vm, this, F_URI_RESOLVER, arg(&args, 1));
            Some(Ok(None))
        }
        (_, "getURIResolver") => ret_id(field_u32(vm, this, F_URI_RESOLVER)),
        ("javax/xml/transform/Transformer", "transform") => {
            match do_transform(vm, this, arg(&args, 1), arg(&args, 2)) {
                Ok(()) => Some(Ok(None)),
                Err(error) => {
                    let listener = field_u32(vm, this, F_ERROR_LISTENER);
                    if listener != 0
                        && let Some(exception) = vm.caught_exception
                    {
                        let _ = invoke_instance_method_sig(vm, listener, "fatalError", &[exception],
                            Some("(Ljavax/xml/transform/TransformerException;)V"));
                        vm.caught_exception = Some(exception);
                    }

                    Some(Err(error))
                }
            }
        }
        ("javax/xml/transform/Transformer", "setOutputProperty") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let value = arg_string(vm, &args, 2).unwrap_or_default();
            set_string_field(vm, this, &format!("xmlOut:{}", name), Some(&value));
            Some(Ok(None))
        }
        ("javax/xml/transform/Transformer", "getOutputProperty") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let props = output_properties(vm, this);
            ret_string(vm, props.get(&name).cloned())
        }
        ("javax/xml/transform/Transformer", "getOutputProperties") => {
            let props = output_properties(vm, this);
            let id = alloc(vm, "java/util/Properties");
            for (key, value) in props {
                let key_id = vm.heap.alloc_string(&key);
                let value_id = vm.heap.alloc_string(&value);
                let _ = invoke_instance_method_sig(vm, id, "setProperty", &[key_id, value_id],
                    Some("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/Object;"));
            }

            ret_id(id)
        }
        ("javax/xml/transform/Transformer", "setOutputProperties") => {
            let properties = arg(&args, 1);
            if properties != 0 {
                for key in ["method", "version", "encoding", "omit-xml-declaration", "standalone",
                            "doctype-public", "doctype-system", "cdata-section-elements", "indent",
                            "media-type", "{http://xml.apache.org/xslt}indent-amount"] {
                    let key_id = vm.heap.alloc_string(key);
                    if let Ok(value) = invoke_instance_method_sig(vm, properties, "getProperty", &[key_id],
                        Some("(Ljava/lang/String;)Ljava/lang/String;"))
                        && value != 0
                    {
                        let text = string_arg(vm, value as u32);
                        set_string_field(vm, this, &format!("xmlOut:{}", key), Some(&text));
                    }
                }
            }

            Some(Ok(None))
        }
        ("javax/xml/transform/Transformer", "setParameter") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            set_field(vm, this, &format!("xmlParam:{}", name), arg(&args, 2));
            Some(Ok(None))
        }
        ("javax/xml/transform/Transformer", "getParameter") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            ret_id(field_u32(vm, this, &format!("xmlParam:{}", name)))
        }
        ("javax/xml/transform/Transformer", "clearParameters") => Some(Ok(None)),
        ("javax/xml/transform/Transformer", "reset") => Some(Ok(None)),
        ("javax/xml/transform/dom/DOMSource", "<init>") => {
            if args.len() >= 2 {
                set_field(vm, this, F_NODE, arg(&args, 1));
            }

            if args.len() >= 3 {
                let system = arg_string(vm, &args, 2);
                set_string_field(vm, this, F_SYSTEM, system.as_deref());
            }

            Some(Ok(None))
        }
        ("javax/xml/transform/dom/DOMSource", "getNode") => ret_id(field_u32(vm, this, F_NODE)),
        ("javax/xml/transform/dom/DOMSource", "setNode") => {
            set_field(vm, this, F_NODE, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/dom/DOMResult", "<init>") => {
            if args.len() >= 2 {
                set_field(vm, this, F_NODE, arg(&args, 1));
            }

            if args.len() >= 3 {
                let system = arg_string(vm, &args, 2);
                set_string_field(vm, this, F_SYSTEM, system.as_deref());
            }

            Some(Ok(None))
        }
        ("javax/xml/transform/dom/DOMResult", "getNode") => ret_id(field_u32(vm, this, F_NODE)),
        ("javax/xml/transform/dom/DOMResult", "setNode") => {
            set_field(vm, this, F_NODE, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/stream/StreamSource", "<init>") => {
            init_stream_source(vm, this, &args, sig.as_deref());
            Some(Ok(None))
        }
        ("javax/xml/transform/stream/StreamSource", "getInputStream") => ret_id(field_u32(vm, this, F_STREAM)),
        ("javax/xml/transform/stream/StreamSource", "setInputStream") => {
            set_field(vm, this, F_STREAM, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/stream/StreamSource", "getReader") => ret_id(field_u32(vm, this, F_READER)),
        ("javax/xml/transform/stream/StreamSource", "setReader") => {
            set_field(vm, this, F_READER, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/stream/StreamSource", "getPublicId") => ret_string(vm, string_field(vm, this, F_PUBLIC)),
        ("javax/xml/transform/stream/StreamSource", "setPublicId") => {
            let value = arg_string(vm, &args, 1);
            set_string_field(vm, this, F_PUBLIC, value.as_deref());
            Some(Ok(None))
        }
        ("javax/xml/transform/stream/StreamResult", "<init>") => {
            init_stream_result(vm, this, &args, sig.as_deref());
            Some(Ok(None))
        }
        ("javax/xml/transform/stream/StreamResult", "getOutputStream") => ret_id(field_u32(vm, this, F_STREAM)),
        ("javax/xml/transform/stream/StreamResult", "setOutputStream") => {
            set_field(vm, this, F_STREAM, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/stream/StreamResult", "getWriter") => ret_id(field_u32(vm, this, F_READER)),
        ("javax/xml/transform/stream/StreamResult", "setWriter") => {
            set_field(vm, this, F_READER, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/sax/SAXSource", "<init>") => {
            match sig.as_deref() {
                Some("(Lorg/xml/sax/XMLReader;Lorg/xml/sax/InputSource;)V") => {
                    set_field(vm, this, F_READER, arg(&args, 1));
                    set_field(vm, this, F_INPUT_SOURCE, arg(&args, 2));
                }
                Some("(Lorg/xml/sax/InputSource;)V") => set_field(vm, this, F_INPUT_SOURCE, arg(&args, 1)),
                _ => {}
            }

            Some(Ok(None))
        }
        ("javax/xml/transform/sax/SAXSource", "getXMLReader") => ret_id(field_u32(vm, this, F_READER)),
        ("javax/xml/transform/sax/SAXSource", "setXMLReader") => {
            set_field(vm, this, F_READER, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/sax/SAXSource", "getInputSource") => ret_id(field_u32(vm, this, F_INPUT_SOURCE)),
        ("javax/xml/transform/sax/SAXSource", "setInputSource") => {
            set_field(vm, this, F_INPUT_SOURCE, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/sax/SAXSource", "sourceToInputSource") if is_static => {
            let source = arg(&args, 0);
            match class_of(vm, source).as_str() {
                "javax/xml/transform/sax/SAXSource" => ret_id(field_u32(vm, source, F_INPUT_SOURCE)),
                "javax/xml/transform/stream/StreamSource" => {
                    let input = alloc(vm, "org/xml/sax/InputSource");
                    set_field(vm, input, "xmlByteStream", field_u32(vm, source, F_STREAM));
                    set_field(vm, input, "xmlCharStream", field_u32(vm, source, F_READER));
                    let system = string_field(vm, source, F_SYSTEM);
                    set_string_field(vm, input, F_SYSTEM, system.as_deref());
                    let public = string_field(vm, source, F_PUBLIC);
                    set_string_field(vm, input, F_PUBLIC, public.as_deref());
                    ret_id(input)
                }
                _ => ret_id(0),
            }
        }
        ("javax/xml/transform/sax/SAXResult", "<init>") => {
            if args.len() >= 2 {
                set_field(vm, this, F_HANDLER, arg(&args, 1));
            }

            Some(Ok(None))
        }
        ("javax/xml/transform/sax/SAXResult", "getHandler") => ret_id(field_u32(vm, this, F_HANDLER)),
        ("javax/xml/transform/sax/SAXResult", "setHandler") => {
            set_field(vm, this, F_HANDLER, arg(&args, 1));
            Some(Ok(None))
        }
        ("javax/xml/transform/sax/SAXResult", "getLexicalHandler") => ret_id(field_u32(vm, this, F_LEXICAL)),
        ("javax/xml/transform/sax/SAXResult", "setLexicalHandler") => {
            set_field(vm, this, F_LEXICAL, arg(&args, 1));
            Some(Ok(None))
        }
        (_, "getSystemId") if class.starts_with("javax/xml/transform/") => {
            ret_string(vm, string_field(vm, this, F_SYSTEM))
        }
        (_, "setSystemId") if class.starts_with("javax/xml/transform/") => {
            let value = arg_string(vm, &args, 1);
            set_string_field(vm, this, F_SYSTEM, value.as_deref());
            Some(Ok(None))
        }
        ("javax/xml/transform/TransformerException", "<init>")
        | ("javax/xml/transform/TransformerConfigurationException", "<init>") => {
            init_transformer_exception(vm, this, &args, sig.as_deref());
            Some(Ok(None))
        }
        ("javax/xml/transform/TransformerException", "getLocator") => ret_id(field_u32(vm, this, F_LOCATOR)),
        ("javax/xml/transform/TransformerException", "getLocationAsString") => ret_string(vm, None),
        ("javax/xml/transform/TransformerFactoryConfigurationError", "<init>") => {
            let message = arg_string(vm, &args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
            Some(Ok(None))
        }
        _ => {
            let _ = XmlEvent::EndDocument;
            None
        }
    }
}

fn is_known_factory_attribute(name: &str) -> bool {
    matches!(name,
        "http://javax.xml.XMLConstants/property/accessExternalDTD"
        | "http://javax.xml.XMLConstants/property/accessExternalSchema"
        | "http://javax.xml.XMLConstants/property/accessExternalStylesheet"
        | "http://xml.apache.org/xalan/features/incremental"
        | "http://xml.apache.org/xalan/features/optimize")
}

fn init_stream_source(vm: &mut Vm, this: u32, args: &[u32], sig: Option<&str>) {
    match sig {
        Some("(Ljava/io/InputStream;)V") => set_field(vm, this, F_STREAM, arg(args, 1)),
        Some("(Ljava/io/Reader;)V") => set_field(vm, this, F_READER, arg(args, 1)),
        Some("(Ljava/io/File;)V") => {
            if let Some(path) = get_file_path(vm, arg(args, 1)) {
                set_string_field(vm, this, F_SYSTEM, Some(&format!("file:{}", path)));
            }
        }
        Some("(Ljava/lang/String;)V") => {
            let system = arg_string(vm, args, 1);
            set_string_field(vm, this, F_SYSTEM, system.as_deref());
        }
        Some("(Ljava/io/InputStream;Ljava/lang/String;)V") => {
            set_field(vm, this, F_STREAM, arg(args, 1));
            let system = arg_string(vm, args, 2);
            set_string_field(vm, this, F_SYSTEM, system.as_deref());
        }
        Some("(Ljava/io/Reader;Ljava/lang/String;)V") => {
            set_field(vm, this, F_READER, arg(args, 1));
            let system = arg_string(vm, args, 2);
            set_string_field(vm, this, F_SYSTEM, system.as_deref());
        }
        _ => {}
    }
}

fn init_stream_result(vm: &mut Vm, this: u32, args: &[u32], sig: Option<&str>) {
    match sig {
        Some("(Ljava/io/OutputStream;)V") => set_field(vm, this, F_STREAM, arg(args, 1)),
        Some("(Ljava/io/Writer;)V") => set_field(vm, this, F_READER, arg(args, 1)),
        Some("(Ljava/io/File;)V") => {
            if let Some(path) = get_file_path(vm, arg(args, 1)) {
                set_string_field(vm, this, F_SYSTEM, Some(&path));
            }
        }
        Some("(Ljava/lang/String;)V") => {
            let system = arg_string(vm, args, 1);
            set_string_field(vm, this, F_SYSTEM, system.as_deref());
        }
        _ => {}
    }
}

fn init_transformer_exception(vm: &mut Vm, this: u32, args: &[u32], sig: Option<&str>) {
    match sig {
        Some("(Ljava/lang/String;)V") => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
        }
        Some("(Ljava/lang/Throwable;)V") => {
            set_field(vm, this, "xmlException", arg(args, 1));
            let message = string_field(vm, arg(args, 1), "detailMessage").unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
        }
        Some("(Ljava/lang/String;Ljava/lang/Throwable;)V") => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
            set_field(vm, this, "xmlException", arg(args, 2));
        }
        Some("(Ljava/lang/String;Ljavax/xml/transform/SourceLocator;)V") => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
            set_field(vm, this, F_LOCATOR, arg(args, 2));
        }
        Some("(Ljava/lang/String;Ljavax/xml/transform/SourceLocator;Ljava/lang/Throwable;)V") => {
            let message = arg_string(vm, args, 1).unwrap_or_default();
            set_string_field(vm, this, "detailMessage", Some(&message));
            set_field(vm, this, F_LOCATOR, arg(args, 2));
            set_field(vm, this, "xmlException", arg(args, 3));
        }
        _ => {}
    }
}
