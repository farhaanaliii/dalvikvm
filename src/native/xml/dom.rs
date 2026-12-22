// org.w3c.dom on heap objects. Every node is a heap instance whose
// fields hold child, parent, owner-document and attribute object
// ids, so identity is the heap id and GC tracing follows the same
// field graph guest code sees. Child and attribute lists live in
// object arrays referenced from fields; NodeList and NamedNodeMap
// are live views computed from the owner on every access.

use crate::interp::invoke_instance_method_sig;
use crate::native::call::NativeCall;
use crate::native::common::{field_u32, set_field};
use crate::vm::{intern_class_name, ArrayData, DalvikObject, InstanceFields, Vm};

use super::parser::{split_qname, valid_qname, valid_xml_name, XmlEvent, XMLNS_NAMESPACE, XML_NAMESPACE};
use super::{arg, arg_string, preset_exception, ret_bool, ret_id, ret_int, ret_string, DomBuildOptions, NativeResult};

pub(crate) const ELEMENT_NODE: i32 = 1;
pub(crate) const ATTRIBUTE_NODE: i32 = 2;
pub(crate) const TEXT_NODE: i32 = 3;
pub(crate) const CDATA_NODE: i32 = 4;
pub(crate) const ENTITY_REFERENCE_NODE: i32 = 5;
pub(crate) const ENTITY_NODE: i32 = 6;
pub(crate) const PROCESSING_INSTRUCTION_NODE: i32 = 7;
pub(crate) const COMMENT_NODE: i32 = 8;
pub(crate) const DOCUMENT_NODE: i32 = 9;
pub(crate) const DOCUMENT_TYPE_NODE: i32 = 10;
pub(crate) const DOCUMENT_FRAGMENT_NODE: i32 = 11;
pub(crate) const NOTATION_NODE: i32 = 12;

const INDEX_SIZE_ERR: i32 = 1;
const HIERARCHY_REQUEST_ERR: i32 = 3;
const WRONG_DOCUMENT_ERR: i32 = 4;
const INVALID_CHARACTER_ERR: i32 = 5;
const NO_MODIFICATION_ALLOWED_ERR: i32 = 7;
const NOT_FOUND_ERR: i32 = 8;
const NOT_SUPPORTED_ERR: i32 = 9;
const INUSE_ATTRIBUTE_ERR: i32 = 10;
const NAMESPACE_ERR: i32 = 14;

const F_TYPE: &str = "xmlNodeType";
const F_NAME: &str = "xmlNodeName";
const F_VALUE: &str = "xmlNodeValue";
const F_PREFIX: &str = "xmlPrefix";
const F_LOCAL: &str = "xmlLocalName";
const F_NS: &str = "xmlNamespaceUri";
const F_PARENT: &str = "xmlParent";
const F_OWNER_DOC: &str = "xmlOwnerDocument";
const F_CHILDREN: &str = "xmlChildren";
const F_ATTRS: &str = "xmlAttributes";
const F_OWNER_ELEM: &str = "xmlOwnerElement";
const F_SPECIFIED: &str = "xmlSpecified";
const F_IS_ID: &str = "xmlIsId";
const F_READONLY: &str = "xmlReadonly";
const F_WS_CONTENT: &str = "xmlElementContentWhitespace";
const F_DOCTYPE: &str = "xmlDoctype";
const F_ENCODING: &str = "xmlEncoding";
const F_INPUT_ENCODING: &str = "xmlInputEncoding";
const F_VERSION: &str = "xmlVersion";
const F_STANDALONE: &str = "xmlStandalone";
const F_DOC_URI: &str = "xmlDocumentUri";
const F_IMPL: &str = "xmlImplementation";
const F_STRICT: &str = "xmlStrictErrorChecking";
const F_DOM_CONFIG: &str = "xmlDomConfig";
const F_PUBLIC: &str = "xmlPublicId";
const F_SYSTEM: &str = "xmlSystemId";
const F_SUBSET: &str = "xmlInternalSubset";
const F_ENTITIES: &str = "xmlEntities";
const F_NOTATIONS: &str = "xmlNotations";
const F_NOTATION: &str = "xmlNotationName";
const F_LIST_OWNER: &str = "xmlListOwner";
const F_LIST_KIND: &str = "xmlListKind";
const F_LIST_NAME: &str = "xmlListName";
const F_LIST_NS: &str = "xmlListNamespace";
const F_MAP_OWNER: &str = "xmlMapOwner";
const F_MAP_KIND: &str = "xmlMapKind";

pub(crate) fn dom_exception(vm: &mut Vm, code: i32, message: &str) -> String {
    let name = match code {
        INDEX_SIZE_ERR => "INDEX_SIZE_ERR",
        HIERARCHY_REQUEST_ERR => "HIERARCHY_REQUEST_ERR",
        WRONG_DOCUMENT_ERR => "WRONG_DOCUMENT_ERR",
        INVALID_CHARACTER_ERR => "INVALID_CHARACTER_ERR",
        NO_MODIFICATION_ALLOWED_ERR => "NO_MODIFICATION_ALLOWED_ERR",
        NOT_FOUND_ERR => "NOT_FOUND_ERR",
        NOT_SUPPORTED_ERR => "NOT_SUPPORTED_ERR",
        INUSE_ATTRIBUTE_ERR => "INUSE_ATTRIBUTE_ERR",
        NAMESPACE_ERR => "NAMESPACE_ERR",
        _ => "DOMException",
    };
    let full = format!("{}: {}", name, message);
    preset_exception(vm, "Lorg/w3c/dom/DOMException;", &[("code", code as u32)], &full);
    format!("org.w3c.dom.DOMException: {}", full)
}

pub(crate) fn class_of(vm: &Vm, id: u32) -> String {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, .. }) => crate::native::common::clean_class_name(class_name).to_string(),
        Some(DalvikObject::String(_)) => "java/lang/String".to_string(),
        _ => String::new(),
    }
}

pub(crate) fn node_type(vm: &Vm, id: u32) -> i32 {
    field_u32(vm, id, F_TYPE) as i32
}

pub(crate) fn is_node(vm: &Vm, id: u32) -> bool {
    id != 0 && node_type(vm, id) != 0 && class_of(vm, id).starts_with("org/w3c/dom/")
}

pub(crate) fn string_field(vm: &Vm, id: u32, name: &str) -> Option<String> {
    let value_id = field_u32(vm, id, name);
    if value_id == 0 {
        None
    } else {
        vm.heap.get_string(value_id).map(|s| s.to_string())
    }
}

pub(crate) fn set_string_field(vm: &mut Vm, id: u32, name: &str, value: Option<&str>) {
    let value_id = match value {
        Some(text) => vm.heap.alloc_string(text),
        None => 0,
    };
    set_field(vm, id, name, value_id);
}

fn alloc_object_array(vm: &mut Vm, ids: &[u32]) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/Object;"),
        data: ArrayData::Object(ids.to_vec()),
    })
}

fn id_list_field(vm: &Vm, id: u32, name: &str) -> Vec<u32> {
    let array_id = field_u32(vm, id, name);
    match vm.heap.get(array_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) => ids.clone(),
        _ => Vec::new(),
    }
}

fn set_id_list_field(vm: &mut Vm, id: u32, name: &str, ids: &[u32]) {
    let array_id = alloc_object_array(vm, ids);
    set_field(vm, id, name, array_id);
}

pub(crate) fn children(vm: &Vm, id: u32) -> Vec<u32> {
    id_list_field(vm, id, F_CHILDREN)
}

fn last_child(vm: &Vm, id: u32) -> Option<u32> {
    let array_id = field_u32(vm, id, F_CHILDREN);
    match vm.heap.get(array_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) => ids.last().copied(),
        _ => None,
    }
}

// Append in place: cloning the child list on every append makes building
// a document with N siblings copy O(N^2) ids.
fn push_child(vm: &mut Vm, parent: u32, child: u32) {
    let array_id = field_u32(vm, parent, F_CHILDREN);
    if let Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) = vm.heap.get_mut(array_id) {
        ids.push(child);
        return;
    }

    set_children(vm, parent, &[child]);
}

fn set_children(vm: &mut Vm, id: u32, ids: &[u32]) {
    set_id_list_field(vm, id, F_CHILDREN, ids);
}

pub(crate) fn attributes(vm: &Vm, id: u32) -> Vec<u32> {
    id_list_field(vm, id, F_ATTRS)
}

fn set_attributes(vm: &mut Vm, id: u32, ids: &[u32]) {
    set_id_list_field(vm, id, F_ATTRS, ids);
}

pub(crate) fn parent_of(vm: &Vm, id: u32) -> u32 {
    field_u32(vm, id, F_PARENT)
}

pub(crate) fn owner_document(vm: &Vm, id: u32) -> u32 {
    if node_type(vm, id) == DOCUMENT_NODE {
        0
    } else {
        field_u32(vm, id, F_OWNER_DOC)
    }
}

fn document_of(vm: &Vm, id: u32) -> u32 {
    if node_type(vm, id) == DOCUMENT_NODE {
        id
    } else {
        field_u32(vm, id, F_OWNER_DOC)
    }
}

fn alloc_node(vm: &mut Vm, class: &str, node_type_value: i32, name: &str, owner_doc: u32) -> u32 {
    let id = vm.alloc_instance(&format!("L{};", class), InstanceFields::default());
    set_field(vm, id, F_TYPE, node_type_value as u32);
    set_string_field(vm, id, F_NAME, Some(name));
    set_field(vm, id, F_OWNER_DOC, owner_doc);
    set_field(vm, id, F_PARENT, 0);
    set_children(vm, id, &[]);
    id
}

pub(crate) fn new_document(vm: &mut Vm) -> u32 {
    let id = alloc_node(vm, "org/w3c/dom/Document", DOCUMENT_NODE, "#document", 0);
    set_field(vm, id, F_STRICT, 1);
    set_string_field(vm, id, F_VERSION, Some("1.0"));
    id
}

pub(crate) fn new_document_type(vm: &mut Vm, name: &str, public_id: Option<&str>, system_id: Option<&str>, owner_doc: u32) -> u32 {
    let id = alloc_node(vm, "org/w3c/dom/DocumentType", DOCUMENT_TYPE_NODE, name, owner_doc);
    set_string_field(vm, id, F_PUBLIC, public_id);
    set_string_field(vm, id, F_SYSTEM, system_id);
    set_id_list_field(vm, id, F_ENTITIES, &[]);
    set_id_list_field(vm, id, F_NOTATIONS, &[]);
    id
}

fn check_qname(vm: &mut Vm, namespace_uri: Option<&str>, qname: &str) -> Result<(Option<String>, Option<String>), String> {
    if !valid_qname(qname, true) {
        return Err(dom_exception(vm, INVALID_CHARACTER_ERR, &format!("invalid qualified name '{}'", qname)));
    }

    let (prefix, local) = split_qname(qname);
    match (&prefix, namespace_uri) {
        (Some(prefix), None) => {
            let _ = prefix;
            Err(dom_exception(vm, NAMESPACE_ERR, "qualified name with a prefix requires a namespace URI"))
        }
        (Some(prefix), Some(uri)) => {
            if prefix == "xml" && uri != XML_NAMESPACE {
                return Err(dom_exception(vm, NAMESPACE_ERR, "the 'xml' prefix must be bound to its standard URI"));
            }

            if prefix == "xmlns" && uri != XMLNS_NAMESPACE {
                return Err(dom_exception(vm, NAMESPACE_ERR, "the 'xmlns' prefix must be bound to its standard URI"));
            }

            if uri == XMLNS_NAMESPACE && prefix != "xmlns" {
                return Err(dom_exception(vm, NAMESPACE_ERR, "only the 'xmlns' prefix may be bound to the xmlns namespace URI"));
            }

            Ok((Some(prefix.clone()), Some(local)))
        }
        (None, _) => {
            if qname == "xmlns" && namespace_uri.is_some_and(|uri| uri != XMLNS_NAMESPACE) {
                return Err(dom_exception(vm, NAMESPACE_ERR, "'xmlns' must be bound to the xmlns namespace URI"));
            }

            Ok((None, Some(local)))
        }
    }
}

pub(crate) fn create_element(vm: &mut Vm, doc: u32, qname: &str) -> Result<u32, String> {
    if !valid_xml_name(qname) {
        return Err(dom_exception(vm, INVALID_CHARACTER_ERR, &format!("invalid element name '{}'", qname)));
    }

    Ok(alloc_node(vm, "org/w3c/dom/Element", ELEMENT_NODE, qname, doc))
}

pub(crate) fn create_element_ns(vm: &mut Vm, doc: u32, namespace_uri: Option<&str>, qname: &str) -> Result<u32, String> {
    let namespace_uri = namespace_uri.filter(|uri| !uri.is_empty());
    let (prefix, local) = check_qname(vm, namespace_uri, qname)?;
    let id = alloc_node(vm, "org/w3c/dom/Element", ELEMENT_NODE, qname, doc);
    set_string_field(vm, id, F_PREFIX, prefix.as_deref());
    set_string_field(vm, id, F_LOCAL, local.as_deref());
    set_string_field(vm, id, F_NS, namespace_uri);
    Ok(id)
}

pub(crate) fn create_attribute(vm: &mut Vm, doc: u32, qname: &str) -> Result<u32, String> {
    if !valid_xml_name(qname) {
        return Err(dom_exception(vm, INVALID_CHARACTER_ERR, &format!("invalid attribute name '{}'", qname)));
    }

    let id = alloc_node(vm, "org/w3c/dom/Attr", ATTRIBUTE_NODE, qname, doc);
    set_string_field(vm, id, F_VALUE, Some(""));
    set_field(vm, id, F_SPECIFIED, 1);
    let text = create_text(vm, doc, "");
    set_field(vm, text, F_PARENT, id);
    set_children(vm, id, &[text]);
    Ok(id)
}

pub(crate) fn create_attribute_ns(vm: &mut Vm, doc: u32, namespace_uri: Option<&str>, qname: &str) -> Result<u32, String> {
    let namespace_uri = namespace_uri.filter(|uri| !uri.is_empty());
    let (prefix, local) = check_qname(vm, namespace_uri, qname)?;
    let id = create_attribute(vm, doc, qname)?;
    set_string_field(vm, id, F_PREFIX, prefix.as_deref());
    set_string_field(vm, id, F_LOCAL, local.as_deref());
    set_string_field(vm, id, F_NS, namespace_uri);
    Ok(id)
}

pub(crate) fn create_text(vm: &mut Vm, doc: u32, data: &str) -> u32 {
    let id = alloc_node(vm, "org/w3c/dom/Text", TEXT_NODE, "#text", doc);
    set_string_field(vm, id, F_VALUE, Some(data));
    id
}

pub(crate) fn create_cdata(vm: &mut Vm, doc: u32, data: &str) -> u32 {
    let id = alloc_node(vm, "org/w3c/dom/CDATASection", CDATA_NODE, "#cdata-section", doc);
    set_string_field(vm, id, F_VALUE, Some(data));
    id
}

pub(crate) fn create_comment(vm: &mut Vm, doc: u32, data: &str) -> u32 {
    let id = alloc_node(vm, "org/w3c/dom/Comment", COMMENT_NODE, "#comment", doc);
    set_string_field(vm, id, F_VALUE, Some(data));
    id
}

pub(crate) fn create_pi(vm: &mut Vm, doc: u32, target: &str, data: &str) -> Result<u32, String> {
    if !valid_xml_name(target) || target.eq_ignore_ascii_case("xml") {
        return Err(dom_exception(vm, INVALID_CHARACTER_ERR, &format!("invalid processing instruction target '{}'", target)));
    }

    if data.contains("?>") {
        return Err(dom_exception(vm, INVALID_CHARACTER_ERR, "processing instruction data must not contain '?>'"));
    }

    let id = alloc_node(vm, "org/w3c/dom/ProcessingInstruction", PROCESSING_INSTRUCTION_NODE, target, doc);
    set_string_field(vm, id, F_VALUE, Some(data));
    Ok(id)
}

fn set_attr_value(vm: &mut Vm, attr: u32, value: &str) {
    set_string_field(vm, attr, F_VALUE, Some(value));
    set_field(vm, attr, F_SPECIFIED, 1);

    let kids = children(vm, attr);
    if let Some(&text) = kids.first() {
        set_string_field(vm, text, F_VALUE, Some(value));
    } else {
        let doc = owner_document(vm, attr);
        let text = create_text(vm, doc, value);
        set_field(vm, text, F_PARENT, attr);
        set_children(vm, attr, &[text]);
    }
}

fn is_ancestor(vm: &Vm, maybe_ancestor: u32, node: u32) -> bool {
    let mut current = parent_of(vm, node);
    while current != 0 {
        if current == maybe_ancestor {
            return true;
        }

        current = parent_of(vm, current);
    }

    false
}

fn check_insert(vm: &mut Vm, parent: u32, child: u32) -> Result<(), String> {
    if child == 0 || !is_node(vm, child) {
        return Err("java.lang.NullPointerException".to_string());
    }

    if field_u32(vm, parent, F_READONLY) != 0 {
        return Err(dom_exception(vm, NO_MODIFICATION_ALLOWED_ERR, "node is read-only"));
    }

    let parent_type = node_type(vm, parent);
    let child_type = node_type(vm, child);

    let allowed = match parent_type {
        DOCUMENT_NODE => matches!(child_type, ELEMENT_NODE | PROCESSING_INSTRUCTION_NODE | COMMENT_NODE | DOCUMENT_TYPE_NODE),
        ELEMENT_NODE | DOCUMENT_FRAGMENT_NODE | ENTITY_REFERENCE_NODE | ENTITY_NODE => {
            matches!(child_type, ELEMENT_NODE | TEXT_NODE | CDATA_NODE | ENTITY_REFERENCE_NODE | PROCESSING_INSTRUCTION_NODE | COMMENT_NODE)
        }
        ATTRIBUTE_NODE => matches!(child_type, TEXT_NODE | ENTITY_REFERENCE_NODE),
        _ => false,
    };
    if !allowed {
        return Err(dom_exception(vm, HIERARCHY_REQUEST_ERR, "node type cannot be inserted here"));
    }

    if child == parent || is_ancestor(vm, child, parent) {
        return Err(dom_exception(vm, HIERARCHY_REQUEST_ERR, "cannot insert a node into itself or its descendant"));
    }

    let parent_doc = document_of(vm, parent);
    let child_doc = document_of(vm, child);
    if child_doc != 0 && parent_doc != 0 && child_doc != parent_doc {
        return Err(dom_exception(vm, WRONG_DOCUMENT_ERR, "node belongs to a different document"));
    }

    if parent_type == DOCUMENT_NODE {
        let kids = children(vm, parent);
        if child_type == ELEMENT_NODE && kids.iter().any(|&k| node_type(vm, k) == ELEMENT_NODE && k != child) {
            return Err(dom_exception(vm, HIERARCHY_REQUEST_ERR, "document already has a root element"));
        }

        if child_type == DOCUMENT_TYPE_NODE && kids.iter().any(|&k| node_type(vm, k) == DOCUMENT_TYPE_NODE && k != child) {
            return Err(dom_exception(vm, HIERARCHY_REQUEST_ERR, "document already has a document type"));
        }
    }

    Ok(())
}

fn detach(vm: &mut Vm, child: u32) {
    let parent = parent_of(vm, child);
    if parent != 0 {
        let mut kids = children(vm, parent);
        kids.retain(|&k| k != child);
        set_children(vm, parent, &kids);
        set_field(vm, child, F_PARENT, 0);
    }
}

fn insert_at(vm: &mut Vm, parent: u32, child: u32, index: usize) {
    detach(vm, child);

    if node_type(vm, child) == DOCUMENT_FRAGMENT_NODE {
        let fragment_kids = children(vm, child);
        set_children(vm, child, &[]);

        let mut kids = children(vm, parent);
        for (offset, &kid) in fragment_kids.iter().enumerate() {
            set_field(vm, kid, F_PARENT, parent);
            kids.insert(index + offset, kid);
        }

        set_children(vm, parent, &kids);
        return;
    }

    let mut kids = children(vm, parent);
    let index = index.min(kids.len());
    kids.insert(index, child);
    set_children(vm, parent, &kids);
    set_field(vm, child, F_PARENT, parent);

    if node_type(vm, child) == DOCUMENT_TYPE_NODE && node_type(vm, parent) == DOCUMENT_NODE {
        set_field(vm, parent, F_DOCTYPE, child);
        if owner_document(vm, child) == 0 {
            set_field(vm, child, F_OWNER_DOC, parent);
        }
    }
}

pub(crate) fn append_child(vm: &mut Vm, parent: u32, child: u32) -> Result<u32, String> {
    if node_type(vm, child) == DOCUMENT_FRAGMENT_NODE {
        for kid in children(vm, child) {
            check_insert(vm, parent, kid)?;
        }
    } else {
        check_insert(vm, parent, child)?;
    }

    detach(vm, child);
    if node_type(vm, child) == DOCUMENT_FRAGMENT_NODE {
        let fragment_kids = children(vm, child);
        set_children(vm, child, &[]);
        for kid in fragment_kids {
            set_field(vm, kid, F_PARENT, parent);
            push_child(vm, parent, kid);
        }

        return Ok(child);
    }

    push_child(vm, parent, child);
    set_field(vm, child, F_PARENT, parent);
    if node_type(vm, child) == DOCUMENT_TYPE_NODE && node_type(vm, parent) == DOCUMENT_NODE {
        set_field(vm, parent, F_DOCTYPE, child);
        if owner_document(vm, child) == 0 {
            set_field(vm, child, F_OWNER_DOC, parent);
        }
    }

    Ok(child)
}

pub(crate) fn insert_before(vm: &mut Vm, parent: u32, child: u32, reference: u32) -> Result<u32, String> {
    if reference == 0 {
        return append_child(vm, parent, child);
    }

    if parent_of(vm, reference) != parent {
        return Err(dom_exception(vm, NOT_FOUND_ERR, "reference node is not a child of this node"));
    }

    if child == reference {
        return Ok(child);
    }

    if node_type(vm, child) == DOCUMENT_FRAGMENT_NODE {
        for kid in children(vm, child) {
            check_insert(vm, parent, kid)?;
        }
    } else {
        check_insert(vm, parent, child)?;
    }

    let kids = children(vm, parent);
    let index = kids.iter().position(|&k| k == reference).expect("reference child");
    insert_at(vm, parent, child, index);
    Ok(child)
}

pub(crate) fn remove_child(vm: &mut Vm, parent: u32, child: u32) -> Result<u32, String> {
    if field_u32(vm, parent, F_READONLY) != 0 {
        return Err(dom_exception(vm, NO_MODIFICATION_ALLOWED_ERR, "node is read-only"));
    }

    if child == 0 || parent_of(vm, child) != parent {
        return Err(dom_exception(vm, NOT_FOUND_ERR, "node is not a child of this node"));
    }

    detach(vm, child);
    if node_type(vm, child) == DOCUMENT_TYPE_NODE && field_u32(vm, parent, F_DOCTYPE) == child {
        set_field(vm, parent, F_DOCTYPE, 0);
    }

    Ok(child)
}

pub(crate) fn replace_child(vm: &mut Vm, parent: u32, new_child: u32, old_child: u32) -> Result<u32, String> {
    if old_child == 0 || parent_of(vm, old_child) != parent {
        return Err(dom_exception(vm, NOT_FOUND_ERR, "node to replace is not a child of this node"));
    }

    if new_child == old_child {
        return Ok(old_child);
    }

    insert_before(vm, parent, new_child, old_child)?;
    remove_child(vm, parent, old_child)
}

pub(crate) fn normalize_node(vm: &mut Vm, node: u32) {
    for attr in attributes(vm, node) {
        normalize_node(vm, attr);
    }

    let kids = children(vm, node);
    let mut merged: Vec<u32> = Vec::new();

    for kid in kids {
        if node_type(vm, kid) == TEXT_NODE {
            let data = string_field(vm, kid, F_VALUE).unwrap_or_default();
            if data.is_empty() {
                set_field(vm, kid, F_PARENT, 0);
                continue;
            }

            if let Some(&last) = merged.last()
                && node_type(vm, last) == TEXT_NODE
            {
                let combined = format!("{}{}", string_field(vm, last, F_VALUE).unwrap_or_default(), data);
                set_string_field(vm, last, F_VALUE, Some(&combined));
                set_field(vm, kid, F_PARENT, 0);
                continue;
            }
        }

        merged.push(kid);
    }

    set_children(vm, node, &merged);

    for kid in merged {
        normalize_node(vm, kid);
    }
}

fn copy_user_data(vm: &mut Vm, from: u32, to: u32, operation: i32) {
    let entries: Vec<(String, u32, u32)> = match vm.heap.get(from) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iter()
            .filter_map(|(name, &value)| name.strip_prefix("xmlUserData:").map(|key| (key.to_string(), value, 0)))
            .collect(),
        _ => Vec::new(),
    };

    for (key, value, _) in entries {
        let handler = field_u32(vm, from, &format!("xmlUserDataHandler:{}", key));
        if handler != 0 {
            let key_id = vm.heap.alloc_string(&key);
            let _ = invoke_instance_method_sig(
                vm,
                handler,
                "handle",
                &[operation as u32, key_id, value, from, to],
                Some("(ILjava/lang/String;Ljava/lang/Object;Lorg/w3c/dom/Node;Lorg/w3c/dom/Node;)V"),
            );
        }
    }
}

pub(crate) fn clone_node(vm: &mut Vm, node: u32, deep: bool, new_owner_doc: Option<u32>) -> u32 {
    let class = class_of(vm, node);
    let owner = new_owner_doc.unwrap_or_else(|| owner_document(vm, node));
    let name = string_field(vm, node, F_NAME).unwrap_or_default();
    let copy = alloc_node(vm, &class, node_type(vm, node), &name, owner);

    for field in [F_VALUE, F_PREFIX, F_LOCAL, F_NS, F_PUBLIC, F_SYSTEM, F_SUBSET, F_NOTATION] {
        let value = string_field(vm, node, field);
        set_string_field(vm, copy, field, value.as_deref());
    }

    for field in [F_SPECIFIED, F_IS_ID, F_WS_CONTENT] {
        set_field(vm, copy, field, field_u32(vm, node, field));
    }

    if node_type(vm, node) == DOCUMENT_NODE {
        set_field(vm, copy, F_STRICT, field_u32(vm, node, F_STRICT));
        for field in [F_ENCODING, F_INPUT_ENCODING, F_VERSION, F_DOC_URI] {
            let value = string_field(vm, node, field);
            set_string_field(vm, copy, field, value.as_deref());
        }
        set_field(vm, copy, F_STANDALONE, field_u32(vm, node, F_STANDALONE));
    }

    let attrs: Vec<u32> = attributes(vm, node).iter().map(|&attr| {
        let attr_copy = clone_node(vm, attr, true, new_owner_doc);
        set_field(vm, attr_copy, F_OWNER_ELEM, copy);
        attr_copy
    }).collect();
    set_attributes(vm, copy, &attrs);

    let entities: Vec<u32> = id_list_field(vm, node, F_ENTITIES).iter().map(|&e| clone_node(vm, e, deep, new_owner_doc)).collect();
    set_id_list_field(vm, copy, F_ENTITIES, &entities);
    let notations: Vec<u32> = id_list_field(vm, node, F_NOTATIONS).iter().map(|&n| clone_node(vm, n, deep, new_owner_doc)).collect();
    set_id_list_field(vm, copy, F_NOTATIONS, &notations);

    if deep || node_type(vm, node) == ATTRIBUTE_NODE {
        let kids: Vec<u32> = children(vm, node).iter().map(|&kid| {
            let kid_copy = clone_node(vm, kid, deep, new_owner_doc);
            set_field(vm, kid_copy, F_PARENT, copy);
            kid_copy
        }).collect();
        set_children(vm, copy, &kids);

        if node_type(vm, copy) == DOCUMENT_NODE
            && let Some(&doctype) = kids.iter().find(|&&k| node_type(vm, k) == DOCUMENT_TYPE_NODE)
        {
            set_field(vm, copy, F_DOCTYPE, doctype);
        }
    }

    copy_user_data(vm, node, copy, if new_owner_doc.is_some() { 2 } else { 1 });
    copy
}

fn set_owner_recursive(vm: &mut Vm, node: u32, doc: u32) {
    set_field(vm, node, F_OWNER_DOC, doc);
    for attr in attributes(vm, node) {
        set_owner_recursive(vm, attr, doc);
    }

    for kid in children(vm, node) {
        set_owner_recursive(vm, kid, doc);
    }
}

pub(crate) fn text_content(vm: &Vm, node: u32) -> Option<String> {
    match node_type(vm, node) {
        ATTRIBUTE_NODE | TEXT_NODE | CDATA_NODE | COMMENT_NODE | PROCESSING_INSTRUCTION_NODE => {
            string_field(vm, node, F_VALUE)
        }
        ELEMENT_NODE | DOCUMENT_FRAGMENT_NODE | ENTITY_REFERENCE_NODE | ENTITY_NODE => {
            let mut out = String::new();
            let mut stack: Vec<u32> = children(vm, node).into_iter().rev().collect();

            while let Some(current) = stack.pop() {
                match node_type(vm, current) {
                    TEXT_NODE | CDATA_NODE => out.push_str(&string_field(vm, current, F_VALUE).unwrap_or_default()),
                    ELEMENT_NODE | ENTITY_REFERENCE_NODE | ENTITY_NODE | DOCUMENT_FRAGMENT_NODE => {
                        for kid in children(vm, current).into_iter().rev() {
                            stack.push(kid);
                        }
                    }
                    _ => {}
                }
            }

            Some(out)
        }
        _ => None,
    }
}

fn collect_elements(vm: &Vm, root: u32, include_root: bool, name: Option<&str>, namespace: Option<Option<&str>>, out: &mut Vec<u32>) {
    let mut stack: Vec<u32> = Vec::new();
    if include_root {
        stack.push(root);
    } else {
        for kid in children(vm, root).into_iter().rev() {
            stack.push(kid);
        }
    }

    while let Some(current) = stack.pop() {
        if node_type(vm, current) == ELEMENT_NODE {
            let matches = match (name, namespace) {
                (Some(want), None) => want == "*" || string_field(vm, current, F_NAME).as_deref() == Some(want),
                (Some(want_local), Some(want_ns)) => {
                    let local_ok = want_local == "*" || string_field(vm, current, F_LOCAL).as_deref() == Some(want_local);
                    let ns_ok = match want_ns {
                        Some("*") => true,
                        Some(uri) => string_field(vm, current, F_NS).as_deref() == Some(uri),
                        None => string_field(vm, current, F_NS).is_none(),
                    };
                    local_ok && ns_ok
                }
                _ => true,
            };

            if matches {
                out.push(current);
            }
        }

        for kid in children(vm, current).into_iter().rev() {
            stack.push(kid);
        }
    }
}

fn find_element_by_id(vm: &Vm, root: u32, id_value: &str) -> u32 {
    let mut elements = Vec::new();
    collect_elements(vm, root, false, Some("*"), None, &mut elements);

    for element in elements {
        for attr in attributes(vm, element) {
            if field_u32(vm, attr, F_IS_ID) != 0 && string_field(vm, attr, F_VALUE).as_deref() == Some(id_value) {
                return element;
            }
        }
    }

    0
}

fn lookup_namespace_uri(vm: &Vm, node: u32, prefix: Option<&str>) -> Option<String> {
    if prefix == Some("xml") {
        return Some(XML_NAMESPACE.to_string());
    }

    if prefix == Some("xmlns") {
        return Some(XMLNS_NAMESPACE.to_string());
    }

    let mut current = if node_type(vm, node) == ATTRIBUTE_NODE {
        field_u32(vm, node, F_OWNER_ELEM)
    } else {
        node
    };

    while current != 0 {
        if node_type(vm, current) == ELEMENT_NODE {
            for attr in attributes(vm, current) {
                let attr_name = string_field(vm, attr, F_NAME).unwrap_or_default();
                let declared = match prefix {
                    None => attr_name == "xmlns",
                    Some(want) => attr_name.strip_prefix("xmlns:") == Some(want),
                };

                if declared {
                    let value = string_field(vm, attr, F_VALUE).unwrap_or_default();
                    return if value.is_empty() { None } else { Some(value) };
                }
            }

            let node_prefix = string_field(vm, current, F_PREFIX);
            if node_prefix.as_deref() == prefix
                && let Some(uri) = string_field(vm, current, F_NS)
            {
                return Some(uri);
            }

            if prefix.is_none() && node_prefix.is_none()
                && let Some(uri) = string_field(vm, current, F_NS)
            {
                return Some(uri);
            }
        }

        current = parent_of(vm, current);
    }

    None
}

fn lookup_prefix(vm: &Vm, node: u32, namespace_uri: &str) -> Option<String> {
    if namespace_uri == XML_NAMESPACE {
        return Some("xml".to_string());
    }

    if namespace_uri == XMLNS_NAMESPACE {
        return Some("xmlns".to_string());
    }

    let mut current = if node_type(vm, node) == ATTRIBUTE_NODE {
        field_u32(vm, node, F_OWNER_ELEM)
    } else {
        node
    };

    while current != 0 {
        if node_type(vm, current) == ELEMENT_NODE {
            for attr in attributes(vm, current) {
                let attr_name = string_field(vm, attr, F_NAME).unwrap_or_default();
                if let Some(prefix) = attr_name.strip_prefix("xmlns:")
                    && string_field(vm, attr, F_VALUE).as_deref() == Some(namespace_uri)
                {
                    return Some(prefix.to_string());
                }
            }

            if string_field(vm, current, F_NS).as_deref() == Some(namespace_uri)
                && let Some(prefix) = string_field(vm, current, F_PREFIX)
            {
                return Some(prefix);
            }
        }

        current = parent_of(vm, current);
    }

    None
}

fn root_of(vm: &Vm, node: u32) -> u32 {
    let mut current = node;
    while parent_of(vm, current) != 0 {
        current = parent_of(vm, current);
    }

    current
}

fn path_from_root(vm: &Vm, node: u32) -> Vec<u32> {
    let mut path = vec![node];
    let mut current = node;
    while parent_of(vm, current) != 0 {
        current = parent_of(vm, current);
        path.push(current);
    }

    path.reverse();
    path
}

fn compare_document_position(vm: &Vm, node: u32, other: u32) -> i32 {
    if node == other {
        return 0;
    }

    if root_of(vm, node) != root_of(vm, other) {
        return 1 | 2 | 32;
    }

    if is_ancestor(vm, other, node) {
        return 8 | 2;
    }

    if is_ancestor(vm, node, other) {
        return 16 | 4;
    }

    let node_path = path_from_root(vm, node);
    let other_path = path_from_root(vm, other);
    let mut depth = 0;
    while depth < node_path.len() && depth < other_path.len() && node_path[depth] == other_path[depth] {
        depth += 1;
    }

    let parent = node_path[depth - 1];
    let kids = children(vm, parent);
    let node_index = kids.iter().position(|&k| k == node_path[depth]).unwrap_or(0);
    let other_index = kids.iter().position(|&k| k == other_path[depth]).unwrap_or(0);

    if other_index > node_index { 4 } else { 2 }
}

fn nodes_equal(vm: &Vm, a: u32, b: u32) -> bool {
    if node_type(vm, a) != node_type(vm, b) {
        return false;
    }

    for field in [F_NAME, F_VALUE, F_PREFIX, F_LOCAL, F_NS, F_PUBLIC, F_SYSTEM, F_SUBSET, F_NOTATION] {
        if string_field(vm, a, field) != string_field(vm, b, field) {
            return false;
        }
    }

    let a_attrs = attributes(vm, a);
    let b_attrs = attributes(vm, b);
    if a_attrs.len() != b_attrs.len() {
        return false;
    }

    for &attr in &a_attrs {
        let found = b_attrs.iter().any(|&other| {
            string_field(vm, attr, F_NAME) == string_field(vm, other, F_NAME)
                && string_field(vm, attr, F_NS) == string_field(vm, other, F_NS)
                && string_field(vm, attr, F_VALUE) == string_field(vm, other, F_VALUE)
        });
        if !found {
            return false;
        }
    }

    let a_kids = children(vm, a);
    let b_kids = children(vm, b);
    a_kids.len() == b_kids.len() && a_kids.iter().zip(b_kids.iter()).all(|(&x, &y)| nodes_equal(vm, x, y))
}

// Build a Document from parser events. Adjacent character data
// merges into one Text node like the JDK; CDATA stays separate
// unless coalescing is on. Entity references stay nodes only when
// expansion is off; an external entity with expansion on becomes
// the empty text node the JDK produces, and is never fetched.
pub fn build_document(vm: &mut Vm, events: &[XmlEvent], options: &DomBuildOptions) -> u32 {
    let doc = new_document(vm);
    set_string_field(vm, doc, F_DOC_URI, options.document_uri.as_deref());
    set_string_field(vm, doc, F_INPUT_ENCODING, options.input_encoding.as_deref());

    let mut stack: Vec<u32> = vec![doc];
    let mut element_only_parents: Vec<bool> = vec![false];
    let mut element_only_names: std::collections::HashSet<String> = std::collections::HashSet::new();

    for event in events {
        match event {
            XmlEvent::StartDocument { version, encoding, standalone } => {
                if let Some(version) = version {
                    set_string_field(vm, doc, F_VERSION, Some(version));
                }

                set_string_field(vm, doc, F_ENCODING, encoding.as_deref());
                set_field(vm, doc, F_STANDALONE, u32::from(*standalone));
            }
            XmlEvent::Doctype { name, public_id, system_id, internal_subset, element_decls: decls, entities, notations, .. } => {
                element_only_names = decls.iter()
                    .filter(|(_, model)| model.contains('(') && !model.contains("#PCDATA"))
                    .map(|(name, _)| name.clone())
                    .collect();
                let doctype = new_document_type(vm, name, public_id.as_deref(), system_id.as_deref(), doc);
                set_string_field(vm, doctype, F_SUBSET, internal_subset.as_deref());

                let entity_ids: Vec<u32> = entities.iter().map(|entity| {
                    let id = alloc_node(vm, "org/w3c/dom/Entity", ENTITY_NODE, &entity.name, doc);
                    set_string_field(vm, id, F_PUBLIC, entity.public_id.as_deref());
                    set_string_field(vm, id, F_SYSTEM, entity.system_id.as_deref());
                    set_string_field(vm, id, F_NOTATION, entity.notation_name.as_deref());
                    set_field(vm, id, F_READONLY, 1);
                    id
                }).collect();
                set_id_list_field(vm, doctype, F_ENTITIES, &entity_ids);

                let notation_ids: Vec<u32> = notations.iter().map(|notation| {
                    let id = alloc_node(vm, "org/w3c/dom/Notation", NOTATION_NODE, &notation.name, doc);
                    set_string_field(vm, id, F_PUBLIC, notation.public_id.as_deref());
                    set_string_field(vm, id, F_SYSTEM, notation.system_id.as_deref());
                    set_field(vm, id, F_READONLY, 1);
                    id
                }).collect();
                set_id_list_field(vm, doctype, F_NOTATIONS, &notation_ids);

                let _ = append_child(vm, doc, doctype);
            }
            XmlEvent::StartElement { qname, prefix, local_name, namespace_uri, attributes: attrs, .. } => {
                let element = alloc_node(vm, "org/w3c/dom/Element", ELEMENT_NODE, qname, doc);
                set_string_field(vm, element, F_PREFIX, prefix.as_deref());
                set_string_field(vm, element, F_LOCAL, local_name.as_deref());
                set_string_field(vm, element, F_NS, namespace_uri.as_deref());

                let attr_ids: Vec<u32> = attrs.iter().map(|attr| {
                    let id = alloc_node(vm, "org/w3c/dom/Attr", ATTRIBUTE_NODE, &attr.qname, doc);
                    set_string_field(vm, id, F_PREFIX, attr.prefix.as_deref());
                    set_string_field(vm, id, F_LOCAL, attr.local_name.as_deref());
                    set_string_field(vm, id, F_NS, attr.namespace_uri.as_deref());
                    set_field(vm, id, F_SPECIFIED, u32::from(attr.specified));
                    set_field(vm, id, F_IS_ID, u32::from(attr.is_id));
                    set_field(vm, id, F_OWNER_ELEM, element);
                    set_string_field(vm, id, F_VALUE, Some(&attr.value));
                    let text = create_text(vm, doc, &attr.value);
                    set_field(vm, text, F_PARENT, id);
                    set_children(vm, id, &[text]);
                    id
                }).collect();
                set_attributes(vm, element, &attr_ids);

                let parent = *stack.last().expect("open element stack");
                let _ = append_child(vm, parent, element);
                stack.push(element);

                let element_only = element_only_names.contains(qname);
                element_only_parents.push(element_only);
            }
            XmlEvent::EndElement { .. } => {
                stack.pop();
                element_only_parents.pop();
            }
            XmlEvent::Text { data, cdata, .. } => {
                let parent = *stack.last().expect("open element stack");
                let whitespace_only = data.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
                let element_only = *element_only_parents.last().unwrap_or(&false);

                if options.ignoring_element_content_whitespace && whitespace_only && element_only && !cdata {
                    continue;
                }

                if *cdata && !options.coalescing {
                    let node = create_cdata(vm, doc, data);
                    let _ = append_child(vm, parent, node);
                } else {
                    append_text(vm, doc, parent, data, whitespace_only && element_only);
                }
            }
            XmlEvent::Comment { data, .. } => {
                if !options.ignoring_comments {
                    let parent = *stack.last().expect("open element stack");
                    let node = create_comment(vm, doc, data);
                    let _ = append_child(vm, parent, node);
                }
            }
            XmlEvent::ProcessingInstruction { target, data, .. } => {
                let parent = *stack.last().expect("open element stack");
                if let Ok(node) = create_pi(vm, doc, target, data) {
                    let _ = append_child(vm, parent, node);
                }
            }
            XmlEvent::EntityReference { name, external, .. } => {
                let parent = *stack.last().expect("open element stack");
                if *external && options.expand_entity_references {
                    append_text(vm, doc, parent, "", false);
                } else {
                    let node = alloc_node(vm, "org/w3c/dom/EntityReference", ENTITY_REFERENCE_NODE, name, doc);
                    set_field(vm, node, F_READONLY, 1);
                    let _ = append_child(vm, parent, node);
                }
            }
            XmlEvent::EndDocument => {}
        }
    }

    doc
}

fn append_text(vm: &mut Vm, doc: u32, parent: u32, data: &str, element_content_whitespace: bool) {
    if let Some(last) = last_child(vm, parent)
        && node_type(vm, last) == TEXT_NODE
    {
        let combined = format!("{}{}", string_field(vm, last, F_VALUE).unwrap_or_default(), data);
        set_string_field(vm, last, F_VALUE, Some(&combined));
        return;
    }

    let node = create_text(vm, doc, data);
    if element_content_whitespace {
        set_field(vm, node, F_WS_CONTENT, 1);
    }

    let _ = append_child(vm, parent, node);
}

pub(crate) fn document_element(vm: &Vm, doc: u32) -> u32 {
    children(vm, doc).into_iter().find(|&k| node_type(vm, k) == ELEMENT_NODE).unwrap_or(0)
}

pub(crate) fn node_list_items(vm: &Vm, list: u32) -> Vec<u32> {
    let owner = field_u32(vm, list, F_LIST_OWNER);
    match field_u32(vm, list, F_LIST_KIND) {
        1 => {
            let name = string_field(vm, list, F_LIST_NAME).unwrap_or_default();
            let mut out = Vec::new();
            collect_elements(vm, owner, false, Some(&name), None, &mut out);
            out
        }
        2 => {
            let local = string_field(vm, list, F_LIST_NAME).unwrap_or_default();
            let ns = string_field(vm, list, F_LIST_NS);
            let mut out = Vec::new();
            collect_elements(vm, owner, false, Some(&local), Some(ns.as_deref()), &mut out);
            out
        }
        _ => children(vm, owner),
    }
}

pub(crate) fn new_node_list(vm: &mut Vm, owner: u32, kind: u32, name: Option<&str>, namespace: Option<&str>) -> u32 {
    let id = vm.alloc_instance("Lorg/w3c/dom/NodeList;", InstanceFields::default());
    set_field(vm, id, F_LIST_OWNER, owner);
    set_field(vm, id, F_LIST_KIND, kind);
    set_string_field(vm, id, F_LIST_NAME, name);
    set_string_field(vm, id, F_LIST_NS, namespace);
    id
}

fn named_node_map_items(vm: &Vm, map: u32) -> Vec<u32> {
    let owner = field_u32(vm, map, F_MAP_OWNER);
    match field_u32(vm, map, F_MAP_KIND) {
        1 => id_list_field(vm, owner, F_ENTITIES),
        2 => id_list_field(vm, owner, F_NOTATIONS),
        _ => attributes(vm, owner),
    }
}

fn new_named_node_map(vm: &mut Vm, owner: u32, kind: u32) -> u32 {
    let id = vm.alloc_instance("Lorg/w3c/dom/NamedNodeMap;", InstanceFields::default());
    set_field(vm, id, F_MAP_OWNER, owner);
    set_field(vm, id, F_MAP_KIND, kind);
    id
}

fn find_attribute(vm: &Vm, element: u32, qname: &str) -> u32 {
    attributes(vm, element).into_iter()
        .find(|&attr| string_field(vm, attr, F_NAME).as_deref() == Some(qname))
        .unwrap_or(0)
}

fn find_attribute_ns(vm: &Vm, element: u32, namespace_uri: Option<&str>, local: &str) -> u32 {
    let namespace_uri = namespace_uri.filter(|uri| !uri.is_empty());
    attributes(vm, element).into_iter()
        .find(|&attr| {
            string_field(vm, attr, F_LOCAL).as_deref() == Some(local)
                && string_field(vm, attr, F_NS).as_deref() == namespace_uri
        })
        .unwrap_or(0)
}

fn set_attribute_node(vm: &mut Vm, element: u32, attr: u32) -> Result<u32, String> {
    if attr == 0 || node_type(vm, attr) != ATTRIBUTE_NODE {
        return Err("java.lang.NullPointerException".to_string());
    }

    let owner = field_u32(vm, attr, F_OWNER_ELEM);
    if owner != 0 && owner != element {
        return Err(dom_exception(vm, INUSE_ATTRIBUTE_ERR, "attribute is already in use by another element"));
    }

    if owner_document(vm, attr) != document_of(vm, element) {
        return Err(dom_exception(vm, WRONG_DOCUMENT_ERR, "attribute belongs to a different document"));
    }

    let name = string_field(vm, attr, F_NAME).unwrap_or_default();
    let existing = find_attribute(vm, element, &name);
    if existing == attr {
        return Ok(0);
    }

    let mut attrs = attributes(vm, element);
    if existing != 0 {
        attrs.retain(|&a| a != existing);
        set_field(vm, existing, F_OWNER_ELEM, 0);
    }

    attrs.push(attr);
    set_attributes(vm, element, &attrs);
    set_field(vm, attr, F_OWNER_ELEM, element);

    Ok(existing)
}

fn remove_attribute_node(vm: &mut Vm, element: u32, attr: u32) -> Result<u32, String> {
    if attr == 0 || field_u32(vm, attr, F_OWNER_ELEM) != element {
        return Err(dom_exception(vm, NOT_FOUND_ERR, "attribute is not an attribute of this element"));
    }

    let mut attrs = attributes(vm, element);
    attrs.retain(|&a| a != attr);
    set_attributes(vm, element, &attrs);
    set_field(vm, attr, F_OWNER_ELEM, 0);

    Ok(attr)
}

fn arg_i32(args: &[u32], index: usize) -> i32 {
    arg(args, index) as i32
}

fn base_uri(vm: &Vm, node: u32) -> Option<String> {
    let mut current = node;
    while current != 0 {
        if node_type(vm, current) == ELEMENT_NODE {
            let attr = find_attribute(vm, current, "xml:base");
            if attr != 0 {
                return string_field(vm, attr, F_VALUE);
            }
        }

        if node_type(vm, current) == DOCUMENT_NODE {
            return string_field(vm, current, F_DOC_URI);
        }

        current = parent_of(vm, current);
    }

    let doc = owner_document(vm, node);
    if doc != 0 {
        string_field(vm, doc, F_DOC_URI)
    } else {
        None
    }
}

fn feature_supported(feature: &str, version: Option<&str>) -> bool {
    let feature = feature.trim_start_matches('+').to_ascii_lowercase();
    let version_ok = matches!(version, None | Some("") | Some("1.0") | Some("2.0") | Some("3.0"));
    version_ok && matches!(feature.as_str(), "xml" | "core")
}

fn implementation_of(vm: &mut Vm, doc: u32) -> u32 {
    let existing = field_u32(vm, doc, F_IMPL);
    if existing != 0 {
        return existing;
    }

    let id = vm.alloc_instance("Lorg/w3c/dom/DOMImplementation;", InstanceFields::default());
    set_field(vm, doc, F_IMPL, id);
    id
}

const CONFIG_PARAMETERS: &[(&str, &str)] = &[
    ("canonical-form", "false"),
    ("cdata-sections", "true"),
    ("check-character-normalization", "false"),
    ("comments", "true"),
    ("datatype-normalization", "false"),
    ("element-content-whitespace", "true"),
    ("entities", "true"),
    ("error-handler", ""),
    ("namespaces", "true"),
    ("namespace-declarations", "true"),
    ("normalize-characters", "false"),
    ("resource-resolver", ""),
    ("schema-location", ""),
    ("schema-type", ""),
    ("split-cdata-sections", "true"),
    ("validate", "false"),
    ("validate-if-schema", "false"),
    ("well-formed", "true"),
];

fn dom_config_of(vm: &mut Vm, doc: u32) -> u32 {
    let existing = field_u32(vm, doc, F_DOM_CONFIG);
    if existing != 0 {
        return existing;
    }

    let id = vm.alloc_instance("Lorg/w3c/dom/DOMConfiguration;", InstanceFields::default());
    set_field(vm, id, F_OWNER_DOC, doc);
    set_field(vm, doc, F_DOM_CONFIG, id);
    id
}

pub(crate) fn invoke(ctx: &mut NativeCall) -> NativeResult {
    let class = ctx.class_name().to_string();
    let method = ctx.method.to_string();
    let this = ctx.this();
    let args: Vec<u32> = ctx.args.to_vec();
    let vm = &mut *ctx.vm;

    match (class.as_str(), method.as_str()) {
        ("org/w3c/dom/DOMException", "<init>") => {
            if args.len() >= 3 {
                set_field(vm, this, "code", arg(&args, 1));
                let message = arg_string(vm, &args, 2).unwrap_or_default();
                set_string_field(vm, this, "detailMessage", Some(&message));
            }

            Some(Ok(None))
        }
        ("org/w3c/dom/NodeList", "getLength") => ret_int(node_list_items(vm, this).len() as i32),
        ("org/w3c/dom/NodeList", "item") => {
            let items = node_list_items(vm, this);
            let index = arg_i32(&args, 1);
            ret_id(if index < 0 { 0 } else { items.get(index as usize).copied().unwrap_or(0) })
        }
        ("org/w3c/dom/DOMStringList", "getLength") => ret_int(id_list_field(vm, this, F_CHILDREN).len() as i32),
        ("org/w3c/dom/DOMStringList", "item") => {
            let items = id_list_field(vm, this, F_CHILDREN);
            let index = arg_i32(&args, 1);
            ret_id(if index < 0 { 0 } else { items.get(index as usize).copied().unwrap_or(0) })
        }
        ("org/w3c/dom/DOMStringList", "contains") => {
            let want = arg_string(vm, &args, 1).unwrap_or_default();
            let found = id_list_field(vm, this, F_CHILDREN).iter()
                .any(|&id| vm.heap.get_string(id) == Some(want.as_str()));
            ret_bool(found)
        }
        ("org/w3c/dom/NamedNodeMap", _) => invoke_named_node_map(ctx, this, &method),
        ("org/w3c/dom/DOMImplementation", _) => invoke_implementation(ctx, this, &method),
        ("org/w3c/dom/DOMConfiguration", _) => invoke_dom_configuration(ctx, this, &method),
        _ if class.starts_with("org/w3c/dom/") => invoke_node(ctx, this, &class, &method),
        _ => None,
    }
}

fn invoke_named_node_map(ctx: &mut NativeCall, this: u32, method: &str) -> NativeResult {
    let args: Vec<u32> = ctx.args.to_vec();
    let vm = &mut *ctx.vm;
    let owner = field_u32(vm, this, F_MAP_OWNER);
    let kind = field_u32(vm, this, F_MAP_KIND);

    match method {
        "getLength" => ret_int(named_node_map_items(vm, this).len() as i32),
        "item" => {
            let items = named_node_map_items(vm, this);
            let index = arg_i32(&args, 1);
            ret_id(if index < 0 { 0 } else { items.get(index as usize).copied().unwrap_or(0) })
        }
        "getNamedItem" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let found = named_node_map_items(vm, this).into_iter()
                .find(|&id| string_field(vm, id, F_NAME).as_deref() == Some(name.as_str()))
                .unwrap_or(0);
            ret_id(found)
        }
        "getNamedItemNS" => {
            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            let found = named_node_map_items(vm, this).into_iter()
                .find(|&id| string_field(vm, id, F_LOCAL).as_deref() == Some(local.as_str())
                    && string_field(vm, id, F_NS).as_deref() == namespace.as_deref())
                .unwrap_or(0);
            ret_id(found)
        }
        "setNamedItem" | "setNamedItemNS" => {
            if kind != 0 {
                return Some(Err(dom_exception(vm, NO_MODIFICATION_ALLOWED_ERR, "map is read-only")));
            }

            match set_attribute_node(vm, owner, arg(&args, 1)) {
                Ok(previous) => ret_id(previous),
                Err(e) => Some(Err(e)),
            }
        }
        "removeNamedItem" => {
            if kind != 0 {
                return Some(Err(dom_exception(vm, NO_MODIFICATION_ALLOWED_ERR, "map is read-only")));
            }

            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let attr = find_attribute(vm, owner, &name);
            if attr == 0 {
                return Some(Err(dom_exception(vm, NOT_FOUND_ERR, "no attribute with that name")));
            }

            match remove_attribute_node(vm, owner, attr) {
                Ok(removed) => ret_id(removed),
                Err(e) => Some(Err(e)),
            }
        }
        "removeNamedItemNS" => {
            if kind != 0 {
                return Some(Err(dom_exception(vm, NO_MODIFICATION_ALLOWED_ERR, "map is read-only")));
            }

            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            let attr = find_attribute_ns(vm, owner, namespace.as_deref(), &local);
            if attr == 0 {
                return Some(Err(dom_exception(vm, NOT_FOUND_ERR, "no attribute with that name")));
            }

            match remove_attribute_node(vm, owner, attr) {
                Ok(removed) => ret_id(removed),
                Err(e) => Some(Err(e)),
            }
        }
        _ => None,
    }
}

fn invoke_implementation(ctx: &mut NativeCall, this: u32, method: &str) -> NativeResult {
    let args: Vec<u32> = ctx.args.to_vec();
    let vm = &mut *ctx.vm;
    let _ = this;

    match method {
        "hasFeature" => {
            let feature = arg_string(vm, &args, 1).unwrap_or_default();
            let version = arg_string(vm, &args, 2);
            ret_bool(feature_supported(&feature, version.as_deref()))
        }
        "getFeature" => {
            let feature = arg_string(vm, &args, 1).unwrap_or_default();
            let version = arg_string(vm, &args, 2);
            if feature_supported(&feature, version.as_deref()) {
                ret_id(this)
            } else {
                ret_id(0)
            }
        }
        "createDocumentType" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            if !valid_qname(&name, true) {
                return Some(Err(dom_exception(vm, INVALID_CHARACTER_ERR, "invalid document type name")));
            }

            let public_id = arg_string(vm, &args, 2);
            let system_id = arg_string(vm, &args, 3);
            ret_id(new_document_type(vm, &name, public_id.as_deref(), system_id.as_deref(), 0))
        }
        "createDocument" => {
            let namespace = arg_string(vm, &args, 1);
            let qname = arg_string(vm, &args, 2);
            let doctype = arg(&args, 3);
            let doc = new_document(vm);
            set_field(vm, doc, F_IMPL, this);

            if doctype != 0 {
                if owner_document(vm, doctype) != 0 {
                    return Some(Err(dom_exception(vm, WRONG_DOCUMENT_ERR, "document type already belongs to a document")));
                }

                if let Err(e) = append_child(vm, doc, doctype) {
                    return Some(Err(e));
                }
            }

            if let Some(qname) = qname {
                match create_element_ns(vm, doc, namespace.as_deref(), &qname) {
                    Ok(root) => {
                        if let Err(e) = append_child(vm, doc, root) {
                            return Some(Err(e));
                        }
                    }
                    Err(e) => return Some(Err(e)),
                }
            }

            ret_id(doc)
        }
        _ => None,
    }
}

fn invoke_dom_configuration(ctx: &mut NativeCall, this: u32, method: &str) -> NativeResult {
    let args: Vec<u32> = ctx.args.to_vec();
    let vm = &mut *ctx.vm;

    match method {
        "canSetParameter" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default().to_ascii_lowercase();
            ret_bool(CONFIG_PARAMETERS.iter().any(|(known, _)| *known == name))
        }
        "setParameter" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default().to_ascii_lowercase();
            if !CONFIG_PARAMETERS.iter().any(|(known, _)| *known == name) {
                return Some(Err(dom_exception(vm, NOT_FOUND_ERR, &format!("parameter '{}' is not recognized", name))));
            }

            set_field(vm, this, &format!("xmlConfig:{}", name), arg(&args, 2));
            Some(Ok(None))
        }
        "getParameter" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default().to_ascii_lowercase();
            let Some((_, default)) = CONFIG_PARAMETERS.iter().find(|(known, _)| *known == name) else {
                return Some(Err(dom_exception(vm, NOT_FOUND_ERR, &format!("parameter '{}' is not recognized", name))));
            };

            let stored = field_u32(vm, this, &format!("xmlConfig:{}", name));
            if stored != 0 {
                return ret_id(stored);
            }

            match *default {
                "true" | "false" => {
                    let class = "Ljava/lang/Boolean;";
                    let id = vm.alloc_instance(class, InstanceFields::wrapper(u32::from(*default == "true"), None));
                    ret_id(id)
                }
                "" => ret_id(0),
                other => ret_string(vm, Some(other.to_string())),
            }
        }
        "getParameterNames" => {
            let ids: Vec<u32> = CONFIG_PARAMETERS.iter().map(|(name, _)| vm.heap.alloc_string(name)).collect();
            let id = vm.alloc_instance("Lorg/w3c/dom/DOMStringList;", InstanceFields::default());
            set_id_list_field(vm, id, F_CHILDREN, &ids);
            ret_id(id)
        }
        _ => None,
    }
}

fn invoke_node(ctx: &mut NativeCall, this: u32, class: &str, method: &str) -> NativeResult {
    let args: Vec<u32> = ctx.args.to_vec();
    let vm = &mut *ctx.vm;
    let kind = node_type(vm, this);

    match method {
        "getNodeType" => ret_int(kind),
        "getNodeName" => ret_string(vm, string_field(vm, this, F_NAME)),
        "getNodeValue" => {
            if matches!(kind, ATTRIBUTE_NODE | TEXT_NODE | CDATA_NODE | COMMENT_NODE | PROCESSING_INSTRUCTION_NODE) {
                ret_string(vm, string_field(vm, this, F_VALUE))
            } else {
                ret_string(vm, None)
            }
        }
        "setNodeValue" => {
            if matches!(kind, ATTRIBUTE_NODE | TEXT_NODE | CDATA_NODE | COMMENT_NODE | PROCESSING_INSTRUCTION_NODE) {
                if field_u32(vm, this, F_READONLY) != 0 {
                    return Some(Err(dom_exception(vm, NO_MODIFICATION_ALLOWED_ERR, "node is read-only")));
                }

                let value = arg_string(vm, &args, 1).unwrap_or_default();
                if kind == ATTRIBUTE_NODE {
                    set_attr_value(vm, this, &value);
                } else {
                    set_string_field(vm, this, F_VALUE, Some(&value));
                }
            }

            Some(Ok(None))
        }
        "getParentNode" => ret_id(if kind == ATTRIBUTE_NODE { 0 } else { parent_of(vm, this) }),
        "getChildNodes" => ret_id(new_node_list(vm, this, 0, None, None)),
        "getFirstChild" => ret_id(children(vm, this).first().copied().unwrap_or(0)),
        "getLastChild" => ret_id(children(vm, this).last().copied().unwrap_or(0)),
        "getPreviousSibling" | "getNextSibling" => {
            let parent = parent_of(vm, this);
            if parent == 0 || kind == ATTRIBUTE_NODE {
                return ret_id(0);
            }

            let kids = children(vm, parent);
            let index = kids.iter().position(|&k| k == this);
            match index {
                Some(index) if method == "getPreviousSibling" => {
                    ret_id(if index == 0 { 0 } else { kids[index - 1] })
                }
                Some(index) => ret_id(kids.get(index + 1).copied().unwrap_or(0)),
                None => ret_id(0),
            }
        }
        "getAttributes" => {
            if kind == ELEMENT_NODE {
                ret_id(new_named_node_map(vm, this, 0))
            } else {
                ret_id(0)
            }
        }
        "getOwnerDocument" => ret_id(owner_document(vm, this)),
        "hasChildNodes" => ret_bool(!children(vm, this).is_empty()),
        "hasAttributes" => ret_bool(kind == ELEMENT_NODE && !attributes(vm, this).is_empty()),
        "appendChild" => match append_child(vm, this, arg(&args, 1)) {
            Ok(child) => ret_id(child),
            Err(e) => Some(Err(e)),
        },
        "insertBefore" => match insert_before(vm, this, arg(&args, 1), arg(&args, 2)) {
            Ok(child) => ret_id(child),
            Err(e) => Some(Err(e)),
        },
        "removeChild" => match remove_child(vm, this, arg(&args, 1)) {
            Ok(child) => ret_id(child),
            Err(e) => Some(Err(e)),
        },
        "replaceChild" => match replace_child(vm, this, arg(&args, 1), arg(&args, 2)) {
            Ok(child) => ret_id(child),
            Err(e) => Some(Err(e)),
        },
        "cloneNode" => ret_id(clone_node(vm, this, arg(&args, 1) != 0, None)),
        "normalize" => {
            normalize_node(vm, this);
            Some(Ok(None))
        }
        "isSupported" => {
            let feature = arg_string(vm, &args, 1).unwrap_or_default();
            let version = arg_string(vm, &args, 2);
            ret_bool(feature_supported(&feature, version.as_deref()))
        }
        "getFeature" => {
            let feature = arg_string(vm, &args, 1).unwrap_or_default();
            let version = arg_string(vm, &args, 2);
            if feature_supported(&feature, version.as_deref()) {
                let doc = document_of(vm, this);
                ret_id(implementation_of(vm, doc))
            } else {
                ret_id(0)
            }
        }
        "getNamespaceURI" => ret_string(vm, string_field(vm, this, F_NS)),
        "getPrefix" => ret_string(vm, string_field(vm, this, F_PREFIX)),
        "setPrefix" => {
            let prefix = arg_string(vm, &args, 1);
            let namespace = string_field(vm, this, F_NS);

            if let Some(prefix) = &prefix {
                if !valid_xml_name(prefix) || prefix.contains(':') {
                    return Some(Err(dom_exception(vm, INVALID_CHARACTER_ERR, "invalid prefix")));
                }

                if prefix == "xml" && namespace.as_deref() != Some(XML_NAMESPACE) {
                    return Some(Err(dom_exception(vm, NAMESPACE_ERR, "the 'xml' prefix requires its standard namespace URI")));
                }

                if prefix == "xmlns" && namespace.as_deref() != Some(XMLNS_NAMESPACE) {
                    return Some(Err(dom_exception(vm, NAMESPACE_ERR, "the 'xmlns' prefix requires its standard namespace URI")));
                }

                if namespace.is_none() {
                    return Some(Err(dom_exception(vm, NAMESPACE_ERR, "prefix requires a namespace URI")));
                }
            }

            if namespace.as_deref() == Some(XML_NAMESPACE) && prefix.as_deref() != Some("xml") {
                return Some(Err(dom_exception(vm, NAMESPACE_ERR, "the xml namespace URI requires the 'xml' prefix")));
            }

            let local = string_field(vm, this, F_LOCAL)
                .unwrap_or_else(|| string_field(vm, this, F_NAME).unwrap_or_default());
            set_string_field(vm, this, F_LOCAL, Some(&local));
            set_string_field(vm, this, F_PREFIX, prefix.as_deref());
            let qname = match &prefix {
                Some(prefix) => format!("{}:{}", prefix, local),
                None => local,
            };
            set_string_field(vm, this, F_NAME, Some(&qname));
            Some(Ok(None))
        }
        "getLocalName" => ret_string(vm, string_field(vm, this, F_LOCAL)),
        "getBaseURI" => ret_string(vm, base_uri(vm, this)),
        "compareDocumentPosition" => ret_int(compare_document_position(vm, this, arg(&args, 1))),
        "getTextContent" => ret_string(vm, text_content(vm, this)),
        "setTextContent" => {
            let value = arg_string(vm, &args, 1);
            match kind {
                ATTRIBUTE_NODE | TEXT_NODE | CDATA_NODE | COMMENT_NODE | PROCESSING_INSTRUCTION_NODE => {
                    let value = value.unwrap_or_default();
                    if kind == ATTRIBUTE_NODE {
                        set_attr_value(vm, this, &value);
                    } else {
                        set_string_field(vm, this, F_VALUE, Some(&value));
                    }
                }
                ELEMENT_NODE | DOCUMENT_FRAGMENT_NODE => {
                    if field_u32(vm, this, F_READONLY) != 0 {
                        return Some(Err(dom_exception(vm, NO_MODIFICATION_ALLOWED_ERR, "node is read-only")));
                    }

                    for kid in children(vm, this) {
                        set_field(vm, kid, F_PARENT, 0);
                    }
                    set_children(vm, this, &[]);

                    if let Some(value) = value
                        && !value.is_empty()
                    {
                        let doc = owner_document(vm, this);
                        let text = create_text(vm, doc, &value);
                        let _ = append_child(vm, this, text);
                    }
                }
                _ => {}
            }

            Some(Ok(None))
        }
        "isSameNode" => ret_bool(this == arg(&args, 1)),
        "isEqualNode" => ret_bool(arg(&args, 1) != 0 && nodes_equal(vm, this, arg(&args, 1))),
        "lookupPrefix" => {
            let namespace = arg_string(vm, &args, 1).unwrap_or_default();
            ret_string(vm, lookup_prefix(vm, this, &namespace))
        }
        "lookupNamespaceURI" => {
            let prefix = arg_string(vm, &args, 1);
            ret_string(vm, lookup_namespace_uri(vm, this, prefix.as_deref()))
        }
        "isDefaultNamespace" => {
            let namespace = arg_string(vm, &args, 1);
            let default = lookup_namespace_uri(vm, this, None);
            ret_bool(default.as_deref() == namespace.as_deref())
        }
        "setUserData" => {
            let key = arg_string(vm, &args, 1).unwrap_or_default();
            let previous = field_u32(vm, this, &format!("xmlUserData:{}", key));
            set_field(vm, this, &format!("xmlUserData:{}", key), arg(&args, 2));
            set_field(vm, this, &format!("xmlUserDataHandler:{}", key), arg(&args, 3));
            ret_id(previous)
        }
        "getUserData" => {
            let key = arg_string(vm, &args, 1).unwrap_or_default();
            ret_id(field_u32(vm, this, &format!("xmlUserData:{}", key)))
        }
        _ => invoke_node_specific(ctx, this, class, method, kind),
    }
}

fn invoke_node_specific(ctx: &mut NativeCall, this: u32, class: &str, method: &str, kind: i32) -> NativeResult {
    let args: Vec<u32> = ctx.args.to_vec();
    let vm = &mut *ctx.vm;

    match (class, method) {
        ("org/w3c/dom/Element", "getTagName") => ret_string(vm, string_field(vm, this, F_NAME)),
        ("org/w3c/dom/Element", "getAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let attr = find_attribute(vm, this, &name);
            ret_string(vm, Some(if attr == 0 { String::new() } else { string_field(vm, attr, F_VALUE).unwrap_or_default() }))
        }
        ("org/w3c/dom/Element", "setAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let value = arg_string(vm, &args, 2).unwrap_or_default();
            if !valid_xml_name(&name) {
                return Some(Err(dom_exception(vm, INVALID_CHARACTER_ERR, "invalid attribute name")));
            }

            let attr = find_attribute(vm, this, &name);
            if attr != 0 {
                set_attr_value(vm, attr, &value);
            } else {
                let doc = owner_document(vm, this);
                match create_attribute(vm, doc, &name) {
                    Ok(attr) => {
                        set_attr_value(vm, attr, &value);
                        if let Err(e) = set_attribute_node(vm, this, attr) {
                            return Some(Err(e));
                        }
                    }
                    Err(e) => return Some(Err(e)),
                }
            }

            Some(Ok(None))
        }
        ("org/w3c/dom/Element", "removeAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let attr = find_attribute(vm, this, &name);
            if attr != 0 {
                let _ = remove_attribute_node(vm, this, attr);
            }

            Some(Ok(None))
        }
        ("org/w3c/dom/Element", "getAttributeNode") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            ret_id(find_attribute(vm, this, &name))
        }
        ("org/w3c/dom/Element", "setAttributeNode") => match set_attribute_node(vm, this, arg(&args, 1)) {
            Ok(previous) => ret_id(previous),
            Err(e) => Some(Err(e)),
        },
        ("org/w3c/dom/Element", "removeAttributeNode") => match remove_attribute_node(vm, this, arg(&args, 1)) {
            Ok(removed) => ret_id(removed),
            Err(e) => Some(Err(e)),
        }
        ("org/w3c/dom/Element", "getAttributeNS") => {
            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            let attr = find_attribute_ns(vm, this, namespace.as_deref(), &local);
            ret_string(vm, Some(if attr == 0 { String::new() } else { string_field(vm, attr, F_VALUE).unwrap_or_default() }))
        }
        ("org/w3c/dom/Element", "setAttributeNS") => {
            let namespace = arg_string(vm, &args, 1);
            let qname = arg_string(vm, &args, 2).unwrap_or_default();
            let value = arg_string(vm, &args, 3).unwrap_or_default();
            let (prefix, local) = match check_qname(vm, namespace.as_deref(), &qname) {
                Ok(parts) => parts,
                Err(e) => return Some(Err(e)),
            };

            let local = local.unwrap_or_default();
            let attr = find_attribute_ns(vm, this, namespace.as_deref(), &local);
            if attr != 0 {
                set_string_field(vm, attr, F_NAME, Some(&qname));
                set_string_field(vm, attr, F_PREFIX, prefix.as_deref());
                set_attr_value(vm, attr, &value);
            } else {
                let doc = owner_document(vm, this);
                match create_attribute_ns(vm, doc, namespace.as_deref(), &qname) {
                    Ok(attr) => {
                        set_attr_value(vm, attr, &value);
                        if let Err(e) = set_attribute_node(vm, this, attr) {
                            return Some(Err(e));
                        }
                    }
                    Err(e) => return Some(Err(e)),
                }
            }

            Some(Ok(None))
        }
        ("org/w3c/dom/Element", "removeAttributeNS") => {
            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            let attr = find_attribute_ns(vm, this, namespace.as_deref(), &local);
            if attr != 0 {
                let _ = remove_attribute_node(vm, this, attr);
            }

            Some(Ok(None))
        }
        ("org/w3c/dom/Element", "getAttributeNodeNS") => {
            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            ret_id(find_attribute_ns(vm, this, namespace.as_deref(), &local))
        }
        ("org/w3c/dom/Element", "setAttributeNodeNS") => match set_attribute_node(vm, this, arg(&args, 1)) {
            Ok(previous) => ret_id(previous),
            Err(e) => Some(Err(e)),
        },
        ("org/w3c/dom/Element", "hasAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            ret_bool(find_attribute(vm, this, &name) != 0)
        }
        ("org/w3c/dom/Element", "hasAttributeNS") => {
            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            ret_bool(find_attribute_ns(vm, this, namespace.as_deref(), &local) != 0)
        }
        ("org/w3c/dom/Element", "getElementsByTagName") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            ret_id(new_node_list(vm, this, 1, Some(&name), None))
        }
        ("org/w3c/dom/Element", "getElementsByTagNameNS") => {
            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            ret_id(new_node_list(vm, this, 2, Some(&local), namespace.as_deref()))
        }
        ("org/w3c/dom/Element", "setIdAttribute") => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            let attr = find_attribute(vm, this, &name);
            if attr == 0 {
                return Some(Err(dom_exception(vm, NOT_FOUND_ERR, "no attribute with that name")));
            }

            set_field(vm, attr, F_IS_ID, u32::from(arg(&args, 2) != 0));
            Some(Ok(None))
        }
        ("org/w3c/dom/Element", "setIdAttributeNS") => {
            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            let attr = find_attribute_ns(vm, this, namespace.as_deref(), &local);
            if attr == 0 {
                return Some(Err(dom_exception(vm, NOT_FOUND_ERR, "no attribute with that name")));
            }

            set_field(vm, attr, F_IS_ID, u32::from(arg(&args, 3) != 0));
            Some(Ok(None))
        }
        ("org/w3c/dom/Element", "setIdAttributeNode") => {
            let attr = arg(&args, 1);
            if attr == 0 || field_u32(vm, attr, F_OWNER_ELEM) != this {
                return Some(Err(dom_exception(vm, NOT_FOUND_ERR, "attribute is not an attribute of this element")));
            }

            set_field(vm, attr, F_IS_ID, u32::from(arg(&args, 2) != 0));
            Some(Ok(None))
        }
        ("org/w3c/dom/Element", "getSchemaTypeInfo") => ret_id(0),
        ("org/w3c/dom/Attr", "getName") => ret_string(vm, string_field(vm, this, F_NAME)),
        ("org/w3c/dom/Attr", "getSpecified") => ret_bool(field_u32(vm, this, F_SPECIFIED) != 0),
        ("org/w3c/dom/Attr", "getValue") => ret_string(vm, string_field(vm, this, F_VALUE)),
        ("org/w3c/dom/Attr", "setValue") => {
            let value = arg_string(vm, &args, 1).unwrap_or_default();
            set_attr_value(vm, this, &value);
            Some(Ok(None))
        }
        ("org/w3c/dom/Attr", "getOwnerElement") => ret_id(field_u32(vm, this, F_OWNER_ELEM)),
        ("org/w3c/dom/Attr", "isId") => ret_bool(field_u32(vm, this, F_IS_ID) != 0),
        ("org/w3c/dom/Attr", "getSchemaTypeInfo") => ret_id(0),
        ("org/w3c/dom/CharacterData", _) | ("org/w3c/dom/Text", _) | ("org/w3c/dom/CDATASection", _) | ("org/w3c/dom/Comment", _) => {
            invoke_character_data(ctx, this, method, kind)
        }
        ("org/w3c/dom/ProcessingInstruction", "getTarget") => ret_string(vm, string_field(vm, this, F_NAME)),
        ("org/w3c/dom/ProcessingInstruction", "getData") => ret_string(vm, string_field(vm, this, F_VALUE)),
        ("org/w3c/dom/ProcessingInstruction", "setData") => {
            let value = arg_string(vm, &args, 1).unwrap_or_default();
            if value.contains("?>") {
                return Some(Err(dom_exception(vm, INVALID_CHARACTER_ERR, "processing instruction data must not contain '?>'")));
            }

            set_string_field(vm, this, F_VALUE, Some(&value));
            Some(Ok(None))
        }
        ("org/w3c/dom/DocumentType", "getName") => ret_string(vm, string_field(vm, this, F_NAME)),
        ("org/w3c/dom/DocumentType", "getEntities") => ret_id(new_named_node_map(vm, this, 1)),
        ("org/w3c/dom/DocumentType", "getNotations") => ret_id(new_named_node_map(vm, this, 2)),
        ("org/w3c/dom/DocumentType", "getPublicId") => ret_string(vm, string_field(vm, this, F_PUBLIC)),
        ("org/w3c/dom/DocumentType", "getSystemId") => ret_string(vm, string_field(vm, this, F_SYSTEM)),
        ("org/w3c/dom/DocumentType", "getInternalSubset") => ret_string(vm, string_field(vm, this, F_SUBSET)),
        ("org/w3c/dom/Entity", "getPublicId") => ret_string(vm, string_field(vm, this, F_PUBLIC)),
        ("org/w3c/dom/Entity", "getSystemId") => ret_string(vm, string_field(vm, this, F_SYSTEM)),
        ("org/w3c/dom/Entity", "getNotationName") => ret_string(vm, string_field(vm, this, F_NOTATION)),
        ("org/w3c/dom/Entity", "getInputEncoding") | ("org/w3c/dom/Entity", "getXmlEncoding") | ("org/w3c/dom/Entity", "getXmlVersion") => {
            ret_string(vm, None)
        }
        ("org/w3c/dom/Notation", "getPublicId") => ret_string(vm, string_field(vm, this, F_PUBLIC)),
        ("org/w3c/dom/Notation", "getSystemId") => ret_string(vm, string_field(vm, this, F_SYSTEM)),
        ("org/w3c/dom/Document", _) => invoke_document(ctx, this, method),
        _ => None,
    }
}

fn invoke_character_data(ctx: &mut NativeCall, this: u32, method: &str, kind: i32) -> NativeResult {
    let args: Vec<u32> = ctx.args.to_vec();
    let vm = &mut *ctx.vm;
    let data = string_field(vm, this, F_VALUE).unwrap_or_default();
    let chars: Vec<char> = data.chars().collect();

    match method {
        "getData" => ret_string(vm, Some(data)),
        "setData" => {
            if field_u32(vm, this, F_READONLY) != 0 {
                return Some(Err(dom_exception(vm, NO_MODIFICATION_ALLOWED_ERR, "node is read-only")));
            }

            let value = arg_string(vm, &args, 1).unwrap_or_default();
            set_string_field(vm, this, F_VALUE, Some(&value));
            Some(Ok(None))
        }
        "getLength" => ret_int(data.encode_utf16().count() as i32),
        "substringData" => {
            let offset = arg_i32(&args, 1);
            let count = arg_i32(&args, 2);
            if offset < 0 || count < 0 || offset as usize > chars.len() {
                return Some(Err(dom_exception(vm, INDEX_SIZE_ERR, "offset or count out of range")));
            }

            let end = (offset as usize + count as usize).min(chars.len());
            ret_string(vm, Some(chars[offset as usize..end].iter().collect()))
        }
        "appendData" => {
            let extra = arg_string(vm, &args, 1).unwrap_or_default();
            set_string_field(vm, this, F_VALUE, Some(&format!("{}{}", data, extra)));
            Some(Ok(None))
        }
        "insertData" => {
            let offset = arg_i32(&args, 1);
            if offset < 0 || offset as usize > chars.len() {
                return Some(Err(dom_exception(vm, INDEX_SIZE_ERR, "offset out of range")));
            }

            let extra = arg_string(vm, &args, 2).unwrap_or_default();
            let mut out: String = chars[..offset as usize].iter().collect();
            out.push_str(&extra);
            out.extend(&chars[offset as usize..]);
            set_string_field(vm, this, F_VALUE, Some(&out));
            Some(Ok(None))
        }
        "deleteData" => {
            let offset = arg_i32(&args, 1);
            let count = arg_i32(&args, 2);
            if offset < 0 || count < 0 || offset as usize > chars.len() {
                return Some(Err(dom_exception(vm, INDEX_SIZE_ERR, "offset or count out of range")));
            }

            let end = (offset as usize + count as usize).min(chars.len());
            let mut out: String = chars[..offset as usize].iter().collect();
            out.extend(&chars[end..]);
            set_string_field(vm, this, F_VALUE, Some(&out));
            Some(Ok(None))
        }
        "replaceData" => {
            let offset = arg_i32(&args, 1);
            let count = arg_i32(&args, 2);
            if offset < 0 || count < 0 || offset as usize > chars.len() {
                return Some(Err(dom_exception(vm, INDEX_SIZE_ERR, "offset or count out of range")));
            }

            let extra = arg_string(vm, &args, 3).unwrap_or_default();
            let end = (offset as usize + count as usize).min(chars.len());
            let mut out: String = chars[..offset as usize].iter().collect();
            out.push_str(&extra);
            out.extend(&chars[end..]);
            set_string_field(vm, this, F_VALUE, Some(&out));
            Some(Ok(None))
        }
        "splitText" => {
            let offset = arg_i32(&args, 1);
            if offset < 0 || offset as usize > chars.len() {
                return Some(Err(dom_exception(vm, INDEX_SIZE_ERR, "offset out of range")));
            }

            let head: String = chars[..offset as usize].iter().collect();
            let tail: String = chars[offset as usize..].iter().collect();
            set_string_field(vm, this, F_VALUE, Some(&head));

            let doc = owner_document(vm, this);
            let new_node = if kind == CDATA_NODE { create_cdata(vm, doc, &tail) } else { create_text(vm, doc, &tail) };

            let parent = parent_of(vm, this);
            if parent != 0 {
                let kids = children(vm, parent);
                if let Some(index) = kids.iter().position(|&k| k == this) {
                    let reference = kids.get(index + 1).copied().unwrap_or(0);
                    let _ = insert_before(vm, parent, new_node, reference);
                }
            }

            ret_id(new_node)
        }
        "isElementContentWhitespace" => ret_bool(field_u32(vm, this, F_WS_CONTENT) != 0),
        "getWholeText" => {
            let parent = parent_of(vm, this);
            if parent == 0 {
                return ret_string(vm, Some(data));
            }

            let kids = children(vm, parent);
            let index = kids.iter().position(|&k| k == this).unwrap_or(0);
            let mut start = index;
            while start > 0 && matches!(node_type(vm, kids[start - 1]), TEXT_NODE | CDATA_NODE) {
                start -= 1;
            }

            let mut end = index;
            while end + 1 < kids.len() && matches!(node_type(vm, kids[end + 1]), TEXT_NODE | CDATA_NODE) {
                end += 1;
            }

            let whole: String = kids[start..=end].iter()
                .map(|&k| string_field(vm, k, F_VALUE).unwrap_or_default())
                .collect();
            ret_string(vm, Some(whole))
        }
        "replaceWholeText" => {
            let content = arg_string(vm, &args, 1).unwrap_or_default();
            let parent = parent_of(vm, this);
            if parent == 0 {
                set_string_field(vm, this, F_VALUE, Some(&content));
                return ret_id(if content.is_empty() { 0 } else { this });
            }

            let kids = children(vm, parent);
            let index = kids.iter().position(|&k| k == this).unwrap_or(0);
            let mut start = index;
            while start > 0 && matches!(node_type(vm, kids[start - 1]), TEXT_NODE | CDATA_NODE) {
                start -= 1;
            }

            let mut end = index;
            while end + 1 < kids.len() && matches!(node_type(vm, kids[end + 1]), TEXT_NODE | CDATA_NODE) {
                end += 1;
            }

            for &kid in &kids[start..=end] {
                if kid != this {
                    detach(vm, kid);
                }
            }

            if content.is_empty() {
                detach(vm, this);
                ret_id(0)
            } else {
                set_string_field(vm, this, F_VALUE, Some(&content));
                ret_id(this)
            }
        }
        _ => None,
    }
}

fn invoke_document(ctx: &mut NativeCall, this: u32, method: &str) -> NativeResult {
    let args: Vec<u32> = ctx.args.to_vec();
    let vm = &mut *ctx.vm;

    match method {
        "getDoctype" => ret_id(field_u32(vm, this, F_DOCTYPE)),
        "getImplementation" => ret_id(implementation_of(vm, this)),
        "getDocumentElement" => ret_id(document_element(vm, this)),
        "createElement" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            match create_element(vm, this, &name) {
                Ok(id) => ret_id(id),
                Err(e) => Some(Err(e)),
            }
        }
        "createDocumentFragment" => ret_id(alloc_node(vm, "org/w3c/dom/DocumentFragment", DOCUMENT_FRAGMENT_NODE, "#document-fragment", this)),
        "createTextNode" => {
            let data = arg_string(vm, &args, 1).unwrap_or_default();
            ret_id(create_text(vm, this, &data))
        }
        "createComment" => {
            let data = arg_string(vm, &args, 1).unwrap_or_default();
            ret_id(create_comment(vm, this, &data))
        }
        "createCDATASection" => {
            let data = arg_string(vm, &args, 1).unwrap_or_default();
            if data.contains("]]>") {
                return Some(Err(dom_exception(vm, INVALID_CHARACTER_ERR, "CDATA section data must not contain ']]>'")));
            }

            ret_id(create_cdata(vm, this, &data))
        }
        "createProcessingInstruction" => {
            let target = arg_string(vm, &args, 1).unwrap_or_default();
            let data = arg_string(vm, &args, 2).unwrap_or_default();
            match create_pi(vm, this, &target, &data) {
                Ok(id) => ret_id(id),
                Err(e) => Some(Err(e)),
            }
        }
        "createAttribute" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            match create_attribute(vm, this, &name) {
                Ok(id) => ret_id(id),
                Err(e) => Some(Err(e)),
            }
        }
        "createEntityReference" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            if !valid_xml_name(&name) {
                return Some(Err(dom_exception(vm, INVALID_CHARACTER_ERR, "invalid entity name")));
            }

            let id = alloc_node(vm, "org/w3c/dom/EntityReference", ENTITY_REFERENCE_NODE, &name, this);
            set_field(vm, id, F_READONLY, 1);
            ret_id(id)
        }
        "getElementsByTagName" => {
            let name = arg_string(vm, &args, 1).unwrap_or_default();
            ret_id(new_node_list(vm, this, 1, Some(&name), None))
        }
        "getElementsByTagNameNS" => {
            let namespace = arg_string(vm, &args, 1);
            let local = arg_string(vm, &args, 2).unwrap_or_default();
            ret_id(new_node_list(vm, this, 2, Some(&local), namespace.as_deref()))
        }
        "createElementNS" => {
            let namespace = arg_string(vm, &args, 1);
            let qname = arg_string(vm, &args, 2).unwrap_or_default();
            match create_element_ns(vm, this, namespace.as_deref(), &qname) {
                Ok(id) => ret_id(id),
                Err(e) => Some(Err(e)),
            }
        }
        "createAttributeNS" => {
            let namespace = arg_string(vm, &args, 1);
            let qname = arg_string(vm, &args, 2).unwrap_or_default();
            match create_attribute_ns(vm, this, namespace.as_deref(), &qname) {
                Ok(id) => ret_id(id),
                Err(e) => Some(Err(e)),
            }
        }
        "getElementById" => {
            let id_value = arg_string(vm, &args, 1).unwrap_or_default();
            ret_id(find_element_by_id(vm, this, &id_value))
        }
        "importNode" => {
            let node = arg(&args, 1);
            if node == 0 || !is_node(vm, node) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            if matches!(node_type(vm, node), DOCUMENT_NODE | DOCUMENT_TYPE_NODE) {
                return Some(Err(dom_exception(vm, NOT_SUPPORTED_ERR, "document and document type nodes cannot be imported")));
            }

            let copy = clone_node(vm, node, arg(&args, 2) != 0, Some(this));
            set_field(vm, copy, F_PARENT, 0);
            if node_type(vm, copy) == ATTRIBUTE_NODE {
                set_field(vm, copy, F_OWNER_ELEM, 0);
            }

            ret_id(copy)
        }
        "adoptNode" => {
            let node = arg(&args, 1);
            if node == 0 || !is_node(vm, node) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            if matches!(node_type(vm, node), DOCUMENT_NODE | DOCUMENT_TYPE_NODE | ENTITY_NODE | NOTATION_NODE) {
                return Some(Err(dom_exception(vm, NOT_SUPPORTED_ERR, "node type cannot be adopted")));
            }

            if node_type(vm, node) == ATTRIBUTE_NODE {
                let owner = field_u32(vm, node, F_OWNER_ELEM);
                if owner != 0 {
                    let _ = remove_attribute_node(vm, owner, node);
                }
            } else {
                detach(vm, node);
            }

            set_owner_recursive(vm, node, this);
            copy_user_data(vm, node, node, 5);
            ret_id(node)
        }
        "renameNode" => {
            let node = arg(&args, 1);
            let namespace = arg_string(vm, &args, 2);
            let qname = arg_string(vm, &args, 3).unwrap_or_default();
            if node == 0 || !matches!(node_type(vm, node), ELEMENT_NODE | ATTRIBUTE_NODE) {
                return Some(Err(dom_exception(vm, NOT_SUPPORTED_ERR, "only element and attribute nodes can be renamed")));
            }

            if owner_document(vm, node) != this {
                return Some(Err(dom_exception(vm, WRONG_DOCUMENT_ERR, "node belongs to a different document")));
            }

            let (prefix, local) = match check_qname(vm, namespace.as_deref(), &qname) {
                Ok(parts) => parts,
                Err(e) => return Some(Err(e)),
            };

            set_string_field(vm, node, F_NAME, Some(&qname));
            set_string_field(vm, node, F_PREFIX, prefix.as_deref());
            set_string_field(vm, node, F_LOCAL, local.as_deref());
            set_string_field(vm, node, F_NS, namespace.as_deref().filter(|uri| !uri.is_empty()));
            copy_user_data(vm, node, node, 4);
            ret_id(node)
        }
        "normalizeDocument" => {
            normalize_node(vm, this);
            Some(Ok(None))
        }
        "getDomConfig" => ret_id(dom_config_of(vm, this)),
        "getInputEncoding" => ret_string(vm, string_field(vm, this, F_INPUT_ENCODING)),
        "getXmlEncoding" => ret_string(vm, string_field(vm, this, F_ENCODING)),
        "getXmlStandalone" => ret_bool(field_u32(vm, this, F_STANDALONE) != 0),
        "setXmlStandalone" => {
            set_field(vm, this, F_STANDALONE, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        "getXmlVersion" => ret_string(vm, string_field(vm, this, F_VERSION)),
        "setXmlVersion" => {
            let version = arg_string(vm, &args, 1).unwrap_or_default();
            if version != "1.0" && version != "1.1" {
                return Some(Err(dom_exception(vm, NOT_SUPPORTED_ERR, "only XML 1.0 and 1.1 are supported")));
            }

            set_string_field(vm, this, F_VERSION, Some(&version));
            Some(Ok(None))
        }
        "getStrictErrorChecking" => ret_bool(field_u32(vm, this, F_STRICT) != 0),
        "setStrictErrorChecking" => {
            set_field(vm, this, F_STRICT, u32::from(arg(&args, 1) != 0));
            Some(Ok(None))
        }
        "getDocumentURI" => ret_string(vm, string_field(vm, this, F_DOC_URI)),
        "setDocumentURI" => {
            let uri = arg_string(vm, &args, 1);
            set_string_field(vm, this, F_DOC_URI, uri.as_deref());
            Some(Ok(None))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::invoke_native;
    use crate::native::xml::parser::{parse_xml_text, ParseOptions};

    fn build(vm: &mut Vm, xml: &str) -> u32 {
        let events = parse_xml_text(xml, ParseOptions { namespace_aware: true, expand_entity_references: true }).expect("parse");
        build_document(vm, &events, &DomBuildOptions {
            ignoring_comments: false,
            ignoring_element_content_whitespace: false,
            expand_entity_references: true,
            coalescing: false,
            document_uri: None,
            input_encoding: None,
        })
    }

    fn call(vm: &mut Vm, class: &str, method: &str, args: &[u32]) -> u64 {
        invoke_native(vm, class, method, "L", None, false, args)
            .expect("native call")
            .unwrap_or(0)
    }

    #[test]
    fn dom_mutation_identity_and_live_list() {
        let mut vm = Vm::new();
        let doc = build(&mut vm, "<manifest xmlns:android=\"urn:a\"><uses-sdk android:minSdkVersion=\"21\"/></manifest>");
        let root = document_element(&vm, doc);
        assert_ne!(root, 0);

        let kids = call(&mut vm, "org/w3c/dom/Node", "getChildNodes", &[root]) as u32;
        assert_eq!(call(&mut vm, "org/w3c/dom/NodeList", "getLength", &[kids]), 1);
        let sdk = call(&mut vm, "org/w3c/dom/NodeList", "item", &[kids, 0]) as u32;
        assert_eq!(call(&mut vm, "org/w3c/dom/NodeList", "item", &[kids, 0]) as u32, sdk);

        let label = vm.heap.alloc_string("android:label");
        let value = vm.heap.alloc_string("App");
        call(&mut vm, "org/w3c/dom/Element", "setAttribute", &[sdk, label, value]);
        let attr = call(&mut vm, "org/w3c/dom/Element", "getAttributeNode", &[sdk, label]) as u32;
        assert_ne!(attr, 0);
        assert_eq!(call(&mut vm, "org/w3c/dom/Attr", "getOwnerElement", &[attr]) as u32, sdk);

        let name = vm.heap.alloc_string("application");
        let app = call(&mut vm, "org/w3c/dom/Document", "createElement", &[doc, name]) as u32;
        call(&mut vm, "org/w3c/dom/Node", "appendChild", &[root, app]);
        assert_eq!(call(&mut vm, "org/w3c/dom/NodeList", "getLength", &[kids]), 2);
        assert_eq!(call(&mut vm, "org/w3c/dom/Node", "getParentNode", &[app]) as u32, root);

        call(&mut vm, "org/w3c/dom/Node", "removeChild", &[root, sdk]);
        assert_eq!(call(&mut vm, "org/w3c/dom/NodeList", "getLength", &[kids]), 1);
        assert_eq!(call(&mut vm, "org/w3c/dom/Node", "getParentNode", &[sdk]), 0);

        let clone = call(&mut vm, "org/w3c/dom/Node", "cloneNode", &[root, 1]) as u32;
        assert_ne!(clone, root);
        assert_eq!(children(&vm, clone).len(), 1);
        assert_ne!(children(&vm, clone)[0], app);
    }

    #[test]
    fn dom_many_siblings_build() {
        // Appending used to clone the whole child list per sibling, so a
        // document with many siblings copied O(N^2) child ids.
        let mut vm = Vm::new();
        let mut xml = String::from("<r>");
        for _ in 0..20000 {
            xml.push_str("<e>x</e>");
        }
        xml.push_str("</r>");
        let doc = build(&mut vm, &xml);
        let root = document_element(&vm, doc);
        assert_eq!(children(&vm, root).len(), 20000);
    }

    #[test]
    fn dom_rejects_second_root_and_wrong_document() {
        let mut vm = Vm::new();
        let doc = build(&mut vm, "<root/>");
        let other = build(&mut vm, "<other/>");
        let other_root = document_element(&vm, other);

        let name = vm.heap.alloc_string("second");
        let second = call(&mut vm, "org/w3c/dom/Document", "createElement", &[doc, name]) as u32;
        let err = invoke_native(&mut vm, "org/w3c/dom/Node", "appendChild", "L", None, false, &[doc, second])
            .expect_err("second root must fail");
        assert!(err.contains("DOMException"), "{}", err);

        let root = document_element(&vm, doc);
        let err = invoke_native(&mut vm, "org/w3c/dom/Node", "appendChild", "L", None, false, &[root, other_root])
            .expect_err("wrong document must fail");
        assert!(err.contains("WRONG_DOCUMENT_ERR"), "{}", err);
    }
}
