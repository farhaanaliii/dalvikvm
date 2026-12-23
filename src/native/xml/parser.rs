// Namespace-aware XML 1.0 parser core. Hand-written, no external
// entity or external DTD subset is ever fetched: external entities
// surface as EntityReference events and the consumer decides.
// Malformed input is an XmlError with line and column, never a
// panic. Entity expansion and element nesting are bounded.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
pub const XMLNS_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";

const MAX_ELEMENT_DEPTH: usize = 4096;
const MAX_ENTITY_EXPANSIONS: usize = 64_000;
const MAX_ENTITY_DEPTH: usize = 64;
const MAX_EXPANDED_CHARS: usize = 16_000_000;

#[derive(Debug, Clone)]
pub struct XmlError {
    pub message: String,
    pub line: i32,
    pub column: i32,
}

impl XmlError {
    fn new(message: impl Into<String>, line: i32, column: i32) -> Self {
        Self { message: message.into(), line, column }
    }
}

impl std::fmt::Display for XmlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (line {}, column {})", self.message, self.line, self.column)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ParseOptions {
    pub namespace_aware: bool,
    pub expand_entity_references: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self { namespace_aware: false, expand_entity_references: true }
    }
}

#[derive(Debug, Clone)]
pub struct XmlAttribute {
    pub qname: String,
    pub prefix: Option<String>,
    pub local_name: Option<String>,
    pub namespace_uri: Option<String>,
    pub value: String,
    pub specified: bool,
    pub is_id: bool,
    pub attr_type: String,
}

#[derive(Debug, Clone)]
pub struct XmlEntityDecl {
    pub name: String,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
    pub notation_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct XmlNotationDecl {
    pub name: String,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
}

#[derive(Debug, Clone)]
pub enum XmlEvent {
    StartDocument { version: Option<String>, encoding: Option<String>, standalone: bool },
    Doctype { name: String, public_id: Option<String>, system_id: Option<String>, internal_subset: Option<String>, element_decls: Vec<(String, String)>, entities: Vec<XmlEntityDecl>, notations: Vec<XmlNotationDecl>, line: i32, column: i32 },
    StartElement { qname: String, prefix: Option<String>, local_name: Option<String>, namespace_uri: Option<String>, attributes: Vec<XmlAttribute>, line: i32, column: i32 },
    EndElement { qname: String, prefix: Option<String>, local_name: Option<String>, namespace_uri: Option<String>, line: i32, column: i32 },
    Text { data: String, cdata: bool, line: i32, column: i32 },
    Comment { data: String, line: i32, column: i32 },
    ProcessingInstruction { target: String, data: String, line: i32, column: i32 },
    EntityReference { name: String, external: bool, line: i32, column: i32 },
    EndDocument,
}

#[derive(Debug, Clone)]
enum EntityKind {
    Internal(String),
    External { public_id: Option<String>, system_id: String, notation: Option<String> },
}

#[derive(Debug, Clone)]
struct AttlistDefault {
    element: String,
    qname: String,
    value: Option<String>,
    is_id: bool,
    attr_type: String,
}

// Per-element ATTLIST summary built once and reused for every instance:
// attribute meta for all declarations (including #IMPLIED and #REQUIRED,
// which carry no value) plus the first valued default per attribute name.
// Without this, each element instance rescans every declaration, so 5000
// #IMPLIED declarations over 5000 elements is 25M uncharged hash inserts.
#[derive(Debug, Clone)]
struct AttlistMeta {
    meta: HashMap<String, (bool, String)>,
    valued: Vec<(String, String)>,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    line: i32,
    column: i32,
    options: ParseOptions,
    entities: Rc<HashMap<String, EntityKind>>,
    entity_order: Vec<String>,
    notations: Vec<XmlNotationDecl>,
    parameter_entities: Rc<HashMap<String, String>>,
    attlist_defaults: Vec<AttlistDefault>,
    attlist_by_element: HashMap<String, Vec<usize>>,
    attlist_meta_cache: HashMap<String, Rc<AttlistMeta>>,
    has_external_subset: bool,
    entity_expansions: usize,
    expanded_chars: usize,
    events: Vec<XmlEvent>,
}

fn is_xml_char(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{a}' | '\u{d}' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':'
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '\u{b7}') || ('\u{300}'..='\u{36f}').contains(&c)
}

fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

pub fn split_qname(qname: &str) -> (Option<String>, String) {
    match qname.split_once(':') {
        Some((prefix, local)) => (Some(prefix.to_string()), local.to_string()),
        None => (None, qname.to_string()),
    }
}

pub fn valid_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if is_name_start(first) => chars.all(is_name_char),
        _ => false,
    }
}

pub fn valid_qname(qname: &str, namespace_aware: bool) -> bool {
    if !valid_xml_name(qname) {
        return false;
    }

    if !namespace_aware {
        return true;
    }

    let parts: Vec<&str> = qname.split(':').collect();
    match parts.len() {
        1 => !parts[0].is_empty(),
        2 => !parts[0].is_empty() && !parts[1].is_empty() && valid_xml_name(parts[0]) && valid_xml_name(parts[1]),
        _ => false,
    }
}

impl Parser {
    fn error(&self, message: impl Into<String>) -> XmlError {
        XmlError::new(message, self.line, self.column)
    }

    fn error_at(&self, message: impl Into<String>, line: i32, column: i32) -> XmlError {
        XmlError::new(message, line, column)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(i, c)| self.peek_at(i) == Some(c))
    }

    fn advance(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;

        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }

        Some(c)
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.starts_with(text) {
            for _ in text.chars() {
                self.advance();
            }
            true
        } else {
            false
        }
    }

    fn expect(&mut self, text: &str) -> Result<(), XmlError> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(self.error(format!("expected '{}'", text)))
        }
    }

    fn skip_whitespace(&mut self) -> bool {
        let mut skipped = false;
        while self.peek().is_some_and(is_whitespace) {
            self.advance();
            skipped = true;
        }

        skipped
    }

    fn read_name(&mut self) -> Result<String, XmlError> {
        let (line, column) = (self.line, self.column);
        match self.peek() {
            Some(c) if is_name_start(c) => {}
            _ => return Err(self.error_at("expected a name", line, column)),
        }

        let mut name = String::new();
        while let Some(c) = self.peek() {
            if !is_name_char(c) {
                break;
            }

            name.push(c);
            self.advance();
        }

        if self.options.namespace_aware && !valid_qname(&name, true) {
            return Err(self.error_at(format!("invalid qualified name '{}'", name), line, column));
        }

        Ok(name)
    }

    fn read_quoted(&mut self) -> Result<String, XmlError> {
        let quote = match self.advance() {
            Some(q @ ('"' | '\'')) => q,
            _ => return Err(self.error("expected a quoted literal")),
        };

        let mut value = String::new();
        loop {
            match self.advance() {
                None => return Err(self.error("unterminated quoted literal")),
                Some(c) if c == quote => return Ok(value),
                Some(c) => value.push(c),
            }
        }
    }

    fn read_reference(&mut self) -> Result<Reference, XmlError> {
        self.expect("&")?;

        if self.eat("#x") || self.eat("#X") {
            let mut digits = String::new();
            while let Some(c) = self.peek() {
                if c.is_ascii_hexdigit() {
                    digits.push(c);
                    self.advance();
                } else {
                    break;
                }
            }

            self.expect(";")?;
            return char_reference(&digits, 16).map(Reference::Char).ok_or_else(|| self.error("invalid character reference"));
        }

        if self.eat("#") {
            let mut digits = String::new();
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    digits.push(c);
                    self.advance();
                } else {
                    break;
                }
            }

            self.expect(";")?;
            return char_reference(&digits, 10).map(Reference::Char).ok_or_else(|| self.error("invalid character reference"));
        }

        let name = self.read_name()?;
        self.expect(";")?;

        Ok(Reference::Entity(name))
    }

    fn predefined(name: &str) -> Option<char> {
        match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "apos" => Some('\''),
            "quot" => Some('"'),
            _ => None,
        }
    }

    fn count_expansion(&mut self, chars: usize) -> Result<(), XmlError> {
        self.entity_expansions += 1;
        self.expanded_chars = self.expanded_chars.saturating_add(chars);

        if self.entity_expansions > MAX_ENTITY_EXPANSIONS {
            return Err(self.error(format!("entity expansion limit of {} exceeded", MAX_ENTITY_EXPANSIONS)));
        }

        if self.expanded_chars > MAX_EXPANDED_CHARS {
            return Err(self.error("entity expansion size limit exceeded"));
        }

        Ok(())
    }

    // Attribute value: whitespace normalized, references expanded.
    // A literal '<' is fatal. Internal entity replacement must not
    // contain '<' either.
    fn read_attribute_value(&mut self, entity_stack: &mut Vec<String>) -> Result<String, XmlError> {
        let quote = match self.advance() {
            Some(q @ ('"' | '\'')) => q,
            _ => return Err(self.error("expected attribute value")),
        };

        let mut value = String::new();
        loop {
            match self.peek() {
                None => return Err(self.error("unterminated attribute value")),
                Some(c) if c == quote => {
                    self.advance();
                    return Ok(value);
                }
                Some('<') => return Err(self.error("'<' is not allowed in an attribute value")),
                Some('&') => {
                    let (line, column) = (self.line, self.column);
                    match self.read_reference()? {
                        Reference::Char(c) => value.push(c),
                        Reference::Entity(name) => {
                            if let Some(c) = Self::predefined(&name) {
                                value.push(c);
                            } else {
                                let text = self.entity_text(&name, entity_stack, line, column)?;
                                value.push_str(&text);
                            }
                        }
                    }
                }
                Some(c) => {
                    self.advance();
                    if !is_xml_char(c) {
                        return Err(self.error("invalid XML character in attribute value"));
                    }

                    value.push(if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c });
                }
            }
        }
    }

    fn entity_text(&mut self, name: &str, entity_stack: &mut Vec<String>, line: i32, column: i32) -> Result<String, XmlError> {
        if entity_stack.iter().any(|n| n == name) {
            return Err(self.error_at(format!("recursive entity reference '&{};'", name), line, column));
        }

        if entity_stack.len() >= MAX_ENTITY_DEPTH {
            return Err(self.error_at("entity nesting too deep", line, column));
        }

        let replacement = match self.entities.get(name) {
            Some(EntityKind::Internal(text)) => text.clone(),
            Some(EntityKind::External { notation: Some(_), .. }) => {
                return Err(self.error_at(format!("unparsed entity '&{};' cannot be referenced here", name), line, column));
            }
            Some(EntityKind::External { .. }) => {
                return Err(self.error_at(format!("external entity '&{};' cannot be referenced in an attribute value", name), line, column));
            }
            None => return Err(self.error(format!("undefined entity '&{};'", name))),
        };

        self.count_expansion(replacement.chars().count())?;

        if replacement.contains('<') {
            return Err(self.error_at(format!("entity '&{};' contains '<' and cannot be used in an attribute value", name), line, column));
        }

        // Replacement text is re-scanned for nested references.
        entity_stack.push(name.to_string());
        let mut sub = Parser::fragment(&replacement, self.options);
        sub.entities = Rc::clone(&self.entities);
        sub.parameter_entities = Rc::clone(&self.parameter_entities);
        let mut text = String::new();
        let result = sub.read_entity_text_into(&mut text, entity_stack);
        self.entity_expansions += sub.entity_expansions;
        self.expanded_chars = self.expanded_chars.saturating_add(sub.expanded_chars);
        entity_stack.pop();
        result.map_err(|e| self.error_at(e.message, line, column))?;

        Ok(text)
    }

    fn read_entity_text_into(&mut self, text: &mut String, entity_stack: &mut Vec<String>) -> Result<(), XmlError> {
        while let Some(c) = self.peek() {
            if c == '&' {
                let (line, column) = (self.line, self.column);
                match self.read_reference()? {
                    Reference::Char(ch) => text.push(ch),
                    Reference::Entity(name) => {
                        if let Some(ch) = Self::predefined(&name) {
                            text.push(ch);
                        } else {
                            let nested = self.entity_text(&name, entity_stack, line, column)?;
                            text.push_str(&nested);
                        }
                    }
                }
            } else {
                text.push(c);
                self.advance();
            }
        }

        Ok(())
    }

    fn fragment(text: &str, options: ParseOptions) -> Parser {
        Parser {
            chars: normalize_newlines(text).chars().collect(),
            pos: 0,
            line: 1,
            column: 1,
            options,
            entities: Rc::new(HashMap::new()),
            entity_order: Vec::new(),
            notations: Vec::new(),
            parameter_entities: Rc::new(HashMap::new()),
            attlist_defaults: Vec::new(),
            attlist_by_element: HashMap::new(),
            attlist_meta_cache: HashMap::new(),
            has_external_subset: false,
            entity_expansions: 0,
            expanded_chars: 0,
            events: Vec::new(),
        }
    }
}

enum Reference {
    Char(char),
    Entity(String),
}

fn char_reference(digits: &str, radix: u32) -> Option<char> {
    if digits.is_empty() || digits.len() > 8 {
        return None;
    }

    let value = u32::from_str_radix(digits, radix).ok()?;
    let c = char::from_u32(value)?;
    if is_xml_char(c) { Some(c) } else { None }
}

fn normalize_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }

    text.replace("\r\n", "\n").replace('\r', "\n")
}

type NameParts = (Option<String>, Option<String>, Option<String>);

struct OpenElement {
    qname: String,
    prefix: Option<String>,
    local_name: Option<String>,
    namespace_uri: Option<String>,
    // Namespace bindings declared on this element, prefix to URI.
    // The empty prefix is the default namespace.
    bindings: Vec<(String, String)>,
}

impl Parser {
    fn lookup_namespace(&self, stack: &[OpenElement], prefix: &str) -> Option<String> {
        if prefix == "xml" {
            return Some(XML_NAMESPACE.to_string());
        }

        for element in stack.iter().rev() {
            for (bound_prefix, uri) in element.bindings.iter().rev() {
                if bound_prefix == prefix {
                    return if uri.is_empty() { None } else { Some(uri.clone()) };
                }
            }
        }

        None
    }

    fn resolve_name(&self, stack: &[OpenElement], qname: &str, is_attribute: bool, line: i32, column: i32) -> Result<NameParts, XmlError> {
        if !self.options.namespace_aware {
            return Ok((None, None, None));
        }

        let (prefix, local) = split_qname(qname);

        match &prefix {
            Some(prefix) => {
                if prefix == "xmlns" {
                    if !is_attribute {
                        return Err(self.error_at("element name must not use the 'xmlns' prefix", line, column));
                    }

                    return Ok((Some(prefix.clone()), Some(local), Some(XMLNS_NAMESPACE.to_string())));
                }

                match self.lookup_namespace(stack, prefix) {
                    Some(uri) => Ok((Some(prefix.clone()), Some(local), Some(uri))),
                    None => Err(self.error_at(format!("unbound namespace prefix '{}'", prefix), line, column)),
                }
            }
            None => {
                if is_attribute {
                    if qname == "xmlns" {
                        return Ok((None, Some("xmlns".to_string()), Some(XMLNS_NAMESPACE.to_string())));
                    }

                    return Ok((None, Some(local), None));
                }

                let uri = self.lookup_namespace(stack, "");
                Ok((None, Some(local), uri))
            }
        }
    }

    fn parse_document(&mut self) -> Result<(), XmlError> {
        let mut version = None;
        let mut encoding = None;
        let mut standalone = false;

        if self.starts_with("<?xml") && self.peek_at(5).is_some_and(is_whitespace) {
            let (v, e, s) = self.parse_xml_declaration()?;
            version = v;
            encoding = e;
            standalone = s;
        }

        self.events.push(XmlEvent::StartDocument { version, encoding, standalone });

        self.parse_misc()?;

        let mut doctype_name: Option<String> = None;
        if self.starts_with("<!DOCTYPE") {
            doctype_name = Some(self.parse_doctype()?);
            self.parse_misc()?;
        }

        if self.peek() != Some('<') || self.starts_with("</") {
            return Err(self.error("document must contain a root element"));
        }

        let mut stack: Vec<OpenElement> = Vec::new();
        self.parse_element(&mut stack, &mut Vec::new())?;

        let _ = &doctype_name;

        self.parse_misc()?;

        if self.peek().is_some() {
            return Err(self.error("content is not allowed after the root element"));
        }

        self.events.push(XmlEvent::EndDocument);
        Ok(())
    }

    fn parse_xml_declaration(&mut self) -> Result<(Option<String>, Option<String>, bool), XmlError> {
        self.expect("<?xml")?;
        let mut version = None;
        let mut encoding = None;
        let mut standalone = false;
        let mut seen: Vec<String> = Vec::new();

        loop {
            let had_space = self.skip_whitespace();
            if self.eat("?>") {
                break;
            }

            if !had_space {
                return Err(self.error("expected whitespace in XML declaration"));
            }

            let name = self.read_name()?;
            if seen.contains(&name) {
                return Err(self.error(format!("duplicate '{}' in XML declaration", name)));
            }

            seen.push(name.clone());
            self.skip_whitespace();
            self.expect("=")?;
            self.skip_whitespace();
            let value = self.read_quoted()?;

            match name.as_str() {
                "version" => {
                    if value != "1.0" && value != "1.1" {
                        return Err(self.error(format!("unsupported XML version '{}'", value)));
                    }

                    version = Some(value);
                }
                "encoding" => encoding = Some(value),
                "standalone" => match value.as_str() {
                    "yes" => standalone = true,
                    "no" => standalone = false,
                    _ => return Err(self.error("standalone must be 'yes' or 'no'")),
                },
                _ => return Err(self.error(format!("unexpected '{}' in XML declaration", name))),
            }
        }

        if version.is_none() {
            return Err(self.error("XML declaration must declare a version"));
        }

        Ok((version, encoding, standalone))
    }

    // Whitespace, comments and processing instructions outside the
    // root element.
    fn parse_misc(&mut self) -> Result<(), XmlError> {
        loop {
            if self.skip_whitespace() {
                continue;
            }

            if self.starts_with("<!--") {
                self.parse_comment()?;
            } else if self.starts_with("<?") {
                self.parse_processing_instruction()?;
            } else {
                return Ok(());
            }
        }
    }

    fn parse_comment(&mut self) -> Result<(), XmlError> {
        self.expect("<!--")?;
        let mut data = String::new();

        loop {
            if self.eat("-->") {
                let (line, column) = (self.line, self.column);
                self.events.push(XmlEvent::Comment { data, line, column });
                return Ok(());
            }

            match self.advance() {
                None => return Err(self.error("unterminated comment")),
                Some('-') if self.peek() == Some('-') => {
                    return Err(self.error("'--' is not allowed inside a comment"));
                }
                Some(c) => {
                    if !is_xml_char(c) {
                        return Err(self.error("invalid XML character in comment"));
                    }

                    data.push(c);
                }
            }
        }
    }

    fn parse_processing_instruction(&mut self) -> Result<(), XmlError> {
        self.expect("<?")?;
        let target = self.read_name()?;

        if target.eq_ignore_ascii_case("xml") {
            return Err(self.error("processing instruction target 'xml' is reserved"));
        }

        let mut data = String::new();
        if !self.starts_with("?>") {
            if !self.skip_whitespace() {
                return Err(self.error("expected whitespace after processing instruction target"));
            }

            while !self.starts_with("?>") {
                match self.advance() {
                    None => return Err(self.error("unterminated processing instruction")),
                    Some(c) => {
                        if !is_xml_char(c) {
                            return Err(self.error("invalid XML character in processing instruction"));
                        }

                        data.push(c);
                    }
                }
            }
        }

        self.expect("?>")?;
        let (line, column) = (self.line, self.column);
        self.events.push(XmlEvent::ProcessingInstruction { target, data, line, column });

        Ok(())
    }

    fn parse_doctype(&mut self) -> Result<String, XmlError> {
        let (line, column) = (self.line, self.column + 9);
        self.expect("<!DOCTYPE")?;
        if !self.skip_whitespace() {
            return Err(self.error("expected whitespace after DOCTYPE"));
        }

        let name = self.read_name()?;
        let mut public_id = None;
        let mut system_id = None;
        let mut internal_subset = None;
        let mut element_decls: Vec<(String, String)> = Vec::new();

        self.skip_whitespace();
        if self.eat("PUBLIC") {
            self.skip_whitespace();
            public_id = Some(self.read_quoted()?);
            self.skip_whitespace();
            system_id = Some(self.read_quoted()?);
            self.has_external_subset = true;
        } else if self.eat("SYSTEM") {
            self.skip_whitespace();
            system_id = Some(self.read_quoted()?);
            self.has_external_subset = true;
        }

        self.skip_whitespace();
        if self.eat("[") {
            let start = self.pos;
            self.parse_internal_subset(&mut element_decls)?;
            let subset: String = self.chars[start..self.pos.saturating_sub(1)].iter().collect();
            internal_subset = Some(subset.trim().to_string());
            self.skip_whitespace();
        }

        self.expect(">")?;
        let entities = self.entity_order.iter().map(|entity_name| match self.entities.get(entity_name) {
            Some(EntityKind::External { public_id, system_id, notation }) => XmlEntityDecl {
                name: entity_name.clone(),
                public_id: public_id.clone(),
                system_id: Some(system_id.clone()),
                notation_name: notation.clone(),
            },
            _ => XmlEntityDecl { name: entity_name.clone(), public_id: None, system_id: None, notation_name: None },
        }).collect();
        let notations = self.notations.clone();
        self.events.push(XmlEvent::Doctype { name: name.clone(), public_id, system_id, internal_subset, element_decls, entities, notations, line, column });

        Ok(name)
    }

    fn parse_internal_subset(&mut self, element_decls: &mut Vec<(String, String)>) -> Result<(), XmlError> {
        loop {
            self.skip_whitespace();

            if self.eat("]") {
                return Ok(());
            }

            if self.peek().is_none() {
                return Err(self.error("unterminated DOCTYPE internal subset"));
            }

            if self.starts_with("<!--") {
                let saved = std::mem::take(&mut self.events);
                self.parse_comment()?;
                self.events = saved;
                continue;
            }

            if self.starts_with("<?") {
                let saved = std::mem::take(&mut self.events);
                self.parse_processing_instruction()?;
                self.events = saved;
                continue;
            }

            if self.peek() == Some('%') {
                self.advance();
                let name = self.read_name()?;
                self.expect(";")?;
                let replacement = self.parameter_entities.get(&name).cloned()
                    .ok_or_else(|| self.error(format!("undefined parameter entity '%{};'", name)))?;
                self.count_expansion(replacement.chars().count())?;
                self.splice_input(&replacement);
                continue;
            }

            if self.eat("<!ENTITY") {
                self.parse_entity_decl()?;
            } else if self.eat("<!ELEMENT") {
                self.skip_whitespace();
                let element = self.read_name()?;
                self.skip_whitespace();
                let model = self.read_until_gt()?;
                element_decls.push((element, model.trim().to_string()));
            } else if self.eat("<!ATTLIST") {
                self.parse_attlist_decl()?;
            } else if self.eat("<!NOTATION") {
                self.parse_notation_decl()?;
            } else {
                return Err(self.error("unexpected markup in DOCTYPE internal subset"));
            }
        }
    }

    // Parameter entity replacement is spliced into the input stream
    // at the current position, as XML requires between declarations.
    fn splice_input(&mut self, replacement: &str) {
        let inserted: Vec<char> = std::iter::once(' ').chain(replacement.chars()).chain(std::iter::once(' ')).collect();
        self.chars.splice(self.pos..self.pos, inserted);
    }

    fn read_until_gt(&mut self) -> Result<String, XmlError> {
        let mut text = String::new();
        let mut quote: Option<char> = None;

        loop {
            match self.advance() {
                None => return Err(self.error("unterminated declaration")),
                Some(c) => {
                    if let Some(q) = quote {
                        if c == q {
                            quote = None;
                        }
                    } else if c == '"' || c == '\'' {
                        quote = Some(c);
                    } else if c == '>' {
                        return Ok(text);
                    }

                    text.push(c);
                }
            }
        }
    }

    fn parse_entity_decl(&mut self) -> Result<(), XmlError> {
        if !self.skip_whitespace() {
            return Err(self.error("expected whitespace in ENTITY declaration"));
        }

        let is_parameter = if self.eat("%") {
            self.skip_whitespace();
            true
        } else {
            false
        };

        let name = self.read_name()?;
        self.skip_whitespace();

        if self.peek() == Some('"') || self.peek() == Some('\'') {
            let value = self.read_entity_value()?;
            self.skip_whitespace();
            self.expect(">")?;

            if is_parameter {
                Rc::make_mut(&mut self.parameter_entities).entry(name).or_insert(value);
            } else if !self.entities.contains_key(&name) {
                self.entity_order.push(name.clone());
                Rc::make_mut(&mut self.entities).insert(name, EntityKind::Internal(value));
            }

            return Ok(());
        }

        let mut public_id = None;
        let system_id = if self.eat("PUBLIC") {
            self.skip_whitespace();
            public_id = Some(self.read_quoted()?);
            self.skip_whitespace();
            self.read_quoted()?
        } else if self.eat("SYSTEM") {
            self.skip_whitespace();
            self.read_quoted()?
        } else {
            return Err(self.error("expected entity value or external identifier"));
        };

        self.skip_whitespace();
        let mut notation = None;
        if self.eat("NDATA") {
            self.skip_whitespace();
            notation = Some(self.read_name()?);
            self.skip_whitespace();
        }

        self.expect(">")?;

        if is_parameter {
            // External parameter entities are never fetched.
            Rc::make_mut(&mut self.parameter_entities).entry(name).or_default();
        } else if !self.entities.contains_key(&name) {
            self.entity_order.push(name.clone());
            Rc::make_mut(&mut self.entities).insert(name, EntityKind::External { public_id, system_id, notation });
        }

        Ok(())
    }

    // Entity value literal: character references and parameter
    // entity references expand now, general references are bypassed
    // and stay literal for expansion at the use site.
    fn read_entity_value(&mut self) -> Result<String, XmlError> {
        let quote = match self.advance() {
            Some(q @ ('"' | '\'')) => q,
            _ => return Err(self.error("expected entity value")),
        };

        let mut value = String::new();
        loop {
            match self.peek() {
                None => return Err(self.error("unterminated entity value")),
                Some(c) if c == quote => {
                    self.advance();
                    return Ok(value);
                }
                Some('%') => {
                    self.advance();
                    let name = self.read_name()?;
                    self.expect(";")?;
                    let replacement = self.parameter_entities.get(&name).cloned()
                        .ok_or_else(|| self.error(format!("undefined parameter entity '%{};'", name)))?;
                    self.count_expansion(replacement.chars().count())?;
                    value.push_str(&replacement);
                }
                Some('&') => {
                    if self.peek_at(1) == Some('#') {
                        match self.read_reference()? {
                            Reference::Char(c) => value.push(c),
                            Reference::Entity(_) => unreachable!(),
                        }
                    } else {
                        value.push('&');
                        self.advance();
                    }
                }
                Some(c) => {
                    value.push(c);
                    self.advance();
                }
            }
        }
    }

    fn parse_notation_decl(&mut self) -> Result<(), XmlError> {
        self.skip_whitespace();
        let name = self.read_name()?;
        self.skip_whitespace();

        let mut public_id = None;
        let mut system_id = None;
        if self.eat("PUBLIC") {
            self.skip_whitespace();
            public_id = Some(self.read_quoted()?);
            self.skip_whitespace();
            if self.peek() == Some('"') || self.peek() == Some('\'') {
                system_id = Some(self.read_quoted()?);
            }
        } else if self.eat("SYSTEM") {
            self.skip_whitespace();
            system_id = Some(self.read_quoted()?);
        } else {
            return Err(self.error("expected external identifier in NOTATION declaration"));
        }

        self.skip_whitespace();
        self.expect(">")?;
        self.notations.push(XmlNotationDecl { name, public_id, system_id });

        Ok(())
    }

    fn push_attlist_default(&mut self, default: AttlistDefault) {
        self.attlist_meta_cache.remove(&default.element);
        self.attlist_by_element.entry(default.element.clone()).or_default().push(self.attlist_defaults.len());
        self.attlist_defaults.push(default);
    }

    fn attlist_meta(&mut self, qname: &str) -> Rc<AttlistMeta> {
        if let Some(meta) = self.attlist_meta_cache.get(qname) {
            return Rc::clone(meta);
        }

        let mut meta: HashMap<String, (bool, String)> = HashMap::new();
        let mut valued: Vec<(String, String)> = Vec::new();
        let mut valued_seen: HashSet<&str> = HashSet::new();
        for &index in self.attlist_by_element.get(qname).map(Vec::as_slice).unwrap_or(&[]) {
            let default = &self.attlist_defaults[index];
            let entry = meta.entry(default.qname.clone()).or_insert((false, default.attr_type.clone()));
            entry.0 |= default.is_id;
            if let Some(value) = &default.value
                && valued_seen.insert(default.qname.as_str())
            {
                valued.push((default.qname.clone(), value.clone()));
            }
        }

        let meta = Rc::new(AttlistMeta { meta, valued });
        self.attlist_meta_cache.insert(qname.to_string(), Rc::clone(&meta));
        meta
    }

    fn parse_attlist_decl(&mut self) -> Result<(), XmlError> {
        self.skip_whitespace();
        let element = self.read_name()?;
        let rest = self.read_until_gt()?;

        // Tokenize the remainder: attname type default, repeated.
        // Types can be parenthesized enumerations or NOTATION lists.
        let mut sub = Parser::fragment(&rest, self.options);
        loop {
            sub.skip_whitespace();
            if sub.peek().is_none() {
                return Ok(());
            }

            let qname = match sub.read_name() {
                Ok(name) => name,
                Err(_) => return Ok(()),
            };

            sub.skip_whitespace();
            let mut is_id = false;
            let mut attr_type = "CDATA".to_string();
            if sub.peek() == Some('(') {
                attr_type = "ENUMERATION".to_string();
                sub.skip_parenthesized()?;
            } else {
                let type_name = sub.read_name().unwrap_or_default();
                is_id = type_name == "ID";
                if !type_name.is_empty() {
                    attr_type = type_name;
                }
                sub.skip_whitespace();
                if sub.peek() == Some('(') {
                    sub.skip_parenthesized()?;
                }
            }

            sub.skip_whitespace();
            if sub.eat("#REQUIRED") || sub.eat("#IMPLIED") {
                self.push_attlist_default(AttlistDefault { element: element.clone(), qname, value: None, is_id, attr_type: attr_type.clone() });
                continue;
            }

            if sub.eat("#FIXED") {
                sub.skip_whitespace();
            }

            if sub.peek() == Some('"') || sub.peek() == Some('\'') {
                let mut stack = Vec::new();
                let value = sub.read_attribute_value(&mut stack).unwrap_or_default();
                self.push_attlist_default(AttlistDefault { element: element.clone(), qname, value: Some(value), is_id, attr_type: attr_type.clone() });
            } else {
                self.push_attlist_default(AttlistDefault { element: element.clone(), qname, value: None, is_id, attr_type: attr_type.clone() });
            }
        }
    }

    fn skip_parenthesized(&mut self) -> Result<(), XmlError> {
        let mut depth = 0usize;
        loop {
            match self.advance() {
                None => return Err(self.error("unterminated parenthesized list")),
                Some('(') => depth += 1,
                Some(')') => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                Some(_) => {}
            }
        }
    }

    fn parse_element(&mut self, stack: &mut Vec<OpenElement>, entity_stack: &mut Vec<String>) -> Result<(), XmlError> {
        if stack.len() >= MAX_ELEMENT_DEPTH {
            return Err(self.error(format!("element nesting deeper than {}", MAX_ELEMENT_DEPTH)));
        }

        let (tag_line, tag_column) = (self.line, self.column);
        self.expect("<")?;
        let qname = self.read_name()?;

        let mut raw_attributes: Vec<(String, String, i32, i32, bool)> = Vec::new();
        let mut seen_attributes: HashSet<String> = HashSet::new();
        let mut bindings: Vec<(String, String)> = Vec::new();
        let empty;

        loop {
            let had_space = self.skip_whitespace();

            if self.eat("/>") {
                empty = true;
                break;
            }

            if self.eat(">") {
                empty = false;
                break;
            }

            if !had_space {
                return Err(self.error("expected whitespace before attribute"));
            }

            let (attr_line, attr_column) = (self.line, self.column);
            let attr_name = self.read_name()?;

            if !seen_attributes.insert(attr_name.clone()) {
                return Err(self.error_at(format!("duplicate attribute '{}'", attr_name), attr_line, attr_column));
            }

            self.skip_whitespace();
            self.expect("=")?;
            self.skip_whitespace();
            let value = self.read_attribute_value(entity_stack)?;

            if self.options.namespace_aware {
                if attr_name == "xmlns" {
                    bindings.push((String::new(), value.clone()));
                } else if let Some(prefix) = attr_name.strip_prefix("xmlns:") {
                    if prefix.is_empty() || !valid_xml_name(prefix) {
                        return Err(self.error_at(format!("invalid namespace declaration '{}'", attr_name), attr_line, attr_column));
                    }

                    if value.is_empty() {
                        return Err(self.error_at(format!("namespace prefix '{}' must not be bound to an empty URI", prefix), attr_line, attr_column));
                    }

                    if prefix == "xmlns" {
                        return Err(self.error_at("the 'xmlns' prefix must not be declared", attr_line, attr_column));
                    }

                    if prefix == "xml" && value != XML_NAMESPACE {
                        return Err(self.error_at("the 'xml' prefix must be bound to its standard URI", attr_line, attr_column));
                    }

                    if value == XMLNS_NAMESPACE {
                        return Err(self.error_at("no prefix may be bound to the xmlns namespace URI", attr_line, attr_column));
                    }

                    bindings.push((prefix.to_string(), value.clone()));
                }
            }

            raw_attributes.push((attr_name, value, attr_line, attr_column, true));
        }

        // DTD attribute defaults for attributes not specified, via the
        // cached per-element summary so a large DTD is scanned once per
        // element name, not once per element instance. #IMPLIED and
        // #REQUIRED declarations carry no value to charge, so the cache
        // is what bounds their scan cost.
        let attlist = self.attlist_meta(&qname);
        let mut applicable_defaults: Vec<(String, String)> = Vec::new();
        for (name, value) in &attlist.valued {
            if seen_attributes.insert(name.clone()) {
                // Default attributes are expansion like entities: a small
                // DTD can stamp the same defaults onto every element, so
                // charge the materialized name and value against the
                // expanded size limit before cloning them.
                self.expanded_chars = self.expanded_chars.saturating_add(name.len() + value.len() + 64);
                if self.expanded_chars > MAX_EXPANDED_CHARS {
                    return Err(self.error("attribute default expansion size limit exceeded"));
                }

                applicable_defaults.push((name.clone(), value.clone()));
            }
        }

        for (name, value) in applicable_defaults {
            raw_attributes.push((name, value, tag_line, tag_column, false));
        }

        stack.push(OpenElement { qname: qname.clone(), prefix: None, local_name: None, namespace_uri: None, bindings });
        let (prefix, local_name, namespace_uri) = self.resolve_name(stack, &qname, false, tag_line, tag_column)?;

        let mut attributes: Vec<XmlAttribute> = Vec::new();
        let mut seen_namespaced: HashSet<(String, String)> = HashSet::new();
        for (attr_name, value, attr_line, attr_column, specified) in raw_attributes {
            let (attr_prefix, attr_local, attr_uri) = self.resolve_name(stack, &attr_name, true, attr_line, attr_column)?;

            if let (Some(uri), Some(local)) = (&attr_uri, &attr_local)
                && !seen_namespaced.insert((uri.clone(), local.clone()))
            {
                return Err(self.error_at(format!("duplicate attribute '{}' in namespace '{}'", local, uri), attr_line, attr_column));
            }

            let (is_id, attr_type) = match attlist.meta.get(attr_name.as_str()) {
                Some((is_id, attr_type)) => (*is_id, attr_type.clone()),
                None => (false, "CDATA".to_string()),
            };
            attributes.push(XmlAttribute {
                qname: attr_name,
                prefix: attr_prefix,
                local_name: attr_local,
                namespace_uri: attr_uri,
                value,
                specified,
                is_id,
                attr_type,
            });
        }

        if let Some(open) = stack.last_mut() {
            open.prefix = prefix.clone();
            open.local_name = local_name.clone();
            open.namespace_uri = namespace_uri.clone();
        }

        let (line, column) = (self.line, self.column);
        self.events.push(XmlEvent::StartElement { qname: qname.clone(), prefix: prefix.clone(), local_name: local_name.clone(), namespace_uri: namespace_uri.clone(), attributes, line, column });

        if empty {
            self.events.push(XmlEvent::EndElement { qname, prefix, local_name, namespace_uri, line, column });
            stack.pop();
            return Ok(());
        }

        self.parse_content(stack, entity_stack)?;

        let open = stack.pop().expect("open element");
        debug_assert_eq!(open.qname, qname);
        Ok(())
    }

    fn parse_content(&mut self, stack: &mut Vec<OpenElement>, entity_stack: &mut Vec<String>) -> Result<(), XmlError> {
        loop {
            match self.peek() {
                None => {
                    let open = stack.last().map(|e| e.qname.clone()).unwrap_or_default();
                    return Err(self.error(format!("element '{}' is not closed", open)));
                }
                Some('<') => {
                    if self.starts_with("</") {
                        self.expect("</")?;
                        let (name_line, name_column) = (self.line, self.column);
                        let qname = self.read_name()?;
                        self.skip_whitespace();
                        self.expect(">")?;

                        let open = stack.last().expect("open element");
                        if open.qname != qname {
                            return Err(self.error_at(
                                format!("The element type \"{}\" must be terminated by the matching end-tag \"</{}>\".", open.qname, open.qname),
                                name_line,
                                name_column,
                            ));
                        }

                        let (prefix, local_name, namespace_uri) = (open.prefix.clone(), open.local_name.clone(), open.namespace_uri.clone());
                        let (line, column) = (self.line, self.column);
                        self.events.push(XmlEvent::EndElement { qname, prefix, local_name, namespace_uri, line, column });
                        return Ok(());
                    }

                    if self.starts_with("<!--") {
                        self.parse_comment()?;
                    } else if self.starts_with("<![CDATA[") {
                        self.parse_cdata()?;
                    } else if self.starts_with("<?") {
                        self.parse_processing_instruction()?;
                    } else if self.starts_with("<!") {
                        return Err(self.error("unexpected markup declaration in content"));
                    } else {
                        self.parse_element(stack, entity_stack)?;
                    }
                }
                Some('&') => {
                    self.parse_entity_reference(stack, entity_stack)?;
                }
                Some(_) => {
                    self.parse_text()?;
                }
            }
        }
    }

    fn parse_text(&mut self) -> Result<(), XmlError> {
        let mut data = String::new();

        loop {
            match self.peek() {
                None | Some('<') | Some('&') => break,
                Some(']') if self.starts_with("]]>") => {
                    return Err(self.error("']]>' is not allowed in character data"));
                }
                Some(c) => {
                    if !is_xml_char(c) {
                        return Err(self.error("invalid XML character in content"));
                    }

                    data.push(c);
                    self.advance();
                }
            }
        }

        if !data.is_empty() {
            let (line, column) = (self.line, self.column);
            self.events.push(XmlEvent::Text { data, cdata: false, line, column });
        }

        Ok(())
    }

    fn parse_cdata(&mut self) -> Result<(), XmlError> {
        self.expect("<![CDATA[")?;
        let mut data = String::new();

        loop {
            if self.eat("]]>") {
                let (line, column) = (self.line, self.column);
                self.events.push(XmlEvent::Text { data, cdata: true, line, column });
                return Ok(());
            }

            match self.advance() {
                None => return Err(self.error("unterminated CDATA section")),
                Some(c) => {
                    if !is_xml_char(c) {
                        return Err(self.error("invalid XML character in CDATA section"));
                    }

                    data.push(c);
                }
            }
        }
    }

    fn parse_entity_reference(&mut self, stack: &mut Vec<OpenElement>, entity_stack: &mut Vec<String>) -> Result<(), XmlError> {
        let (line, column) = (self.line, self.column);

        match self.read_reference()? {
            Reference::Char(c) => {
                self.events.push(XmlEvent::Text { data: c.to_string(), cdata: false, line: self.line, column: self.column });
                Ok(())
            }
            Reference::Entity(name) => {
                if let Some(c) = Self::predefined(&name) {
                    self.events.push(XmlEvent::Text { data: c.to_string(), cdata: false, line: self.line, column: self.column });
                    return Ok(());
                }

                if entity_stack.iter().any(|n| n == &name) {
                    return Err(self.error_at(format!("recursive entity reference '&{};'", name), line, column));
                }

                if entity_stack.len() >= MAX_ENTITY_DEPTH {
                    return Err(self.error_at("entity nesting too deep", line, column));
                }

                match self.entities.get(&name).cloned() {
                    Some(EntityKind::Internal(replacement)) => {
                        self.count_expansion(replacement.chars().count())?;

                        if !self.options.expand_entity_references {
                            self.events.push(XmlEvent::EntityReference { name, external: false, line, column });
                            return Ok(());
                        }

                        entity_stack.push(name);
                        let result = self.parse_fragment_content(&replacement, stack, entity_stack);
                        entity_stack.pop();
                        result
                    }
                    Some(EntityKind::External { notation, .. }) => {
                        if notation.is_some() {
                            return Err(self.error_at(format!("unparsed entity '&{};' cannot be referenced in content", name), line, column));
                        }

                        self.events.push(XmlEvent::EntityReference { name, external: true, line, column });
                        Ok(())
                    }
                    None => {
                        if self.has_external_subset {
                            self.events.push(XmlEvent::EntityReference { name, external: true, line, column });
                            Ok(())
                        } else {
                            Err(self.error(format!("undefined entity '&{};'", name)))
                        }
                    }
                }
            }
        }
    }

    // Internal entity replacement text is parsed as content in the
    // current element context, sharing namespace bindings and the
    // entity table. Events append to the same stream.
    fn parse_fragment_content(&mut self, replacement: &str, stack: &mut Vec<OpenElement>, entity_stack: &mut Vec<String>) -> Result<(), XmlError> {
        let saved_chars = std::mem::replace(&mut self.chars, normalize_newlines(replacement).chars().collect());
        let saved_pos = std::mem::replace(&mut self.pos, 0);
        let saved_line = self.line;
        let saved_column = self.column;

        let result = self.parse_fragment_loop(stack, entity_stack);

        self.chars = saved_chars;
        self.pos = saved_pos;
        self.line = saved_line;
        self.column = saved_column;

        result
    }

    fn parse_fragment_loop(&mut self, stack: &mut Vec<OpenElement>, entity_stack: &mut Vec<String>) -> Result<(), XmlError> {
        let base_depth = stack.len();

        loop {
            match self.peek() {
                None => {
                    if stack.len() != base_depth {
                        return Err(self.error("entity replacement text leaves an element unclosed"));
                    }

                    return Ok(());
                }
                Some('<') => {
                    if self.starts_with("</") {
                        if stack.len() == base_depth {
                            return Err(self.error("entity replacement text closes an element it did not open"));
                        }

                        // Reuse content parsing for the close tag by
                        // delegating to parse_content on the inner
                        // element: it returns after the end tag.
                        self.parse_content(stack, entity_stack)?;
                        stack.pop();
                    } else if self.starts_with("<!--") {
                        self.parse_comment()?;
                    } else if self.starts_with("<![CDATA[") {
                        self.parse_cdata()?;
                    } else if self.starts_with("<?") {
                        self.parse_processing_instruction()?;
                    } else if self.starts_with("<!") {
                        return Err(self.error("unexpected markup declaration in entity replacement text"));
                    } else {
                        self.parse_element(stack, entity_stack)?;
                    }
                }
                Some('&') => self.parse_entity_reference(stack, entity_stack)?,
                Some(_) => self.parse_text()?,
            }
        }
    }
}

pub fn parse_xml_text(text: &str, options: ParseOptions) -> Result<Vec<XmlEvent>, XmlError> {
    let (events, error) = parse_xml_text_partial(text, options);
    match error {
        Some(error) => Err(error),
        None => Ok(events),
    }
}

// Events parsed before a fatal error, for SAX consumers that must
// deliver startElement callbacks before reporting the error.
pub fn parse_xml_text_partial(text: &str, options: ParseOptions) -> (Vec<XmlEvent>, Option<XmlError>) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut parser = Parser::fragment(text, options);
    let error = parser.parse_document().err();

    (parser.events, error)
}

// Decode byte input honoring BOM and the XML declaration encoding.
// Supported encodings are the ones manifest and config XML uses in
// practice; anything else is a parse error naming the encoding,
// never a silent lossy decode.
pub fn decode_xml_bytes(bytes: &[u8]) -> Result<(String, Option<String>), XmlError> {
    let (encoding, body): (Option<String>, &[u8]) = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        (Some("UTF-8".to_string()), &bytes[3..])
    } else if bytes.starts_with(&[0xff, 0xfe]) {
        (Some("UTF-16LE".to_string()), &bytes[2..])
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        (Some("UTF-16BE".to_string()), &bytes[2..])
    } else if bytes.starts_with(&[0x3c, 0x00, 0x3f, 0x00]) {
        (Some("UTF-16LE".to_string()), bytes)
    } else if bytes.starts_with(&[0x00, 0x3c, 0x00, 0x3f]) {
        (Some("UTF-16BE".to_string()), bytes)
    } else {
        (declared_encoding(bytes), bytes)
    };

    let name = encoding.clone().unwrap_or_else(|| "UTF-8".to_string());
    let text = decode_with_encoding(body, &name)?;

    Ok((text, encoding))
}

fn declared_encoding(bytes: &[u8]) -> Option<String> {
    let head: String = bytes.iter().take(1024).map(|&b| b as char).collect();
    let decl_end = head.find("?>")?;
    let decl = &head[..decl_end];
    if !decl.trim_start().starts_with("<?xml") {
        return None;
    }

    let at = decl.find("encoding")?;
    let rest = &decl[at + "encoding".len()..];
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }

    let value: String = rest[1..].chars().take_while(|&c| c != quote).collect();
    if value.is_empty() { None } else { Some(value) }
}

pub fn decode_with_encoding(bytes: &[u8], encoding: &str) -> Result<String, XmlError> {
    let upper = encoding.to_ascii_uppercase().replace('_', "-");
    let err = |message: String| XmlError::new(message, 1, 1);

    match upper.as_str() {
        "UTF-8" | "UTF8" => String::from_utf8(bytes.to_vec())
            .map_err(|_| err("input is not valid UTF-8".to_string())),
        "UTF-16" | "UTF-16LE" | "UTF-16BE" => {
            let little = upper != "UTF-16BE";
            if !bytes.len().is_multiple_of(2) {
                return Err(err("truncated UTF-16 input".to_string()));
            }

            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| {
                if little { u16::from_le_bytes([pair[0], pair[1]]) } else { u16::from_be_bytes([pair[0], pair[1]]) }
            }).collect();
            let units: &[u16] = if units.first() == Some(&0xfeff) { &units[1..] } else { &units };
            String::from_utf16(units).map_err(|_| err("input is not valid UTF-16".to_string()))
        }
        "US-ASCII" | "ASCII" => {
            if bytes.iter().any(|&b| b >= 0x80) {
                return Err(err("input is not valid US-ASCII".to_string()));
            }

            Ok(bytes.iter().map(|&b| b as char).collect())
        }
        "ISO-8859-1" | "ISO8859-1" | "LATIN1" => Ok(bytes.iter().map(|&b| b as char).collect()),
        "WINDOWS-1252" | "CP1252" => Ok(bytes.iter().map(|&b| windows_1252_char(b)).collect()),
        _ => Err(err(format!("unsupported XML encoding '{}'", encoding))),
    }
}

fn windows_1252_char(byte: u8) -> char {
    match byte {
        0x80 => '\u{20ac}', 0x82 => '\u{201a}', 0x83 => '\u{0192}', 0x84 => '\u{201e}',
        0x85 => '\u{2026}', 0x86 => '\u{2020}', 0x87 => '\u{2021}', 0x88 => '\u{02c6}',
        0x89 => '\u{2030}', 0x8a => '\u{0160}', 0x8b => '\u{2039}', 0x8c => '\u{0152}',
        0x8e => '\u{017d}', 0x91 => '\u{2018}', 0x92 => '\u{2019}', 0x93 => '\u{201c}',
        0x94 => '\u{201d}', 0x95 => '\u{2022}', 0x96 => '\u{2013}', 0x97 => '\u{2014}',
        0x98 => '\u{02dc}', 0x99 => '\u{2122}', 0x9a => '\u{0161}', 0x9b => '\u{203a}',
        0x9c => '\u{0153}', 0x9e => '\u{017e}', 0x9f => '\u{0178}',
        _ => byte as char,
    }
}

pub fn parse_xml_bytes(bytes: &[u8], options: ParseOptions) -> Result<(Vec<XmlEvent>, Option<String>), XmlError> {
    let (text, encoding) = decode_xml_bytes(bytes)?;
    Ok((parse_xml_text(&text, options)?, encoding))
}

pub fn parse_xml_bytes_partial(
    bytes: &[u8],
    options: ParseOptions,
) -> (Vec<XmlEvent>, Option<XmlError>, Option<String>) {
    match decode_xml_bytes(bytes) {
        Ok((text, encoding)) => {
            let (events, error) = parse_xml_text_partial(&text, options);
            (events, error, encoding)
        }
        Err(error) => (Vec::new(), Some(error), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ns_options() -> ParseOptions {
        ParseOptions { namespace_aware: true, expand_entity_references: true }
    }

    #[test]
    fn parses_namespaces_and_positions() {
        let xml = "<manifest xmlns:android=\"urn:a\" package=\"p\">\n  <uses-sdk android:minSdkVersion=\"21\"/>\n</manifest>";
        let events = parse_xml_text(xml, ns_options()).expect("parse");
        let starts: Vec<&XmlEvent> = events.iter().filter(|e| matches!(e, XmlEvent::StartElement { .. })).collect();
        assert_eq!(starts.len(), 2);

        match starts[1] {
            XmlEvent::StartElement { qname, prefix, local_name, namespace_uri, attributes, line, .. } => {
                assert_eq!(qname, "uses-sdk");
                assert_eq!(prefix, &None);
                assert_eq!(local_name.as_deref(), Some("uses-sdk"));
                assert_eq!(namespace_uri, &None);
                assert_eq!(*line, 2);
                assert_eq!(attributes.len(), 1);
                assert_eq!(attributes[0].namespace_uri.as_deref(), Some("urn:a"));
                assert_eq!(attributes[0].value, "21");
            }
            _ => panic!("start element"),
        }
    }

    #[test]
    fn expands_internal_entities_and_rejects_external_fetch() {
        let xml = "<!DOCTYPE r [<!ENTITY g \"hi <b>bold</b>\"><!ENTITY x SYSTEM \"file:///etc/passwd\">]><r>&g;&x;</r>";
        let events = parse_xml_text(xml, ns_options()).expect("parse");
        assert!(events.iter().any(|e| matches!(e, XmlEvent::StartElement { qname, .. } if qname == "b")));
        assert!(events.iter().any(|e| matches!(e, XmlEvent::EntityReference { name, external: true, .. } if name == "x")));
    }

    #[test]
    fn rejects_mismatched_and_unbound_and_recursive() {
        assert!(parse_xml_text("<a><b></a>", ns_options()).is_err());
        assert!(parse_xml_text("<x:a/>", ns_options()).is_err());
        let recursive = "<!DOCTYPE r [<!ENTITY a \"&b;\"><!ENTITY b \"&a;\">]><r>&a;</r>";
        assert!(parse_xml_text(recursive, ns_options()).is_err());
        assert!(parse_xml_text("<a>&undefined;</a>", ns_options()).is_err());
        assert!(parse_xml_text("<a x=\"1\" x=\"2\"/>", ns_options()).is_err());
    }

    #[test]
    fn bounds_entity_expansion() {
        let mut xml = String::from("<!DOCTYPE r [<!ENTITY a \"xxxxxxxxxx\">");
        let mut prev = "a".to_string();
        for i in 0..12 {
            let name = format!("e{}", i);
            xml.push_str(&format!("<!ENTITY {} \"{}\">", name, format!("&{};", prev).repeat(10)));
            prev = name;
        }
        xml.push_str(&format!("]><r>&{};</r>", prev));
        assert!(parse_xml_text(&xml, ns_options()).is_err());
    }

    #[test]
    fn many_attributes_and_defaults_stay_linear() {
        // 50000 unique attributes timed out past 5 s with the quadratic
        // duplicate scans; 1000 ATTLIST defaults over 1000 elements timed
        // out cloning and rescanning the whole DTD per element.
        let mut xml = String::from("<r");
        for i in 0..50000 {
            xml.push_str(&format!(" a{i}='v'"));
        }
        xml.push_str("/>");
        let events = parse_xml_text(&xml, ns_options()).expect("many attributes parse");
        let attrs = events.iter().find_map(|e| match e {
            XmlEvent::StartElement { attributes, .. } => Some(attributes.len()),
            _ => None,
        });
        assert_eq!(attrs, Some(50000));

        let mut xml = String::from("<!DOCTYPE r [");
        for i in 0..200 {
            xml.push_str(&format!("<!ATTLIST e a{i} CDATA 'v{i}'>"));
        }
        xml.push_str("]><r>");
        for _ in 0..200 {
            xml.push_str("<e/>");
        }
        xml.push_str("</r>");
        let events = parse_xml_text(&xml, ns_options()).expect("attlist defaults parse");
        let defaulted = events.iter().filter(|e| matches!(e, XmlEvent::StartElement { qname, attributes, .. } if qname == "e" && attributes.len() == 200)).count();
        assert_eq!(defaulted, 200);
    }

    #[test]
    fn attlist_default_expansion_is_bounded() {
        // 5000 defaults over 5000 elements is 25M materialized default
        // attributes from a 178 KB document; it must error cleanly.
        let mut xml = String::from("<!DOCTYPE r [");
        for i in 0..5000 {
            xml.push_str(&format!("<!ATTLIST e a{i} CDATA 'v{i}'>"));
        }
        xml.push_str("]><r>");
        for _ in 0..5000 {
            xml.push_str("<e/>");
        }
        xml.push_str("</r>");
        let err = parse_xml_text(&xml, ns_options()).expect_err("default expansion must be bounded");
        assert!(err.message.contains("attribute default expansion"), "unexpected error: {}", err.message);
    }

    #[test]
    fn attlist_implied_scan_is_cached_per_element() {
        // 5000 #IMPLIED declarations over 5000 elements used to rescan
        // every declaration per instance, 25M uncharged hash inserts.
        // The per-element cache makes it one scan; meta must still apply.
        let mut xml = String::from("<!DOCTYPE r [<!ATTLIST e id ID #IMPLIED><!ATTLIST e kind CDATA 'plain'>");
        for i in 0..5000 {
            xml.push_str(&format!("<!ATTLIST e a{i} CDATA #IMPLIED>"));
        }
        xml.push_str("]><r>");
        for _ in 0..5000 {
            xml.push_str("<e id='x'/>");
        }
        xml.push_str("<e kind='set'/></r>");
        let events = parse_xml_text(&xml, ns_options()).expect("implied attlist parse");
        let mut checked = 0;
        for event in &events {
            if let XmlEvent::StartElement { qname, attributes, .. } = event
                && qname == "e"
            {
                checked += 1;
                let id = attributes.iter().find(|a| a.qname == "id");
                let kind = attributes.iter().find(|a| a.qname == "kind").expect("kind default or specified");
                if checked <= 5000 {
                    let id = id.expect("specified id");
                    assert!(id.is_id && id.attr_type == "ID" && id.specified);
                    assert_eq!(kind.value, "plain");
                    assert!(!kind.specified);
                } else {
                    assert_eq!(kind.value, "set");
                    assert!(kind.specified);
                }
            }
        }
        assert_eq!(checked, 5001);
    }

    #[test]
    fn many_entities_attribute_references_parse() {
        // Each attribute entity reference used to clone the whole entity
        // map: 10000 entities with 10000 references timed out past 5 s.
        let mut xml = String::from("<!DOCTYPE r [");
        for i in 0..2000 {
            xml.push_str(&format!("<!ENTITY e{i} 'v'>"));
        }
        xml.push_str("]><r");
        for i in 0..2000 {
            xml.push_str(&format!(" a{i}='&e0;'"));
        }
        xml.push_str("/>");
        let events = parse_xml_text(&xml, ns_options()).expect("entity references parse");
        let attrs = events.iter().find_map(|e| match e {
            XmlEvent::StartElement { attributes, .. } => Some(attributes.len()),
            _ => None,
        });
        assert_eq!(attrs, Some(2000));
    }

    #[test]
    fn decodes_declared_encoding() {
        let mut bytes = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><r>caf".to_vec();
        bytes.push(0xe9);
        bytes.extend_from_slice(b"</r>");
        let (events, _) = parse_xml_bytes(&bytes, ns_options()).expect("parse");
        assert!(events.iter().any(|e| matches!(e, XmlEvent::Text { data, .. } if data == "caf\u{e9}")));
    }
}
