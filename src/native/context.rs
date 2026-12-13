use crate::vm::Vm;

use super::common;

pub struct NativeContext<'a, 'b> {
    pub vm: &'a mut Vm,
    pub class: &'b str,
    pub method: &'b str,
    pub shorty: &'b str,
    pub sig: Option<&'b str>,
    pub is_static: bool,
    pub args: &'b [u32],
    pub view_target: u32,
}

impl<'a, 'b> NativeContext<'a, 'b> {
    #[inline(always)]
    pub fn new(
        vm: &'a mut Vm,
        class: &'b str,
        method: &'b str,
        shorty: &'b str,
        sig: Option<&'b str>,
        is_static: bool,
        args: &'b [u32],
    ) -> Self {
        Self {
            vm,
            class: common::clean_class_name(class),
            method,
            shorty,
            sig,
            is_static,
            args,
            view_target: 0,
        }
    }

    #[inline]
    pub fn raw_this(&self) -> u32 {
        self.args.first().copied().unwrap_or(0)
    }

    #[inline]
    pub fn this(&self) -> u32 {
        if self.view_target != 0 {
            return self.view_target;
        }

        self.raw_this()
    }

    #[inline]
    pub fn arg(&self, idx: usize) -> u32 {
        self.args.get(idx).copied().unwrap_or(0)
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
