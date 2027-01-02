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

    /// Read a guest `String` heap object back as Rust text.
    pub fn string_value(&self, object_id: u32) -> Option<String> {
        match self.heap.get(object_id) {
            Some(DalvikObject::String(value)) => Some(value.clone()),
            _ => None,
        }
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

    /// Call one static guest method by exact descriptor signature,
    /// e.g. `call_static("com.example.Main", "add", "(II)I", &[19, 23])`.
    /// Arguments are register words in declaration order; wide
    /// values take two words, low first, object references are heap
    /// ids with 0 as null. The class is initialized first, exactly
    /// once. Guest failures return `ExecuteError::Guest`, host
    /// traps `ExecuteError::Trap`; neither panics. First dex on the
    /// builder wins when several define the class.
    pub fn call_static(&mut self, class: &str, method: &str, signature: &str, args: &[u32]) -> Result<u64, ExecuteError> {
        let (dex, desc, proto, code) = self.find_static(class, method, signature)?;
        crate::interp::ensure_class_initialized(self, &desc)?;
        crate::interp::execute_method(self, &dex, &desc, method, &proto, &code, args)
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
