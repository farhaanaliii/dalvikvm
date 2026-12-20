use crate::vm::Vm;

use super::common;

pub type NativeBodyFn = for<'a, 'b> fn(&'a mut Vm, &'b NativeIdentity<'b>, &'b [u32], u64) -> Result<Option<u64>, String>;

// Package bodies return this sentinel when no arm implements the
// identity; invocation then runs the shared fallthrough defaults.
// Exact registered bodies never return it.
pub const UNIMPLEMENTED: &str = "\0dalvikvm-unimplemented";

// Canonical declaring identity of a native method. A resolved
// target owns one identity and every invocation borrows it, so the
// hot path copies a pointer instead of the identity fields.
#[derive(Clone, Copy)]
pub struct NativeIdentity<'b> {
    pub class: &'b str,
    pub method: &'b str,
    pub shorty: &'b str,
    pub sig: Option<&'b str>,
    pub is_static: bool,
    pub declaring_class_id: u32,
    pub generation: u64,
}

impl<'b> NativeIdentity<'b> {
    pub fn new(class: &'b str, method: &'b str, shorty: &'b str, sig: Option<&'b str>, is_static: bool) -> Self {
        Self {
            class: common::clean_class_name(class),
            method,
            shorty,
            sig,
            is_static,
            declaring_class_id: 0,
            generation: 0,
        }
    }
}

// The one native invocation ABI. Registration resolves a canonical
// declaring class, method, signature and static-ness to one body;
// invocation carries that identity plus the receiver and argument
// words. Guest dispatch is validated against the method-reference
// signature before the body runs, so bodies may read fixed arg
// slots. Internal native-to-native and direct-call embedders pass
// sig: None and may omit trailing args; arg() then defaults a
// missing slot to 0 instead of panicking. Overload discrimination
// is sig-primary (sig_is / sig_has_param, exact descriptor tokens);
// shorty and args.len() are fallbacks for the sig-None path only,
// since shorty collapses reference types to L.
pub struct NativeCall<'a, 'b> {
    pub vm: &'a mut Vm,
    pub identity: &'b NativeIdentity<'b>,
    pub args: &'b [u32],
    // Packed per-call state: view target id in the low half, and
    // the no-dex-check proof bit above it. The proof means the body
    // may skip dex-receiver and wrapper checks. It is baked only
    // for: static exact bodies (no receiver), constructor exact
    // bodies whose receiver check is meaningless, exact-instance
    // bodies with a pinned receiver of exactly the declaring
    // class, and receiver-dispatch bodies resolved that way. It
    // is never derived from a concrete native receiver alone: a
    // dex subclass can still override. Object.<init> carries no
    // exact-receiver claim, and getClass keeps its null check and
    // runtime-class read regardless of proof.
    pub state: u64,
}

impl<'a, 'b> std::ops::Deref for NativeCall<'a, 'b> {
    type Target = NativeIdentity<'b>;

    #[inline(always)]
    fn deref(&self) -> &NativeIdentity<'b> {
        self.identity
    }
}

impl<'a, 'b> NativeCall<'a, 'b> {
    #[inline(always)]
    pub fn new(vm: &'a mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32]) -> Self {
        Self {
            vm,
            identity,
            args,
            state: 0,
        }
    }

    #[inline(always)]
    pub fn with_state(vm: &'a mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Self {
        Self {
            vm,
            identity,
            args,
            state,
        }
    }

    #[inline(always)]
    pub fn class_name(&self) -> &'b str {
        self.identity.class
    }

    #[inline(always)]
    pub fn no_dex_check(&self) -> bool {
        self.state >> 32 & 1 != 0
    }

    #[inline(always)]
    pub fn set_no_dex_check(&mut self, exact: bool) {
        if exact {
            self.state |= 1 << 32;
        }
    }

    #[inline(always)]
    pub fn set_view_target(&mut self, target: u32) {
        self.state = (self.state & !0xffff_ffff) | target as u64;
    }

    #[inline]
    pub fn raw_this(&self) -> u32 {
        self.args.first().copied().unwrap_or(0)
    }

    #[inline]
    pub fn with_args<'c>(&'c mut self, args: &'c [u32]) -> NativeCall<'c, 'c> {
        NativeCall {
            vm: &mut *self.vm,
            identity: self.identity,
            args,
            state: self.state,
        }
    }

    pub fn this(&self) -> u32 {
        let view_target = self.state as u32;
        if view_target != 0 {
            return view_target;
        }

        self.raw_this()
    }

    #[inline]
    pub fn arg(&self, idx: usize) -> u32 {
        self.args.get(idx).copied().unwrap_or(0)
    }

    #[inline]
    pub fn rest_args(&self, from: usize) -> &'b [u32] {
        self.args.get(from..).unwrap_or(&[])
    }

    #[inline]
    pub fn sig_is(&self, sigs: &[&str]) -> bool {
        self.sig.map_or(false, |sig| sigs.contains(&sig))
    }

    // True when a parameter descriptor exactly equals desc. Unlike a
    // substring search this cannot match the return type, an array of
    // desc, or a longer class name containing desc.
    pub fn sig_has_param(&self, desc: &str) -> bool {
        let Some(sig) = self.sig else {
            return false;
        };
        let Some(params) = sig.strip_prefix('(').and_then(|rest| rest.split(')').next()) else {
            return false;
        };

        let bytes = params.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let start = i;
            while i < bytes.len() && bytes[i] == b'[' {
                i += 1;
            }

            if i < bytes.len() && bytes[i] == b'L' {
                while i < bytes.len() && bytes[i] != b';' {
                    i += 1;
                }
                i += 1;
            } else {
                i += 1;
            }

            if &params[start..i.min(params.len())] == desc {
                return true;
            }
        }

        false
    }

    #[inline]
    pub fn arg_i32(&self, idx: usize) -> i32 {
        self.arg(idx) as i32
    }

    #[inline]
    pub fn arg_u64(&self, idx: usize) -> u64 {
        let low = self.arg(idx) as u64;
        let high = self.arg(idx + 1) as u64;

        low | (high << 32)
    }

    #[inline]
    pub fn string_arg(&self, idx: usize) -> String {
        common::string_arg(self.vm, self.arg(idx))
    }

    #[inline]
    pub fn ok_void(&self) -> Result<Option<u64>, String> {
        Ok(None)
    }

    #[inline]
    pub fn ok_val(&self, val: u64) -> Result<Option<u64>, String> {
        Ok(Some(val))
    }

    #[inline]
    pub fn ok_bool(&self, b: bool) -> Result<Option<u64>, String> {
        Ok(Some(if b { 1 } else { 0 }))
    }

    #[inline]
    pub fn ok_string(&mut self, s: &str) -> Result<Option<u64>, String> {
        let id = self.vm.heap.alloc_string(s);
        Ok(Some(id as u64))
    }
}
