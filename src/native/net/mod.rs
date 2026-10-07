use crate::vm::DalvikObject;
use super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/net/URI", "toString") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let sid = fields.get("string").copied().unwrap_or(0);
                return Some(Ok(Some(sid as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/net/URI", "getPath") => {
            let this_id = ctx.this();
            let path_str = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let sid = fields.get("string").copied().unwrap_or(0);
                ctx.vm
                    .heap
                    .get_string(sid)
                    .map(|s| s.strip_prefix("file://").unwrap_or(s).to_string())
            } else {
                None
            };
            if let Some(p) = path_str {
                let pid = ctx.vm.heap.alloc_string(&p);
                return Some(Ok(Some(pid as u64)));
            }
            Some(Ok(Some(0)))
        }
        _ => None,
    }
}
