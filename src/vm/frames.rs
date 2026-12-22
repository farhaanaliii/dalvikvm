use super::*;
pub struct CallFrame<'a> {
    pub(crate) registers: crate::threading::RegSlice,
    pub(crate) pc: usize,
    pub(crate) class_name: &'a str,
    pub(crate) method_name: &'a str,
    pub(crate) proto: &'a ProtoId,
    pub(crate) code: &'a CodeItem,
}
impl<'a> CallFrame<'a> {
    #[inline(always)]
    pub fn new(
        class_name: &'a str,
        method_name: &'a str,
        proto: &'a ProtoId,
        code: &'a CodeItem,
        registers: crate::threading::RegSlice,
    ) -> Self {
        Self {
            registers,
            pc: 0,
            class_name,
            method_name,
            proto,
            code,
        }
    }
    pub fn class_name(&self) -> &'a str {
        self.class_name
    }
    pub fn method_name(&self) -> &'a str {
        self.method_name
    }

    pub fn pc(&self) -> usize {
        self.pc
    }

    // Register allocation is padded past the highest register operand in
    // the predecoded code, so operand registers are always in bounds.
    #[inline(always)]
    pub(crate) fn get_reg(&self, reg: impl Into<u32>) -> u32 {
        self.registers.get_reg(reg.into() as usize)
    }

    #[inline(always)]
    pub(crate) fn set_reg(&mut self, reg: impl Into<u32>, val: u32) {
        self.registers.set_reg(reg.into() as usize, val);
    }

    #[inline(always)]
    pub(crate) fn get_wide(&self, reg: impl Into<u32>) -> u64 {
self.registers.get_wide(reg.into() as usize)
    }

    #[inline(always)]
    pub(crate) fn set_wide(&mut self, reg: impl Into<u32>, val: u64) {
self.registers.set_wide(reg.into() as usize, val);
    }
}

#[derive(Debug, Clone, Default)]
pub struct VerboseFlags {
    pub class: bool,
}

#[derive(Clone, Copy)]
pub struct FrameInfo {
    pub(crate) class_ptr: *const u8,
    pub(crate) method_ptr: *const u8,
    pub(crate) debug_info_off: u32,
    pub(crate) class_len: u16,
    pub(crate) method_len: u16,
}

impl FrameInfo {
    #[inline(always)]
    pub(crate) fn new(class_name: &str, method_name: &str, debug_info_off: u32) -> Self {
        Self { class_ptr: class_name.as_ptr(), method_ptr: method_name.as_ptr(), debug_info_off, class_len: Self::name_len(class_name), method_len: Self::name_len(method_name) }
    }

    #[inline(always)]
    fn name_len(name: &str) -> u16 {
        if name.len() <= u16::MAX as usize {
            name.len() as u16
        } else {
            Self::truncated_name_len(name)
        }
    }

    #[cold]
    fn truncated_name_len(name: &str) -> u16 {
        let mut len = u16::MAX as usize;
        while !name.is_char_boundary(len) {
            len -= 1;
        }
        len as u16
    }

    #[inline(always)]
    pub fn class_name(&self) -> &str {
        // SAFETY: ptr/len were taken from a live &str truncated on a char boundary in FrameInfo::new, and the caller keeps the backing name alive for the whole activation.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.class_ptr, self.class_len as usize)) }
    }

    #[inline(always)]
    pub fn method_name(&self) -> &str {
        // SAFETY: ptr/len were taken from a live &str truncated on a char boundary in FrameInfo::new, and the caller keeps the backing name alive for the whole activation.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.method_ptr, self.method_len as usize)) }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SyncMethodEntry {
    pub(super) class_name: &'static str,
    pub(super) method_name: &'static str,
    pub(super) debug_info_off: u32,
    pub(super) kind: u8,
    pub(super) this_reg: u16,
    pub(super) class_object: ObjectId,
}

#[derive(Clone, Copy)]
pub struct CallStackFrame {
    pub(crate) info: *const FrameInfo,
    pub(crate) reg_ptr: usize,
    pub(crate) pc: u32,
    pub(crate) reg_len: u32,
    pub(crate) sync_monitor: u32,
}

const _: () = assert!(std::mem::size_of::<CallStackFrame>() == 32);

impl CallStackFrame {
    #[inline(always)]
    pub fn class_name(&self) -> &str {
        // SAFETY: info points to a FrameInfo owned by the executing method activation, which outlives this frame; its ptr/len were taken from a live &str truncated on a char boundary, and the backing name outlives the frame.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts((*self.info).class_ptr, (*self.info).class_len as usize)) }
    }

    #[inline(always)]
    pub fn method_name(&self) -> &str {
        // SAFETY: info points to a FrameInfo owned by the executing method activation, which outlives this frame; its ptr/len were taken from a live &str truncated on a char boundary, and the backing name outlives the frame.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts((*self.info).method_ptr, (*self.info).method_len as usize)) }
    }

    #[inline(always)]
    pub fn debug_info_off(&self) -> u32 {
        // SAFETY: info points to a FrameInfo owned by the executing method activation, which outlives this frame.
        unsafe { (*self.info).debug_info_off }
    }
}

#[derive(Clone, Debug)]
pub struct StackFrameInfo {
    pub class_name: String,
    pub method_name: String,
    pub pc: usize,
    pub debug_info_off: u32,
}
