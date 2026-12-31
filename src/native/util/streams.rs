use super::*;
use crate::vm::{StreamData, StreamOp, StreamSource};

pub(super) const KIND_OBJECT: u8 = 3;
pub(super) const STREAM_USED: &str = "java.lang.IllegalStateException:stream has already been operated upon or closed";

pub(super) fn alloc_data(vm: &mut Vm, data: StreamData) -> u32 {
    vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(data)))
}
pub(super) fn alloc_stream(vm: &mut Vm, elems: Vec<u32>) -> u32 {
    alloc_data(vm, StreamData::objects(elems))
}
pub(super) fn alloc_prim(vm: &mut Vm, kind: u8, vals: Vec<u64>) -> u32 {
    alloc_data(vm, StreamData::elems(kind, vals))
}
pub(super) fn prim_kind(clean: &str) -> Option<u8> {
    match clean {
        "java/util/stream/IntStream" => Some(0),
        "java/util/stream/LongStream" => Some(1),
        "java/util/stream/DoubleStream" => Some(2),
        _ => None,
    }
}
pub(super) fn stream_kind(clean: &str) -> Option<u8> {
    if clean == "java/util/stream/Stream" { Some(KIND_OBJECT) } else { prim_kind(clean) }
}

pub(super) fn prim_apply(kind: u8) -> &'static str {
    match kind {
        0 => "applyAsInt",
        1 => "applyAsLong",
        _ => "applyAsDouble",
    }
}

pub(super) fn prim_mask(kind: u8, v: u64) -> u64 {
    if kind == 0 { v as u32 as u64 } else { v }
}

// Callback argument arity is exact: object and int callbacks take
// one word, long and double callbacks take two words, low first.
pub(super) fn call_value(vm: &mut Vm, func_id: u32, name: &str, kind: u8, v: u64) -> Result<u64, String> {
    if kind == 0 || kind == KIND_OBJECT {
        invoke_instance_method(vm, func_id, name, &[v as u32])
    } else {
        invoke_instance_method(vm, func_id, name, &[v as u32, (v >> 32) as u32])
    }
}

pub(super) fn prim_binary(vm: &mut Vm, func_id: u32, kind: u8, a: u64, b: u64) -> Result<u64, String> {
    if kind == 0 {
        invoke_instance_method(vm, func_id, prim_apply(kind), &[a as u32, b as u32])
    } else {
        invoke_instance_method(vm, func_id, prim_apply(kind), &[a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32])
    }
}

pub(super) fn make_prim_optional(vm: &mut Vm, kind: u8, val: Option<u64>) -> u32 {
    match kind {
        0 => make_optional_int(vm, val.map(|v| v as u32 as i32)),
        1 => make_optional_long(vm, val.map(|v| v as i64)),
        _ => make_optional_double(vm, val.map(f64::from_bits)),
    }
}

pub(super) fn box_value(vm: &mut Vm, kind: u8, v: u64) -> u32 {
    let class = match kind {
        0 => "Ljava/lang/Integer;",
        1 => "Ljava/lang/Long;",
        _ => "Ljava/lang/Double;",
    };
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_VALUE.to_string(), v as u32);
    if kind != 0 {
        fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (v >> 32) as u32);
    }
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class), fields: fields.into() })
}

// Map with function id 0 is a built-in conversion: boxed, or a
// primitive widening (asLongStream, asDoubleStream). A null mapper
// from guest code is rejected before the op is appended, so 0 is
// unambiguous here.
fn convert_value(vm: &mut Vm, v: u64, from: u8, to: u8) -> u64 {
    if to == KIND_OBJECT {
        return box_value(vm, from, v) as u64;
    }
    match (from, to) {
        (0, 1) => v as u32 as i32 as i64 as u64,
        (0, 2) => (v as u32 as i32 as f64).to_bits(),
        (1, 2) => (v as i64 as f64).to_bits(),
        _ => v,
    }
}

fn data_of(vm: &Vm, id: u32) -> Option<StreamData> {
    match vm.heap.get(id) {
        Some(DalvikObject::Native(NativeResource::Stream(data))) => Some(data.clone()),
        _ => None,
    }
}

// Clone the pipeline and mark the stream operated upon. Every
// intermediate and terminal operation goes through here, which is
// what makes reuse throw instead of silently re-running.
fn mark_used(vm: &mut Vm, id: u32) -> Result<StreamData, String> {
    match vm.heap.get_mut(id) {
        Some(DalvikObject::Native(NativeResource::Stream(data))) => {
            if data.used {
                return Err(STREAM_USED.to_string());
            }
            data.used = true;
            Ok(data.clone())
        }
        _ => Ok(StreamData::objects(Vec::new())),
    }
}

fn intermediate(ctx: &mut NativeCall, op: StreamOp, new_kind: u8) -> Result<u64, String> {
    let this_id = ctx.this();
    let mut data = mark_used(ctx.vm, this_id)?;
    data.used = false;
    data.kind = new_kind;
    data.ops.push(op);
    let id = alloc_data(ctx.vm, data);
    if ctx.vm.parallel_streams.contains(&this_id) {
        ctx.vm.parallel_streams.insert(id);
    }
    Ok(id as u64)
}

// Exact size when the JDK can know it without traversing: a sized
// source through size-preserving ops. count() uses this and skips
// intermediate side effects, matching the JDK.
fn known_size(vm: &mut Vm, data: &StreamData, depth: u32) -> Option<u64> {
    if depth > 16 {
        return None;
    }
    let mut size = match &data.source {
        StreamSource::Elems(elems) => Some(elems.len() as u64),
        StreamSource::Collection(id) => {
            let resolved = resolve_view(vm, *id);
            vm.heap.coll_elems(resolved).map(|elems| elems.len() as u64)
        }
        StreamSource::Range(start, end, inclusive, _) => {
            let span = if *inclusive { end.wrapping_sub(*start).wrapping_add(1) } else { end.wrapping_sub(*start) };
            Some(if span <= 0 { 0 } else { span as u64 })
        }
        StreamSource::Concat(a, b) => {
            let left = data_of(vm, *a).and_then(|d| known_size(vm, &d, depth + 1))?;
            let right = data_of(vm, *b).and_then(|d| known_size(vm, &d, depth + 1))?;
            Some(left + right)
        }
        _ => None,
    }?;
    for op in &data.ops {
        match op {
            StreamOp::Map(..) | StreamOp::Peek(..) | StreamOp::Sorted(..) => {}
            StreamOp::Limit(n) => size = size.min(*n),
            StreamOp::Skip(n) => size = size.saturating_sub(*n),
            _ => return None,
        }
    }
    Some(size)
}

enum SourcePull {
    Elems(std::vec::IntoIter<u64>),
    Iterate { cur: Option<u64>, next_fn: u32, pred: u32, kind: u8, started: bool },
    Generate(u32, u8),
    Range { cur: i64, end: i64, inclusive: bool, kind: u8 },
    Concat(Box<Pull>, Option<u32>),
}

struct Stage {
    op: StreamOp,
    up: Pull,
    seen: Vec<u64>,
    buffer: Option<std::vec::IntoIter<u64>>,
    inner: Option<Box<Pull>>,
    remaining: u64,
    done: bool,
}

enum Pull {
    Source(SourcePull),
    Stage(Box<Stage>),
}

impl Pull {
    fn next(&mut self, vm: &mut Vm) -> Result<Option<u64>, String> {
        match self {
            Pull::Source(source) => source.next(vm),
            Pull::Stage(stage) => stage.next(vm),
        }
    }
}

impl SourcePull {
    fn next(&mut self, vm: &mut Vm) -> Result<Option<u64>, String> {
        match self {
            SourcePull::Elems(iter) => Ok(iter.next()),
            SourcePull::Generate(supplier, kind) => {
                let name = match kind {
                    0 => "getAsInt",
                    1 => "getAsLong",
                    2 => "getAsDouble",
                    _ => crate::vm::METHOD_GET,
                };
                let v = invoke_instance_method(vm, *supplier, name, &[])?;
                Ok(Some(prim_mask(*kind, v)))
            }
            SourcePull::Iterate { cur, next_fn, pred, kind, started } => {
                let value = if !*started {
                    *started = true;
                    match *cur {
                        Some(seed) => seed,
                        None => return Ok(None),
                    }
                } else {
                    let prev = match *cur {
                        Some(v) => v,
                        None => return Ok(None),
                    };
                    let name = if *kind == KIND_OBJECT { "apply" } else { prim_apply(*kind) };
                    prim_mask(*kind, call_value(vm, *next_fn, name, *kind, prev)?)
                };
                if *pred != 0 && call_value(vm, *pred, "test", *kind, value)? == 0 {
                    *cur = None;
                    return Ok(None);
                }
                *cur = Some(value);
                Ok(Some(value))
            }
            SourcePull::Range { cur, end, inclusive, kind } => {
                if if *inclusive { *cur > *end } else { *cur >= *end } {
                    return Ok(None);
                }
                let value = prim_mask(*kind, *cur as u64);
                if *inclusive && *cur == *end {
                    *inclusive = false;
                } else {
                    *cur = cur.wrapping_add(1);
                }
                Ok(Some(value))
            }
            SourcePull::Concat(left, right_id) => {
                if let Some(v) = left.next(vm)? {
                    return Ok(Some(v));
                }
                match right_id.take() {
                    Some(id) => {
                        // Both sides were marked used when concat
                        // linked them; open the right side only
                        // once the left is exhausted.
                        let data = data_of(vm, id).unwrap_or_else(|| StreamData::objects(Vec::new()));
                        *self = SourcePull::Concat(Box::new(pull_from_data(vm, data)?), None);
                        self.next(vm)
                    }
                    None => Ok(None),
                }
            }
        }
    }
}

impl Stage {
    fn next(&mut self, vm: &mut Vm) -> Result<Option<u64>, String> {
        match self.op.clone() {
            StreamOp::Filter(f, kind) | StreamOp::TakeWhile(f, kind) => {
                if self.done {
                    return Ok(None);
                }
                loop {
                    let Some(v) = self.up.next(vm)? else { return Ok(None) };
                    if call_value(vm, f, "test", kind, v)? != 0 {
                        return Ok(Some(v));
                    }
                    if matches!(self.op, StreamOp::TakeWhile(..)) {
                        self.done = true;
                        return Ok(None);
                    }
                }
            }
            StreamOp::DropWhile(f, kind) => loop {
                let Some(v) = self.up.next(vm)? else { return Ok(None) };
                if self.done || call_value(vm, f, "test", kind, v)? == 0 {
                    self.done = true;
                    return Ok(Some(v));
                }
            },
            StreamOp::Map(f, from, to) => {
                let Some(v) = self.up.next(vm)? else { return Ok(None) };
                if f == 0 {
                    return Ok(Some(convert_value(vm, v, from, to)));
                }
                let name = if to == KIND_OBJECT { "apply" } else { prim_apply(to) };
                Ok(Some(prim_mask(to, call_value(vm, f, name, from, v)?)))
            }
            StreamOp::Peek(f, kind) => {
                let Some(v) = self.up.next(vm)? else { return Ok(None) };
                call_value(vm, f, crate::vm::METHOD_ACCEPT, kind, v)?;
                Ok(Some(v))
            }
            StreamOp::FlatMap(f, from, _to) => loop {
                if let Some(inner) = &mut self.inner {
                    if let Some(v) = inner.next(vm)? {
                        return Ok(Some(v));
                    }
                    self.inner = None;
                }
                let Some(v) = self.up.next(vm)? else { return Ok(None) };
                let inner_id = call_value(vm, f, "apply", from, v)? as u32;
                // A null stream from the mapper is an empty stream.
                if inner_id != 0 {
                    self.inner = Some(Box::new(open_pull(vm, inner_id)?));
                }
            },
            StreamOp::Distinct(kind) => loop {
                let Some(v) = self.up.next(vm)? else { return Ok(None) };
                let duplicate = if kind == KIND_OBJECT {
                    self.seen.iter().any(|&kept| stream_key_equal(vm, kept as u32, v as u32))
                } else {
                    let key = if kind == 2 { double_canonical_bits(f64::from_bits(v)) } else { v };
                    self.seen.contains(&key)
                };
                if !duplicate {
                    let key = if kind == 2 { double_canonical_bits(f64::from_bits(v)) } else { v };
                    self.seen.push(key);
                    return Ok(Some(v));
                }
            },
            StreamOp::Sorted(comp, kind) => {
                if self.buffer.is_none() {
                    let mut vals = Vec::new();
                    while let Some(v) = self.up.next(vm)? {
                        vals.push(v);
                    }
                    sort_values(vm, comp, kind, &mut vals)?;
                    self.buffer = Some(vals.into_iter());
                }
                Ok(self.buffer.as_mut().and_then(|iter| iter.next()))
            }
            StreamOp::Limit(_) => {
                if self.remaining == 0 {
                    return Ok(None);
                }
                let v = self.up.next(vm)?;
                if v.is_some() {
                    self.remaining -= 1;
                } else {
                    self.remaining = 0;
                }
                Ok(v)
            }
            StreamOp::Skip(_) => {
                while self.remaining > 0 {
                    self.remaining -= 1;
                    if self.up.next(vm)?.is_none() {
                        return Ok(None);
                    }
                }
                self.up.next(vm)
            }
        }
    }
}

fn sort_values(vm: &mut Vm, comp: u32, kind: u8, vals: &mut [u64]) -> Result<(), String> {
    match kind {
        0 => vals.sort_by_key(|v| *v as u32 as i32),
        1 => vals.sort_by_key(|v| *v as i64),
        2 => vals.sort_by(|a, b| f64::from_bits(*a).total_cmp(&f64::from_bits(*b))),
        _ => {
            // Stable insertion sort, as before, so comparator
            // exceptions propagate instead of being swallowed.
            for i in 1..vals.len() {
                let mut j = i;
                while j > 0 {
                    let (a, b) = (vals[j - 1] as u32, vals[j] as u32);
                    let cmp = if comp != 0 {
                        (invoke_instance_method(vm, comp, "compare", &[a, b])? as i32).cmp(&0)
                    } else if a == b {
                        std::cmp::Ordering::Equal
                    } else if let (Some(sa), Some(sb)) = (vm.heap.get_string(a), vm.heap.get_string(b)) {
                        sa.cmp(sb)
                    } else {
                        (invoke_instance_method(vm, a, crate::vm::METHOD_COMPARE_TO, &[b])? as i32).cmp(&0)
                    };
                    if cmp == std::cmp::Ordering::Greater {
                        vals.swap(j - 1, j);
                        j -= 1;
                    } else {
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

fn pull_from_data(vm: &mut Vm, data: StreamData) -> Result<Pull, String> {
    let source = match data.source {
        StreamSource::Elems(elems) => SourcePull::Elems(elems.into_iter()),
        StreamSource::Collection(id) => {
            let items = get_collection_items(vm, id);
            SourcePull::Elems(items.into_iter().map(|id| id as u64).collect::<Vec<_>>().into_iter())
        }
        StreamSource::Spliterator(id) => {
            let items = collect_spliterator(vm, id)?;
            SourcePull::Elems(items.into_iter().map(|id| id as u64).collect::<Vec<_>>().into_iter())
        }
        StreamSource::SpliteratorSupplier(supplier) => {
            let spliterator_id = invoke_instance_method(vm, supplier, crate::vm::METHOD_GET, &[])? as u32;
            let items = collect_spliterator(vm, spliterator_id)?;
            SourcePull::Elems(items.into_iter().map(|id| id as u64).collect::<Vec<_>>().into_iter())
        }
        StreamSource::Range(start, end, inclusive, range_kind) => SourcePull::Range { cur: start, end, inclusive, kind: range_kind },
        StreamSource::Iterate { seed, next_fn, pred, kind: iter_kind } => SourcePull::Iterate { cur: Some(seed), next_fn, pred, kind: iter_kind, started: false },
        StreamSource::Generate(supplier, gen_kind) => SourcePull::Generate(supplier, gen_kind),
        StreamSource::Concat(a, b) => {
            let left_data = data_of(vm, a).unwrap_or_else(|| StreamData::objects(Vec::new()));
            SourcePull::Concat(Box::new(pull_from_data(vm, left_data)?), Some(b))
        }
    };
    let mut pull = Pull::Source(source);
    for op in data.ops {
        let remaining = match op {
            StreamOp::Limit(n) | StreamOp::Skip(n) => n,
            _ => 0,
        };
        pull = Pull::Stage(Box::new(Stage { op, up: pull, seen: Vec::new(), buffer: None, inner: None, remaining, done: false }));
    }
    Ok(pull)
}

fn open_pull(vm: &mut Vm, id: u32) -> Result<Pull, String> {
    let data = mark_used(vm, id)?;
    pull_from_data(vm, data)
}

// Run a terminal operation with the stream pinned as a GC root, so
// pipeline elements and functions stay alive across callbacks.
fn run_terminal<T>(vm: &mut Vm, id: u32, body: impl FnOnce(&mut Vm, &mut Pull) -> Result<T, String>) -> Result<T, String> {
    vm.pin_root(id);
    let result = open_pull(vm, id).and_then(|mut pull| body(vm, &mut pull));
    vm.unpin_root(id);
    result
}

pub(super) fn drain_stream(vm: &mut Vm, id: u32) -> Result<(u8, Vec<u64>), String> {
    let kind = data_of(vm, id).map(|data| data.kind).unwrap_or(KIND_OBJECT);
    let vals = run_terminal(vm, id, |vm, pull| {
        let mut vals = Vec::new();
        while let Some(v) = pull.next(vm)? {
            vals.push(v);
        }
        Ok(vals)
    })?;
    Ok((kind, vals))
}

pub(super) fn make_stream_iterator(vm: &mut Vm, kind: u8, vals: Vec<u64>) -> u32 {
    let (iterator_class, elems): (&str, Vec<u32>) = if kind == KIND_OBJECT {
        ("Ljava/util/Iterator;", vals.into_iter().map(|v| v as u32).collect())
    } else {
        let class = match kind {
            0 => "Ljava/util/PrimitiveIterator$OfInt;",
            1 => "Ljava/util/PrimitiveIterator$OfLong;",
            _ => "Ljava/util/PrimitiveIterator$OfDouble;",
        };
        (class, vals.into_iter().map(|v| box_value(vm, kind, v)).collect())
    };
    let mut coll_fields = crate::vm::InstanceFields::default();
    for (i, &eid) in elems.iter().enumerate() {
        coll_fields.set_elem(i, eid);
    }
    coll_fields.set_coll_len(elems.len());
    let coll_id = vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"), fields: coll_fields });
    vm.heap.alloc_with_class_id(
        DalvikObject::Instance { class_name: crate::vm::intern_class_name(iterator_class), fields: crate::vm::InstanceFields::iterator(coll_id, 0, 0, false) },
        crate::vm::iterator_class_id(),
    )
}

pub(super) const SPLITERATOR_ORDERED: u32 = 0x10;
pub(super) const SPLITERATOR_SIZED: u32 = 0x40;
pub(super) const SPLITERATOR_SUBSIZED: u32 = 0x4000;

pub(super) fn alloc_spliterator(vm: &mut Vm, elems: Vec<u32>, characteristics: u32) -> u32 {
    let mut coll_fields = crate::vm::InstanceFields::default();
    for (i, &eid) in elems.iter().enumerate() {
        coll_fields.set_elem(i, eid);
    }
    coll_fields.set_coll_len(elems.len());
    let coll_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: coll_fields,
    });
    let mut fields = crate::vm::InstanceFields::iterator(coll_id, 0, 0, false);
    fields.insert(crate::vm::FIELD_CHARACTERISTICS.to_string(), characteristics);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/Spliterator;"),
        fields,
    })
}

// Iterator-backed spliterator for Spliterators.spliteratorUnknownSize
// and friends: elements pull from the guest iterator on demand, so
// infinite or mutating iterators keep JDK timing.
pub(super) fn alloc_iterator_spliterator(vm: &mut Vm, iterator_id: u32, characteristics: u32) -> u32 {
    let mut fields = crate::vm::InstanceFields::default();
    fields.insert("_spliterator_iterator".to_string(), iterator_id);
    fields.insert(crate::vm::FIELD_CHARACTERISTICS.to_string(), characteristics);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/Spliterator;"),
        fields,
    })
}

pub(super) fn spliterator_iterator(vm: &Vm, id: u32) -> u32 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("_spliterator_iterator").copied().unwrap_or(0),
        _ => 0,
    }
}

pub(super) fn spliterator_parts(vm: &Vm, id: u32) -> (Vec<u32>, u32, u32) {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let (_, target, cursor, _) = fields.iterator_state();
            let elems = vm.heap.coll_elems(target).unwrap_or_default();
            let characteristics = fields.get(crate::vm::FIELD_CHARACTERISTICS).copied().unwrap_or(SPLITERATOR_ORDERED | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
            (elems, cursor, characteristics)
        }
        _ => (Vec::new(), 0, SPLITERATOR_ORDERED | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED),
    }
}

pub(super) fn spliterator_set_cursor(vm: &mut Vm, id: u32, cursor: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.set_iterator_cursor(cursor, cursor);
    }
}

pub(super) fn collect_spliterator(vm: &mut Vm, spliterator_id: u32) -> Result<Vec<u32>, String> {
    let is_native = matches!(vm.heap.get(spliterator_id), Some(DalvikObject::Instance { class_name, .. }) if *class_name == "Ljava/util/Spliterator;");
    if is_native && spliterator_iterator(vm, spliterator_id) != 0 {
        let iterator_id = spliterator_iterator(vm, spliterator_id);
        let mut elems = Vec::new();
        while invoke_instance_method(vm, iterator_id, "hasNext", &[])? != 0 {
            elems.push(invoke_instance_method(vm, iterator_id, crate::vm::METHOD_NEXT, &[])? as u32);
        }
        return Ok(elems);
    }
    if is_native {
        let (elems, cursor, _) = spliterator_parts(vm, spliterator_id);
        spliterator_set_cursor(vm, spliterator_id, elems.len() as u32);
        return Ok(elems[cursor as usize..].to_vec());
    }
    // A dex-defined spliterator (for example a mapping spliterator
    // wrapping another one) keeps its elements in guest state, so
    // drain it through its own tryAdvance with a collecting consumer.
    let coll_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: crate::vm::InstanceFields::default(),
    });
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_TARGET.to_string(), coll_id);
    let consumer_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/function/Consumer$Collect;"),
        fields: fields.into(),
    });
    vm.pin_root(spliterator_id);
    vm.pin_root(consumer_id);
    vm.pin_root(coll_id);
    let mut result = Ok(());
    loop {
        match invoke_instance_method_sig(vm, spliterator_id, "tryAdvance", &[consumer_id], Some("(Ljava/util/function/Consumer;)Z")) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => { result = Err(e); break; }
        }
    }
    let elems = vm.heap.coll_elems(coll_id).unwrap_or_default();
    vm.unpin_root(coll_id);
    vm.unpin_root(consumer_id);
    vm.unpin_root(spliterator_id);
    result.map(|()| elems)
}

pub(super) fn object_array_elems(vm: &Vm, arr_id: u32) -> Vec<u32> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) => ids.clone(),
        _ => Vec::new(),
    }
}

pub(super) fn int_array_vals(vm: &Vm, arr_id: u32) -> Vec<u32> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Int(vals), .. }) => vals.iter().map(|&v| v as u32).collect(),
        _ => Vec::new(),
    }
}

pub(super) fn long_array_vals(vm: &Vm, arr_id: u32) -> Vec<u64> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Long(vals), .. }) => vals.iter().map(|&v| v as u64).collect(),
        _ => Vec::new(),
    }
}

pub(super) fn double_array_vals(vm: &Vm, arr_id: u32) -> Vec<u64> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Double(vals), .. }) => vals.iter().map(|&v| v.to_bits()).collect(),
        _ => Vec::new(),
    }
}


pub(super) fn double_canonical_bits(v: f64) -> u64 {
    if v.is_nan() {
        0x7ff8000000000000
    } else {
        v.to_bits()
    }
}

pub(super) fn stream_key_equal(vm: &mut Vm, a: u32, b: u32) -> bool {
    if a == b || objects_equal(vm, a, b) {
        return true;
    }

    let both_instances = matches!(vm.heap.get(a), Some(DalvikObject::Instance { .. })) && matches!(vm.heap.get(b), Some(DalvikObject::Instance { .. }));
    if both_instances && let Ok(r) = invoke_instance_method(vm, a, crate::vm::METHOD_EQUALS, &[b]) {
        return r != 0;
    }

    false
}

fn collector_field(vm: &Vm, id: u32, name: &str) -> u32 {
    field_u32(vm, id, name)
}

fn make_list(vm: &mut Vm, elems: &[u32], unmodifiable: bool) -> u32 {
    let mut fields = crate::vm::InstanceFields::default();
    for (i, &eid) in elems.iter().enumerate() {
        fields.set_elem(i, eid);
    }
    fields.set_coll_len(elems.len());
    if unmodifiable {
        fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);
    }
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"), fields })
}

fn make_set(vm: &mut Vm, elems: &[u32], unmodifiable: bool) -> u32 {
    let mut fields = crate::vm::InstanceFields::default();
    for (i, &eid) in elems.iter().enumerate() {
        fields.set_elem(i, eid);
    }
    fields.set_coll_len(elems.len());
    if unmodifiable {
        fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);
    }
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"), fields })
}

fn unique_elems(vm: &mut Vm, elems: &[u32]) -> Vec<u32> {
    let mut unique: Vec<u32> = Vec::new();
    for &eid in elems {
        if !unique.iter().any(|&kept| stream_key_equal(vm, kept, eid)) {
            unique.push(eid);
        }
    }
    unique
}

fn make_map(vm: &mut Vm, factory: u32, concurrent: bool) -> Result<u32, String> {
    if factory != 0 {
        let id = invoke_instance_method(vm, factory, crate::vm::METHOD_GET, &[])? as u32;
        if id == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }
        return Ok(id);
    }
    let class = if concurrent { "Ljava/util/concurrent/ConcurrentHashMap;" } else { "Ljava/util/HashMap;" };
    Ok(vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class), fields: crate::vm::InstanceFields::default() }))
}

fn map_put(vm: &mut Vm, map: u32, key: u32, value: u32) -> Result<(), String> {
    invoke_instance_method(vm, map, "put", &[key, value])?;
    Ok(())
}

fn downstream_or_list(vm: &mut Vm, downstream: u32) -> u32 {
    if downstream != 0 {
        downstream
    } else {
        alloc_collector(vm, "Ljava/util/stream/Collectors$ToList;", &[])
    }
}

pub(super) fn apply_collector(vm: &mut Vm, collector_id: u32, elems: &[u32]) -> Result<u32, String> {
    let collector_class = match vm.heap.get(collector_id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        _ => "",
    };
    let f0 = collector_field(vm, collector_id, "f0");
    let f1 = collector_field(vm, collector_id, "f1");
    let f2 = collector_field(vm, collector_id, "f2");
    let downstream = collector_field(vm, collector_id, "downstream");

    match collector_class {
        "Ljava/util/stream/Collectors$ToList;" => Ok(make_list(vm, elems, false)),
        "Ljava/util/stream/Collectors$ToUnmodifiableList;" => Ok(make_list(vm, elems, true)),
        "Ljava/util/stream/Collectors$ToSet;" => {
            let unique = unique_elems(vm, elems);
            Ok(make_set(vm, &unique, false))
        }
        "Ljava/util/stream/Collectors$ToUnmodifiableSet;" => {
            let unique = unique_elems(vm, elems);
            Ok(make_set(vm, &unique, true))
        }
        "Ljava/util/stream/Collectors$ToCollection;" => {
            if f0 == 0 {
                return Err("java.lang.NullPointerException".to_string());
            }
            let collection_id = invoke_instance_method(vm, f0, crate::vm::METHOD_GET, &[])? as u32;
            if collection_id == 0 {
                return Err("java.lang.NullPointerException".to_string());
            }
            for &eid in elems {
                invoke_instance_method(vm, collection_id, crate::vm::METHOD_ADD, &[eid])?;
            }
            Ok(collection_id)
        }
        "Ljava/util/stream/Collectors$Counting;" => Ok(box_value(vm, 1, elems.len() as u64)),
        "Ljava/util/stream/Collectors$Joining;" => {
            let delim = vm.heap.get_string(f0).unwrap_or("").to_string();
            let prefix = vm.heap.get_string(f1).unwrap_or("").to_string();
            let suffix = vm.heap.get_string(f2).unwrap_or("").to_string();
            let parts: Vec<String> = elems.iter().map(|&eid| value_to_string(vm, eid)).collect();
            Ok(vm.heap.alloc_string(&format!("{}{}{}", prefix, parts.join(&delim), suffix)))
        }
        "Ljava/util/stream/Collectors$ToMap;" | "Ljava/util/stream/Collectors$ToUnmodifiableMap;" => {
            // f0 keyFn, f1 valFn, f2 mergeFn, downstream map factory.
            let concurrent = collector_field(vm, collector_id, "concurrent") != 0;
            let map = make_map(vm, downstream, concurrent)?;
            let mut entries: Vec<(u32, u32)> = Vec::new();
            for &eid in elems {
                let key = invoke_instance_method(vm, f0, "apply", &[eid])? as u32;
                let value = invoke_instance_method(vm, f1, "apply", &[eid])? as u32;
                if value == 0 {
                    return Err("java.lang.NullPointerException".to_string());
                }
                if concurrent && key == 0 {
                    return Err("java.lang.NullPointerException".to_string());
                }
                let existing = entries.iter().position(|&(k, _)| stream_key_equal(vm, k, key));
                match existing {
                    Some(idx) => {
                        if f2 == 0 {
                            let message = format!(
                                "java.lang.IllegalStateException:Duplicate key {} (attempted merging values {} and {})",
                                value_to_string(vm, key),
                                value_to_string(vm, entries[idx].1),
                                value_to_string(vm, value)
                            );
                            return Err(message);
                        }
                        let merged = invoke_instance_method(vm, f2, "apply", &[entries[idx].1, value])? as u32;
                        if merged == 0 {
                            return Err("java.lang.NullPointerException".to_string());
                        }
                        entries[idx].1 = merged;
                        map_put(vm, map, entries[idx].0, merged)?;
                    }
                    None => {
                        entries.push((key, value));
                        map_put(vm, map, key, value)?;
                    }
                }
            }
            if collector_class.contains("Unmodifiable") {
                set_field(vm, map, crate::vm::FIELD_UNMODIFIABLE, 1);
            }
            Ok(map)
        }
        "Ljava/util/stream/Collectors$GroupingBy;" => {
            // f0 classifier, f1 map factory, downstream collector.
            let concurrent = collector_field(vm, collector_id, "concurrent") != 0;
            let mut groups: Vec<(u32, Vec<u32>)> = Vec::new();
            for &eid in elems {
                let key = invoke_instance_method(vm, f0, "apply", &[eid])? as u32;
                if key == 0 {
                    return Err("java.lang.NullPointerException".to_string());
                }
                match groups.iter().position(|(k, _)| stream_key_equal(vm, *k, key)) {
                    Some(idx) => groups[idx].1.push(eid),
                    None => groups.push((key, vec![eid])),
                }
            }
            let downstream_id = downstream_or_list(vm, downstream);
            let map = make_map(vm, f1, concurrent)?;
            for (key, group_elems) in &groups {
                let value = apply_collector(vm, downstream_id, group_elems)?;
                map_put(vm, map, *key, value)?;
            }
            Ok(map)
        }
        "Ljava/util/stream/Collectors$PartitioningBy;" => {
            let mut false_elems = Vec::new();
            let mut true_elems = Vec::new();
            for &eid in elems {
                if invoke_instance_method(vm, f0, "test", &[eid])? != 0 {
                    true_elems.push(eid);
                } else {
                    false_elems.push(eid);
                }
            }
            let downstream_id = downstream_or_list(vm, downstream);
            let map = make_map(vm, 0, false)?;
            let false_key = vm.get_static_field_resolved("Ljava/lang/Boolean;", "FALSE") as u32;
            let true_key = vm.get_static_field_resolved("Ljava/lang/Boolean;", "TRUE") as u32;
            let false_value = apply_collector(vm, downstream_id, &false_elems)?;
            map_put(vm, map, false_key, false_value)?;
            let true_value = apply_collector(vm, downstream_id, &true_elems)?;
            map_put(vm, map, true_key, true_value)?;
            Ok(map)
        }
        "Ljava/util/stream/Collectors$Mapping;" => {
            let mut mapped = Vec::with_capacity(elems.len());
            for &eid in elems {
                mapped.push(invoke_instance_method(vm, f0, "apply", &[eid])? as u32);
            }
            apply_collector(vm, downstream, &mapped)
        }
        "Ljava/util/stream/Collectors$Filtering;" => {
            let mut kept = Vec::new();
            for &eid in elems {
                if invoke_instance_method(vm, f0, "test", &[eid])? != 0 {
                    kept.push(eid);
                }
            }
            apply_collector(vm, downstream, &kept)
        }
        "Ljava/util/stream/Collectors$FlatMapping;" => {
            let mut flat = Vec::new();
            for &eid in elems {
                let inner_id = invoke_instance_method(vm, f0, "apply", &[eid])? as u32;
                if inner_id != 0 {
                    let (_, vals) = drain_stream(vm, inner_id)?;
                    flat.extend(vals.into_iter().map(|v| v as u32));
                }
            }
            apply_collector(vm, downstream, &flat)
        }
        "Ljava/util/stream/Collectors$Teeing;" => {
            // f0 merger, downstream first, f1 second.
            let first = apply_collector(vm, downstream, elems)?;
            let second = apply_collector(vm, f1, elems)?;
            Ok(invoke_instance_method(vm, f0, "apply", &[first, second])? as u32)
        }
        "Ljava/util/stream/Collectors$CollectingAndThen;" => {
            let result = apply_collector(vm, downstream, elems)?;
            Ok(invoke_instance_method(vm, f0, "apply", &[result])? as u32)
        }
        "Ljava/util/stream/Collectors$MinBy;" | "Ljava/util/stream/Collectors$MaxBy;" => {
            let want_min = collector_class.contains("MinBy");
            let mut best: Option<u32> = None;
            for &eid in elems {
                best = Some(match best {
                    None => eid,
                    Some(b) => {
                        let cmp = (invoke_instance_method(vm, f0, "compare", &[eid, b])? as i32).cmp(&0);
                        if (want_min && cmp == std::cmp::Ordering::Less) || (!want_min && cmp == std::cmp::Ordering::Greater) { eid } else { b }
                    }
                });
            }
            Ok(make_optional(vm, best))
        }
        "Ljava/util/stream/Collectors$Summing;" | "Ljava/util/stream/Collectors$Averaging;" | "Ljava/util/stream/Collectors$Summarizing;" => {
            let kind = collector_field(vm, collector_id, "kind") as u8;
            let mut vals = Vec::with_capacity(elems.len());
            for &eid in elems {
                vals.push(prim_mask(kind, invoke_instance_method(vm, f0, prim_apply(kind), &[eid])?));
            }
            if collector_class.contains("Summarizing") {
                return Ok(make_summary(vm, kind, &vals));
            }
            if collector_class.contains("Averaging") {
                let avg = if vals.is_empty() {
                    0.0
                } else {
                    let sum: f64 = vals.iter().map(|&v| match kind {
                        0 => v as u32 as i32 as f64,
                        1 => v as i64 as f64,
                        _ => f64::from_bits(v),
                    }).sum();
                    sum / vals.len() as f64
                };
                return Ok(box_value(vm, 2, avg.to_bits()));
            }
            let sum = match kind {
                0 => vals.iter().map(|&v| v as u32 as i32).sum::<i32>() as u32 as u64,
                1 => vals.iter().map(|&v| v as i64).sum::<i64>() as u64,
                _ => vals.iter().map(|&v| f64::from_bits(v)).sum::<f64>().to_bits(),
            };
            Ok(box_value(vm, kind, sum))
        }
        "Ljava/util/stream/Collectors$Reducing;" => {
            // Mode 0: operator only, Optional result. Mode 1:
            // identity plus operator. Mode 2: identity, mapper,
            // operator. Identity rides in f1, mapper in f2.
            let mode = collector_field(vm, collector_id, "mode");
            let mut acc = if mode == 0 { None } else { Some(f1) };
            for &eid in elems {
                let value = if mode == 2 { invoke_instance_method(vm, f2, "apply", &[eid])? as u32 } else { eid };
                acc = Some(match acc {
                    None => value,
                    Some(a) => invoke_instance_method(vm, f0, "apply", &[a, value])? as u32,
                });
            }
            if mode == 0 {
                Ok(make_optional(vm, acc))
            } else {
                Ok(acc.unwrap_or(0))
            }
        }
        "Ljava/util/stream/Collectors$Custom;" => {
            let container = invoke_instance_method(vm, f0, crate::vm::METHOD_GET, &[])? as u32;
            for &eid in elems {
                invoke_instance_method(vm, f1, crate::vm::METHOD_ACCEPT, &[container, eid])?;
            }
            if downstream != 0 {
                Ok(invoke_instance_method(vm, downstream, "apply", &[container])? as u32)
            } else {
                Ok(container)
            }
        }
        _ => {
            // A guest Collector implementation: run its own
            // supplier, accumulator, and finisher. The combiner is
            // not needed for a sequential pull.
            let supplier = invoke_instance_method(vm, collector_id, "supplier", &[])? as u32;
            let container = invoke_instance_method(vm, supplier, crate::vm::METHOD_GET, &[])? as u32;
            let accumulator = invoke_instance_method(vm, collector_id, "accumulator", &[])? as u32;
            for &eid in elems {
                invoke_instance_method(vm, accumulator, crate::vm::METHOD_ACCEPT, &[container, eid])?;
            }
            let finisher = invoke_instance_method(vm, collector_id, "finisher", &[])? as u32;
            Ok(invoke_instance_method(vm, finisher, "apply", &[container])? as u32)
        }
    }
}


#[cold]
#[inline(never)]
pub(super) fn stream_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    // Spliterator and its factory keep their own arms.
    match (clean, ctx.method) {
        ("java/util/Spliterator", "characteristics") => {
            let (_, _, characteristics) = spliterator_parts(ctx.vm, ctx.this());
            return Some(Ok(Some(characteristics as u64)));
        }
        ("java/util/Spliterator", "hasCharacteristics") => {
            let (_, _, characteristics) = spliterator_parts(ctx.vm, ctx.this());
            return Some(Ok(Some(if characteristics & ctx.arg(1) == ctx.arg(1) { 1 } else { 0 })));
        }
        ("java/util/Spliterator", "estimateSize") | ("java/util/Spliterator", "getExactSizeIfKnown") => {
            if spliterator_iterator(ctx.vm, ctx.this()) != 0 {
                let (_, _, characteristics) = spliterator_parts(ctx.vm, ctx.this());
                if characteristics & SPLITERATOR_SIZED == 0 {
                    return Some(Ok(Some(if ctx.method == "getExactSizeIfKnown" { u64::MAX } else { i64::MAX as u64 })));
                }
            }
            let (elems, cursor, characteristics) = spliterator_parts(ctx.vm, ctx.this());
            if ctx.method == "getExactSizeIfKnown" && characteristics & SPLITERATOR_SIZED == 0 {
                return Some(Ok(Some(u64::MAX)));
            }
            return Some(Ok(Some(elems.len().saturating_sub(cursor as usize) as u64)));
        }
        ("java/util/Spliterator", "tryAdvance") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if consumer_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let iterator_id = spliterator_iterator(ctx.vm, this_id);
            if iterator_id != 0 {
                let item = match invoke_instance_method(ctx.vm, iterator_id, "hasNext", &[]) {
                    Ok(0) => return Some(Ok(Some(0))),
                    Ok(_) => match invoke_instance_method(ctx.vm, iterator_id, crate::vm::METHOD_NEXT, &[]) {
                        Ok(item) => item as u32,
                        Err(e) => return Some(Err(e)),
                    },
                    Err(e) => return Some(Err(e)),
                };
                ctx.vm.pin_root(item);
                let accepted = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]);
                ctx.vm.unpin_root(item);
                return Some(match accepted {
                    Ok(_) => Ok(Some(1)),
                    Err(e) => Err(e),
                });
            }
            let (elems, cursor, _) = spliterator_parts(ctx.vm, this_id);
            if (cursor as usize) >= elems.len() {
                return Some(Ok(Some(0)));
            }
            let item = elems[cursor as usize];
            spliterator_set_cursor(ctx.vm, this_id, cursor + 1);
            ctx.vm.pin_root(this_id);
            ctx.vm.pin_root(item);
            let accepted = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]);
            ctx.vm.unpin_root(item);
            ctx.vm.unpin_root(this_id);
            return Some(match accepted {
                Ok(_) => Ok(Some(1)),
                Err(e) => Err(e),
            });
        }
        ("java/util/Spliterator", "forEachRemaining") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if consumer_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let iterator_id = spliterator_iterator(ctx.vm, this_id);
            if iterator_id != 0 {
                loop {
                    let item = match invoke_instance_method(ctx.vm, iterator_id, "hasNext", &[]) {
                        Ok(0) => break,
                        Ok(_) => match invoke_instance_method(ctx.vm, iterator_id, crate::vm::METHOD_NEXT, &[]) {
                            Ok(item) => item as u32,
                            Err(e) => return Some(Err(e)),
                        },
                        Err(e) => return Some(Err(e)),
                    };
                    ctx.vm.pin_root(item);
                    let accepted = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]);
                    ctx.vm.unpin_root(item);
                    if let Err(e) = accepted {
                        return Some(Err(e));
                    }
                }
                return Some(ctx.ok_void());
            }
            let (elems, cursor, _) = spliterator_parts(ctx.vm, this_id);
            spliterator_set_cursor(ctx.vm, this_id, elems.len() as u32);
            let checkpoint = ctx.vm.pin_checkpoint();
            for &item in &elems[cursor as usize..] {
                ctx.vm.pin_root(item);
            }
            ctx.vm.pin_root(this_id);
            let mut result = Ok(());
            for &item in &elems[cursor as usize..] {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]) {
                    result = Err(e);
                    break;
                }
            }
            ctx.vm.unpin_to(checkpoint);
            return Some(match result {
                Ok(()) => ctx.ok_void(),
                Err(e) => Err(e),
            });
        }
        ("java/util/Spliterator", "trySplit") => {
            let this_id = ctx.this();
            let iterator_id = spliterator_iterator(ctx.vm, this_id);
            if iterator_id != 0 {
                // JDK IteratorSpliterator.trySplit drains a batch
                // (1024, growing) into an array spliterator.
                let mut batch = Vec::new();
                while batch.len() < 1024 {
                    match invoke_instance_method(ctx.vm, iterator_id, "hasNext", &[]) {
                        Ok(0) => break,
                        Ok(_) => match invoke_instance_method(ctx.vm, iterator_id, crate::vm::METHOD_NEXT, &[]) {
                            Ok(item) => batch.push(item as u32),
                            Err(e) => return Some(Err(e)),
                        },
                        Err(e) => return Some(Err(e)),
                    }
                }
                if batch.is_empty() {
                    return Some(Ok(Some(0)));
                }
                let (_, _, characteristics) = spliterator_parts(ctx.vm, this_id);
                let id = alloc_spliterator(ctx.vm, batch, characteristics | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
                return Some(Ok(Some(id as u64)));
            }
            let (elems, cursor, characteristics) = spliterator_parts(ctx.vm, this_id);
            let remaining = elems.len().saturating_sub(cursor as usize);
            if remaining < 2 {
                return Some(Ok(Some(0)));
            }
            let split = cursor as usize + remaining / 2;
            spliterator_set_cursor(ctx.vm, this_id, split as u32);
            let id = alloc_spliterator(ctx.vm, elems[cursor as usize..split].to_vec(), characteristics);
            return Some(Ok(Some(id as u64)));
        }
        ("java/util/Spliterator", "getComparator") => return Some(Ok(Some(0))),
        ("java/util/Spliterators", crate::vm::METHOD_ITERATOR) => {
            return Some(match collect_spliterator(ctx.vm, ctx.arg(0)) {
                Ok(elems) => Ok(Some(make_stream_iterator(ctx.vm, KIND_OBJECT, elems.into_iter().map(|id| id as u64).collect()) as u64)),
                Err(e) => Err(e),
            });
        }
        ("java/util/Spliterators", "emptySpliterator") => {
            let id = alloc_spliterator(ctx.vm, Vec::new(), SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
            return Some(Ok(Some(id as u64)));
        }
        ("java/util/Spliterators", "spliteratorUnknownSize") => {
            let iterator_id = ctx.arg(0);
            if iterator_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let characteristics = ctx.arg(1) & !(SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
            let id = alloc_iterator_spliterator(ctx.vm, iterator_id, characteristics);
            return Some(Ok(Some(id as u64)));
        }
        ("java/util/Spliterators", "spliterator") => {
            // (Iterator, long, int), (Collection, int), (Object[], int)
            let sig = ctx.sig.unwrap_or("");
            if sig.starts_with("(Ljava/util/Iterator;") {
                let iterator_id = ctx.arg(0);
                if iterator_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                let characteristics = ctx.arg(3) | SPLITERATOR_SIZED;
                let id = alloc_iterator_spliterator(ctx.vm, iterator_id, characteristics);
                return Some(Ok(Some(id as u64)));
            }
            if sig.starts_with("(Ljava/util/Collection;") {
                let elems = get_collection_items(ctx.vm, ctx.arg(0));
                let id = alloc_spliterator(ctx.vm, elems, ctx.arg(1) | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
                return Some(Ok(Some(id as u64)));
            }
            if sig.starts_with("([Ljava/lang/Object;") {
                let elems = get_collection_items(ctx.vm, ctx.arg(0));
                let id = alloc_spliterator(ctx.vm, elems, ctx.arg(1) | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
                return Some(Ok(Some(id as u64)));
            }
            return None;
        }
        _ => {}
    }

    if clean == "java/util/stream/Collectors" {
        return collectors_invoke(ctx);
    }
    if clean == "java/util/stream/Collector" {
        // Collector.of(supplier, accumulator, combiner[, finisher,
        // characteristics...])
        if ctx.method != "of" || ctx.arg(0) == 0 || ctx.arg(1) == 0 || ctx.arg(2) == 0 {
            return None;
        }
        let finisher = if ctx.sig.unwrap_or("").contains("Function") { ctx.arg(3) } else { 0 };
        let id = alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$Custom;", &[("f0", ctx.arg(0)), ("f1", ctx.arg(1)), ("f2", ctx.arg(2)), ("downstream", finisher)]);
        return Some(Ok(Some(id as u64)));
    }
    if clean == "java/util/stream/StreamSupport" {
        return stream_support_invoke(ctx);
    }
    if let Some(builder_kind) = builder_kind(clean) {
        return builder_invoke(builder_kind, ctx);
    }
    if let Some(stats_kind) = summary_kind(clean) {
        return summary_invoke(stats_kind, ctx);
    }

    // BaseStream operations apply to whichever kind the receiver is.
    let kind = if clean == "java/util/stream/BaseStream" {
        data_of(ctx.vm, ctx.this()).map(|data| data.kind).unwrap_or(KIND_OBJECT)
    } else {
        stream_kind(clean)?
    };
    let this_id = ctx.this();
    let sig = ctx.sig.unwrap_or("");

    match ctx.method {
        // Factories. Static calls carry the first argument in slot 0.
        "of" => {
            let vals: Vec<u64> = if sig.starts_with("([") {
                match kind {
                    0 => int_array_vals(ctx.vm, ctx.arg(0)).into_iter().map(|v| v as u64).collect(),
                    1 => long_array_vals(ctx.vm, ctx.arg(0)),
                    2 => double_array_vals(ctx.vm, ctx.arg(0)),
                    _ => object_array_elems(ctx.vm, ctx.arg(0)).into_iter().map(|id| id as u64).collect(),
                }
            } else if kind == 1 || kind == 2 {
                vec![ctx.arg_u64(0)]
            } else {
                vec![ctx.arg(0) as u64]
            };
            Some(Ok(Some(alloc_data(ctx.vm, StreamData::elems(kind, vals)) as u64)))
        }
        "empty" => Some(Ok(Some(alloc_data(ctx.vm, StreamData::elems(kind, Vec::new())) as u64))),
        "ofNullable" if kind == KIND_OBJECT => {
            let single = ctx.arg(0);
            let elems = if single == 0 { Vec::new() } else { vec![single as u64] };
            Some(Ok(Some(alloc_data(ctx.vm, StreamData::elems(kind, elems)) as u64)))
        }
        "concat" => {
            let (a, b) = (ctx.arg(0), ctx.arg(1));
            if a == 0 || b == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            // Linking both sides operates upon them at once.
            if let Err(e) = mark_used(ctx.vm, a).and_then(|_| mark_used(ctx.vm, b)) {
                return Some(Err(e));
            }
            let data = StreamData { kind, source: StreamSource::Concat(a, b), ops: Vec::new(), used: false, close_handlers: Vec::new() };
            let id = alloc_data(ctx.vm, data);
            if ctx.vm.parallel_streams.contains(&a) || ctx.vm.parallel_streams.contains(&b) {
                ctx.vm.parallel_streams.insert(id);
            }
            Some(Ok(Some(id as u64)))
        }
        "iterate" => {
            let (seed, pred, next_fn) = if kind == KIND_OBJECT && sig.contains("Predicate") {
                (ctx.arg(0) as u64, ctx.arg(1), ctx.arg(2))
            } else if kind == 1 || kind == 2 {
                (ctx.arg_u64(0), 0, ctx.arg(2))
            } else {
                (ctx.arg(0) as u64, 0, ctx.arg(1))
            };
            if next_fn == 0 || (sig.contains("Predicate") && pred == 0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let data = StreamData { kind, source: StreamSource::Iterate { seed, next_fn, pred, kind }, ops: Vec::new(), used: false, close_handlers: Vec::new() };
            Some(Ok(Some(alloc_data(ctx.vm, data) as u64)))
        }
        "generate" => {
            let supplier = ctx.arg(0);
            if supplier == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let data = StreamData { kind, source: StreamSource::Generate(supplier, kind), ops: Vec::new(), used: false, close_handlers: Vec::new() };
            Some(Ok(Some(alloc_data(ctx.vm, data) as u64)))
        }
        "builder" => {
            let stream_id = alloc_data(ctx.vm, StreamData::elems(kind, Vec::new()));
            let class = match kind {
                0 => "Ljava/util/stream/IntStream$Builder;",
                1 => "Ljava/util/stream/LongStream$Builder;",
                2 => "Ljava/util/stream/DoubleStream$Builder;",
                _ => "Ljava/util/stream/Stream$Builder;",
            };
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TARGET.to_string(), stream_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class), fields: fields.into() });
            Some(Ok(Some(id as u64)))
        }
        "range" | "rangeClosed" if kind == 0 || kind == 1 => {
            let inclusive = ctx.method == "rangeClosed";
            let (start, end) = if kind == 0 {
                (ctx.arg(0) as i32 as i64, ctx.arg(1) as i32 as i64)
            } else {
                (ctx.arg_u64(0) as i64, ctx.arg_u64(2) as i64)
            };
            let data = StreamData { kind, source: StreamSource::Range(start, end, inclusive, kind), ops: Vec::new(), used: false, close_handlers: Vec::new() };
            Some(Ok(Some(alloc_data(ctx.vm, data) as u64)))
        }

        // Intermediate operations: append an op, run nothing.
        "filter" | "peek" | "takeWhile" | "dropWhile" => {
            let f = ctx.arg(1);
            if f == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let op = match ctx.method {
                "filter" => StreamOp::Filter(f, kind),
                "peek" => StreamOp::Peek(f, kind),
                "takeWhile" => StreamOp::TakeWhile(f, kind),
                _ => StreamOp::DropWhile(f, kind),
            };
            Some(intermediate(ctx, op, kind).map(Some))
        }
        "map" | "mapToInt" | "mapToLong" | "mapToDouble" | "mapToObj" => {
            let to = match ctx.method {
                "map" => kind,
                "mapToInt" => 0,
                "mapToLong" => 1,
                "mapToDouble" => 2,
                _ => KIND_OBJECT,
            };
            if (to == kind && ctx.method != "map") || (kind == KIND_OBJECT && ctx.method == "mapToObj") {
                return None;
            }
            let f = ctx.arg(1);
            if f == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            Some(intermediate(ctx, StreamOp::Map(f, kind, to), to).map(Some))
        }
        "flatMap" | "flatMapToInt" | "flatMapToLong" | "flatMapToDouble" => {
            let to = match ctx.method {
                "flatMap" => kind,
                "flatMapToInt" => 0,
                "flatMapToLong" => 1,
                _ => 2,
            };
            if to == kind && ctx.method != "flatMap" {
                return None;
            }
            let f = ctx.arg(1);
            if f == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            Some(intermediate(ctx, StreamOp::FlatMap(f, kind, to), to).map(Some))
        }
        "boxed" if kind != KIND_OBJECT => Some(intermediate(ctx, StreamOp::Map(0, kind, KIND_OBJECT), KIND_OBJECT).map(Some)),
        "asLongStream" if kind == 0 => Some(intermediate(ctx, StreamOp::Map(0, kind, 1), 1).map(Some)),
        "asDoubleStream" if kind == 0 || kind == 1 => Some(intermediate(ctx, StreamOp::Map(0, kind, 2), 2).map(Some)),
        "distinct" => Some(intermediate(ctx, StreamOp::Distinct(kind), kind).map(Some)),
        "sorted" => {
            let comp = if kind == KIND_OBJECT && ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            Some(intermediate(ctx, StreamOp::Sorted(comp, kind), kind).map(Some))
        }
        "limit" | "skip" => {
            let n = ctx.arg_u64(1) as i64;
            if n < 0 {
                return Some(Err(format!("java.lang.IllegalArgumentException:{}", n)));
            }
            let op = if ctx.method == "limit" { StreamOp::Limit(n as u64) } else { StreamOp::Skip(n as u64) };
            Some(intermediate(ctx, op, kind).map(Some))
        }
        "sequential" | "parallel" | "unordered" => {
            if ctx.method == "parallel" {
                ctx.vm.parallel_streams.insert(this_id);
            } else if ctx.method == "sequential" {
                ctx.vm.parallel_streams.remove(&this_id);
            }
            Some(Ok(Some(this_id as u64)))
        }
        "isParallel" => Some(Ok(Some(ctx.vm.parallel_streams.contains(&this_id) as u64))),
        "onClose" => {
            let handler = ctx.arg(1);
            if handler == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            if let Some(DalvikObject::Native(NativeResource::Stream(data))) = ctx.vm.heap.get_mut(this_id) {
                if data.used {
                    return Some(Err(STREAM_USED.to_string()));
                }
                data.close_handlers.push(handler);
            }
            Some(Ok(Some(this_id as u64)))
        }
        "close" => {
            let handlers = match ctx.vm.heap.get_mut(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(data))) => {
                    data.used = true;
                    std::mem::take(&mut data.close_handlers)
                }
                _ => Vec::new(),
            };
            let mut first_err = None;
            for handler in handlers {
                if let Err(e) = invoke_instance_method(ctx.vm, handler, "run", &[]) {
                    first_err.get_or_insert(e);
                }
            }
            Some(match first_err {
                Some(e) => Err(e),
                None => ctx.ok_void(),
            })
        }

        // Terminal operations: pull, stopping early where the JDK
        // short-circuits.
        "count" => {
            let data = match mark_used(ctx.vm, this_id) {
                Ok(data) => data,
                Err(e) => return Some(Err(e)),
            };
            if let Some(size) = known_size(ctx.vm, &data, 0) {
                return Some(Ok(Some(size)));
            }
            ctx.vm.pin_root(this_id);
            let result = pull_from_data(ctx.vm, data).and_then(|mut pull| {
                let mut n = 0u64;
                while pull.next(ctx.vm)?.is_some() {
                    n += 1;
                }
                Ok(n)
            });
            ctx.vm.unpin_root(this_id);
            Some(result.map(Some))
        }
        "forEach" | "forEachOrdered" => {
            let consumer = ctx.arg(1);
            if consumer == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let result = run_terminal(ctx.vm, this_id, |vm, pull| {
                while let Some(v) = pull.next(vm)? {
                    call_value(vm, consumer, crate::vm::METHOD_ACCEPT, kind, v)?;
                }
                Ok(())
            });
            Some(match result {
                Ok(()) => ctx.ok_void(),
                Err(e) => Err(e),
            })
        }
        "anyMatch" | "allMatch" | "noneMatch" => {
            let pred = ctx.arg(1);
            if pred == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let method = ctx.method;
            let result = run_terminal(ctx.vm, this_id, |vm, pull| {
                while let Some(v) = pull.next(vm)? {
                    let matched = call_value(vm, pred, "test", kind, v)? != 0;
                    match (method, matched) {
                        ("anyMatch", true) => return Ok(true),
                        ("allMatch", false) => return Ok(false),
                        ("noneMatch", true) => return Ok(false),
                        _ => {}
                    }
                }
                Ok(method != "anyMatch")
            });
            Some(result.map(|b| Some(b as u64)))
        }
        "findFirst" | "findAny" => {
            let result = run_terminal(ctx.vm, this_id, |vm, pull| pull.next(vm));
            Some(match result {
                Ok(found) => {
                    let id = if kind == KIND_OBJECT { make_optional(ctx.vm, found.map(|v| v as u32)) } else { make_prim_optional(ctx.vm, kind, found) };
                    Ok(Some(id as u64))
                }
                Err(e) => Err(e),
            })
        }
        "reduce" => {
            let binary_form = sig.starts_with("(Ljava/util/function/BinaryOperator;")
                || sig.starts_with("(Ljava/util/function/IntBinaryOperator;")
                || sig.starts_with("(Ljava/util/function/LongBinaryOperator;")
                || sig.starts_with("(Ljava/util/function/DoubleBinaryOperator;");
            if binary_form {
                let op = ctx.arg(1);
                let result = run_terminal(ctx.vm, this_id, |vm, pull| {
                    let mut acc = pull.next(vm)?;
                    while let Some(v) = pull.next(vm)? {
                        let a = acc.unwrap_or(0);
                        acc = Some(if kind == KIND_OBJECT {
                            invoke_instance_method(vm, op, "apply", &[a as u32, v as u32])? as u32 as u64
                        } else {
                            prim_mask(kind, prim_binary(vm, op, kind, a, v)?)
                        });
                    }
                    Ok(acc)
                });
                return Some(match result {
                    Ok(found) => {
                        let id = if kind == KIND_OBJECT { make_optional(ctx.vm, found.map(|v| v as u32)) } else { make_prim_optional(ctx.vm, kind, found) };
                        Ok(Some(id as u64))
                    }
                    Err(e) => Err(e),
                });
            }
            // Identity forms: reduce(identity, accumulator) and the
            // three-argument object form, whose combiner a
            // sequential pull never needs.
            let (identity, op) = if kind == 1 || kind == 2 {
                (ctx.arg_u64(1), ctx.arg(3))
            } else {
                (ctx.arg(1) as u64, ctx.arg(2))
            };
            let result = run_terminal(ctx.vm, this_id, |vm, pull| {
                let mut acc = identity;
                while let Some(v) = pull.next(vm)? {
                    acc = if kind == KIND_OBJECT {
                        invoke_instance_method(vm, op, "apply", &[acc as u32, v as u32])? as u32 as u64
                    } else {
                        prim_mask(kind, prim_binary(vm, op, kind, acc, v)?)
                    };
                }
                Ok(acc)
            });
            Some(result.map(Some))
        }
        "collect" => {
            if sig.contains("Supplier") {
                // collect(supplier, accumulator, combiner)
                let (supplier, accumulator) = (ctx.arg(1), ctx.arg(2));
                let result = run_terminal(ctx.vm, this_id, |vm, pull| {
                    let container = invoke_instance_method(vm, supplier, crate::vm::METHOD_GET, &[])? as u32;
                    while let Some(v) = pull.next(vm)? {
                        if kind == KIND_OBJECT || kind == 0 {
                            invoke_instance_method(vm, accumulator, crate::vm::METHOD_ACCEPT, &[container, v as u32])?;
                        } else {
                            invoke_instance_method(vm, accumulator, crate::vm::METHOD_ACCEPT, &[container, v as u32, (v >> 32) as u32])?;
                        }
                    }
                    Ok(container)
                });
                return Some(result.map(|id| Some(id as u64)));
            }
            if kind != KIND_OBJECT {
                return None;
            }
            let collector_id = ctx.arg(1);
            let result = drain_stream(ctx.vm, this_id).and_then(|(_, vals)| {
                let elems: Vec<u32> = vals.into_iter().map(|v| v as u32).collect();
                apply_collector(ctx.vm, collector_id, &elems)
            });
            Some(result.map(|id| Some(id as u64)))
        }
        "min" | "max" => {
            let want_min = ctx.method == "min";
            let comp = if kind == KIND_OBJECT { ctx.arg(1) } else { 0 };
            if kind == KIND_OBJECT && comp == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let result = run_terminal(ctx.vm, this_id, |vm, pull| {
                let mut best: Option<u64> = None;
                while let Some(v) = pull.next(vm)? {
                    best = Some(match best {
                        None => v,
                        Some(b) => {
                            let cmp = match kind {
                                0 => (v as u32 as i32).cmp(&(b as u32 as i32)),
                                1 => (v as i64).cmp(&(b as i64)),
                                2 => {
                                    let (x, y) = (f64::from_bits(v), f64::from_bits(b));
                                    if x.is_nan() || y.is_nan() {
                                        // Math.min/max propagate NaN.
                                        return Ok(Some(f64::NAN.to_bits()));
                                    }
                                    x.total_cmp(&y)
                                }
                                _ => (invoke_instance_method(vm, comp, "compare", &[v as u32, b as u32])? as i32).cmp(&0),
                            };
                            if (want_min && cmp == std::cmp::Ordering::Less) || (!want_min && cmp == std::cmp::Ordering::Greater) { v } else { b }
                        }
                    });
                }
                Ok(best)
            });
            Some(match result {
                Ok(found) => {
                    let id = if kind == KIND_OBJECT { make_optional(ctx.vm, found.map(|v| v as u32)) } else { make_prim_optional(ctx.vm, kind, found) };
                    Ok(Some(id as u64))
                }
                Err(e) => Err(e),
            })
        }
        "sum" if kind != KIND_OBJECT => {
            let result = run_terminal(ctx.vm, this_id, |vm, pull| {
                let mut int_sum = 0i32;
                let mut long_sum = 0i64;
                let mut double_sum = 0f64;
                while let Some(v) = pull.next(vm)? {
                    match kind {
                        0 => int_sum = int_sum.wrapping_add(v as u32 as i32),
                        1 => long_sum = long_sum.wrapping_add(v as i64),
                        _ => double_sum += f64::from_bits(v),
                    }
                }
                Ok(match kind {
                    0 => int_sum as u32 as u64,
                    1 => long_sum as u64,
                    _ => double_sum.to_bits(),
                })
            });
            Some(result.map(Some))
        }
        "average" if kind != KIND_OBJECT => {
            let result = run_terminal(ctx.vm, this_id, |vm, pull| {
                let mut sum = 0f64;
                let mut n = 0u64;
                while let Some(v) = pull.next(vm)? {
                    sum += match kind {
                        0 => v as u32 as i32 as f64,
                        1 => v as i64 as f64,
                        _ => f64::from_bits(v),
                    };
                    n += 1;
                }
                Ok(if n == 0 { None } else { Some(sum / n as f64) })
            });
            Some(match result {
                Ok(avg) => Ok(Some(make_optional_double(ctx.vm, avg) as u64)),
                Err(e) => Err(e),
            })
        }
        "summaryStatistics" if kind != KIND_OBJECT => {
            let result = drain_stream(ctx.vm, this_id);
            Some(match result {
                Ok((_, vals)) => Ok(Some(make_summary(ctx.vm, kind, &vals) as u64)),
                Err(e) => Err(e),
            })
        }
        "toArray" => {
            let generator = if kind == KIND_OBJECT && sig.contains("IntFunction") { ctx.arg(1) } else { 0 };
            let result = drain_stream(ctx.vm, this_id);
            let vals = match result {
                Ok((_, vals)) => vals,
                Err(e) => return Some(Err(e)),
            };
            if generator != 0 {
                let arr_id = match invoke_instance_method(ctx.vm, generator, "apply", &[vals.len() as u32]) {
                    Ok(r) => r as u32,
                    Err(e) => return Some(Err(e)),
                };
                if arr_id != 0 {
                    if let Some(DalvikObject::Array { data: ArrayData::Object(data), .. }) = ctx.vm.heap.get_mut(arr_id) {
                        for (i, &v) in vals.iter().enumerate() {
                            if i < data.len() {
                                data[i] = v as u32;
                            }
                        }
                    }
                    return Some(Ok(Some(arr_id as u64)));
                }
                return Some(Ok(Some(0)));
            }
            let (element_type, data) = match kind {
                0 => ("I", ArrayData::Int(vals.into_iter().map(|v| v as u32 as i32).collect())),
                1 => ("J", ArrayData::Long(vals.into_iter().map(|v| v as i64).collect())),
                2 => ("D", ArrayData::Double(vals.into_iter().map(f64::from_bits).collect())),
                _ => ("Ljava/lang/Object;", ArrayData::Object(vals.into_iter().map(|v| v as u32).collect())),
            };
            let id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name(element_type), data });
            Some(Ok(Some(id as u64)))
        }
        "iterator" => {
            let result = drain_stream(ctx.vm, this_id);
            Some(match result {
                Ok((kind, vals)) => Ok(Some(make_stream_iterator(ctx.vm, kind, vals) as u64)),
                Err(e) => Err(e),
            })
        }
        "spliterator" => {
            let result = drain_stream(ctx.vm, this_id);
            Some(match result {
                Ok((kind, vals)) => {
                    let elems: Vec<u32> = if kind == KIND_OBJECT {
                        vals.into_iter().map(|v| v as u32).collect()
                    } else {
                        vals.into_iter().map(|v| box_value(ctx.vm, kind, v)).collect()
                    };
                    Ok(Some(alloc_spliterator(ctx.vm, elems, SPLITERATOR_ORDERED | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED) as u64))
                }
                Err(e) => Err(e),
            })
        }
        _ => None,
    }
}

fn builder_kind(clean: &str) -> Option<u8> {
    match clean {
        "java/util/stream/IntStream$Builder" => Some(0),
        "java/util/stream/LongStream$Builder" => Some(1),
        "java/util/stream/DoubleStream$Builder" => Some(2),
        "java/util/stream/Stream$Builder" => Some(KIND_OBJECT),
        _ => None,
    }
}

fn builder_invoke(kind: u8, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let this_id = ctx.this();
    let stream_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_TARGET);
    let built = field_u32(ctx.vm, this_id, "built") != 0;
    match ctx.method {
        "add" | "accept" => {
            if built {
                return Some(Err("java.lang.IllegalStateException".to_string()));
            }
            let value = if kind == 1 || kind == 2 { ctx.arg_u64(1) } else { ctx.arg(1) as u64 };
            if let Some(DalvikObject::Native(NativeResource::Stream(data))) = ctx.vm.heap.get_mut(stream_id)
                && let StreamSource::Elems(elems) = &mut data.source {
                elems.push(value);
            }
            if ctx.method == "add" {
                Some(Ok(Some(this_id as u64)))
            } else {
                Some(ctx.ok_void())
            }
        }
        "build" => {
            if built {
                return Some(Err("java.lang.IllegalStateException".to_string()));
            }
            set_field(ctx.vm, this_id, "built", 1);
            Some(Ok(Some(stream_id as u64)))
        }
        _ => None,
    }
}

fn stream_support_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let kind = match ctx.method {
        "stream" => KIND_OBJECT,
        "intStream" => 0,
        "longStream" => 1,
        "doubleStream" => 2,
        _ => return None,
    };
    let sig = ctx.sig.unwrap_or("");
    let (source, parallel) = if sig.starts_with("(Ljava/util/function/Supplier;") {
        (StreamSource::SpliteratorSupplier(ctx.arg(0)), ctx.arg(3) != 0)
    } else {
        (StreamSource::Spliterator(ctx.arg(0)), ctx.arg(1) != 0)
    };
    let data = StreamData { kind, source, ops: Vec::new(), used: false, close_handlers: Vec::new() };
    let id = alloc_data(ctx.vm, data);
    if parallel {
        ctx.vm.parallel_streams.insert(id);
    }
    Some(Ok(Some(id as u64)))
}

fn summary_kind(clean: &str) -> Option<u8> {
    match clean {
        "java/util/IntSummaryStatistics" => Some(0),
        "java/util/LongSummaryStatistics" => Some(1),
        "java/util/DoubleSummaryStatistics" => Some(2),
        _ => None,
    }
}

// Summary statistics ride in instance fields: count and sum as wide
// pairs, min and max as raw value words, present once count > 0.
pub(super) fn make_summary(vm: &mut Vm, kind: u8, vals: &[u64]) -> u32 {
    let class = match kind {
        0 => "Ljava/util/IntSummaryStatistics;",
        1 => "Ljava/util/LongSummaryStatistics;",
        _ => "Ljava/util/DoubleSummaryStatistics;",
    };
    let mut fields = crate::hash::InternalMap::default();
    let count = vals.len() as u64;
    fields.insert("count".to_string(), count as u32);
    fields.insert("countHigh".to_string(), (count >> 32) as u32);
    let (sum, min, max) = summary_values(kind, vals);
    fields.insert("sum".to_string(), sum as u32);
    fields.insert("sumHigh".to_string(), (sum >> 32) as u32);
    fields.insert("min".to_string(), min as u32);
    fields.insert("minHigh".to_string(), (min >> 32) as u32);
    fields.insert("max".to_string(), max as u32);
    fields.insert("maxHigh".to_string(), (max >> 32) as u32);
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class), fields: fields.into() })
}

fn summary_values(kind: u8, vals: &[u64]) -> (u64, u64, u64) {
    if vals.is_empty() {
        // JDK empty statistics: min is the type maximum, max the
        // type minimum, sum zero.
        return match kind {
            0 => (0, i32::MAX as u32 as u64, i32::MIN as u32 as u64),
            1 => (0, i64::MAX as u64, i64::MIN as u64),
            _ => (0f64.to_bits(), f64::INFINITY.to_bits(), f64::NEG_INFINITY.to_bits()),
        };
    }
    match kind {
        0 => {
            let sum: i64 = vals.iter().map(|&v| v as u32 as i32 as i64).sum();
            let min = vals.iter().map(|&v| v as u32 as i32).min().unwrap_or(0);
            let max = vals.iter().map(|&v| v as u32 as i32).max().unwrap_or(0);
            (sum as u64, min as u32 as u64, max as u32 as u64)
        }
        1 => {
            let sum: i64 = vals.iter().map(|&v| v as i64).sum();
            let min = vals.iter().map(|&v| v as i64).min().unwrap_or(0);
            let max = vals.iter().map(|&v| v as i64).max().unwrap_or(0);
            (sum as u64, min as u64, max as u64)
        }
        _ => {
            let sum: f64 = vals.iter().map(|&v| f64::from_bits(v)).sum();
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for &v in vals {
                let x = f64::from_bits(v);
                min = min.min(x);
                max = max.max(x);
            }
            (sum.to_bits(), min.to_bits(), max.to_bits())
        }
    }
}

fn summary_field(vm: &Vm, id: u32, name: &str, high: &str) -> u64 {
    let low = field_u32(vm, id, name) as u64;
    let high = field_u32(vm, id, high) as u64;
    low | (high << 32)
}

fn summary_invoke(kind: u8, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let this_id = ctx.this();
    match ctx.method {
        "getCount" => Some(Ok(Some(summary_field(ctx.vm, this_id, "count", "countHigh")))),
        "getSum" => {
            let sum = summary_field(ctx.vm, this_id, "sum", "sumHigh");
            Some(Ok(Some(sum)))
        }
        "getMin" => Some(Ok(Some(summary_field(ctx.vm, this_id, "min", "minHigh")))),
        "getMax" => Some(Ok(Some(summary_field(ctx.vm, this_id, "max", "maxHigh")))),
        "getAverage" => {
            let count = summary_field(ctx.vm, this_id, "count", "countHigh");
            let sum = summary_field(ctx.vm, this_id, "sum", "sumHigh");
            let avg = if count == 0 {
                0.0
            } else if kind == 2 {
                f64::from_bits(sum) / count as f64
            } else {
                sum as i64 as f64 / count as f64
            };
            Some(Ok(Some(avg.to_bits())))
        }
        "accept" => {
            let value = if kind == 0 { ctx.arg(1) as u64 } else { ctx.arg_u64(1) };
            let count = summary_field(ctx.vm, this_id, "count", "countHigh");
            let vals = if count == 0 {
                vec![value]
            } else {
                // Recompute from stored aggregates plus the new
                // value: sum, min, and max fold exactly.
                let sum = summary_field(ctx.vm, this_id, "sum", "sumHigh");
                let min = summary_field(ctx.vm, this_id, "min", "minHigh");
                let max = summary_field(ctx.vm, this_id, "max", "maxHigh");
                let (new_sum, new_min, new_max) = fold_summary(kind, sum, min, max, value);
                set_summary(ctx.vm, this_id, count + 1, new_sum, new_min, new_max);
                return Some(ctx.ok_void());
            };
            let (sum, min, max) = summary_values(kind, &vals);
            set_summary(ctx.vm, this_id, 1, sum, min, max);
            Some(ctx.ok_void())
        }
        "combine" => {
            let other = ctx.arg(1);
            let other_count = summary_field(ctx.vm, other, "count", "countHigh");
            if other_count == 0 {
                return Some(ctx.ok_void());
            }
            let count = summary_field(ctx.vm, this_id, "count", "countHigh");
            let other_sum = summary_field(ctx.vm, other, "sum", "sumHigh");
            let other_min = summary_field(ctx.vm, other, "min", "minHigh");
            let other_max = summary_field(ctx.vm, other, "max", "maxHigh");
            if count == 0 {
                set_summary(ctx.vm, this_id, other_count, other_sum, other_min, other_max);
                return Some(ctx.ok_void());
            }
            let sum = summary_field(ctx.vm, this_id, "sum", "sumHigh");
            let min = summary_field(ctx.vm, this_id, "min", "minHigh");
            let max = summary_field(ctx.vm, this_id, "max", "maxHigh");
            let (_, new_min, new_max) = fold_summary(kind, sum, min, max, other_min);
            let (_, new_min, new_max) = fold_summary(kind, sum, new_min, new_max, other_max);
            let total_sum = if kind == 2 {
                (f64::from_bits(sum) + f64::from_bits(other_sum)).to_bits()
            } else {
                sum.wrapping_add(other_sum)
            };
            set_summary(ctx.vm, this_id, count + other_count, total_sum, new_min, new_max);
            Some(ctx.ok_void())
        }
        crate::vm::METHOD_TO_STRING => {
            let count = summary_field(ctx.vm, this_id, "count", "countHigh");
            let sum = summary_field(ctx.vm, this_id, "sum", "sumHigh");
            let min = summary_field(ctx.vm, this_id, "min", "minHigh");
            let max = summary_field(ctx.vm, this_id, "max", "maxHigh");
            let avg = if count == 0 {
                0.0
            } else if kind == 2 {
                f64::from_bits(sum) / count as f64
            } else {
                sum as i64 as f64 / count as f64
            };
            let text = match kind {
                0 => format!("IntSummaryStatistics{{count={}, sum={}, min={}, average={:.6}, max={}}}", count, sum as i64, min as u32 as i32, avg, max as u32 as i32),
                1 => format!("LongSummaryStatistics{{count={}, sum={}, min={}, average={:.6}, max={}}}", count, sum as i64, min as i64, avg, max as i64),
                _ => format!("DoubleSummaryStatistics{{count={}, sum={:.6}, min={:.6}, average={:.6}, max={:.6}}}", count, f64::from_bits(sum), f64::from_bits(min), avg, f64::from_bits(max)),
            };
            Some(Ok(Some(ctx.vm.heap.alloc_string(&text) as u64)))
        }
        _ => None,
    }
}

fn fold_summary(kind: u8, sum: u64, min: u64, max: u64, value: u64) -> (u64, u64, u64) {
    match kind {
        0 => {
            let v = value as u32 as i32;
            ((sum as i64 + v as i64) as u64, (min as u32 as i32).min(v) as u32 as u64, (max as u32 as i32).max(v) as u32 as u64)
        }
        1 => {
            let v = value as i64;
            (sum.wrapping_add(value), (min as i64).min(v) as u64, (max as i64).max(v) as u64)
        }
        _ => {
            let v = f64::from_bits(value);
            ((f64::from_bits(sum) + v).to_bits(), f64::from_bits(min).min(v).to_bits(), f64::from_bits(max).max(v).to_bits())
        }
    }
}

fn set_summary(vm: &mut Vm, id: u32, count: u64, sum: u64, min: u64, max: u64) {
    set_field(vm, id, "count", count as u32);
    set_field(vm, id, "countHigh", (count >> 32) as u32);
    set_field(vm, id, "sum", sum as u32);
    set_field(vm, id, "sumHigh", (sum >> 32) as u32);
    set_field(vm, id, "min", min as u32);
    set_field(vm, id, "minHigh", (min >> 32) as u32);
    set_field(vm, id, "max", max as u32);
    set_field(vm, id, "maxHigh", (max >> 32) as u32);
}


fn alloc_collector(vm: &mut Vm, class: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = crate::hash::InternalMap::default();
    for &(name, value) in fields {
        map.insert(name.to_string(), value);
    }
    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class), fields: map.into() })
}

fn collectors_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    // Every factory argument is a required object except a reducing
    // identity, which may be null.
    let args = ctx.args;
    let null_arg = |from: usize| args.iter().skip(from).any(|&arg| arg == 0);
    let id = match ctx.method {
        "joining" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let (delim, prefix, suffix) = match args.len() {
                0 => (String::new(), String::new(), String::new()),
                1 => (ctx.string_arg(0), String::new(), String::new()),
                _ => (ctx.string_arg(0), ctx.string_arg(1), ctx.string_arg(2)),
            };
            let delim_id = ctx.vm.heap.alloc_string(&delim);
            let prefix_id = ctx.vm.heap.alloc_string(&prefix);
            let suffix_id = ctx.vm.heap.alloc_string(&suffix);
            alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$Joining;", &[("f0", delim_id), ("f1", prefix_id), ("f2", suffix_id)])
        }
        "groupingBy" | "groupingByConcurrent" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let (factory, downstream) = match args.len() {
                0 | 1 => (0, 0),
                2 => (0, ctx.arg(1)),
                _ => (ctx.arg(1), ctx.arg(2)),
            };
            let concurrent = (ctx.method == "groupingByConcurrent") as u32;
            alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$GroupingBy;", &[("f0", ctx.arg(0)), ("f1", factory), ("downstream", downstream), ("concurrent", concurrent)])
        }
        "partitioningBy" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let downstream = if args.len() > 1 { ctx.arg(1) } else { 0 };
            alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$PartitioningBy;", &[("f0", ctx.arg(0)), ("downstream", downstream)])
        }
        "counting" => alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$Counting;", &[]),
        "toList" => alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$ToList;", &[]),
        "toUnmodifiableList" => alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$ToUnmodifiableList;", &[]),
        "toSet" => alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$ToSet;", &[]),
        "toUnmodifiableSet" => alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$ToUnmodifiableSet;", &[]),
        "toCollection" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$ToCollection;", &[("f0", ctx.arg(0))])
        }
        "toMap" | "toConcurrentMap" | "toUnmodifiableMap" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let (merge, factory) = match args.len() {
                0..=2 => (0, 0),
                3 => (ctx.arg(2), 0),
                _ => (ctx.arg(2), ctx.arg(3)),
            };
            let class = if ctx.method == "toUnmodifiableMap" { "Ljava/util/stream/Collectors$ToUnmodifiableMap;" } else { "Ljava/util/stream/Collectors$ToMap;" };
            let concurrent = (ctx.method == "toConcurrentMap") as u32;
            alloc_collector(ctx.vm, class, &[("f0", ctx.arg(0)), ("f1", ctx.arg(1)), ("f2", merge), ("downstream", factory), ("concurrent", concurrent)])
        }
        "mapping" | "filtering" | "flatMapping" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let class = match ctx.method {
                "mapping" => "Ljava/util/stream/Collectors$Mapping;",
                "filtering" => "Ljava/util/stream/Collectors$Filtering;",
                _ => "Ljava/util/stream/Collectors$FlatMapping;",
            };
            alloc_collector(ctx.vm, class, &[("f0", ctx.arg(0)), ("downstream", ctx.arg(1))])
        }
        "teeing" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$Teeing;", &[("downstream", ctx.arg(0)), ("f1", ctx.arg(1)), ("f0", ctx.arg(2))])
        }
        "collectingAndThen" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$CollectingAndThen;", &[("downstream", ctx.arg(0)), ("f0", ctx.arg(1))])
        }
        "minBy" | "maxBy" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let class = if ctx.method == "minBy" { "Ljava/util/stream/Collectors$MinBy;" } else { "Ljava/util/stream/Collectors$MaxBy;" };
            alloc_collector(ctx.vm, class, &[("f0", ctx.arg(0))])
        }
        "summingInt" | "summingLong" | "summingDouble" | "averagingInt" | "averagingLong" | "averagingDouble" | "summarizingInt" | "summarizingLong" | "summarizingDouble" => {
            if null_arg(0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let kind = if ctx.method.ends_with("Int") { 0 } else if ctx.method.ends_with("Long") { 1 } else { 2 };
            let class = if ctx.method.starts_with("summing") {
                "Ljava/util/stream/Collectors$Summing;"
            } else if ctx.method.starts_with("averaging") {
                "Ljava/util/stream/Collectors$Averaging;"
            } else {
                "Ljava/util/stream/Collectors$Summarizing;"
            };
            alloc_collector(ctx.vm, class, &[("f0", ctx.arg(0)), ("kind", kind)])
        }
        "reducing" => {
            // (operator), (identity, operator), or (identity,
            // mapper, operator). Identity may be null.
            let (mode, identity, mapper, operator) = match args.len() {
                0 | 1 => (0, 0, 0, ctx.arg(0)),
                2 => (1, ctx.arg(0), 0, ctx.arg(1)),
                _ => (2, ctx.arg(0), ctx.arg(1), ctx.arg(2)),
            };
            if operator == 0 || (mode == 2 && mapper == 0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            alloc_collector(ctx.vm, "Ljava/util/stream/Collectors$Reducing;", &[("mode", mode), ("f1", identity), ("f2", mapper), ("f0", operator)])
        }
        _ => return None,
    };
    Some(Ok(Some(id as u64)))
}
