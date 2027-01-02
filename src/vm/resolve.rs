use super::*;
impl Vm {
    // dex_runtimes stays parallel to dex_files. add_dex is the
    // contract, but dex_files is public and tests push directly,
    // so lookups sync the vec instead of trusting the caller.
    pub(crate) fn sync_dex_runtimes(&mut self) {
        if self.dex_runtimes.len() > self.dex_files.len() {
            self.dex_runtimes.truncate(self.dex_files.len());
            self.last_dex_runtime = (0, 0);
        }
        while self.dex_runtimes.len() < self.dex_files.len() {
            let dex = &self.dex_files[self.dex_runtimes.len()];
            self.dex_runtimes.push(DexRuntime::new(dex));
        }
    }

    pub(crate) fn dex_runtime_index(&mut self, dex: &DexFile) -> Option<usize> {
        let ptr = dex as *const DexFile as usize;
        let (last_ptr, last_index) = self.last_dex_runtime;
        if last_ptr == ptr && self.dex_files.get(last_index).is_some_and(|d| Arc::as_ptr(d) as usize == ptr) {
            return Some(last_index);
        }
        self.sync_dex_runtimes();
        let index = self.dex_files.iter().position(|d| Arc::as_ptr(d) as usize == ptr)?;
        self.last_dex_runtime = (ptr, index);
        Some(index)
    }

    #[inline(always)]
    pub(crate) fn cached_interned_string(&mut self, dex: &DexFile, idx: usize) -> u32 {
        match self.dex_runtime_index(dex) {
            Some(index) => self.dex_runtimes[index].interned_string_ids.get(idx).map(|cell| cell.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0),
            None => 0,
        }
    }

    #[inline(always)]
    pub(crate) fn cached_class_object(&mut self, dex: &DexFile, idx: usize) -> u32 {
        match self.dex_runtime_index(dex) {
            Some(index) => self.dex_runtimes[index].class_object_ids.get(idx).map(|cell| cell.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0),
            None => 0,
        }
    }

    pub(crate) fn store_interned_string(&mut self, dex: &DexFile, idx: usize, obj_id: u32) {
        if let Some(index) = self.dex_runtime_index(dex)
            && let Some(cell) = self.dex_runtimes[index].interned_string_ids.get(idx) {
            cell.store(obj_id, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub(crate) fn store_class_object(&mut self, dex: &DexFile, idx: usize, obj_id: u32) {
        if let Some(index) = self.dex_runtime_index(dex)
            && let Some(cell) = self.dex_runtimes[index].class_object_ids.get(idx) {
            cell.store(obj_id, std::sync::atomic::Ordering::Relaxed);
        }
    }
    pub fn add_dex(&mut self, dex: Arc<DexFile>) {
        if self.verbose.class {
            eprintln!("[Loaded DEX: {} classes]", dex.class_defs.len());
        }
        self.dex_files.push(dex);
        self.cache_tag += 1;
        self.field_epoch = next_field_epoch();
        self.class_field_layouts.clear();
        self.class_slot_names.clear();
        self.class_instance_field_counts.clear();
        self.class_layouts.clear();
        self.method_cache.clear();
        self.mega_cache.clear();
        self.static_resolved_slots.clear();
        self.callback_cache.clear();
        self.coll_meta_cache.clear();
        for slot in self.callback_slots.iter_mut() { *slot = None; }
        self.key_override_cache.clear();
        self.key_override_by_id.clear();
        if let Ok(mut cache) = self.dex_receiver_cache.try_borrow_mut() {
            cache.clear();
        }
        if let Ok(mut cache) = self.type_compat_cache.try_borrow_mut() {
            cache.clear();
        }
        if let Ok(mut cache) = self.receiver_belongs_cache.try_borrow_mut() {
            cache.clear();
        }
        self.sync_dex_runtimes();
        for runtime in &self.dex_runtimes {
            runtime.reset();
        }

        for entry in self.sync_method_cache.iter_mut() {
            *entry = SyncMethodEntry::default();
        }

        // Synchronized dex methods lock in push_frame_info, which the
        // frameless tiny path bypasses. Exclude them from tiny plans
        // for this cache generation so every activation takes the
        // frame path. Recomputed on every add_dex because the cache
        // tag moves, which also re-keys the tiny plan when a parsed
        // dex is shared with another Vm.
        self.has_synchronized_methods = false;
        for d in &self.dex_files {
            for def in &d.class_defs {
                for method in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if method.access_flags & 0x0020 == 0 {
                        continue;
                    }

                    if let Some((_, name, _)) = d.get_method(method.method_idx)
                        && (name == "<init>" || name == "<clinit>") {
                        continue;
                    }

                    if let Some(code) = &method.code {
                        self.has_synchronized_methods = true;
                        let Ok(pre) = code.predecoded(d) else { continue };
                        pre.tiny_plan.store(crate::opcode::TinyPlan {
                            generation: self.cache_tag,
                            supported: false,
                            bucket: 0,
                            start: 0,
                            shape: 0,
                            slots: [u32::MAX; 32],
                        });
                    }
                }
            }
        }
    }

    pub fn describe_register_val(&self, r: u32) -> String {
        if r == 0 {
            return "0x00000000 (null / 0)".to_string();
        }
        if let Some(obj) = self.heap.get(r) {
            match obj {
                DalvikObject::String(s) => {
                    let preview = if s.len() > 40 {
                        format!("{}...", &s[..37])
                    } else {
                        s.clone()
                    };

                    format!("0x{:08x} [String: \"{}\"]", r, preview.replace('\n', "\\n"))
                }

                DalvikObject::Instance { class_name, .. } => {
                    let clean = clean_class_name(class_name).replace('/', ".");
                    format!("0x{:08x} [Instance: {}]", r, clean)
                }
                DalvikObject::Array { element_type, data } => {
                    let clean = clean_class_name(element_type).replace('/', ".");
                    format!("0x{:08x} [Array<{}> len={}]", r, clean, data.len())
                }
                DalvikObject::Class(c) => {
                    let clean = clean_class_name(c).replace('/', ".");
                    format!("0x{:08x} [Class: {}]", r, clean)
                }
                DalvikObject::Native(res) => {
                    format!("0x{:08x} [Native: {:?}]", r, std::mem::discriminant(res))
                }
            }
        } else {
            format!("0x{:08x} ({})", r, r as i32)
        }
    }

    pub fn fault_report(&self, dex: &DexFile, frame: &CallFrame, pc: usize) -> String {
        let sig = dex
            .get_proto_signature(frame.proto)
            .unwrap_or_default();
        let at = format!(
            "{}.{}{}",
            clean_class_name(frame.class_name).replace('/', "."),
            frame.method_name,
            sig
        );
        let insn_line = match frame.code.predecoded.get().and_then(|pre| pre.insns.get(pc)) {
            Some(insn) => describe_insn(dex, insn),
            None => "<could not decode instruction>".to_string(),
        };

        let mut out = String::new();
        out.push_str("--- dalvikvm fault report ---");
        out.push('\n');
        out.push_str(&format!("fault at {} (pc {})\n", at, pc));
        out.push_str(&format!("    {}\n", insn_line));
        out.push_str("  registers:\n");

        if frame.registers.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for (i, &r) in frame.registers.iter().enumerate() {
                out.push_str(&format!("    v{:2} = {}\n", i, self.describe_register_val(r)));
            }
        }

        out.push_str("  dalvik stack:\n");
        for f in self.call_stack.iter().rev() {
            out.push_str(&self.format_call_frame(f));
        }
        out
    }

    pub fn find_method(
        &self,
        class_name: &str,
        method_name: &str,
        signature: Option<&str>,
    ) -> Option<(Arc<DexFile>, crate::dex::EncodedMethod, ProtoId)> {
        use std::borrow::Cow;
        let curr_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            Cow::Borrowed(class_name)
        } else {
            Cow::Owned(format!("L{};", class_name.replace('.', "/")))
        };

        // Java method resolution: a concrete method anywhere in the
        // class hierarchy wins over an interface default method, so
        // walk the superclass chain first and only then search
        // interfaces. A breadth-first mix of both finds an interface
        // default declared on a subclass before a concrete superclass
        // method, which can dispatch in a cycle when the default
        // delegates to the superclass method.
        let mut visited: Vec<Cow<str>> = Vec::new();
        let mut fallback = None;
        let mut interfaces: Vec<Cow<str>> = Vec::new();
        let mut start_is_interface = false;
        let mut curr = Some(curr_desc);

        while let Some(desc) = curr.take() {
            if visited.iter().any(|seen| seen.as_ref() == desc.as_ref()) {
                break;
            }

            let is_start = visited.is_empty();
            visited.push(desc.clone());
            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(desc.as_ref()) {
                    if is_start {
                        start_is_interface = def.access_flags & 0x0200 != 0;
                    }

                    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                        if let Some((_, name, proto)) = dex.get_method(m.method_idx)
                            && name == method_name {
                            if let Some(target_sig) = signature
                                && let Some(cand_sig) = dex.get_proto_signature(proto)
                                && cand_sig != target_sig {
                                continue;
                            }

                            if m.code.is_some() {
                                return Some((Arc::clone(dex), m.clone(), proto.clone()));
                            } else if fallback.is_none() {
                                fallback = Some((Arc::clone(dex), m.clone(), proto.clone()));
                            }
                        }
                    }

                    for &iface_idx in &def.interfaces {
                        if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                            interfaces.push(Cow::Borrowed(iface_name));
                        }
                    }

                    if def.superclass_idx != 0xffffffff
                        && let Some(super_name) = dex.get_type_name(def.superclass_idx)
                        && super_name != "Ljava/lang/Object;" {
                        curr = Some(Cow::Borrowed(super_name));
                    }
                    break;
                }
            }
        }

        if fallback.is_some() && !start_is_interface {
            return fallback;
        }

        // Interface defaults resolve to the maximally specific
        // superinterface declaration: a default in a subinterface
        // overrides the same default in its superinterface, even when
        // the superinterface is reached first through a superclass.
        // Collect every candidate first, then drop overridden ones.
        let mut candidates: Vec<(String, Arc<DexFile>, crate::dex::EncodedMethod, ProtoId)> = Vec::new();
        let mut queue = interfaces;
        let mut queue_idx = 0;
        while queue_idx < queue.len() {
            let desc = queue[queue_idx].clone();
            queue_idx += 1;
            if visited.iter().any(|seen| seen.as_ref() == desc.as_ref()) {
                continue;
            }

            visited.push(desc.clone());
            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(desc.as_ref()) {
                    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                        if let Some((_, name, proto)) = dex.get_method(m.method_idx)
                            && name == method_name {
                            if let Some(target_sig) = signature
                                && let Some(cand_sig) = dex.get_proto_signature(proto)
                                && cand_sig != target_sig {
                                continue;
                            }

                            candidates.push((desc.as_ref().to_string(), Arc::clone(dex), m.clone(), proto.clone()));
                        }
                    }

                    for &iface_idx in &def.interfaces {
                        if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                            queue.push(Cow::Borrowed(iface_name));
                        }
                    }
                    break;
                }
            }
        }

        if !candidates.is_empty() {
            let is_subinterface = |sub: &str, sup: &str| -> bool {
                if sub == sup {
                    return false;
                }

                let mut seen: Vec<String> = Vec::new();
                let mut stack: Vec<String> = vec![sub.to_string()];
                while let Some(desc) = stack.pop() {
                    if seen.contains(&desc) {
                        continue;
                    }

                    seen.push(desc.clone());
                    for dex in &self.dex_files {
                        if let Some(def) = dex.find_class(&desc) {
                            for &iface_idx in &def.interfaces {
                                if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                                    if iface_name == sup {
                                        return true;
                                    }

                                    stack.push(iface_name.to_string());
                                }
                            }
                            break;
                        }
                    }
                }

                false
            };

            let maximal: Vec<usize> = candidates.iter().enumerate().filter(|(_, cand)| {
                !candidates.iter().any(|other| is_subinterface(&other.0, &cand.0))
            }).map(|(i, _)| i).collect();

            for &i in &maximal {
                let (_, dex, m, proto) = &candidates[i];
                if m.code.is_some() {
                    return Some((Arc::clone(dex), m.clone(), proto.clone()));
                }
            }

            if fallback.is_none()
                && let Some(&i) = maximal.first() {
                let (_, dex, m, proto) = &candidates[i];
                fallback = Some((Arc::clone(dex), m.clone(), proto.clone()));
            }
        }

        fallback
    }

    pub fn resolve_method_target(
        &mut self,
        class_name: &str,
        target_class: &str,
        method_name: &str,
        signature: Option<&str>,
        is_static: Option<bool>,
    ) -> ResolvedMethodTarget {
        if self.profiling {
            self.profiler.resolve_method_calls += 1;
        }
        let key_hash = {
            let mut h = (class_name.as_ptr() as u64).rotate_left(17) ^ (class_name.len() as u64);
            h = (h ^ (target_class.as_ptr() as u64)).rotate_left(13) ^ (target_class.len() as u64);
            h = (h ^ (method_name.as_ptr() as u64)).rotate_left(7) ^ (method_name.len() as u64);

            if let Some(sig) = signature {
                h = (h ^ (sig.as_ptr() as u64)).rotate_left(11) ^ (sig.len() as u64);
            }

            h = (h ^ is_static.map_or(2u64, |s| s as u64)).rotate_left(5);
            h.wrapping_mul(0x9e3779b97f4a7c15)
        };

        if let Some(entries) = self.method_cache.get(&key_hash) {
            for entry in entries {
                if entry.0 == class_name && (std::ptr::eq(class_name, target_class) && entry.0.as_ptr() == entry.1.as_ptr() || entry.1 == target_class) && entry.2 == method_name && entry.3 == signature && entry.4 == is_static {
                    return entry.5.clone();
                }
            }
        }

        macro_rules! cache_insert {
            ($res:expr) => {
                self.method_cache.entry(key_hash).or_default().push((intern_class_name(class_name), intern_class_name(target_class), intern_string(method_name), signature.map(intern_string), is_static, $res))
            };
        }

        let override_class = if crate::native::is_native_override_class(class_name) {
            Some(class_name)
        } else if target_class != class_name && crate::native::is_native_override_class(target_class) {
            Some(target_class)
        } else {
            None
        };

        if let Some(oc) = override_class {
            let res = ResolvedMethodTarget::Native(intern_class_name(oc));
            cache_insert!(res.clone());
            return res;
        }

        let dex_res = self
            .find_method(class_name, method_name, signature)
            .or_else(|| {
                if target_class != class_name {
                    self.find_method(target_class, method_name, signature)
                } else {
                    None
                }
            });

        let dex_found = dex_res.is_some();
        if let Some((dex, m, proto)) = dex_res
            && let Some(code) = m.code {
            let res = ResolvedMethodTarget::Dex {
                dex,
                code,
                proto: Arc::new(proto),
            };

            cache_insert!(res.clone());
            return res;
        }

        // No dex code backs this reference, so it can only reach a
        // native body through the one native route. For registered
        // methods a signature that is not a real overload is a forged
        // reference (typically invoke-static smuggling the receiver
        // in as a fake first parameter, or extra args a fixed-slot
        // body would silently ignore); resolve it to NotFound so
        // the caller raises NoSuchMethodError instead of dispatching.
        // The declaring class may arrive as either the receiver class
        // or the reference target class, so check both. A missing
        // signature is an internal call and keeps its contract.
        if let Some(sig) = signature {
            for candidate in [class_name, target_class] {
                if let Some((_, overloads)) = native_method_overloads(clean_class_name(candidate), method_name)
                    && !overloads.contains(&sig) {
                    let res = ResolvedMethodTarget::NotFound;
                    cache_insert!(res.clone());
                    return res;
                }
            }
        }

        if !dex_found && is_static != Some(true) && method_name == METHOD_EQUALS && signature == Some("(Ljava/lang/Object;)Z") {
            let mut eligible = class_name.starts_with('[');
            let mut curr = class_name;
            for _ in 0..64 {
                if eligible {
                    break;
                }

                let mut super_name = None;
                for dex in &self.dex_files {
                    if let Some(def) = dex.find_class(curr) {
                        if def.superclass_idx == 0xffffffff {
                            eligible = true;
                        } else if let Some(sname) = dex.get_type_name(def.superclass_idx) {
                            if sname == "Ljava/lang/Object;" {
                                eligible = true;
                            } else {
                                super_name = Some(sname);
                            }
                        }

                        break;
                    }
                }

                match super_name {
                    Some(sname) => curr = sname,
                    None => break,
                }
            }

            if eligible {
                let res = ResolvedMethodTarget::Native(intern_class_name("Ljava/lang/Object;"));
                cache_insert!(res.clone());
                return res;
            }
        }

        if crate::native::is_native_class(class_name) {
            let res = ResolvedMethodTarget::Native(intern_class_name(class_name));
            cache_insert!(res.clone());
            return res;
        }

        if crate::native::common::clean_class_name(target_class) != "java/lang/Object"
            && crate::native::is_native_class(target_class)
        {
            let res = ResolvedMethodTarget::Native(intern_class_name(target_class));
            cache_insert!(res.clone());
            return res;
        }

        // A dex receiver can inherit a native interface default method
        // (Iterable.forEach and friends) while the call site names the
        // receiver class, not the interface. Without this scan the
        // superclass walk below resolves such calls to Object, which
        // has no such method. Only defaults with a native arm are
        // listed, each with its exact signature.
        if is_static != Some(true) {
            const NATIVE_INTERFACE_DEFAULTS: &[(&str, &str, &str)] = &[
                ("java/lang/Iterable", METHOD_FOR_EACH, "(Ljava/util/function/Consumer;)V"),
                ("java/util/Collection", METHOD_FOR_EACH, "(Ljava/util/function/Consumer;)V"),
                ("java/util/Collection", "removeIf", "(Ljava/util/function/Predicate;)Z"),
                ("java/util/Collection", "stream", "()Ljava/util/stream/Stream;"),
                ("java/util/Collection", "parallelStream", "()Ljava/util/stream/Stream;"),
                ("java/util/List", METHOD_FOR_EACH, "(Ljava/util/function/Consumer;)V"),
                ("java/util/List", "sort", "(Ljava/util/Comparator;)V"),
                ("java/util/Map", METHOD_FOR_EACH, "(Ljava/util/function/BiConsumer;)V"),
                ("java/util/Map", "getOrDefault", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
                ("java/util/Map", "putIfAbsent", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
                ("java/util/Map", "computeIfAbsent", "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;"),
                ("java/util/Map", "computeIfPresent", "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"),
                ("java/util/Map", "merge", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"),
                ("java/util/Map", "replaceAll", "(Ljava/util/function/BiFunction;)V"),
                ("java/util/Iterator", "forEachRemaining", "(Ljava/util/function/Consumer;)V"),
                ("java/util/Comparator", "thenComparing", "(Ljava/util/Comparator;)Ljava/util/Comparator;"),
                ("java/lang/CharSequence", METHOD_IS_EMPTY, "()Z"),
                ("java/lang/CharSequence", "chars", "()Ljava/util/stream/IntStream;"),
                ("java/lang/CharSequence", "codePoints", "()Ljava/util/stream/IntStream;"),
            ];

            let mut iface_queue: Vec<String> = Vec::new();
            let mut class_queue: Vec<String> = vec![class_name.to_string()];
            let mut seen_classes: Vec<String> = Vec::new();

            while let Some(desc) = class_queue.pop() {
                if seen_classes.contains(&desc) {
                    continue;
                }

                seen_classes.push(desc.clone());
                for dex in &self.dex_files {
                    if let Some(def) = dex.find_class(&desc) {
                        for &iface_idx in &def.interfaces {
                            if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                                iface_queue.push(iface_name.to_string());
                            }
                        }

                        if def.superclass_idx != 0xffffffff
                            && let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                            class_queue.push(super_name.to_string());
                        }
                        break;
                    }
                }
            }

            let mut seen_ifaces: Vec<String> = Vec::new();
            let mut iface_idx = 0;
            while iface_idx < iface_queue.len() {
                let desc = iface_queue[iface_idx].clone();
                iface_idx += 1;
                if seen_ifaces.contains(&desc) {
                    continue;
                }

                seen_ifaces.push(desc.clone());
                let clean = crate::native::common::clean_class_name(&desc).to_string();
                if NATIVE_INTERFACE_DEFAULTS.iter().any(|(iface, name, sig)| *iface == clean && *name == method_name && signature.is_none_or(|s| s == *sig)) {
                    let res = ResolvedMethodTarget::Native(intern_class_name(&desc));
                    cache_insert!(res.clone());
                    return res;
                }

                for dex in &self.dex_files {
                    if let Some(def) = dex.find_class(&desc) {
                        for &parent_idx in &def.interfaces {
                            if let Some(parent_name) = dex.get_type_name(parent_idx as u32) {
                                iface_queue.push(parent_name.to_string());
                            }
                        }
                        break;
                    }
                }

                for parent in crate::native::common::native_parents(&clean) {
                    iface_queue.push(format!("L{};", parent));
                }
            }
        }

        use std::borrow::Cow;
        let mut curr_check = Cow::Borrowed(class_name);
        let mut visited: Vec<Cow<str>> = Vec::new();
        while !visited.iter().any(|seen| seen.as_ref() == curr_check.as_ref()) {
            visited.push(curr_check.clone());
            if crate::native::is_native_class(curr_check.as_ref()) {
                let res = ResolvedMethodTarget::Native(intern_class_name(curr_check.as_ref()));
                cache_insert!(res.clone());
                return res;
            }

            let mut next_super = None;
            if curr_check.starts_with('[') {
                next_super = Some(Cow::Borrowed("Ljava/lang/Object;"));
            } else {
                for dex_check in &self.dex_files {
                    if let Some(def_check) = dex_check.find_class(curr_check.as_ref()) {
                        if def_check.superclass_idx != 0xffffffff
                            && let Some(sname) = dex_check.get_type_name(def_check.superclass_idx) {
                            next_super = Some(Cow::Borrowed(sname));
                        }
                        break;
                    }
                }
            }

            if next_super.is_none() {
                let clean = crate::native::common::clean_class_name(curr_check.as_ref());
                if let Some(parent) = crate::native::common::native_parents(clean).first() {
                    next_super = Some(Cow::Owned(format!("L{};", parent)));
                }
            }

            match next_super {
                Some(s) => curr_check = s,
                None => break,
            }
        }

        if crate::native::is_native_class(target_class) {
            let res = ResolvedMethodTarget::Native(intern_class_name(target_class));
            cache_insert!(res.clone());
            return res;
        }

        let res = ResolvedMethodTarget::NotFound;
        cache_insert!(res.clone());
        res
    }

}
