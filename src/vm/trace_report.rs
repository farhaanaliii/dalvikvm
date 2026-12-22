use super::*;
impl Vm {
    pub fn record_exception_trace(&mut self, ex_id: ObjectId) {
        if !self.exception_traces.contains_key(&ex_id) {
            let mut frames: Vec<StackFrameInfo> = self.call_stack.iter().map(|f| StackFrameInfo {
                class_name: f.class_name().to_string(),
                method_name: f.method_name().to_string(),
                pc: f.pc as usize,
                debug_info_off: f.debug_info_off(),
            }).collect();
            while let Some(top) = frames.last() {
                if top.method_name == "<init>" {
                    frames.pop();
                } else {
                    break;
                }
            }
            if frames.is_empty() {
                frames = self.call_stack.iter().map(|f| StackFrameInfo {
                    class_name: f.class_name().to_string(),
                    method_name: f.method_name().to_string(),
                    pc: f.pc as usize,
                    debug_info_off: f.debug_info_off(),
                }).collect();
            }
            self.exception_traces.insert(ex_id, frames);
        }
    }
    pub fn resolve_location(&self, class_name: &str, debug_info_off: u32, pc: usize) -> (String, Option<u32>) {
        let clean_cls = clean_class_name(class_name).replace('/', ".");
        for dex in &self.dex_files {
            if let Some(src) = dex.get_source_file(class_name) {
                let line = if debug_info_off != 0 {
                    dex.get_line_number(debug_info_off, pc)
                } else {
                    None
                };
                return (src.to_string(), line);
            }
        }

        let simple_name = clean_cls.rsplit('.').next().unwrap_or(&clean_cls);
        let default_source = format!("{}.java", simple_name.split('$').next().unwrap_or(simple_name));
        (default_source, None)
    }

    pub fn resolve_frame_location(&self, frame: &StackFrameInfo) -> (String, Option<u32>) {
        self.resolve_location(&frame.class_name, frame.debug_info_off, frame.pc)
    }

    pub fn format_frame_info(&self, class_name: &str, method_name: &str, debug_info_off: u32, pc: usize) -> String {
        let clean_cls = clean_class_name(class_name).replace('/', ".");
        let (source_file, line_num) = self.resolve_location(class_name, debug_info_off, pc);
        let loc = match line_num {
            Some(line) => format!("{}:{}", source_file, line),
            None if !source_file.is_empty() => source_file,
            None => "Unknown Source".to_string(),
        };

        format!("\tat {}.{}({}) [pc {}]\n", clean_cls, method_name, loc, pc)
    }

    pub fn format_frame(&self, frame: &StackFrameInfo) -> String {
        self.format_frame_info(&frame.class_name, &frame.method_name, frame.debug_info_off, frame.pc)
    }

    pub fn format_call_frame(&self, frame: &CallStackFrame) -> String {
        self.format_frame_info(frame.class_name(), frame.method_name(), frame.debug_info_off(), frame.pc as usize)
    }

    pub fn format_stack_trace(&self) -> String {
        let mut s = String::new();
        for frame in self.call_stack.iter().rev() {
            s.push_str(&self.format_call_frame(frame));
        }
        s
    }

    pub fn format_exception(&self, ex_id: ObjectId) -> String {
        let mut out = String::new();
        let mut curr_id = ex_id;
        let mut depth = 0;
        let mut visited = std::collections::HashSet::new();
        while curr_id != 0 && depth < 20 && visited.insert(curr_id) {
            if let Some(DalvikObject::Instance { class_name, fields }) = self.heap.get(curr_id) {
                let clean_cls = clean_class_name(class_name).replace('/', ".");
                let msg = fields.get(FIELD_DETAIL_MESSAGE)
                    .or_else(|| fields.get("message"))
                    .and_then(|&mid| self.heap.get_string(mid))
                    .unwrap_or("");

                let prefix = if depth == 0 { "" } else { "Caused by: " };
                if msg.is_empty() {
                    out.push_str(&format!("{}{}\n", prefix, clean_cls));
                } else {
                    out.push_str(&format!("{}{}: {}\n", prefix, clean_cls, msg));
                }

                if let Some(frames) = self.exception_traces.get(&curr_id) {
                    for frame in frames.iter().rev() {
                        out.push_str(&self.format_frame(frame));
                    }
                } else if depth == 0 {
                    out.push_str(&self.format_stack_trace());
                }

                let next_id = fields.get("cause")
                    .or_else(|| fields.get("exception"))
                    .or_else(|| fields.get(FIELD_TARGET))
                    .copied()
                    .unwrap_or(0);
                curr_id = if next_id == curr_id { 0 } else { next_id };
                depth += 1;
            } else {
                break;
            }
        }

        if out.is_empty() {
            out = self.format_stack_trace();
        }
        out
    }

    pub fn report_unimplemented_native(
        &mut self,
        class_name: &str,
        method_name: &str,
        sig: Option<&str>,
        shorty: &str,
    ) {
        let clean_cls = clean_class_name(class_name).replace('/', ".");
        let sig_str = sig.unwrap_or(shorty);
        let key = format!("{}.{}{}", clean_cls, method_name, sig_str);
        let entry = self.unimplemented_natives.entry(key).or_insert_with(|| {
            UnimplementedNativeInfo {
                class_name: clean_cls.clone(),
                method_name: method_name.to_string(),
                signature: sig_str.to_string(),
                count: 0,
            }
        });

        entry.count += 1;

        if entry.count == 1 && self.report_unimplemented {
            eprintln!("[unimplemented-native] {}.{}{}", clean_cls, method_name, sig_str);
            let trace = self.format_stack_trace();
            if !trace.is_empty() {
                eprint!("{}", trace);
            }
        }
    }

    pub fn print_unimplemented_natives_summary(&self) {
        if self.report_unimplemented && !self.unimplemented_natives.is_empty() {
            eprintln!("--- dalvikvm unimplemented native methods summary ---");
            let mut list: Vec<_> = self.unimplemented_natives.values().collect();
            list.sort_by_key(|e| std::cmp::Reverse(e.count));
            for e in list {
                eprintln!("{:6}x {}.{}{}", e.count, e.class_name, e.method_name, e.signature);
            }
            eprintln!("--- end unimplemented native methods summary ---");
        }
    }

    pub fn print_profile(&self) {
        if !self.profiling {
            return;
        }

        eprintln!("============================================================");
        eprintln!("DALVIKVM RUNTIME PROFILE");
        eprintln!("============================================================");
        eprintln!("  Total Instructions:   {}", self.profiler.instruction_count);
        eprintln!("  Method Invocations:   {}", self.profiler.method_invocations);

        let pct = if self.profiler.method_invocations > 0 {
            (self.profiler.inline_cache_hits as f64 / self.profiler.method_invocations as f64) * 100.0
        } else { 0.0 };
        eprintln!("    Inline Cache Hits:   {} ({:.1}%)", self.profiler.inline_cache_hits, pct);
        eprintln!("    Inline Cache Misses: {}", self.profiler.inline_cache_misses);
        eprintln!("    Dex Calls:           {}", self.profiler.dex_invocations);
        eprintln!("    Tiny Inline Hits:    {}", self.profiler.tiny_inline_hits);
        eprintln!("    Tiny Invokes:        {} in {} executions", self.profiler.tiny_invokes, self.profiler.tiny_invoke_executions);

        let tiny_reject_labels = ["tries", "registers>64", "len33-48 supported", "len49-64 supported", "len65+ supported", "unused5", "len<=32 div/rem", "len<=32 new", "unused8", "len<=32 monitor/throw", "len<=32 switch/fill", "len<=32 other opcode", "len<=32 mixed opcodes", "len33-64 unsupported", "branch/end shape", "iput slot unresolved", "other", "len65+ unsupported", "unused18", "unused19"];
        for (label, count) in tiny_reject_labels.iter().zip(self.profiler.tiny_reject.iter()) {
            if *count > 0 {
                eprintln!("    Tiny Reject {:24}: {}", label, count);
            }
        }
        eprintln!("    Native Calls:        {}", self.profiler.native_invocations);
        eprintln!("      Native Target:     {}", self.profiler.native_target_invocations);
        eprintln!("      Native Fallthrough:{}", self.profiler.native_fallthroughs);
        eprintln!("      Native Setup ns:     {} over {} timed calls", self.profiler.native_setup_ns, self.profiler.native_timed_calls);
        eprintln!("      Native Body ns:      {}", self.profiler.native_body_ns);
        eprintln!("    Callback Calls:      {}", self.profiler.callback_invocations);
        eprintln!("      Callback Native:   {}", self.profiler.callback_native_calls);
        eprintln!("      Callback Dex:      {}", self.profiler.callback_dex_calls);
        eprintln!("    resolve_method Calls:{}", self.profiler.resolve_method_calls);
        let diag_labels = ["objects_equal", "object_hash", "key_hash", "key_equals", "key_compare", "ensure_rehash_elems", "view_rebuild_elems", "set_contains", "map_get", "coll_find_fallback", "dex_map_entries", "gc_collections", "hash_cache_hit", "hash_cache_miss", "coll_hash_calls", "object_hash_top", "hash_miss_list", "hash_miss_set", "hash_miss_map", "hash_miss_elems"];
        let diag_values: [u64; 20] = DIAG_COUNTERS.with(|c| std::array::from_fn(|i| c[i].get()));
        for (label, value) in diag_labels.iter().zip(diag_values.iter()) {
            eprintln!("    diag {:24}: {}", label, value);
        }
        eprintln!("    Class Init Checks:   {}", self.profiler.class_init_checks);
        eprintln!("  Top Opcodes:");

        let mut sorted_ops: Vec<(usize, u64)> = self.profiler.opcode_counts.iter().copied().enumerate().filter(|(_, c)| *c > 0).collect();
        sorted_ops.sort_by_key(|a| std::cmp::Reverse(a.1));
        for (op_byte, count) in sorted_ops.iter().take(15) {
            let op_name = crate::opcode::Opcode::from_u8(*op_byte as u8).map(|o| format!("{:?}", o)).unwrap_or_else(|| format!("0x{:02x}", op_byte));
            let pct = (*count as f64 / self.profiler.instruction_count.max(1) as f64) * 100.0;
            eprintln!("    {:20}: {:10} ({:4.1}%)", op_name, count, pct);
        }
        if !self.profiler.native_counts.is_empty() {
            eprintln!("  Top Native Methods:");
            let mut sorted_natives: Vec<(&(String, String), &u64)> = self.profiler.native_counts.iter().collect();
            sorted_natives.sort_by(|a, b| b.1.cmp(a.1));
            for ((cls, meth), count) in sorted_natives.iter().take(25) {
                let pct = (**count as f64 / self.profiler.native_invocations.max(1) as f64) * 100.0;
                eprintln!("    {:45}.{:20}: {:8} ({:4.1}%)", cls, meth, count, pct);
            }
        }

        eprintln!("============================================================");
    }
}
