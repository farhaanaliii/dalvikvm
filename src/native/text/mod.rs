use crate::vm::{ArrayData, DalvikObject};
use super::common::format_arg;
use super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/text/MessageFormat", "<init>") => Some(Ok(None)),
        ("java/text/MessageFormat", "applyPattern") => Some(Ok(None)),
        ("java/text/MessageFormat", "format") => {
            let pattern_id = ctx.arg(0);
            let args_arr_id = ctx.arg(1);
            let mut pattern = ctx.vm.heap.get_string(pattern_id).unwrap_or("").to_string();
            if let Some(DalvikObject::Array {
                data: ArrayData::Object(obj_ids),
                ..
            }) = ctx.vm.heap.get(args_arr_id)
            {
                let ids = obj_ids.clone();
                for (idx, &obj_id) in ids.iter().enumerate() {
                    let placeholder = format!("{{{}}}", idx);
                    let rep = if obj_id == 0 {
                        "null".to_string()
                    } else if let Some(s) = ctx.vm.heap.get_string(obj_id) {
                        s.to_string()
                    } else {
                        format_arg(ctx.vm, "LL", &[obj_id])
                    };
                    pattern = pattern.replace(&placeholder, &rep);
                }
            }
            let id = ctx.vm.heap.alloc_string(&pattern);
            Some(Ok(Some(id as u64)))
        }
        _ => None,
    }
}
