use super::*;
impl Vm {
    pub fn effective_max_heap_bytes(&self) -> usize {
        if self.max_heap_bytes == 0 {
            DEFAULT_MAX_HEAP_BYTES
        } else {
            self.max_heap_bytes
        }
    }
    pub(super) fn sync_heap_limit(&mut self) {
        self.heap.max_bytes = self.effective_max_heap_bytes();
    }
    pub(super) fn raise_pending_oom(&mut self) {
        if self.pending_oom {
            return;
        }
        self.pending_oom = true;
        let saved_max = self.heap.max_bytes;
        self.heap.max_bytes = usize::MAX / 2;
        let msg_id = self.heap.alloc_string("Java heap space");
        let mut fields = InternalMap::default();
        fields.insert(FIELD_DETAIL_MESSAGE.to_string(), msg_id);
        let ex_id = self.heap.alloc(DalvikObject::Instance {
            class_name: intern_class_name("Ljava/lang/OutOfMemoryError;"),
            fields: fields.into(),
        });
        self.heap.max_bytes = saved_max;
        self.caught_exception = Some(ex_id);
        self.record_exception_trace(ex_id);
    }
    pub fn check_heap_limit(&mut self) -> Result<(), String> {
        self.sync_heap_limit();
        if self.gc_suppress == 0 {
            self.collect_garbage();
        }

        let limit = self.effective_max_heap_bytes();
        if self.heap.post_gc_bytes > limit {
            if self.sandbox.as_ref().is_some_and(|state| state.policy.heap_bytes.is_some()) {
                let used = self.heap.post_gc_bytes;
                self.sandbox_trap(crate::vm::SandboxTrapKind::Heap, format!("heap quota exceeded: {} bytes live over a limit of {}", used, limit));
            }
            self.raise_pending_oom();
            return Err(format!("java.lang.OutOfMemoryError: Java heap space ({} bytes live, limit {} bytes)", self.heap.post_gc_bytes, limit));
        }

        self.pending_oom = false;
        self.heap.oom_pending = false;
        Ok(())
    }

    // Opt-in execution budget for embedders running untrusted dex.
    // None (the default) is unlimited and preserves existing
    // behavior exactly. With a limit, every interpreter checkpoint
    // (each 1024 backward branches or invokes) charges
    // BUDGET_CHECKPOINT_STEPS steps; exceeding the limit aborts the
    // running guest execution by panicking with
    // ExecutionBudgetExceeded, which also stops a tight infinite
    // loop that never allocates or calls out. The budget is shared
    // across guest threads of this Vm: whichever thread crosses it
    // is the one aborted. Blocking natives (socket/file I/O, monitor
    // waits) are not interrupted; the abort lands at the next
    // checkpoint after they return. Setting a budget resets the
    // step counter.
    pub fn profiler(&self) -> &VmProfiler {
        &self.profiler
    }

    pub fn is_class_initialized(&self, class_name: &str) -> bool {
        self.initialized_classes.contains(class_name)
    }

    pub fn exception_trace(&self, ex_id: ObjectId) -> Option<&[StackFrameInfo]> {
        self.exception_traces.get(&ex_id).map(Vec::as_slice)
    }

    pub fn set_execution_budget(&mut self, budget: Option<u64>) {
        self.execution_budget = budget;
        self.budget_steps = 0;
        self.budget_exceeded = false;
    }

    pub fn budget_steps_used(&self) -> u64 {
        self.budget_steps
    }

    pub fn budget_exceeded(&self) -> bool {
        self.budget_exceeded
    }

    pub fn weak_ref_count(&self) -> usize {
        self.weak_refs.len()
    }

    // Call on the executing thread after catching an
    // ExecutionBudgetExceeded panic, before reusing or dropping the
    // Vm. The unwind skipped the interpreter's frame pop and GIL
    // release; this clears the stale frames and execution state and
    // releases the GIL so other threads and Vms are not wedged.
    pub fn reset_after_budget_abort(&mut self) {
        self.call_stack.clear();
        self.caught_exception = None;
        self.gc_suppress = 0;
        self.budget_steps = 0;
        self.budget_exceeded = false;
        exec_reset();
        crate::threading::release_all();
    }

    pub fn is_shutdown(&self) -> bool {
        self.shutdown_flag.load(std::sync::atomic::Ordering::Relaxed)
    }

    // End this Vm lifecycle: stop executor pools, wake blocked guest
    // threads, abort busy guest threads at the next interpreter
    // checkpoint with the VmShutdown trap, and join every guest
    // thread spawned against this Vm, daemon included. Idempotent
    // and terminal: after shutdown, execute_method returns the
    // VmShutdown trap as a typed Err and new guest threads fail by
    // name. Call it from the owning host thread while it is not
    // executing guest code (after reset_after_budget_abort if a
    // trap returned here).
    // Dropping the Vm runs shutdown, so embedders no longer join by
    // hand; a guest thread blocked in a host native call (socket or
    // file I/O) is joined only after that call returns, exactly as
    // with the budget and sandbox traps. Keep the Vm at a stable
    // address (Box it) once guest threads have started: they hold
    // its address, so moving it while they live is still invalid.
    pub fn shutdown(&self) {
        self.shutdown_flag.store(true, std::sync::atomic::Ordering::Relaxed);
        for pool in self.executor_pools.values() {
            let mut inner = pool.inner.lock().unwrap();
            inner.shutdown = true;
            inner.queue.clear();
            drop(inner);
            pool.ready.notify_all();
        }
        for blocker in self.thread_blockers.values() {
            blocker.wake_interrupted();
        }
        for queue in self.wait_sets.values() {
            for blocker in queue {
                blocker.wake_interrupted();
            }
        }
        // A trap that unwound on this thread without
        // reset_after_budget_abort leaves the GIL held here; guest
        // threads queued for it could never reach a checkpoint.
        crate::threading::release_all();
        crate::threading::join_threads_for_vm(self as *const Vm as usize);
    }

    pub(super) fn budget_checkpoint(&mut self) {
        if self.is_shutdown() {
            self.call_stack.clear();
            self.release_monitors();
            self.release_reentrant_locks();
            self.gc_suppress = 0;
            std::panic::panic_any(VmShutdown);
        }
        if self.sandbox_checkpoint() {
            return;
        }

        let Some(limit) = self.execution_budget else {
            return;
        };

        self.budget_steps = self.budget_steps.saturating_add(BUDGET_CHECKPOINT_STEPS);
        if self.budget_steps <= limit {
            return;
        }

        // Clear state the unwind would otherwise leave dangling:
        // call-stack frames point into register arenas of frames
        // that are about to unwind, and monitors held by this
        // thread would never be released.
        self.budget_exceeded = true;
        if self.profiling {
            eprintln!("budget abort stack (top last):");
            for frame in self.call_stack.iter().rev().take(25) {
                // SAFETY: info points to a FrameInfo owned by the executing method activation, which outlives this call-stack frame.
                let info = unsafe { &*frame.info };
                eprintln!("  {}.{} pc={}", info.class_name(), info.method_name(), frame.pc);
            }
        }
        self.call_stack.clear();
        self.release_monitors();
        self.release_reentrant_locks();
        self.gc_suppress = 0;
        std::panic::panic_any(ExecutionBudgetExceeded { limit, steps: self.budget_steps });
    }

    // Native code that holds a guest object id in a Rust local across
    // a guest callback must pin it: the id is in no guest frame, and
    // the recent-allocation ring only covers a bounded window, so a
    // callback that allocates heavily can otherwise collect the very
    // iterator or entry the native loop is still using.
    pub(crate) fn pin_root(&mut self, id: ObjectId) {
        if id != 0 {
            self.pinned_roots.push(id);
        }
    }

    pub(crate) fn unpin_root(&mut self, id: ObjectId) {
        // Pins nest like a stack in native loops, so the common case
        // pops the top in O(1). Root order carries no meaning, so the
        // out-of-order fallback swap-removes instead of shifting.
        if self.pinned_roots.last() == Some(&id) {
            self.pinned_roots.pop();
        } else if let Some(pos) = self.pinned_roots.iter().rposition(|&pinned| pinned == id) {
            self.pinned_roots.swap_remove(pos);
        }
    }

    pub(crate) fn pin_checkpoint(&self) -> usize {
        self.pinned_roots.len()
    }

    pub(crate) fn unpin_to(&mut self, checkpoint: usize) {
        self.pinned_roots.truncate(checkpoint);
    }

    #[inline(always)]
    pub fn maybe_collect(&mut self) {
        self.budget_checkpoint();
        if self.gc_suppress == 0 {
            crate::threading::preempt_checkpoint();
        }
        self.sync_heap_limit();
        if self.gc_suppress > 0 {
            return;
        }

        let count_threshold = self.heap.post_gc_live.max(100_000);
        let byte_threshold = self.heap.post_gc_bytes.clamp(256 * 1024, 64 * 1024 * 1024).min(self.effective_max_heap_bytes() / 2).max(64 * 1024);
        let bytes_since_gc = self.heap.allocated_bytes.saturating_sub(self.heap.post_gc_bytes);
        if self.heap.allocs_since_gc < count_threshold && bytes_since_gc < byte_threshold && !self.heap.oom_pending {
            return;
        }

        self.collect_garbage();
        if self.heap.post_gc_bytes > self.effective_max_heap_bytes() {
            self.raise_pending_oom();
        } else {
            self.pending_oom = false;
            self.heap.oom_pending = false;
        }
    }


    pub fn collect_garbage(&mut self) {
        diag_inc(DIAG_GC_COLLECTIONS, 1);
        let n = self.heap.objects.len();
        let mut marked = std::mem::take(&mut self.gc_mark_buf);
        marked.clear();
        marked.resize(n, false);

        let mut weak_map_ids: Vec<ObjectId> = Vec::new();
        let mut stack: Vec<ObjectId> = std::mem::take(&mut self.gc_stack_buf);
        stack.clear();
        if stack.capacity() < self.heap.post_gc_live {
            stack.reserve(self.heap.post_gc_live - stack.capacity());
        }
        let soft_pressure = self.heap.allocated_bytes > self.effective_max_heap_bytes() * 3 / 4;
        macro_rules! push {
            ($id:expr, $stack:expr, $marked:expr) => {{
                let id = $id;
                if id != 0 && (id as usize) < n {
                    // SAFETY: id is bounds-checked against n, which is both marked.len() and heap.objects.len() for this collection.
                    unsafe {
                        if !*$marked.get_unchecked(id as usize) && self.heap.objects.get_unchecked(id as usize).is_some() {
                            *$marked.get_unchecked_mut(id as usize) = true;
                            $stack.push(id);
                        }
                    }
                }
            }};
        }

        for &id in &self.pinned_roots {
            push!(id, &mut stack, &mut marked);
        }
        for fields in self.static_fields.values() {
            for &v in fields.values() {
                push!(v as u32, &mut stack, &mut marked);
            }
        }
        for &v in &self.static_slots {
            push!(v as u32, &mut stack, &mut marked);
        }
        // Interned strings, class objects and the valueOf cache are
        // weak caches, not roots: an entry the program still holds is
        // reachable through that reference and marks normally, and an
        // entry nobody holds can collect and be recreated on demand
        // without breaking identity. Rooting them pinned every string
        // ever interned for the life of the VM; dead entries are
        // pruned in the sweep below. Baked const-string and
        // const-class ids in loaded dex tables are roots, like
        // literals of loaded classes in a real VM: the interpreter
        // reads those ids directly, so collecting one would hand a
        // later const-string a reused id for a different object.
        self.sync_dex_runtimes();
        for runtime in &self.dex_runtimes {
            for cell in runtime.interned_string_ids.iter().chain(runtime.class_object_ids.iter()) {
                push!(cell.load(std::sync::atomic::Ordering::Relaxed), &mut stack, &mut marked);
            }
        }
        for &id in self.heap.integer_cache.iter() {
            if id != 0 {
                push!(id, &mut stack, &mut marked);
            }
        }
        if self.heap.empty_iterator_id != 0 {
            push!(self.heap.empty_iterator_id, &mut stack, &mut marked);
        }

        for ids in self.enum_values.values() {
            for &id in ids {
                push!(id, &mut stack, &mut marked);
            }
        }

        for &id in self.monitors.keys() {
            push!(id, &mut stack, &mut marked);
        }
        for &id in self.monitor_waiters.keys() {
            push!(id, &mut stack, &mut marked);
        }
        for &id in self.wait_sets.keys() {
            push!(id, &mut stack, &mut marked);
        }
        // A locked or contended lock and a condition with waiters are
        // roots, with their owner and waiter threads. An unlocked,
        // uncontended lock is not rooted by its state entry, so
        // unreachable locks still collect and their entries drop in
        // the sweep retain below.
        for (&id, state) in &self.reentrant_locks {
            if state.owner_key != 0 || !state.waiters.is_empty() {
                push!(id, &mut stack, &mut marked);
            }

            push!(state.owner_thread, &mut stack, &mut marked);
            for &(_, thread) in &state.waiters {
                push!(thread, &mut stack, &mut marked);
            }
        }
        for (&id, state) in &self.condition_states {
            if !state.waiters.is_empty() {
                push!(id, &mut stack, &mut marked);
                push!(state.lock_id, &mut stack, &mut marked);
            }

            for waiter in &state.waiters {
                push!(waiter.thread, &mut stack, &mut marked);
            }
        }
        for &id in self.thread_blockers.keys() {
            push!(id, &mut stack, &mut marked);
        }
        for &id in self.park_permits.keys() {
            push!(id, &mut stack, &mut marked);
        }
        for (&id, pool) in &self.executor_pools {
            if pool.is_active() {
                push!(id, &mut stack, &mut marked);
            }
            for root in pool.root_ids() {
                push!(root, &mut stack, &mut marked);
            }
        }
        push!(crate::threading::current_thread(), &mut stack, &mut marked);
        // Only guest threads are roots this way. Matching any
        // instance with alive/started fields pinned unrelated
        // objects that happen to carry those field names. The scan
        // reads the dense receiver-word array and only touches the
        // object itself for exact Thread class ids.
        let thread_class_id = intern_class_id("Ljava/lang/Thread;");
        for (id, word) in self.heap.receiver_words.iter().enumerate().skip(1) {
            if *word as u32 != thread_class_id {
                continue;
            }

            if let Some(Some(DalvikObject::Instance { class_name, fields })) = self.heap.objects.get(id)
                && *class_name == "Ljava/lang/Thread;" && fields.get(FIELD_ALIVE).copied().unwrap_or(0) != 0 && fields.get("started").copied().unwrap_or(0) != 0 {
                push!(id as ObjectId, &mut stack, &mut marked);
            }
        }
        if let Some(id) = self.caught_exception {
            push!(id, &mut stack, &mut marked);
        }
        push!(self.return_val as u32, &mut stack, &mut marked);
        for frame in &self.call_stack {
            push!(frame.sync_monitor, &mut stack, &mut marked);
        }
        for state in self.exec_states.values() {
            if let Some(id) = state.caught_exception {
                push!(id, &mut stack, &mut marked);
            }
            push!(state.return_val as u32, &mut stack, &mut marked);
            for frame in &state.call_stack {
                push!(frame.sync_monitor, &mut stack, &mut marked);
            }
        }

        let recent_budget = (self.effective_max_heap_bytes() / 8).clamp(64 * 1024, 8 * 1024 * 1024);
        let mut recent_bytes = 0usize;
        for back in 1..=self.heap.recent.len() {
            let id = self.heap.recent[(self.heap.recent_idx + self.heap.recent.len() - back) % self.heap.recent.len()];
            if id == 0 || marked.get(id as usize).copied().unwrap_or(false) {
                continue;
            }

            let bytes = self.heap.get(id).map_or(0, approx_object_bytes);
            if recent_bytes + bytes > recent_budget && recent_bytes > 0 {
                continue;
            }

            recent_bytes += bytes;
            push!(id, &mut stack, &mut marked);
        }
        for frame in self.call_stack.iter().chain(self.exec_states.values().flat_map(|state| state.call_stack.iter())) {
            if frame.reg_len == 0 {
                continue;
            }

            // SAFETY: Frame reg_ptr/reg_len describe a live frame register allocation (arena chunk, boxed and never moved or freed, or a suspended thread's stack). GC runs under the GIL, so no thread mutates those registers concurrently.
            let regs = unsafe { std::slice::from_raw_parts(frame.reg_ptr as *const u32, frame.reg_len as usize) };
            for &id in regs {
                push!(id, &mut stack, &mut marked);
            }
        }

        loop {
        while let Some(id) = stack.pop() {
            if let Some(obj) = &self.heap.objects[id as usize] {
                match obj {
                    DalvikObject::Instance { fields, .. } => {
                        // SAFETY: id came off the mark stack, so it was bounds-checked against the heap arrays when pushed.
                        let flags = (unsafe { *self.heap.receiver_words.get_unchecked(id as usize) } >> 32) as u8;
                        let weak_referent = if flags & (WEAK_REF_FLAG | 32) != 0 || (soft_pressure && flags & SOFT_REF_FLAG != 0) {
                            fields.get("java/lang/ref/referent").copied().unwrap_or(0)
                        } else {
                            0
                        };

                        if weak_referent == 0 {
                            match &fields.extra {
                                ExtraFields::Empty => {}
                                ExtraFields::One(_, child) => push!(*child, &mut stack, &mut marked),
                                ExtraFields::Many(map) => {
                                    for &child in map.values() {
                                        push!(child, &mut stack, &mut marked);
                                    }
                                }
                            }
                        } else {
                            for (name, &child) in fields.iter() {
                                if name == "java/lang/ref/referent" {
                                    continue;
                                }

                                push!(child, &mut stack, &mut marked);
                            }
                        }

                        let referent_slot = if weak_referent != 0 {
                            fields.layout.as_ref().and_then(|layout| layout.name_slots.get("java/lang/ref/referent").copied()).map(|slot| slot as usize)
                        } else {
                            None
                        };
                        // Declared slots mark by reference mask when a
                        // layout is attached: primitive slots hold
                        // values, not ids. No layout means the native
                        // homes are unclassified, so stay conservative.
                        // Store paths verify opcode against field type
                        // at bake time, so a reference cannot hide in
                        // a primitive slot through guest code.
                        match fields.layout {
                            Some(layout) => {
                                for (word_idx, &word) in layout.ref_mask.iter().enumerate() {
                                    let mut bits = word;
                                    while bits != 0 {
                                        let slot = word_idx * 64 + bits.trailing_zeros() as usize;
                                        bits &= bits - 1;
                                        if Some(slot) == referent_slot {
                                            continue;
                                        }
                                        if let Some(child) = fields.declared.get_slot(slot) {
                                            push!(child, &mut stack, &mut marked);
                                        }
                                    }
                                }
                            }
                            None => {
                                for (slot, &child) in fields.declared.iter().enumerate() {
                                    if Some(slot) == referent_slot {
                                        continue;
                                    }
                                    push!(child, &mut stack, &mut marked);
                                }
                            }
                        }

                        if let Some(coll) = &fields.coll {
                            push!(coll.comparator, &mut stack, &mut marked);
                            for &child in &coll.elems {
                                push!(child, &mut stack, &mut marked);
                            }
                            if coll.weak_keys {
                                if coll.kind == CollKind::Map {
                                    weak_map_ids.push(id);
                                }
                            } else {
                                for &child in &coll.keys {
                                    push!(child, &mut stack, &mut marked);
                                }
                            }

                            for &child in &coll.vals {
                                push!(child, &mut stack, &mut marked);
                            }
                        }
                    }

                    DalvikObject::Array { data: ArrayData::Object(ids), .. } => {
                        for &child in ids {
                            push!(child, &mut stack, &mut marked);
                        }
                    }

                    DalvikObject::Native(NativeResource::Stream(data)) => {
                        data.mark_ids(&mut |child| push!(child, &mut stack, &mut marked));
                    }

                    _ => {}
                }
            }
        }

        let mut rescues: Vec<ObjectId> = Vec::new();
        let weak_refs = std::mem::take(&mut self.weak_refs);
        for ref_id in weak_refs {
            if !marked.get(ref_id as usize).copied().unwrap_or(false) {
                continue;
            }

            let (referent, queue, enqueued) = match self.heap.get(ref_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("java/lang/ref/referent").copied().unwrap_or(0),
                    fields.get("java/lang/ref/queue").copied().unwrap_or(0),
                    fields.get("java/lang/ref/enqueued").copied().unwrap_or(0),
                ),
                _ => (0, 0, 0),
            };

            if referent == 0 {
                // Cleared already, by guest code or an earlier
                // collection. Nothing left to watch; drop the
                // registration instead of retaining it forever.
                continue;
            }
            if marked.get(referent as usize).copied().unwrap_or(false) {
                self.weak_refs.push(ref_id);
                continue;
            }
            let is_phantom = self.heap.has_object_flag(ref_id, 32);
            let is_soft = self.heap.has_object_flag(ref_id, 16);
            if is_soft && !soft_pressure {
                rescues.push(referent);
                self.weak_refs.push(ref_id);
                continue;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(ref_id) {
                if !is_phantom {
                    fields.insert("java/lang/ref/referent".to_string(), 0);
                }
                if queue != 0 && enqueued == 0 {
                    fields.insert("java/lang/ref/enqueued".to_string(), 1);
                }
            }

            if queue != 0 && enqueued == 0 && marked.get(queue as usize).copied().unwrap_or(false)
                && let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(queue) {
                let count = fields.get("java/lang/ref/queue_count").copied().unwrap_or(0);
                fields.insert(format!("java/lang/ref/queue_{}", count), ref_id);
                fields.insert("java/lang/ref/queue_count".to_string(), count + 1);
            }
            if is_phantom {
                rescues.push(referent);
            }
        }
        if rescues.is_empty() {
            break;
        }
        for referent in rescues {
            if referent != 0 && (referent as usize) < n && !marked[referent as usize] && self.heap.objects[referent as usize].is_some() {
                marked[referent as usize] = true;
                stack.push(referent);
            }
        }
        }

        for id in weak_map_ids {
            if let Some(DalvikObject::Instance { fields, .. }) = &mut self.heap.objects[id as usize]
                && let Some(coll) = &mut fields.coll {
                let old_keys_len = coll.keys.len();
                let old_hash_len = coll.entry_hashes.len();
                let hashes_known = coll.hashes_dirty || old_hash_len == old_keys_len;
                let mut write = 0usize;
                let mut hash_write = 0usize;
                for read in 0..coll.keys.len() {
                    let key = coll.keys[read];
                    if key == 0 || marked.get(key as usize).copied().unwrap_or(false) {
                        coll.keys[write] = key;
                        coll.vals[write] = coll.vals[read];
                        if read < old_hash_len {
                            coll.entry_hashes[write] = coll.entry_hashes[read];
                            hash_write += 1;
                        }
                        write += 1;
                    }
                }

                if write != old_keys_len {
                    coll.bump_version();
                    coll.keys.truncate(write);
                    coll.vals.truncate(write);
                    if hashes_known {
                        coll.entry_hashes.truncate(hash_write);
                        coll.hashes_dirty = hash_write < write;
                    } else {
                        coll.entry_hashes.clear();
                        coll.hashes_dirty = false;
                    }
                    coll.rebuild_buckets();
                }
            }
        }

        let mut live = 0usize;
        let mut dead = 0usize;
        let mut live_bytes = 0usize;
        for (id, &is_marked) in marked.iter().enumerate().take(n).skip(1) {
            if self.heap.objects[id].is_some() {
                if is_marked {
                    live += 1;
                    live_bytes += approx_object_bytes(self.heap.objects[id].as_ref().unwrap());
                } else {
                    dead += 1;
                    self.heap.objects[id] = None;
                    self.heap.string_meta[id] = 0;
                    self.heap.free_list.push(id as u32);
                }
            }
        }

        self.heap.live_count = live;
        self.heap.post_gc_live = live;
        self.heap.allocs_since_gc = 0;
        self.heap.allocated_bytes = live_bytes;
        self.heap.post_gc_bytes = live_bytes;
        if dead > 0 {
            self.interned_strings.retain(|_, id| marked.get(*id as usize).copied().unwrap_or(false));
            self.interned_overflow.retain(|_, id| marked.get(*id as usize).copied().unwrap_or(false));
            self.heap.class_objects.retain(|_, id| marked.get(*id as usize).copied().unwrap_or(false));
            self.heap.valueof_cache.retain(|_, id| marked.get(*id as usize).copied().unwrap_or(false));
            for id in &mut self.heap.class_object_by_id {
                if *id != 0 && !marked.get(*id as usize).copied().unwrap_or(false) {
                    *id = 0;
                }
            }
            self.exception_traces.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.open_files.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.monitors.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.monitor_waiters.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.wait_sets.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.reentrant_locks.retain(|id, state| marked.get(*id as usize).copied().unwrap_or(false) || state.owner_key != 0 || !state.waiters.is_empty());
            self.condition_states.retain(|id, state| marked.get(*id as usize).copied().unwrap_or(false) || !state.waiters.is_empty());
            self.thread_blockers.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.park_permits.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.executor_pools.retain(|id, pool| marked.get(*id as usize).copied().unwrap_or(false) || pool.is_active());
        }
        self.gc_mark_buf = marked;
        self.gc_stack_buf = stack;
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        self.shutdown();
    }
}
