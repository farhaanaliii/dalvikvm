//! Narrow embedding facade: build a `Vm`, run a `main`, call a
//! static method. This is the supported front door; the wide
//! `vm` and `interp` modules stay reachable for advanced use but
//! are doc-hidden and may change without notice.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::dex::{CodeItem, DexFile, ProtoId};
use crate::vm::{ArrayData, DalvikObject, ExecuteError, SandboxPolicy, Vm, VmError, intern_class_name};

const ACC_STATIC: u32 = 0x0008;
const MAIN_SIGNATURE: &str = "([Ljava/lang/String;)V";
const STRING_DESC: &str = "Ljava/lang/String;";

/// Narrow host value for `Vm::call_static`: primitives, `String`,
/// `Null`, and `Void` return. Other guest objects and arrays are
/// deliberately not exposed as heap ids; passing one is impossible
/// in this type, and a method returning one fails by name before
/// it runs. `Null` is accepted for any reference or array argument.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Void,
    Boolean(bool),
    Byte(i8),
    Char(u16),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    Null,
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Self::Void => "Void",
            Self::Boolean(_) => "Boolean",
            Self::Byte(_) => "Byte",
            Self::Char(_) => "Char",
            Self::Short(_) => "Short",
            Self::Int(_) => "Int",
            Self::Long(_) => "Long",
            Self::Float(_) => "Float",
            Self::Double(_) => "Double",
            Self::String(_) => "String",
            Self::Null => "Null",
        }
    }
}

/// Host-side `Value` conversion failure, named with the method,
/// argument index where relevant, expected descriptor, and the
/// value kind received. Raised before class initialization,
/// argument allocation, or guest execution, so a failed conversion
/// has no guest side effect and allocates no heap object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueError(String);

impl std::fmt::Display for ValueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ValueError {}

/// `Vm::call_static` failure: host `Value` conversion, or the
/// usual guest/trap execution channels.
#[derive(Debug)]
pub enum CallStaticError {
    Value(ValueError),
    Execute(ExecuteError),
}

impl std::fmt::Display for CallStaticError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Value(err) => write!(f, "{err}"),
            Self::Execute(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for CallStaticError {}

impl From<ExecuteError> for CallStaticError {
    fn from(err: ExecuteError) -> Self {
        Self::Execute(err)
    }
}

fn value_error(message: String) -> CallStaticError {
    CallStaticError::Value(ValueError(message))
}

fn descriptor_end(desc: &str) -> Option<usize> {
    match desc.as_bytes().first()? {
        b'V' | b'Z' | b'B' | b'C' | b'S' | b'I' | b'J' | b'F' | b'D' => Some(1),
        b'L' => desc.find(';').map(|index| index + 1).filter(|end| *end > 2),
        b'[' if !desc[1..].starts_with('V') => descriptor_end(&desc[1..]).map(|end| end + 1),
        _ => None,
    }
}

fn split_signature(signature: &str) -> Option<(Vec<&str>, &str)> {
    let (mut rest, ret) = signature.strip_prefix('(')?.split_once(')')?;
    if descriptor_end(ret)? != ret.len() {
        return None;
    }
    let mut params = Vec::new();
    while !rest.is_empty() {
        let end = descriptor_end(rest)?;
        params.push(&rest[..end]);
        rest = &rest[end..];
    }
    Some((params, ret))
}

fn supported_return(desc: &str) -> bool {
    matches!(desc, "V" | "Z" | "B" | "C" | "S" | "I" | "J" | "F" | "D" | STRING_DESC)
}

/// Validate every argument and plan register words without
/// allocating: `String` slots stay placeholder 0 with their text
/// listed for allocation after class initialization succeeds.
type ArgPlan<'a> = (Vec<u32>, Vec<(usize, &'a str)>);

fn plan_args<'a>(identity: &str, params: &[&str], args: &'a [Value]) -> Result<ArgPlan<'a>, CallStaticError> {
    if params.len() != args.len() {
        return Err(value_error(format!("Value conversion failed for {identity}: expected {} arguments, got {}", params.len(), args.len())));
    }
    let mut words = Vec::new();
    let mut strings = Vec::new();
    for (index, (param, arg)) in params.iter().zip(args).enumerate() {
        match (*param, arg) {
            ("Z", Value::Boolean(value)) => words.push(u32::from(*value)),
            ("B", Value::Byte(value)) => words.push(i32::from(*value) as u32),
            ("C", Value::Char(value)) => words.push(u32::from(*value)),
            ("S", Value::Short(value)) => words.push(i32::from(*value) as u32),
            ("I", Value::Int(value)) => words.push(*value as u32),
            ("J", Value::Long(value)) => words.extend([*value as u32, (*value >> 32) as u32]),
            ("F", Value::Float(value)) => words.push(value.to_bits()),
            ("D", Value::Double(value)) => words.extend([value.to_bits() as u32, (value.to_bits() >> 32) as u32]),
            (STRING_DESC, Value::String(value)) => {
                strings.push((words.len(), value.as_str()));
                words.push(0);
            }
            (desc, Value::Null) if desc.starts_with('L') || desc.starts_with('[') => words.push(0),
            (desc, value) => return Err(value_error(format!("Value conversion failed for {identity}: argument {index} expects {desc}, got {}", value.kind()))),
        }
    }
    Ok((words, strings))
}

/// Builder for a boxed `Vm`. Boxed on purpose: guest threads hold
/// the `Vm` address, so the facade hands back a stable address
/// instead of making every embedder remember the Box rule.
/// Defaults match `Vm::new`: unrestricted, process exit behavior,
/// stdout to the host. Any `sandbox_*` or `allow_*` call installs
/// the deny-host policy first, then applies that limit or allow.
#[derive(Default)]
pub struct VmBuilder {
    dex_files: Vec<Arc<DexFile>>,
    properties: Vec<(String, String)>,
    max_heap_bytes: Option<usize>,
    max_stack_depth: Option<usize>,
    execution_budget: Option<u64>,
    sandbox: Option<SandboxPolicy>,
    capture_stdout: bool,
}

impl VmBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn dex(mut self, dex: Arc<DexFile>) -> Self {
        self.dex_files.push(dex);
        self
    }

    pub fn property(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.properties.push((name.into(), value.into()));
        self
    }

    pub fn max_heap_bytes(mut self, bytes: usize) -> Self {
        self.max_heap_bytes = Some(bytes);
        self
    }

    pub fn max_stack_depth(mut self, depth: usize) -> Self {
        self.max_stack_depth = Some(depth);
        self
    }

    /// Rough guest step cap; exceeding it returns
    /// `ExecuteError::Trap(VmTrap::Budget(..))`. With a sandbox
    /// policy and no explicit fuel, this becomes the fuel quota.
    pub fn execution_budget(mut self, steps: u64) -> Self {
        self.execution_budget = Some(steps);
        self
    }

    /// Capture guest stdout into a buffer read back with
    /// `Vm::take_captured_stdout` instead of writing to host stdout.
    pub fn capture_stdout(mut self, capture: bool) -> Self {
        self.capture_stdout = capture;
        self
    }

    pub fn sandbox(mut self, policy: SandboxPolicy) -> Self {
        self.sandbox = Some(policy);
        self
    }

    pub fn sandbox_deny_host(mut self) -> Self {
        self.sandbox = Some(SandboxPolicy::deny_host());
        self
    }

    fn policy(&mut self) -> &mut SandboxPolicy {
        self.sandbox.get_or_insert_with(SandboxPolicy::deny_host)
    }

    pub fn sandbox_fuel(mut self, steps: u64) -> Self {
        self.policy().fuel = Some(steps);
        self
    }

    pub fn sandbox_deadline(mut self, deadline: Duration) -> Self {
        self.policy().deadline = Some(deadline);
        self
    }

    pub fn sandbox_heap_bytes(mut self, bytes: usize) -> Self {
        self.policy().heap_bytes = Some(bytes);
        self
    }

    pub fn sandbox_stack_depth(mut self, depth: usize) -> Self {
        self.policy().stack_depth = Some(depth);
        self
    }

    pub fn sandbox_output_bytes(mut self, bytes: u64) -> Self {
        self.policy().output_bytes = Some(bytes);
        self
    }

    pub fn sandbox_max_file_opens(mut self, count: u64) -> Self {
        self.policy().max_file_opens = Some(count);
        self
    }

    pub fn sandbox_max_socket_opens(mut self, count: u64) -> Self {
        self.policy().max_socket_opens = Some(count);
        self
    }

    pub fn sandbox_max_threads(mut self, count: u64) -> Self {
        self.policy().max_threads = Some(count);
        self
    }

    pub fn sandbox_max_native_calls(mut self, count: u64) -> Self {
        self.policy().max_native_calls = Some(count);
        self
    }

    pub fn allow_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.policy().allow_roots.push(root.into());
        self
    }

    pub fn allow_host(mut self, host: impl Into<String>) -> Self {
        self.policy().allow_hosts.push(host.into());
        self
    }

    pub fn allow_env(mut self, name: impl Into<String>) -> Self {
        self.policy().allow_env.push(name.into());
        self
    }

    pub fn allow_native(mut self, identity: impl Into<String>) -> Self {
        self.policy().allow_native.push(identity.into());
        self
    }

    pub fn build(self) -> Box<Vm> {
        let mut vm = Box::new(Vm::new());
        for dex in self.dex_files {
            vm.add_dex(dex);
        }
        for (name, value) in self.properties {
            vm.properties.insert(name, value);
        }
        if let Some(bytes) = self.max_heap_bytes {
            vm.max_heap_bytes = bytes;
        }
        if let Some(depth) = self.max_stack_depth {
            vm.max_stack_depth = depth;
        }
        if self.capture_stdout {
            vm.stdout_buffer = Some(String::new());
        }
        match self.sandbox {
            Some(mut policy) => {
                if policy.fuel.is_none() {
                    policy.fuel = self.execution_budget;
                }
                vm.set_sandbox(Some(policy));
            }
            None => vm.set_execution_budget(self.execution_budget),
        }
        vm
    }
}

fn descriptor(class: &str) -> String {
    if class.starts_with('L') && class.ends_with(';') {
        class.to_string()
    } else {
        format!("L{};", class.replace('.', "/"))
    }
}

fn guest_error(message: String) -> ExecuteError {
    ExecuteError::Guest(VmError::from(message))
}

impl Vm {
    pub fn builder() -> VmBuilder {
        VmBuilder::new()
    }

    /// Guest stdout captured by `VmBuilder::capture_stdout`, taken
    /// out so the next run starts empty. `None` when not capturing.
    pub fn take_captured_stdout(&mut self) -> Option<String> {
        self.stdout_buffer.as_mut().map(std::mem::take)
    }

    fn find_static(&self, class: &str, method: &str, signature: &str) -> Result<(Arc<DexFile>, String, ProtoId, Arc<CodeItem>), ExecuteError> {
        let desc = descriptor(class);
        let mut class_seen = false;
        for dex in &self.dex_files {
            let Some(def) = dex.find_class(&desc) else { continue };
            class_seen = true;
            for encoded in def.direct_methods.iter().chain(&def.virtual_methods) {
                let Some((_, name, proto)) = dex.get_method(encoded.method_idx) else { continue };
                if name != method || proto.signature != signature {
                    continue;
                }
                if encoded.access_flags & ACC_STATIC == 0 {
                    return Err(guest_error(format!("java.lang.IncompatibleClassChangeError: {desc}.{method}{signature} is not static")));
                }
                let Some(code) = &encoded.code else {
                    return Err(guest_error(format!("java.lang.AbstractMethodError: {desc}.{method}{signature} has no code")));
                };
                return Ok((Arc::clone(dex), desc, proto.clone(), Arc::clone(code)));
            }
        }
        if class_seen {
            Err(guest_error(format!("java.lang.NoSuchMethodError: {desc}.{method}{signature}")))
        } else {
            Err(guest_error(format!("java.lang.ClassNotFoundException: {desc}")))
        }
    }

    fn return_value(&self, identity: &str, desc: &str, raw: u64) -> Result<Value, CallStaticError> {
        Ok(match desc {
            "V" => Value::Void,
            "Z" => Value::Boolean(raw as u32 != 0),
            "B" => Value::Byte(raw as u8 as i8),
            "C" => Value::Char(raw as u16),
            "S" => Value::Short(raw as u16 as i16),
            "I" => Value::Int(raw as u32 as i32),
            "J" => Value::Long(raw as i64),
            "F" => Value::Float(f32::from_bits(raw as u32)),
            "D" => Value::Double(f64::from_bits(raw)),
            STRING_DESC if raw == 0 => Value::Null,
            STRING_DESC => match self.heap.get(raw as u32) {
                Some(DalvikObject::String(value)) => Value::String(value.clone()),
                _ => return Err(value_error(format!("Value conversion failed for {identity}: return expects {STRING_DESC}, got a non-String guest object"))),
            },
            _ => return Err(value_error(format!("Value conversion failed for {identity}: return type {desc} is not supported by Value"))),
        })
    }

    /// Call one static guest method by exact descriptor signature,
    /// e.g. `call_static("com.example.Main", "add", "(II)I",
    /// &[Value::Int(19), Value::Int(23)])`. Arguments and the
    /// return convert through the narrow [`Value`] type:
    /// primitives, `String`, `Null`, and `Void`. `Null` fits any
    /// reference or array argument; no other guest object or array
    /// crosses, and no heap id is exposed. Conversion is exact,
    /// with no widening: a mismatch, wrong argument count, or an
    /// unsupported return type fails by name as
    /// `CallStaticError::Value` before class initialization,
    /// argument allocation, or guest execution. The class is then
    /// initialized exactly once. Guest failures and host traps
    /// return as `CallStaticError::Execute`; neither panics. First
    /// dex on the builder wins when several define the class.
    pub fn call_static(&mut self, class: &str, method: &str, signature: &str, args: &[Value]) -> Result<Value, CallStaticError> {
        let (dex, desc, proto, code) = self.find_static(class, method, signature)?;
        let identity = format!("{desc}.{method}{signature}");
        let Some((params, ret)) = split_signature(signature) else {
            return Err(value_error(format!("Value conversion failed for {identity}: malformed signature")));
        };
        if !supported_return(ret) {
            return Err(value_error(format!("Value conversion failed for {identity}: return type {ret} is not supported by Value")));
        }
        let (mut words, strings) = plan_args(&identity, &params, args)?;
        crate::interp::ensure_class_initialized(self, &desc)?;
        for (slot, text) in strings {
            words[slot] = self.heap.alloc_string(text);
        }
        let raw = crate::interp::execute_method(self, &dex, &desc, method, &proto, &code, &words)?;
        self.return_value(&identity, ret, raw)
    }

    /// Run `public static void main(String[])` on a dotted name or
    /// descriptor, with `args` as the guest `String[]`. Same error
    /// channels as `call_static`; a missing class or main is a
    /// named guest error, never a panic or silent success.
    pub fn run_main(&mut self, class: &str, args: &[&str]) -> Result<(), ExecuteError> {
        let (dex, desc, proto, code) = self.find_static(class, "main", MAIN_SIGNATURE)?;
        let arg_ids: Vec<u32> = args.iter().map(|value| self.heap.alloc_string(value)).collect();
        let args_array = self.heap.alloc(DalvikObject::Array {
            element_type: intern_class_name("Ljava/lang/String;"),
            data: ArrayData::Object(arg_ids),
        });
        crate::interp::ensure_class_initialized(self, &desc)?;
        crate::interp::execute_method(self, &dex, &desc, "main", &proto, &code, &[args_array])?;
        Ok(())
    }
}
