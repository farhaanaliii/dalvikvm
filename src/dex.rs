use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use crate::native::common::clean_class_name;

pub fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

pub struct BinaryReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinaryReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn at(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos;
    }

    pub fn read_u8(&mut self) -> Result<u8, String> {
        if self.pos >= self.data.len() {
            return Err("Unexpected end of data".to_string());
        }
        let val = self.data[self.pos];
        self.pos += 1;
        Ok(val)
    }

    pub fn read_u16(&mut self) -> Result<u16, String> {
        if self.pos + 2 > self.data.len() {
            return Err("Unexpected end of data".to_string());
        }
        let val = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(val)
    }

    pub fn read_u32(&mut self) -> Result<u32, String> {
        if self.pos + 4 > self.data.len() {
            return Err("Unexpected end of data".to_string());
        }
        let val = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(val)
    }

    pub fn read_uleb128(&mut self) -> Result<u32, String> {
        let mut result: u32 = 0;
        let mut shift = 0;
        loop {
            let byte = self.read_u8()?;
            result |= ((byte & 0x7f) as u32) << shift;
            if (byte & 0x80) == 0 {
                break;
            }
            shift += 7;
            if shift >= 35 {
                return Err("Malformed ULEB128".to_string());
            }
        }
        Ok(result)
    }

    pub fn read_sleb128(&mut self) -> Result<i32, String> {
        let mut result: i32 = 0;
        let mut shift = 0;
        let mut byte;
        loop {
            byte = self.read_u8()?;
            result |= ((byte & 0x7f) as i32) << shift;
            shift += 7;
            if (byte & 0x80) == 0 {
                break;
            }
            if shift >= 35 {
                return Err("Malformed SLEB128".to_string());
            }
        }
        if shift < 32 && (byte & 0x40) != 0 {
            result |= -1 << shift;
        }
        Ok(result)
    }

    pub fn read_mutf8(&mut self) -> Result<String, String> {
        let _utf16_size = self.read_uleb128()?;
        let mut bytes = Vec::new();
        loop {
            let b = self.read_u8()?;
            if b == 0 {
                break;
            }
            bytes.push(b);
        }

        if bytes.iter().all(|&b| b < 0x80) {
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        let mut units: Vec<u16> = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            let b1 = bytes[i];
            i += 1;
            if b1 < 0x80 {
                units.push(b1 as u16);
            } else if (b1 & 0xe0) == 0xc0 {
                if i >= bytes.len() {
                    return Err("Truncated MUTF-8 sequence".to_string());
                }
                let b2 = bytes[i];
                i += 1;
                let ch = (((b1 & 0x1f) as u16) << 6) | ((b2 & 0x3f) as u16);
                units.push(ch);
            } else if (b1 & 0xf0) == 0xe0 {
                if i + 1 >= bytes.len() {
                    return Err("Truncated MUTF-8 sequence".to_string());
                }
                let b2 = bytes[i];
                let b3 = bytes[i + 1];
                i += 2;
                let ch = (((b1 & 0x0f) as u32) << 12)
                    | (((b2 & 0x3f) as u32) << 6)
                    | ((b3 & 0x3f) as u32);
                units.push(ch as u16);
            } else {
                units.push(0xFFFD);
            }
        }
        Ok(String::from_utf16_lossy(&units))
    }
}

#[derive(Debug, Clone)]
pub struct DexHeader {
    pub magic: [u8; 8],
    pub checksum: u32,
    pub signature: [u8; 20],
    pub file_size: u32,
    pub header_size: u32,
    pub endian_tag: u32,
    pub link_size: u32,
    pub link_off: u32,
    pub map_off: u32,
    pub string_ids_size: u32,
    pub string_ids_off: u32,
    pub type_ids_size: u32,
    pub type_ids_off: u32,
    pub proto_ids_size: u32,
    pub proto_ids_off: u32,
    pub field_ids_size: u32,
    pub field_ids_off: u32,
    pub method_ids_size: u32,
    pub method_ids_off: u32,
    pub class_defs_size: u32,
    pub class_defs_off: u32,
    pub data_size: u32,
    pub data_off: u32,
}

#[derive(Debug, Clone)]
pub struct ProtoId {
    pub shorty_idx: u32,
    pub return_type_idx: u32,
    pub parameters: Vec<u16>,
    pub signature: String,
}

#[derive(Debug, Clone)]
pub struct FieldId {
    pub class_idx: u16,
    pub type_idx: u16,
    pub name_idx: u32,
}

#[derive(Debug, Clone)]
pub struct MethodId {
    pub class_idx: u16,
    pub proto_idx: u16,
    pub name_idx: u32,
}

#[derive(Debug, Clone)]
pub struct ResolvedField {
    pub class_name: String,
    pub type_name: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedMethod {
    pub class_name: String,
    pub name: String,
    pub proto_idx: usize,
}

#[derive(Debug, Clone)]
pub struct EncodedField {
    pub field_idx: u32,
    pub access_flags: u32,
}

#[derive(Debug, Clone)]
pub struct EncodedMethod {
    pub method_idx: u32,
    pub access_flags: u32,
    pub code_off: u32,
    pub code: Option<Arc<CodeItem>>,
}

#[derive(Debug, Clone)]
pub struct TryItem {
    pub start_addr: u32,
    pub insn_count: u16,
    pub handler_off: u16,
}

#[derive(Debug, Clone)]
pub struct CatchHandler {
    pub offset: u16,
    pub pairs: Vec<(u32, u32)>,
    pub catch_all_addr: Option<u32>,
}

#[derive(Debug)]
pub struct CodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub tries_size: u16,
    pub debug_info_off: u32,
    pub insns_size: u32,
    pub insns: Vec<u16>,
    pub tries: Vec<TryItem>,
    pub handlers: Vec<CatchHandler>,
    pub predecoded: OnceLock<crate::opcode::PredecodedCode>,
}

impl Clone for CodeItem {
    fn clone(&self) -> Self {
        Self {
            registers_size: self.registers_size,
            ins_size: self.ins_size,
            outs_size: self.outs_size,
            tries_size: self.tries_size,
            debug_info_off: self.debug_info_off,
            insns_size: self.insns_size,
            insns: self.insns.clone(),
            tries: self.tries.clone(),
            handlers: self.handlers.clone(),
            predecoded: OnceLock::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EncodedAnnotation {
    pub visibility: u8,
    pub type_name: String,
    pub elements: HashMap<String, AnnotationValue>,
}

#[derive(Debug, Clone)]
pub enum AnnotationValue {
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    Type(String),
    Field(String, String),
    Enum(String, String),
    Array(Vec<AnnotationValue>),
    Annotation(EncodedAnnotation),
    Null,
    Boolean(bool),
}

#[derive(Debug, Clone)]
pub struct ClassDef {
    pub class_idx: u32,
    pub access_flags: u32,
    pub superclass_idx: u32,
    pub interfaces: Vec<u16>,
    pub source_file_idx: u32,
    pub annotations_off: u32,
    pub class_data_off: u32,
    pub static_values_off: u32,
    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,
    pub annotations: Vec<EncodedAnnotation>,
    pub field_annotations: HashMap<String, Vec<EncodedAnnotation>>,
    pub method_annotations: HashMap<u32, Vec<EncodedAnnotation>>,
}

pub struct DexFile {
    pub header: DexHeader,
    pub strings: Vec<String>,
    pub types: Vec<u32>,
    pub protos: Vec<ProtoId>,
    pub fields: Vec<FieldId>,
    pub methods: Vec<MethodId>,
    pub class_defs: Vec<ClassDef>,
    class_map: HashMap<String, usize>,
    pub type_names: Vec<String>,
    pub resolved_fields: Vec<ResolvedField>,
    pub resolved_methods: Vec<ResolvedMethod>,
    pub raw_bytes: Arc<Vec<u8>>,
    pub interned_string_ids: Box<[std::sync::atomic::AtomicU32]>,
    pub class_object_ids: Box<[std::sync::atomic::AtomicU32]>,
    pub static_field_declaring_classes: Box<[crate::opcode::BakedCell<(u64, String, bool)>]>,
    pub instance_field_slots: Box<[std::sync::atomic::AtomicU32]>,
    pub static_field_slots: Box<[std::sync::atomic::AtomicU32]>,
}

impl DexFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 112 {
            return Err("Invalid DEX file: smaller than header size".to_string());
        }

        let magic = &bytes[0..8];
        if magic != b"dex\n035\0"
            && magic != b"dex\n037\0"
            && magic != b"dex\n038\0"
            && magic != b"dex\n039\0"
        {
            return Err("Invalid or unsupported DEX magic".to_string());
        }

        let calculated_checksum = adler32(&bytes[12..]);
        let mut reader = BinaryReader::new(bytes);

        let mut magic_arr = [0u8; 8];
        magic_arr.copy_from_slice(&bytes[0..8]);
        reader.set_pos(8);
        let checksum = reader.read_u32()?;
        if checksum != calculated_checksum {
            return Err("DEX Adler32 checksum mismatch".to_string());
        }

        let mut signature = [0u8; 20];
        signature.copy_from_slice(&bytes[12..32]);
        reader.set_pos(32);

        let file_size = reader.read_u32()?;
        let header_size = reader.read_u32()?;
        let endian_tag = reader.read_u32()?;
        let link_size = reader.read_u32()?;
        let link_off = reader.read_u32()?;
        let map_off = reader.read_u32()?;
        let string_ids_size = reader.read_u32()?;
        let string_ids_off = reader.read_u32()?;
        let type_ids_size = reader.read_u32()?;
        let type_ids_off = reader.read_u32()?;
        let proto_ids_size = reader.read_u32()?;
        let proto_ids_off = reader.read_u32()?;
        let field_ids_size = reader.read_u32()?;
        let field_ids_off = reader.read_u32()?;
        let method_ids_size = reader.read_u32()?;
        let method_ids_off = reader.read_u32()?;
        let class_defs_size = reader.read_u32()?;
        let class_defs_off = reader.read_u32()?;
        let data_size = reader.read_u32()?;
        let data_off = reader.read_u32()?;

        let header = DexHeader {
            magic: magic_arr,
            checksum,
            signature,
            file_size,
            header_size,
            endian_tag,
            link_size,
            link_off,
            map_off,
            string_ids_size,
            string_ids_off,
            type_ids_size,
            type_ids_off,
            proto_ids_size,
            proto_ids_off,
            field_ids_size,
            field_ids_off,
            method_ids_size,
            method_ids_off,
            class_defs_size,
            class_defs_off,
            data_size,
            data_off,
        };

        let mut strings = Vec::with_capacity(string_ids_size as usize);
        for i in 0..string_ids_size {
            let offset_pos = (string_ids_off + i * 4) as usize;
            let mut off_reader = BinaryReader::at(bytes, offset_pos);
            let str_off = off_reader.read_u32()? as usize;
            let mut str_reader = BinaryReader::at(bytes, str_off);
            strings.push(str_reader.read_mutf8()?);
        }

        let mut types = Vec::with_capacity(type_ids_size as usize);
        for i in 0..type_ids_size {
            let offset_pos = (type_ids_off + i * 4) as usize;
            let mut type_reader = BinaryReader::at(bytes, offset_pos);
            types.push(type_reader.read_u32()?);
        }

        let mut protos = Vec::with_capacity(proto_ids_size as usize);
        for i in 0..proto_ids_size {
            let offset_pos = (proto_ids_off + i * 12) as usize;
            let mut proto_reader = BinaryReader::at(bytes, offset_pos);
            let shorty_idx = proto_reader.read_u32()?;
            let return_type_idx = proto_reader.read_u32()?;
            let parameters_off = proto_reader.read_u32()? as usize;

            let mut parameters = Vec::new();
            if parameters_off != 0 {
                let mut params_reader = BinaryReader::at(bytes, parameters_off);
                let count = params_reader.read_u32()?;
                for _ in 0..count {
                    parameters.push(params_reader.read_u16()?);
                }
            }

            let get_type = |idx: u32| -> &str {
                types.get(idx as usize)
                    .and_then(|&s_idx| strings.get(s_idx as usize))
                    .map(|s| s.as_str())
                    .unwrap_or("")
            };
            let ret = get_type(return_type_idx);
            let mut signature = String::from("(");
            for &p_idx in &parameters {
                signature.push_str(get_type(p_idx as u32));
            }
            signature.push(')');
            signature.push_str(ret);

            protos.push(ProtoId {
                shorty_idx,
                return_type_idx,
                parameters,
                signature,
            });
        }

        let mut fields = Vec::with_capacity(field_ids_size as usize);
        for i in 0..field_ids_size {
            let offset_pos = (field_ids_off + i * 8) as usize;
            let mut field_reader = BinaryReader::at(bytes, offset_pos);
            fields.push(FieldId {
                class_idx: field_reader.read_u16()?,
                type_idx: field_reader.read_u16()?,
                name_idx: field_reader.read_u32()?,
            });
        }

        let mut methods = Vec::with_capacity(method_ids_size as usize);
        for i in 0..method_ids_size {
            let offset_pos = (method_ids_off + i * 8) as usize;
            let mut meth_reader = BinaryReader::at(bytes, offset_pos);
            methods.push(MethodId {
                class_idx: meth_reader.read_u16()?,
                proto_idx: meth_reader.read_u16()?,
                name_idx: meth_reader.read_u32()?,
            });
        }

        let mut class_defs = Vec::with_capacity(class_defs_size as usize);
        for i in 0..class_defs_size {
            let offset_pos = (class_defs_off + i * 32) as usize;
            let mut def_reader = BinaryReader::at(bytes, offset_pos);
            let class_idx = def_reader.read_u32()?;
            let access_flags = def_reader.read_u32()?;
            let superclass_idx = def_reader.read_u32()?;
            let interfaces_off = def_reader.read_u32()? as usize;
            let source_file_idx = def_reader.read_u32()?;
            let annotations_off = def_reader.read_u32()?;
            let class_data_off = def_reader.read_u32()? as usize;
            let static_values_off = def_reader.read_u32()?;

            let mut interfaces = Vec::new();
            if interfaces_off != 0 {
                let mut iface_reader = BinaryReader::at(bytes, interfaces_off);
                let count = iface_reader.read_u32()?;
                for _ in 0..count {
                    interfaces.push(iface_reader.read_u16()?);
                }
            }

            let mut static_fields = Vec::new();
            let mut instance_fields = Vec::new();
            let mut direct_methods = Vec::new();
            let mut virtual_methods = Vec::new();

            if class_data_off != 0 {
                let mut data_reader = BinaryReader::at(bytes, class_data_off);
                let static_fields_size = data_reader.read_uleb128()?;
                let instance_fields_size = data_reader.read_uleb128()?;
                let direct_methods_size = data_reader.read_uleb128()?;
                let virtual_methods_size = data_reader.read_uleb128()?;

                let mut last_idx = 0;
                for _ in 0..static_fields_size {
                    let diff = data_reader.read_uleb128()?;
                    last_idx += diff;
                    let flags = data_reader.read_uleb128()?;
                    static_fields.push(EncodedField {
                        field_idx: last_idx,
                        access_flags: flags,
                    });
                }

                last_idx = 0;
                for _ in 0..instance_fields_size {
                    let diff = data_reader.read_uleb128()?;
                    last_idx += diff;
                    let flags = data_reader.read_uleb128()?;
                    instance_fields.push(EncodedField {
                        field_idx: last_idx,
                        access_flags: flags,
                    });
                }

                last_idx = 0;
                for _ in 0..direct_methods_size {
                    let diff = data_reader.read_uleb128()?;
                    last_idx += diff;
                    let flags = data_reader.read_uleb128()?;
                    let code_off = data_reader.read_uleb128()?;
                    let code = if code_off != 0 {
                        Some(Arc::new(Self::parse_code_item(bytes, code_off as usize)?))
                    } else {
                        None
                    };
                    direct_methods.push(EncodedMethod {
                        method_idx: last_idx,
                        access_flags: flags,
                        code_off,
                        code,
                    });
                }

                last_idx = 0;
                for _ in 0..virtual_methods_size {
                    let diff = data_reader.read_uleb128()?;
                    last_idx += diff;
                    let flags = data_reader.read_uleb128()?;
                    let code_off = data_reader.read_uleb128()?;
                    let code = if code_off != 0 {
                        Some(Arc::new(Self::parse_code_item(bytes, code_off as usize)?))
                    } else {
                        None
                    };
                    virtual_methods.push(EncodedMethod {
                        method_idx: last_idx,
                        access_flags: flags,
                        code_off,
                        code,
                    });
                }
            }

            let (annotations, field_annotations, method_annotations) = if annotations_off != 0 {
                parse_annotations_directory(
                    bytes,
                    annotations_off as usize,
                    &strings,
                    &types,
                    &fields,
                    &methods,
                )
                .unwrap_or_default()
            } else {
                (Vec::new(), HashMap::new(), HashMap::new())
            };

            class_defs.push(ClassDef {
                class_idx,
                access_flags,
                superclass_idx,
                interfaces,
                source_file_idx,
                annotations_off,
                class_data_off: class_data_off as u32,
                static_values_off,
                static_fields,
                instance_fields,
                direct_methods,
                virtual_methods,
                annotations,
                field_annotations,
                method_annotations,
            });
        }

        let mut class_map = HashMap::new();
        for (i, def) in class_defs.iter().enumerate() {
            let str_idx = types[def.class_idx as usize] as usize;
            if str_idx < strings.len() {
                class_map.insert(strings[str_idx].clone(), i);
            }
        }

        let mut type_names = Vec::with_capacity(types.len());
        for &str_idx in &types {
            type_names.push(strings.get(str_idx as usize).cloned().unwrap_or_default());
        }

        let mut resolved_fields = Vec::with_capacity(fields.len());
        for f in &fields {
            let class_name = type_names.get(f.class_idx as usize).cloned().unwrap_or_default();
            let type_name = type_names.get(f.type_idx as usize).cloned().unwrap_or_default();
            let name = strings.get(f.name_idx as usize).cloned().unwrap_or_default();
            resolved_fields.push(ResolvedField { class_name, type_name, name });
        }

        let mut resolved_methods = Vec::with_capacity(methods.len());
        for m in &methods {
            let class_name = type_names.get(m.class_idx as usize).cloned().unwrap_or_default();
            let name = strings.get(m.name_idx as usize).cloned().unwrap_or_default();
            resolved_methods.push(ResolvedMethod { class_name, name, proto_idx: m.proto_idx as usize });
        }

        let interned_string_ids: Box<[std::sync::atomic::AtomicU32]> =
            (0..strings.len()).map(|_| std::sync::atomic::AtomicU32::new(0)).collect();
        let class_object_ids: Box<[std::sync::atomic::AtomicU32]> =
            (0..types.len()).map(|_| std::sync::atomic::AtomicU32::new(0)).collect();
        let static_field_declaring_classes: Box<[crate::opcode::BakedCell<(u64, String, bool)>]> =
            (0..fields.len()).map(|_| crate::opcode::BakedCell::new()).collect();
        let instance_field_slots: Box<[std::sync::atomic::AtomicU32]> =
            (0..fields.len()).map(|_| std::sync::atomic::AtomicU32::new(u32::MAX)).collect();
        let static_field_slots: Box<[std::sync::atomic::AtomicU32]> =
            (0..fields.len()).map(|_| std::sync::atomic::AtomicU32::new(u32::MAX)).collect();

        Ok(Self {
            header,
            strings,
            types,
            protos,
            fields,
            methods,
            class_defs,
            class_map,
            type_names,
            resolved_fields,
            resolved_methods,
            raw_bytes: Arc::new(bytes.to_vec()),
            interned_string_ids,
            class_object_ids,
            static_field_declaring_classes,
            instance_field_slots,
            static_field_slots,
        })
    }

    fn parse_code_item(bytes: &[u8], offset: usize) -> Result<CodeItem, String> {
        let mut reader = BinaryReader::at(bytes, offset);
        let registers_size = reader.read_u16()?;
        let ins_size = reader.read_u16()?;
        let outs_size = reader.read_u16()?;
        let tries_size = reader.read_u16()?;
        let debug_info_off = reader.read_u32()?;
        let insns_size = reader.read_u32()?;

        let mut insns = Vec::with_capacity(insns_size as usize);
        for _ in 0..insns_size {
            insns.push(reader.read_u16()?);
        }

        let mut tries = Vec::new();
        let mut handlers = Vec::new();

        if tries_size > 0 {
            if insns_size % 2 == 1 {
                let _pad = reader.read_u16()?;
            }

            for _ in 0..tries_size {
                tries.push(TryItem {
                    start_addr: reader.read_u32()?,
                    insn_count: reader.read_u16()?,
                    handler_off: reader.read_u16()?,
                });
            }

            let handlers_base = reader.pos();
            let handlers_count = reader.read_uleb128()?;
            for _ in 0..handlers_count {
                let handler_offset = (reader.pos() - handlers_base) as u16;
                let size = reader.read_sleb128()?;
                let abs_size = size.unsigned_abs();
                let mut pairs = Vec::with_capacity(abs_size as usize);
                for _ in 0..abs_size {
                    let type_idx = reader.read_uleb128()?;
                    let addr = reader.read_uleb128()?;
                    pairs.push((type_idx, addr));
                }
                let catch_all_addr = if size <= 0 {
                    Some(reader.read_uleb128()?)
                } else {
                    None
                };
                handlers.push(CatchHandler {
                    offset: handler_offset,
                    pairs,
                    catch_all_addr,
                });
            }
        }

        Ok(CodeItem {
            registers_size,
            ins_size,
            outs_size,
            tries_size,
            debug_info_off,
            insns_size,
            insns,
            tries,
            handlers,
            predecoded: OnceLock::new(),
        })
    }

    pub fn get_string(&self, idx: u32) -> Option<&str> {
        self.strings.get(idx as usize).map(|s| s.as_str())
    }

    #[inline(always)]
    pub fn get_type_name(&self, type_idx: u32) -> Option<&str> {
        self.type_names.get(type_idx as usize).map(|s| s.as_str())
    }

    #[inline(always)]
    pub fn get_field(&self, field_idx: u32) -> Option<(&str, &str, &str)> {
        let f = self.resolved_fields.get(field_idx as usize)?;
        Some((&f.class_name, &f.type_name, &f.name))
    }

    #[inline(always)]
    pub fn get_method(&self, method_idx: u32) -> Option<(&str, &str, &ProtoId)> {
        let m = self.resolved_methods.get(method_idx as usize)?;
        let proto = self.protos.get(m.proto_idx)?;
        Some((&m.class_name, &m.name, proto))
    }

    pub fn find_class(&self, descriptor: &str) -> Option<&ClassDef> {
        let idx = self.class_map.get(descriptor)?;
        self.class_defs.get(*idx)
    }

    pub fn get_proto_signature<'a>(&self, proto: &'a ProtoId) -> Option<&'a str> {
        Some(proto.signature.as_str())
    }

    pub fn get_source_file(&self, class_name: &str) -> Option<&str> {
        let desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            std::borrow::Cow::Borrowed(class_name)
        } else {
            std::borrow::Cow::Owned(format!("L{};", clean_class_name(&class_name.replace('.', "/"))))
        };
        let def = self.find_class(desc.as_ref())?;
        if def.source_file_idx != 0xffff_ffff {
            self.get_string(def.source_file_idx)
        } else {
            None
        }
    }

    pub fn get_line_number(&self, debug_info_off: u32, target_pc: usize) -> Option<u32> {
        if debug_info_off == 0 || (debug_info_off as usize) >= self.raw_bytes.len() {
            return None;
        }
        let mut reader = BinaryReader::at(&self.raw_bytes, debug_info_off as usize);
        let line_start = reader.read_uleb128().ok()?;
        let parameters_size = reader.read_uleb128().ok()?;
        for _ in 0..parameters_size {
            let _ = reader.read_uleb128().ok()?;
        }

        let mut current_pc: usize = 0;
        let mut current_line = line_start;
        let mut best_line = line_start;

        loop {
            let opcode = match reader.read_u8() {
                Ok(op) => op,
                Err(_) => break,
            };
            match opcode {
                0x00 => break,
                0x01 => {
                    let addr_diff = reader.read_uleb128().ok()? as usize;
                    current_pc += addr_diff;
                    if current_pc <= target_pc {
                        best_line = current_line;
                    } else {
                        break;
                    }
                }
                0x02 => {
                    let line_diff = reader.read_sleb128().ok()?;
                    current_line = (current_line as i32 + line_diff) as u32;
                    if current_pc <= target_pc {
                        best_line = current_line;
                    }
                }
                0x03 => {
                    let _ = reader.read_uleb128().ok()?;
                    let _ = reader.read_uleb128().ok()?;
                    let _ = reader.read_uleb128().ok()?;
                }
                0x04 => {
                    let _ = reader.read_uleb128().ok()?;
                    let _ = reader.read_uleb128().ok()?;
                    let _ = reader.read_uleb128().ok()?;
                    let _ = reader.read_uleb128().ok()?;
                }
                0x05 | 0x06 => {
                    let _ = reader.read_uleb128().ok()?;
                }
                0x07 | 0x08 => {}
                0x09 => {
                    let _ = reader.read_uleb128().ok()?;
                }
                special => {
                    let adjusted = (special - 0x0a) as u32;
                    let pc_diff = (adjusted / 15) as usize;
                    let line_diff = (adjusted % 15) as i32 - 4;
                    current_pc += pc_diff;
                    current_line = (current_line as i32 + line_diff) as u32;
                    if current_pc <= target_pc {
                        best_line = current_line;
                    } else {
                        break;
                    }
                }
            }
        }
        Some(best_line)
    }
}

fn parse_annotations_directory(
    bytes: &[u8],
    offset: usize,
    strings: &[String],
    types: &[u32],
    fields: &[FieldId],
    methods: &[MethodId],
) -> Result<
    (
        Vec<EncodedAnnotation>,
        HashMap<String, Vec<EncodedAnnotation>>,
        HashMap<u32, Vec<EncodedAnnotation>>,
    ),
    String,
> {
    let mut reader = BinaryReader::at(bytes, offset);
    let class_ann_off = reader.read_u32()? as usize;
    let fields_size = reader.read_u32()? as usize;
    let methods_size = reader.read_u32()? as usize;
    let _params_size = reader.read_u32()? as usize;

    let mut class_annotations = Vec::new();
    if class_ann_off != 0 {
        let mut set_reader = BinaryReader::at(bytes, class_ann_off);
        let count = set_reader.read_u32()? as usize;
        for _ in 0..count {
            let item_off = set_reader.read_u32()? as usize;
            if let Ok(ann) = parse_annotation_item(bytes, item_off, strings, types, fields, methods)
            {
                class_annotations.push(ann);
            }
        }
    }

    let mut field_annotations = HashMap::new();
    for _ in 0..fields_size {
        let field_idx = reader.read_u32()? as usize;
        let ann_off = reader.read_u32()? as usize;
        let fname = if let Some(f) = fields.get(field_idx) {
            strings.get(f.name_idx as usize).cloned().unwrap_or_default()
        } else {
            String::new()
        };
        if ann_off != 0 && !fname.is_empty() {
            let mut set_reader = BinaryReader::at(bytes, ann_off);
            let count = set_reader.read_u32()? as usize;
            let mut list = Vec::new();
            for _ in 0..count {
                let item_off = set_reader.read_u32()? as usize;
                if let Ok(ann) =
                    parse_annotation_item(bytes, item_off, strings, types, fields, methods)
                {
                    list.push(ann);
                }
            }
            field_annotations.insert(fname, list);
        }
    }

    let mut method_annotations = HashMap::new();
    for _ in 0..methods_size {
        let method_idx = reader.read_u32()?;
        let ann_off = reader.read_u32()? as usize;
        if ann_off != 0 {
            let mut set_reader = BinaryReader::at(bytes, ann_off);
            let count = set_reader.read_u32()? as usize;
            let mut list = Vec::new();
            for _ in 0..count {
                let item_off = set_reader.read_u32()? as usize;
                if let Ok(ann) =
                    parse_annotation_item(bytes, item_off, strings, types, fields, methods)
                {
                    list.push(ann);
                }
            }
            method_annotations.insert(method_idx, list);
        }
    }

    Ok((class_annotations, field_annotations, method_annotations))
}

fn parse_annotation_item(
    bytes: &[u8],
    offset: usize,
    strings: &[String],
    types: &[u32],
    fields: &[FieldId],
    methods: &[MethodId],
) -> Result<EncodedAnnotation, String> {
    let mut reader = BinaryReader::at(bytes, offset);
    let visibility = reader.read_u8()?;
    let type_idx = reader.read_uleb128()? as usize;
    let type_name = if type_idx < types.len() {
        let str_idx = types[type_idx] as usize;
        strings.get(str_idx).cloned().unwrap_or_default()
    } else {
        String::new()
    };
    let num_elements = reader.read_uleb128()? as usize;
    let mut elements = HashMap::new();
    for _ in 0..num_elements {
        let name_idx = reader.read_uleb128()? as usize;
        let elem_name = strings.get(name_idx).cloned().unwrap_or_default();
        let value = parse_encoded_value(&mut reader, bytes, strings, types, fields, methods)?;
        elements.insert(elem_name, value);
    }
    Ok(EncodedAnnotation {
        visibility,
        type_name,
        elements,
    })
}

fn parse_encoded_value(
    reader: &mut BinaryReader,
    bytes: &[u8],
    strings: &[String],
    types: &[u32],
    fields: &[FieldId],
    methods: &[MethodId],
) -> Result<AnnotationValue, String> {
    let b0 = reader.read_u8()?;
    let val_type = b0 & 0x1f;
    let val_arg = (b0 >> 5) as usize;
    let size = val_arg + 1;
    match val_type {
        0x00 => {
            let b = reader.read_u8()? as i8;
            Ok(AnnotationValue::Byte(b))
        }
        0x02 => {
            let mut val: i32 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as i32;
                val |= byte << (i * 8);
            }
            let shift = (4 - size) * 8;
            val = (val << shift) >> shift;
            Ok(AnnotationValue::Short(val as i16))
        }
        0x03 => {
            let mut val: u32 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as u32;
                val |= byte << (i * 8);
            }
            Ok(AnnotationValue::Char(val as u16))
        }
        0x04 => {
            let mut val: i32 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as i32;
                val |= byte << (i * 8);
            }
            let shift = (4 - size) * 8;
            val = (val << shift) >> shift;
            Ok(AnnotationValue::Int(val))
        }
        0x06 => {
            let mut val: i64 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as i64;
                val |= byte << (i * 8);
            }
            let shift = (8 - size) * 8;
            val = (val << shift) >> shift;
            Ok(AnnotationValue::Long(val))
        }
        0x10 => {
            let mut bits: u32 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as u32;
                bits |= byte << ((4 - size + i) * 8);
            }
            Ok(AnnotationValue::Float(f32::from_bits(bits)))
        }
        0x11 => {
            let mut bits: u64 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as u64;
                bits |= byte << ((8 - size + i) * 8);
            }
            Ok(AnnotationValue::Double(f64::from_bits(bits)))
        }
        0x17 => {
            let mut idx: u32 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as u32;
                idx |= byte << (i * 8);
            }
            let s = strings.get(idx as usize).cloned().unwrap_or_default();
            Ok(AnnotationValue::String(s))
        }
        0x18 => {
            let mut idx: u32 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as u32;
                idx |= byte << (i * 8);
            }
            let t = if (idx as usize) < types.len() {
                let str_idx = types[idx as usize] as usize;
                strings.get(str_idx).cloned().unwrap_or_default()
            } else {
                String::new()
            };
            Ok(AnnotationValue::Type(t))
        }
        0x19 => {
            let mut idx: u32 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as u32;
                idx |= byte << (i * 8);
            }
            if let Some(f) = fields.get(idx as usize) {
                let c_idx = types.get(f.class_idx as usize).copied().unwrap_or(0) as usize;
                let cname = strings.get(c_idx).cloned().unwrap_or_default();
                let fname = strings.get(f.name_idx as usize).cloned().unwrap_or_default();
                Ok(AnnotationValue::Field(cname, fname))
            } else {
                Ok(AnnotationValue::Null)
            }
        }
        0x1b => {
            let mut idx: u32 = 0;
            for i in 0..size {
                let byte = reader.read_u8()? as u32;
                idx |= byte << (i * 8);
            }
            if let Some(f) = fields.get(idx as usize) {
                let c_idx = types.get(f.class_idx as usize).copied().unwrap_or(0) as usize;
                let cname = strings.get(c_idx).cloned().unwrap_or_default();
                let fname = strings.get(f.name_idx as usize).cloned().unwrap_or_default();
                Ok(AnnotationValue::Enum(cname, fname))
            } else {
                Ok(AnnotationValue::Null)
            }
        }
        0x1c => {
            let count = reader.read_uleb128()? as usize;
            let mut arr = Vec::with_capacity(count);
            for _ in 0..count {
                arr.push(parse_encoded_value(reader, bytes, strings, types, fields, methods)?);
            }
            Ok(AnnotationValue::Array(arr))
        }
        0x1d => {
            let type_idx = reader.read_uleb128()? as usize;
            let type_name = if type_idx < types.len() {
                let str_idx = types[type_idx] as usize;
                strings.get(str_idx).cloned().unwrap_or_default()
            } else {
                String::new()
            };
            let num_elements = reader.read_uleb128()? as usize;
            let mut elements = HashMap::new();
            for _ in 0..num_elements {
                let name_idx = reader.read_uleb128()? as usize;
                let elem_name = strings.get(name_idx).cloned().unwrap_or_default();
                let value = parse_encoded_value(reader, bytes, strings, types, fields, methods)?;
                elements.insert(elem_name, value);
            }
            Ok(AnnotationValue::Annotation(EncodedAnnotation {
                visibility: 0,
                type_name,
                elements,
            }))
        }
        0x1e => Ok(AnnotationValue::Null),
        0x1f => Ok(AnnotationValue::Boolean(val_arg != 0)),
        _ => {
            for _ in 0..size {
                let _ = reader.read_u8()?;
            }
            Ok(AnnotationValue::Null)
        }
    }
}
