use super::*;
impl Vm {
    #[inline]
    pub(crate) fn acquire_registers_zero_locals(&mut self, size: usize, zero_count: usize) -> crate::threading::RegSlice {
        crate::threading::acquire_registers_zero_locals(size, zero_count)
    }
    #[inline]
    pub(crate) fn release_registers(&mut self, regs: crate::threading::RegSlice) {
        crate::threading::release_registers(regs);
    }
    pub(super) fn layout_for(&mut self, class_name: &str) -> Option<&'static FieldLayout> {
        let desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            std::borrow::Cow::Borrowed(class_name)
        } else {
            std::borrow::Cow::Owned(format!("L{};", clean_class_name(class_name).replace('.', "/")))
        };
        if let Some(layout) = self.class_layouts.get(desc.as_ref()) {
            return Some(layout);
        }
        self.compute_class_field_layout(desc.as_ref());
        self.class_layouts.get(desc.as_ref()).copied()
    }

    pub fn alloc_instance(&mut self, class_name: &str, fields: InstanceFields) -> ObjectId {
        self.sync_heap_limit();
        let layout = self.layout_for(class_name);
        let mut fields = fields;
        let mut class_id = 0;
        if let Some(layout) = layout {
            class_id = layout.class_id;
            if !layout.name_slots.is_empty() {
                fields.attach_layout(layout, layout.num_slots);
            } else {
                fields.init_declared(layout.num_slots);
            }
        }

        self.heap.alloc_with_class_id(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class_name), fields }, class_id)
    }

    pub fn alloc_layout(&mut self, class_name: &str) -> (Option<&'static FieldLayout>, usize) {
        let layout = self.layout_for(class_name);
        (layout, layout.map(|l| l.num_slots).unwrap_or(0))
    }

    pub fn attach_layout(&mut self, id: ObjectId) {
        let class_name = match self.heap.get(id) {
            Some(DalvikObject::Instance { class_name, fields }) if fields.layout.is_none() => *class_name,
            _ => return,
        };

        let layout = self.layout_for(class_name);
        if let Some(layout) = layout.filter(|l| !l.name_slots.is_empty())
            && let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(id) {
            fields.attach_layout(layout, layout.num_slots);
        }
    }

    pub fn get_or_compute_field_slot(&mut self, class_name: &str, field_name: &str) -> Option<u32> {
        let desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            class_name.to_string()
        } else {
            let clean = clean_class_name(class_name);
            format!("L{};", clean.replace('.', "/"))
        };

        self.compute_class_field_layout(&desc);

        let mut current = desc.clone();
        let mut visited = std::collections::HashSet::new();

        loop {
            if !visited.insert(current.clone()) {
                return None;
            }

            let key = format!("{}#{}", current, field_name);

            if let Some(slot) = self.class_field_layouts.get(&desc).and_then(|m| m.get(&key).copied()) {
                return Some(slot);
            }

            let mut superclass_name = None;

            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(&current) {
                    if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff
                        && let Some(sname) = dex.get_type_name(def.superclass_idx) {
                        superclass_name = Some(sname.to_string());
                    }

                    break;
                }
            }

            match superclass_name {
                Some(sname) if sname != "Ljava/lang/Object;" => current = sname,
                _ => return None,
            }
        }
    }

    pub(crate) fn field_slot_is_ref(&mut self, class_name: &str, slot: u32) -> bool {
        match self.layout_for(class_name) {
            Some(layout) => layout.ref_mask.get((slot / 64) as usize).is_some_and(|word| word & (1u64 << (slot % 64)) != 0),
            None => false,
        }
    }


    pub(super) fn compute_class_field_layout(&mut self, class_name: &str) {
        if self.class_field_layouts.contains_key(class_name) {
            return;
        }

        // Collect the superclass chain iteratively: a hierarchy cycle
        // (A extends B extends A) or a deep chain must not recurse on the
        // host stack. Layouts are then built superclass-first; in a cycle
        // the first class built simply has no inherited base yet.
        type LayoutChainEntry = (String, Option<String>, Vec<(String, bool, bool)>);
        let mut chain: Vec<LayoutChainEntry> = Vec::new();
        let mut visited = std::collections::HashSet::new();
        let mut current = class_name.to_string();
        loop {
            if current == "Ljava/lang/Object;" || self.class_field_layouts.contains_key(&current) || !visited.insert(current.clone()) {
                break;
            }

            let mut superclass_name = None;
            let mut declared_fields = Vec::new();
            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(&current) {
                    if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff
                        && let Some(sname) = dex.get_type_name(def.superclass_idx) {
                        superclass_name = Some(sname.to_string());
                    }
                    for f in &def.instance_fields {
                        if let Some((_, ftype, name)) = dex.get_field(f.field_idx) {
                            declared_fields.push((name.to_string(), matches!(ftype, "J" | "D"), ftype.starts_with('L') || ftype.starts_with('[')));
                        }
                    }

                    break;
                }
            }

            let next = match &superclass_name {
                Some(sname) if sname != "Ljava/lang/Object;" => Some(sname.clone()),
                _ => None,
            };
            chain.push((current, superclass_name, declared_fields));

            match next {
                Some(sname) => current = sname,
                None => break,
            }
        }

        for (name, superclass_name, declared_fields) in chain.into_iter().rev() {
            if self.class_field_layouts.contains_key(&name) {
                continue;
            }

            let mut slot_map = InternalMap::default();
            let mut slot_names: Vec<&'static str> = Vec::new();
            let mut ref_mask: Vec<u64> = Vec::new();
            let mut current_slot = 0u32;

            if let Some(sname) = &superclass_name && sname != "Ljava/lang/Object;" {
                if let Some(super_map) = self.class_field_layouts.get(sname) {
                    slot_map = super_map.clone();
                }
                if let Some(super_names) = self.class_slot_names.get(sname) {
                    slot_names = super_names.clone();
                }
                if let Some(super_layout) = self.class_layouts.get(sname) {
                    ref_mask = super_layout.ref_mask.clone();
                }
                if let Some(&super_count) = self.class_instance_field_counts.get(sname) {
                    current_slot = super_count as u32;
                }
            }

            for (fname, is_wide, is_ref) in declared_fields {
                let key = format!("{}#{}", name, fname);
                if let std::collections::hash_map::Entry::Vacant(e) = slot_map.entry(key) {
                    e.insert(current_slot);
                    let width = if is_wide { 2 } else { 1 };
                    if slot_names.len() <= (current_slot + width - 1) as usize {
                        slot_names.resize((current_slot + width) as usize, "");
                    }
                    slot_names[current_slot as usize] = intern_string(fname.as_str());
                    if is_ref {
                        let word = (current_slot / 64) as usize;
                        if ref_mask.len() <= word {
                            ref_mask.resize(word + 1, 0);
                        }
                        ref_mask[word] |= 1u64 << (current_slot % 64);
                    }
                    if is_wide {
                        slot_names[(current_slot + 1) as usize] = intern_string(&format!("{}_high", fname));
                    }
                    current_slot += width;
                }
            }

            let total_slots = current_slot as usize;
            let mut name_slots = InternalMap::default();
            for (slot, slot_name) in slot_names.iter().enumerate() {
                if !slot_name.is_empty() {
                    name_slots.insert(Box::from(*slot_name), slot as u32);
                }
            }
            let layout = FieldLayout::new(name_slots, intern_class_id(&name), total_slots, ref_mask);
            self.class_layouts.insert(name.clone(), Box::leak(Box::new(layout)));
            self.class_field_layouts.insert(name.clone(), slot_map);
            self.class_slot_names.insert(name.clone(), slot_names);
            self.class_instance_field_counts.insert(name, total_slots);
        }
    }

    pub fn find_static_field_declaring_class(&self, class_name: &str, field_name: &str) -> Option<String> {
        use std::borrow::Cow;
        let curr_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            Cow::Borrowed(class_name)
        } else {
            let clean = clean_class_name(class_name);
            Cow::Owned(format!("L{};", clean.replace('.', "/")))
        };

        let mut queue = std::collections::VecDeque::new();
        queue.push_back(curr_desc);
        let mut visited = std::collections::HashSet::new();

        while let Some(desc) = queue.pop_front() {
            if !visited.insert(desc.clone()) {
                continue;
            }

            let mut class_found = false;
            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(desc.as_ref()) {
                    class_found = true;
                    for f in &def.static_fields {
                        if let Some((_, _, name)) = dex.get_field(f.field_idx)
                            && name == field_name {
                            return Some(desc.into_owned());
                        }
                    }

                    for &iface_idx in &def.interfaces {
                        if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                            queue.push_back(Cow::Borrowed(iface_name));
                        }
                    }

                    if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff
                        && let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                        queue.push_back(Cow::Borrowed(super_name));
                    }
                    break;
                }
            }

            if !class_found {
                if self.static_fields.get(desc.as_ref()).is_some_and(|m| m.contains_key(field_name)) {
                    return Some(desc.into_owned());
                }

                // Native class: inherited static fields live under
                // the declaring ancestor, walk registry parents.
                let clean = desc.trim_start_matches('L').trim_end_matches(';');
                for parent in crate::native::common::native_parents(clean) {
                    queue.push_back(Cow::Owned(format!("L{};", parent)));
                }
            }
        }

        None
    }

    pub fn static_slot_id(&mut self, decl_cls: &str, field_name: &str) -> u32 {
        let key = format!("{}#{}", decl_cls, field_name);
        if let Some(&slot) = self.static_slot_ids.get(&key) {
            return slot;
        }

        let slot = self.static_slots.len() as u32;
        let init = self.static_fields.get(decl_cls).and_then(|map| map.get(field_name)).copied().unwrap_or(0);
        self.static_slots.push(init);
        self.static_slot_ids.insert(key, slot);

        slot
    }

    pub fn get_static_field_resolved(&self, decl_cls: &str, field_name: &str) -> u64 {
        let key = format!("{}#{}", decl_cls, field_name);
        if let Some(&slot) = self.static_slot_ids.get(&key) {
            return self.static_slots.get(slot as usize).copied().unwrap_or(0);
        }

        self.static_fields.get(decl_cls).and_then(|map| map.get(field_name)).copied().unwrap_or(0)
    }

    pub fn set_static_field_resolved(&mut self, decl_cls: &str, field_name: &str, val: u64) {
        let key = format!("{}#{}", decl_cls, field_name);
        if let Some(&slot) = self.static_slot_ids.get(&key)
            && let Some(entry) = self.static_slots.get_mut(slot as usize) {
            *entry = val;
        }
        if let Some(map) = self.static_fields.get_mut(decl_cls)
            && let Some(entry) = map.get_mut(field_name) {
            *entry = val;
            return;
        }

        self.static_fields.entry(decl_cls.to_string()).or_default().insert(field_name.to_string(), val);
    }

    /// One central write for a static initial value: slot and
    /// name map updated together, key formatted once.
    pub fn set_static_initial(&mut self, decl_cls: &str, field_name: &str, val: u64) {
        let slot = self.static_slot_id(decl_cls, field_name);
        if let Some(entry) = self.static_slots.get_mut(slot as usize) {
            *entry = val;
        }
        match self.static_fields.get_mut(decl_cls) {
            Some(map) => match map.get_mut(field_name) {
                Some(entry) => *entry = val,
                None => {
                    map.insert(field_name.to_string(), val);
                }
            },
            None => {
                let mut map = InternalMap::default();
                map.insert(field_name.to_string(), val);
                self.static_fields.insert(decl_cls.to_string(), map);
            }
        }
    }

    pub(super) fn static_resolved_key(class_name: &str, field_name: &str) -> u64 {
        ((intern_class_id(class_name) as u64) << 32) | intern_class_id(field_name) as u64
    }

    pub(super) fn resolve_static_slot(&mut self, class_name: &str, field_name: &str) -> u32 {
        let key = Self::static_resolved_key(class_name, field_name);
        if let Some(&slot) = self.static_resolved_slots.get(&key) {
            return slot;
        }

        let canonical = if class_name.starts_with('L') && class_name.ends_with(';') {
            class_name.to_string()
        } else {
            let clean = clean_class_name(class_name);
            format!("L{};", clean.replace('.', "/"))
        };

        let decl_cls = self.find_static_field_declaring_class(&canonical, field_name).unwrap_or(canonical);
        let slot = self.static_slot_id(&decl_cls, field_name);
        self.static_resolved_slots.insert(key, slot);

        slot
    }

    pub fn get_static_field(&mut self, class_name: &str, field_name: &str) -> u64 {
        let slot = self.resolve_static_slot(class_name, field_name);
        self.static_slots.get(slot as usize).copied().unwrap_or(0)
    }

    pub fn set_static_field(&mut self, class_name: &str, field_name: &str, val: u64) {
        let slot = self.resolve_static_slot(class_name, field_name);
        if let Some(entry) = self.static_slots.get_mut(slot as usize) {
            *entry = val;
        }
    }
}
