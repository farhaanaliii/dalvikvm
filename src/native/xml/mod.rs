// XML subsystem: parser core, DOM, javax.xml.parsers, SAX and the
// transformer serializer. One native body serves every XML class;
// registration in src/native.rs routes the XML packages here.

pub mod parser;

pub use parser::{parse_xml_bytes, parse_xml_text, ParseOptions, XmlAttribute, XmlError, XmlEvent};
