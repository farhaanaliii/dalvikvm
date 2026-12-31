use super::*;
pub(crate) fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = (z - era * 146097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m - 1, d)
}
pub(crate) fn days_from_civil(y: i32, m0: u32, d: u32) -> i64 {
    let m = (m0 + 1) as i64;
    let y2 = if m <= 2 { y - 1 } else { y } as i64;
    let era = (if y2 >= 0 { y2 } else { y2 - 399 }) / 400;
    let yoe = (y2 - era * 400) as u32;
    let mp = (if m > 2 { m - 3 } else { m + 9 }) as u32;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}
pub(crate) fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}
pub(crate) fn month_len(y: i32, m0: u32) -> u32 {
    match m0 {
        0 | 2 | 4 | 6 | 7 | 9 | 11 => 31,
        3 | 5 | 8 | 10 => 30,
        1 => if is_leap_year(y) { 29 } else { 28 },
        _ => 30,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CalParts {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    min: u32,
    sec: u32,
    millis: u32,
    doy: u32,
    dow: u32,
}

impl CalParts {
    pub(crate) fn from_ymd_hms(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32, millis: u32) -> Self {
        Self { year, month, day, hour, min, sec, millis, doy: 0, dow: 0 }
    }
}

pub(super) fn cal_parts(ms: i64, tz_offset: i64) -> CalParts {
    let local = ms + tz_offset;
    let days = local.div_euclid(86400000);
    let rem = local.rem_euclid(86400000);
    let (year, month, day) = civil_from_days(days);
    let jan1 = days_from_civil(year, 0, 1);
    CalParts {
        year,
        month,
        day,
        hour: (rem / 3600000) as u32,
        min: ((rem % 3600000) / 60000) as u32,
        sec: ((rem % 60000) / 1000) as u32,
        millis: (rem % 1000) as u32,
        doy: (days - jan1 + 1) as u32,
        dow: ((days + 4).rem_euclid(7) + 1) as u32,
    }
}

pub(super) fn week_year_start_days(year: i32) -> i64 {
    let jan1 = days_from_civil(year, 0, 1);
    jan1 - (jan1 + 4).rem_euclid(7)
}

pub(crate) fn cal_week_of_year(year: i32, doy: u32) -> u32 {
    let days = days_from_civil(year, 0, 1) + (doy as i64 - 1);
    if days >= week_year_start_days(year + 1) {
        return 1;
    }

    ((days - week_year_start_days(year)) / 7 + 1) as u32
}

pub(crate) fn cal_weeks_in_year(year: i32) -> u32 {
    ((week_year_start_days(year + 1) - week_year_start_days(year)) / 7) as u32
}

pub(crate) fn cal_week_of_month(year: i32, month: u32, day: u32) -> u32 {
    let first = days_from_civil(year, month, 1);
    let start = first - (first + 4).rem_euclid(7);
    ((first + (day as i64 - 1) - start) / 7 + 1) as u32
}

pub(super) fn cal_actual_max_year(p: &CalParts, off: i64) -> u32 {
    let mut y = 292278994i32;
    loop {
        let days = days_from_civil(y, p.month, 1) as i128 + (p.day as i128 - 1);
        let ms = days * 86400000i128 + p.hour as i128 * 3600000 + p.min as i128 * 60000 + p.sec as i128 * 1000 + p.millis as i128 - off as i128;
        if ms <= i64::MAX as i128 {
            return y as u32;
        }

        y -= 1;
    }
}

pub(crate) fn cal_ms_from_parts(parts: &CalParts, tz_offset: i64) -> i64 {
    let total_months = parts.year as i64 * 12 + parts.month as i64;
    let y = total_months.div_euclid(12) as i32;
    let m0 = total_months.rem_euclid(12) as u32;
    let days = days_from_civil(y, m0, 1) + (parts.day as i64 - 1);
    days * 86400000 + parts.hour as i64 * 3600000 + parts.min as i64 * 60000 + parts.sec as i64 * 1000 + parts.millis as i64 - tz_offset
}

pub(super) fn cal_get_millis(vm: &Vm, id: u32) -> i64 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
            let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
            (low | (high << 32)) as i64
        }
        _ => 0,
    }
}

pub(super) fn cal_get_offset(vm: &Vm, id: u32) -> i64 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("tz_offset").copied().unwrap_or(0) as i32 as i64,
        _ => 0,
    }
}

pub(super) fn cal_store_millis(vm: &mut Vm, id: u32, ms: i64) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
        fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
        let stale: Vec<&'static str> = fields.keys().filter(|k| k.starts_with("field_") || k.starts_with("raw_")).collect();

        for k in stale {
            fields.remove(k);
        }
    }
}

pub(super) fn tz_parse(id: &str) -> (i32, String) {
    match id {
        "UTC" | "UT" | "GMT" | "Z" | "Etc/UTC" | "Etc/GMT" | "Greenwich" => return (0, id.to_string()),
        _ => {}
    }

    if let Some(rest) = id.strip_prefix("GMT") && !rest.is_empty() {
        let (sign, digits) = if let Some(r) = rest.strip_prefix('+') {
            (1i64, r)
        } else if let Some(r) = rest.strip_prefix('-') {
            (-1i64, r)
        } else {
            (1i64, rest)
        };

        if !digits.bytes().all(|b| b.is_ascii_digit() || b == b':') {
            return (0, "GMT".to_string());
        }

        let (hh, mm) = if let Some((h, m)) = digits.split_once(':') {
            (h.parse::<i64>().unwrap_or(-1), m.parse::<i64>().unwrap_or(-1))
        } else if digits.len() >= 4 {
            (digits[..2].parse::<i64>().unwrap_or(-1), digits[2..4].parse::<i64>().unwrap_or(-1))
        } else {
            (digits.parse::<i64>().unwrap_or(-1), 0)
        };

        if (0..=23).contains(&hh) && (0..=59).contains(&mm) {
            let offset = sign.checked_mul(hh * 3600000 + mm * 60000).unwrap_or(0);
            return (offset as i32, id.to_string());
        }
    }

    if let Ok(tz) = id.parse::<chrono_tz::Tz>() && let Some(raw) = iana_raw_offset(tz) {
        return (raw, id.to_string());
    }

    (0, "GMT".to_string())
}

pub(crate) fn iana_offsets_at(id: &str, ms: i64) -> Option<(i32, i32)> {
    let tz: chrono_tz::Tz = id.parse().ok()?;
    iana_offsets_for(tz, ms)
}

// Offset in seconds for a zone id at an epoch second. Fixed ids
// (UTC, GMT, Z, GMT+05:00) resolve without the tz database; named
// ids go through chrono-tz, the same source Calendar DST uses.
pub(crate) fn zone_offset_seconds(id: &str, epoch_sec: i64) -> Option<i32> {
    match id {
        "UTC" | "UT" | "GMT" | "Z" | "Etc/UTC" | "Etc/GMT" | "Greenwich" => return Some(0),
        _ => {}
    }

    for prefix in ["UTC", "GMT", "UT"] {
        if let Some(rest) = id.strip_prefix(prefix) && (rest.starts_with('+') || rest.starts_with('-')) {
            return parse_offset_seconds(rest);
        }
    }

    if id.starts_with('+') || id.starts_with('-') {
        return parse_offset_seconds(id);
    }

    let ms = epoch_sec.checked_mul(1000)?;
    let (raw, dst) = iana_offsets_at(id, ms)?;
    Some((raw + dst) / 1000)
}

pub(crate) fn parse_offset_seconds(text: &str) -> Option<i32> {
    let (sign, rest) = text
        .strip_prefix('+')
        .map(|r| (1i32, r))
        .or_else(|| text.strip_prefix('-').map(|r| (-1i32, r)))?;
    let parts: Vec<&str> = rest.split(':').collect();
    let (h, m, sec) = match parts.len() {
        1 if rest.len() <= 2 => (rest.parse::<i32>().ok()?, 0, 0),
        1 if rest.len() == 4 => (rest[..2].parse::<i32>().ok()?, rest[2..].parse::<i32>().ok()?, 0),
        1 if rest.len() == 6 => (rest[..2].parse::<i32>().ok()?, rest[2..4].parse::<i32>().ok()?, rest[4..].parse::<i32>().ok()?),
        2 => (parts[0].parse::<i32>().ok()?, parts[1].parse::<i32>().ok()?, 0),
        3 => (parts[0].parse::<i32>().ok()?, parts[1].parse::<i32>().ok()?, parts[2].parse::<i32>().ok()?),
        _ => return None,
    };

    if !(0..=18).contains(&h) || !(0..=59).contains(&m) || !(0..=59).contains(&sec) {
        return None;
    }

    let total = sign * (h * 3600 + m * 60 + sec);
    if total.abs() > 18 * 3600 { None } else { Some(total) }
}

// Resolve a local date-time (as epoch seconds ignoring offset) in a
// zone to (epoch second, offset seconds). Overlap picks the earlier
// offset for java.time and the later (standard) offset for Calendar
// when prefer_earlier is false. A gap shifts the local time forward
// by the gap length, matching both JDK families.
pub(crate) fn zone_local_to_epoch(id: &str, local_sec: i64, prefer_earlier: bool) -> Option<(i64, i32)> {
    let mut offsets: Vec<i32> = Vec::new();
    for sample in [local_sec - 172800, local_sec, local_sec + 172800] {
        if let Some(off) = zone_offset_seconds(id, sample) && !offsets.contains(&off) {
            offsets.push(off);
        }
    }

    let mut valid: Vec<i32> = offsets.iter().copied().filter(|off| zone_offset_seconds(id, local_sec - *off as i64) == Some(*off)).collect();
    valid.sort_unstable();
    if let Some(off) = if prefer_earlier { valid.last() } else { valid.first() } {
        return Some((local_sec - *off as i64, *off));
    }

    let before = zone_offset_seconds(id, local_sec - 86400)?;
    let after = zone_offset_seconds(id, local_sec + 86400)?;
    if after <= before {
        return None;
    }

    Some((local_sec + (after - before) as i64 - after as i64, after))
}

pub(super) fn iana_offsets_for(tz: chrono_tz::Tz, ms: i64) -> Option<(i32, i32)> {
    use chrono::TimeZone as _;
    use chrono_tz::OffsetComponents as _;
    let dt = tz.timestamp_millis_opt(ms).single()?;
    let off = dt.offset();

    Some((off.base_utc_offset().num_milliseconds() as i32, off.dst_offset().num_milliseconds() as i32))
}

pub(super) fn iana_raw_offset(tz: chrono_tz::Tz) -> Option<i32> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    iana_offsets_for(tz, now_ms).map(|(raw, _)| raw)
}

pub(super) fn cal_tz_id(vm: &Vm, id: u32) -> Option<String> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let sid = fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0);
            if sid != 0 {
                vm.heap.get_string(sid).map(|s| s.to_string())
            } else {
                None
            }
        }

        _ => None,
    }
}

pub(super) fn cal_effective_offset(vm: &Vm, id: u32, ms: i64) -> (i64, i64, i64) {
    if let Some(zid) = cal_tz_id(vm, id) && let Some((raw, dst)) = iana_offsets_at(&zid, ms) {
        return ((raw + dst) as i64, raw as i64, dst as i64);
    }

    let stored = cal_get_offset(vm, id);
    (stored, stored, 0)
}

pub(super) fn cal_parts_to_ms(vm: &Vm, id: u32, parts: &CalParts, base_off: i64) -> i64 {
    if let Some(zid) = cal_tz_id(vm, id) {
        let local_ms = cal_ms_from_parts(parts, 0);
        let local_sec = local_ms.div_euclid(1000);
        if let Some((epoch_sec, _)) = zone_local_to_epoch(&zid, local_sec, false) {
            return epoch_sec * 1000 + local_ms.rem_euclid(1000);
        }
    }

    cal_ms_from_parts(parts, base_off)
}

pub(super) fn cal_strict_error(vm: &Vm, id: u32) -> Option<String> {
    let fields = match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields,
        _ => return None,
    };
    if fields.get("lenient").copied().unwrap_or(1) != 2 || fields.get("raw_present").copied().unwrap_or(0) == 0 {
        return None;
    }

    let get = |name: &str| fields.get(name).copied().unwrap_or(0) as i32;
    let (year, month, day) = (get("raw_year"), get("raw_month"), get("raw_day"));
    let bad = if !(0..=11).contains(&month) {
        Some("MONTH")
    } else if day < 1 || day as u32 > month_len(year, month as u32) {
        Some("DAY_OF_MONTH")
    } else if !(0..=23).contains(&get("raw_hour")) {
        Some("HOUR_OF_DAY")
    } else if !(0..=59).contains(&get("raw_minute")) {
        Some("MINUTE")
    } else if !(0..=59).contains(&get("raw_second")) {
        Some("SECOND")
    } else if !(0..=999).contains(&get("raw_millis")) {
        Some("MILLISECOND")
    } else {
        None
    };

    bad.map(|field| format!("java.lang.IllegalArgumentException: {}", field))
}

// Pending field parts from consecutive set calls. The JDK resolves
// calendar fields lazily, so set(YEAR) then set(MONTH) then
// set(DAY_OF_MONTH) must not normalize an intermediate overflow
// (December 31 moved to November is not December 1 until a read
// resolves it, and a later day set still lands in November). The
// raw parts are that pending state; a resolving read materializes
// them by clearing raw_present, after which the stored instant is
// the base for later sets.
pub(super) fn cal_raw_parts(vm: &Vm, id: u32) -> Option<(i64, i64, i64, i64, i64, i64, i64)> {
    let fields = match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields,
        _ => return None,
    };
    if fields.get("raw_present").copied().unwrap_or(0) == 0 {
        return None;
    }
    let get = |name: &str| fields.get(name).copied().unwrap_or(0) as i32 as i64;
    Some((get("raw_year"), get("raw_month"), get("raw_day"), get("raw_hour"), get("raw_minute"), get("raw_second"), get("raw_millis")))
}

pub(super) fn cal_materialize(vm: &mut Vm, id: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.remove("raw_present");
    }
}

#[cold]
#[inline(never)]
pub(super) fn calendar_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/Date", "<init>") => {
            let this_id = ctx.this();
            let ms = if ctx.args.len() > 1 {
                ctx.arg_u64(1)
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0)
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
                fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Date", "getTime") | ("java/util/Calendar", "getTimeInMillis") | ("java/util/GregorianCalendar", "getTimeInMillis") => {
            let this_id = ctx.this();
            if clean != "java/util/Date" && let Some(e) = cal_strict_error(ctx.vm, this_id) {
                return Some(Err(e));
            }
            if clean != "java/util/Date" {
                cal_materialize(ctx.vm, this_id);
            }
            let ms = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            Some(ctx.ok_val(ms))
        }

        ("java/util/Date", "setTime") | ("java/util/Calendar", "setTimeInMillis") | ("java/util/GregorianCalendar", "setTimeInMillis") => {
            let this_id = ctx.this();
            let ms = ctx.arg_u64(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
                fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Date", "before") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let get_ms = |id: u32| match ctx.vm.heap.get(id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            Some(ctx.ok_bool(get_ms(this_id) < get_ms(other_id)))
        }

        ("java/util/Date", "after") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let get_ms = |id: u32| match ctx.vm.heap.get(id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            Some(ctx.ok_bool(get_ms(this_id) > get_ms(other_id)))
        }

        ("java/util/Date", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let get_ms = |id: u32| match ctx.vm.heap.get(id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            let t1 = get_ms(this_id);
            let t2 = get_ms(other_id);
            let cmp = if t1 < t2 { -1i32 } else if t1 > t2 { 1i32 } else { 0i32 };
            Some(ctx.ok_val(cmp as u32 as u64))
        }

        ("java/util/Date", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let get_ms = |id: u32| match ctx.vm.heap.get(id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            Some(ctx.ok_bool(get_ms(this_id) == get_ms(other_id)))
        }

        ("java/util/Date", "clone") => {
            let this_id = ctx.this();
            let copied = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.clone(),
                _ => crate::vm::InstanceFields::default(),
            };
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Date;"),
                fields: copied,
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Date", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let ms = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    (low | (high << 32)) as i64
                }
                _ => 0,
            };
            let p = cal_parts(ms, 0);
            let dow_names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            let month_names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let text = format!(
                "{} {} {:02} {:02}:{:02}:{:02} UTC {}",
                dow_names[((p.dow - 1) % 7) as usize],
                month_names[(p.month % 12) as usize],
                p.day, p.hour, p.min, p.sec, p.year
            );
            let id = ctx.vm.heap.alloc_string(&text);
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Calendar", "getInstance") | ("java/util/GregorianCalendar", "getInstance") => {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let mut tz_offset = 0i32;
            let mut tz_sid = 0u32;

            for i in 0..ctx.args.len() {
                let a = ctx.arg(i);
                if a != 0
                    && let Some(DalvikObject::Instance { class_name, fields }) = ctx.vm.heap.get(a)
                    && class_name.contains("TimeZone") {
                    tz_offset = fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0) as i32;
                    tz_sid = fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0);
                }
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
            fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            fields.insert("tz_offset".to_string(), tz_offset as u32);

            if tz_sid != 0 {
                fields.insert(crate::vm::FIELD_TZ_ID.to_string(), tz_sid);
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/GregorianCalendar;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Calendar", "<init>") | ("java/util/GregorianCalendar", "<init>") => {
            let this_id = ctx.this();
            let mut tz_offset = 0i32;
            let mut tz_sid = 0u32;
            let mut numeric: Vec<i32> = Vec::new();
            let sig = ctx.sig.unwrap_or("");

            if sig.contains("TimeZone") {
                let a = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(a) {
                    tz_offset = fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0) as i32;
                    tz_sid = fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0);
                }
            } else if !sig.contains('L') {
                for i in 1..ctx.args.len() {
                    numeric.push(ctx.arg(i) as i32);
                }
            }

            let ms = if numeric.len() >= 3 {
                let sec = if numeric.len() >= 6 { numeric[5] as u32 } else { 0 };
                let min = if numeric.len() >= 5 { numeric[4] as u32 } else { 0 };
                let hour = if numeric.len() >= 4 { numeric[3] as u32 } else { 0 };
                cal_ms_from_parts(&CalParts::from_ymd_hms(numeric[0], numeric[1] as u32, numeric[2] as u32, hour, min, sec, 0), tz_offset as i64)
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0)
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
                fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
                fields.insert("tz_offset".to_string(), tz_offset as u32);

                if tz_sid != 0 {
                    fields.insert(crate::vm::FIELD_TZ_ID.to_string(), tz_sid);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/GregorianCalendar", "isLeapYear") => {
            let year = ctx.arg(1) as i32;
            Some(ctx.ok_bool(is_leap_year(year)))
        }

        ("java/util/TimeZone", "getTimeZone") => {
            let id_str = if ctx.sig_is(&["(Ljava/time/ZoneId;)Ljava/util/TimeZone;"]) {
                crate::native::time::read_zone_id_string(ctx.vm, ctx.arg(0))
            } else {
                ctx.string_arg(0)
            };
            let (offset, out_id) = tz_parse(&id_str);
            let sid = ctx.vm.heap.alloc_string(&out_id);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TZ_ID.to_string(), sid);
            fields.insert(crate::vm::FIELD_RAW_OFFSET.to_string(), offset as u32);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/TimeZone;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/util/TimeZone", "setDefault") => {
            let zone = ctx.arg(0);
            ctx.vm.set_static_field("Ljava/util/TimeZone;", "defaultZone", zone as u64);
            Some(ctx.ok_void())
        }

        ("java/util/TimeZone", "getDefault") => {
            let stored = ctx.vm.get_static_field("Ljava/util/TimeZone;", "defaultZone") as u32;
            if stored != 0
                && let Some(crate::vm::DalvikObject::Instance { class_name, fields }) = ctx.vm.heap.get(stored).cloned() {
                let id = ctx.vm.heap.alloc(crate::vm::DalvikObject::Instance { class_name, fields });
                return Some(ctx.ok_val(id as u64));
            }

            let sid = ctx.vm.heap.alloc_string("GMT");
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TZ_ID.to_string(), sid);
            fields.insert(crate::vm::FIELD_RAW_OFFSET.to_string(), 0);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/TimeZone;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/util/TimeZone", "getID") | ("java/util/TimeZone", "getDisplayName") => {
            let this_id = ctx.this();
            let sid = field_u32(ctx.vm, this_id, crate::vm::FIELD_TZ_ID);

            if sid != 0 {
                return Some(ctx.ok_val(sid as u64));
            }

            let id = ctx.vm.heap.alloc_string("GMT");
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/TimeZone", "getRawOffset") => {
            let this_id = ctx.this();
            let off = field_u32(ctx.vm, this_id, crate::vm::FIELD_RAW_OFFSET);

            Some(ctx.ok_val(off as u64))
        }

        ("java/util/TimeZone", "getOffset") => {
            let this_id = ctx.this();
            if ctx.sig_is(&["(J)I"])
                && let Some(zid) = cal_tz_id(ctx.vm, this_id)
                && let Some((raw, dst)) = iana_offsets_at(&zid, ctx.arg_u64(1) as i64) {
                return Some(ctx.ok_val((raw + dst) as u32 as u64));
            }

            let off = field_u32(ctx.vm, this_id, crate::vm::FIELD_RAW_OFFSET);

            Some(ctx.ok_val(off as u64))
        }

        ("java/util/Calendar", "setTimeZone") | ("java/util/GregorianCalendar", "setTimeZone") => {
            let this_id = ctx.this();
            let tz_arg = ctx.arg(1);
            let (off, sid) = match ctx.vm.heap.get(tz_arg) {
                Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0), fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0)),
                _ => (0, 0),
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("tz_offset".to_string(), off);
                if sid != 0 {
                    fields.insert(crate::vm::FIELD_TZ_ID.to_string(), sid);
                } else {
                    fields.remove(crate::vm::FIELD_TZ_ID);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/TimeZone", "setRawOffset") => {
            let this_id = ctx.this();
            let off = ctx.arg(1);
            set_field(ctx.vm, this_id, crate::vm::FIELD_RAW_OFFSET, off);

            Some(ctx.ok_void())
        }

        ("java/util/Calendar", "getTime") | ("java/util/GregorianCalendar", "getTime") => {
            let this_id = ctx.this();
            cal_materialize(ctx.vm, this_id);
            let ms = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            let mut d_fields = crate::hash::InternalMap::default();
            d_fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
            d_fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);

            let d_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Date;"),
                fields: d_fields.into(),
            });

            Some(ctx.ok_val(d_id as u64))
        }

        ("java/util/Calendar", "setTime") | ("java/util/GregorianCalendar", "setTime") => {
            let this_id = ctx.this();
            let date_id = ctx.arg(1);
            let ms = match ctx.vm.heap.get(date_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
                fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Calendar", crate::vm::METHOD_GET) | ("java/util/GregorianCalendar", crate::vm::METHOD_GET) => {
            let this_id = ctx.this();
            if let Some(e) = cal_strict_error(ctx.vm, this_id) {
                return Some(Err(e));
            }
            cal_materialize(ctx.vm, this_id);
            let field = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && let Some(&val) = fields.get(&format!("field_{}", field)) {
                return Some(ctx.ok_val(val as u64));
            }

            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, raw, dst) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let val: u32 = match field {
                0 => 1,
                1 => p.year as u32,
                2 => p.month,
                3 => cal_week_of_year(p.year, p.doy),
                4 => cal_week_of_month(p.year, p.month, p.day),
                5 => p.day,
                6 => p.doy,
                7 => p.dow,
                8 => (p.day - 1) / 7 + 1,
                9 => if p.hour < 12 { 0 } else { 1 },
                10 => p.hour % 12,
                11 => p.hour,
                12 => p.min,
                13 => p.sec,
                14 => p.millis,
                15 => raw as u32,
                16 => dst as u32,
                _ => 0,
            };

            Some(ctx.ok_val(val as u64))
        }

        ("java/util/Calendar", "set") | ("java/util/GregorianCalendar", "set") => {
            let this_id = ctx.this();
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, cal_get_millis(ctx.vm, this_id));
            let ms = cal_get_millis(ctx.vm, this_id);
            let p = cal_parts(ms, off);
            let (mut year, mut month, mut day, mut hour, mut min, mut sec, mut millis) =
                cal_raw_parts(ctx.vm, this_id)
                    .unwrap_or((p.year as i64, p.month as i64, p.day as i64, p.hour as i64, p.min as i64, p.sec as i64, p.millis as i64));

            if ctx.args.len() == 3 {
                let field = ctx.arg(1);
                let value = ctx.arg(2) as i32 as i64;
                match field {
                    1 => year = value,
                    2 => month = value,
                    5 => day = value,
                    6 => {
                        let days = days_from_civil(year as i32, 0, 1) + (value - 1);
                        let (y2, m2, d2) = civil_from_days(days);
                        year = y2 as i64;
                        month = m2 as i64;
                        day = d2 as i64;
                    }
                    9 => hour = (hour % 12) + value * 12,
                    10 => hour = (hour / 12) * 12 + value.rem_euclid(12),
                    11 => hour = value,
                    12 => min = value,
                    13 => sec = value,
                    14 => millis = value,
                    _ => {}
                }
            } else if ctx.args.len() >= 4 {
                year = ctx.arg(1) as i32 as i64;
                month = ctx.arg(2) as i32 as i64;
                day = ctx.arg(3) as i32 as i64;

                if ctx.args.len() >= 6 {
                    hour = ctx.arg(4) as i32 as i64;
                    min = ctx.arg(5) as i32 as i64;
                }

                if ctx.args.len() >= 7 {
                    sec = ctx.arg(6) as i32 as i64;
                }
            }

            // Raw values stay for strict (non-lenient) validation on
            // the next read; the stored instant is the lenient
            // normalization, cascading time overflow into the date
            // and date overflow through the civil calendar.
            let raw = (year, month, day, hour, min, sec, millis);
            sec += millis.div_euclid(1000);
            millis = millis.rem_euclid(1000);
            min += sec.div_euclid(60);
            sec = sec.rem_euclid(60);
            hour += min.div_euclid(60);
            min = min.rem_euclid(60);
            day += hour.div_euclid(24);
            hour = hour.rem_euclid(24);
            let total_months = year * 12 + month;
            let norm_year = total_months.div_euclid(12);
            let norm_month = total_months.rem_euclid(12);
            let days = days_from_civil(norm_year as i32, norm_month as u32, 1) + (day - 1);
            let (fy, fm, fd) = civil_from_days(days);
            let parts = CalParts::from_ymd_hms(fy, fm, fd, hour as u32, min as u32, sec as u32, millis as u32);
            let new_ms = cal_parts_to_ms(ctx.vm, this_id, &parts, off);
            cal_store_millis(ctx.vm, this_id, new_ms);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("raw_present".to_string(), 1);
                fields.insert("raw_year".to_string(), raw.0 as i32 as u32);
                fields.insert("raw_month".to_string(), raw.1 as i32 as u32);
                fields.insert("raw_day".to_string(), raw.2 as i32 as u32);
                fields.insert("raw_hour".to_string(), raw.3 as i32 as u32);
                fields.insert("raw_minute".to_string(), raw.4 as i32 as u32);
                fields.insert("raw_second".to_string(), raw.5 as i32 as u32);
                fields.insert("raw_millis".to_string(), raw.6 as i32 as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Calendar", "clear") | ("java/util/GregorianCalendar", "clear") => {
            // Millis-based model: clearing resets to epoch defaults,
            // clear(field) resets that one component to its epoch
            // value. Later set calls overwrite components as usual.
            let this_id = ctx.this();
            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let (mut year, mut month, mut day, mut hour, mut min, mut sec, mut millis) =
                (p.year, p.month, p.day, p.hour, p.min, p.sec, p.millis);

            if ctx.args.len() == 1 {
                year = 1970;
                month = 0;
                day = 1;
                hour = 0;
                min = 0;
                sec = 0;
                millis = 0;
            } else {
                match ctx.arg(1) {
                    1 => year = 1970,
                    2 => month = 0,
                    5 => day = 1,
                    6 => {
                        month = 0;
                        day = 1;
                    }
                    9..=11 => hour = 0,
                    12 => min = 0,
                    13 => sec = 0,
                    14 => millis = 0,
                    _ => {}
                }
            }

            let new_ms = cal_parts_to_ms(ctx.vm, this_id, &CalParts::from_ymd_hms(year, month, day, hour, min, sec, millis), off);
            cal_store_millis(ctx.vm, this_id, new_ms);
            Some(ctx.ok_void())
        }

        ("java/util/Calendar", crate::vm::METHOD_ADD) | ("java/util/GregorianCalendar", crate::vm::METHOD_ADD) => {
            let this_id = ctx.this();
            cal_materialize(ctx.vm, this_id);
            let field = ctx.arg(1);
            let amount = ctx.arg(2) as i32;
            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let new_ms = match field {
                1 => {
                    let y = p.year + amount;
                    let d = p.day.min(month_len(y, p.month));
                    cal_parts_to_ms(ctx.vm, this_id, &CalParts { year: y, day: d, ..p }, off)
                }
                2 => {
                    let total = p.year as i64 * 12 + p.month as i64 + amount as i64;
                    let y = total.div_euclid(12) as i32;
                    let m0 = total.rem_euclid(12) as u32;
                    let d = p.day.min(month_len(y, m0));
                    cal_parts_to_ms(ctx.vm, this_id, &CalParts { year: y, month: m0, day: d, ..p }, off)
                }
                3 => ms + amount as i64 * 7 * 86400000,
                5..=7 => ms + amount as i64 * 86400000,
                9 => ms + amount as i64 * 12 * 3600000,
                10 | 11 => ms + amount as i64 * 3600000,
                12 => ms + amount as i64 * 60000,
                13 => ms + amount as i64 * 1000,
                14 => ms + amount as i64,
                _ => ms,
            };

            cal_store_millis(ctx.vm, this_id, new_ms);
            Some(ctx.ok_void())
        }

        ("java/util/Calendar", "roll") | ("java/util/GregorianCalendar", "roll") => {
            let this_id = ctx.this();
            cal_materialize(ctx.vm, this_id);
            let field = ctx.arg(1);
            let amount = ctx.arg(2) as i32;
            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let new_ms = match field {
                1 => {
                    let y = p.year + amount;
                    let d = p.day.min(month_len(y, p.month));
                    cal_parts_to_ms(ctx.vm, this_id, &CalParts { year: y, day: d, ..p }, off)
                }
                2 => {
                    let m0 = (p.month as i64 + amount as i64).rem_euclid(12) as u32;
                    let d = p.day.min(month_len(p.year, m0));
                    cal_parts_to_ms(ctx.vm, this_id, &CalParts { month: m0, day: d, ..p }, off)
                }
                5 => {
                    let ml = month_len(p.year, p.month) as i64;
                    let d = ((p.day as i64 - 1 + amount as i64).rem_euclid(ml) + 1) as u32;
                    cal_parts_to_ms(ctx.vm, this_id, &CalParts { day: d, ..p }, off)
                }
                6 => {
                    let yl = if is_leap_year(p.year) { 366 } else { 365 };
                    let doy = ((p.doy as i64 - 1 + amount as i64).rem_euclid(yl) + 1) as u32;
                    let days = days_from_civil(p.year, 0, 1) + (doy as i64 - 1);
                    let (_, m2, d2) = civil_from_days(days);
                    cal_parts_to_ms(ctx.vm, this_id, &CalParts { month: m2, day: d2, ..p }, off)
                }
                11 => cal_parts_to_ms(ctx.vm, this_id, &CalParts { hour: (p.hour as i64 + amount as i64).rem_euclid(24) as u32, ..p }, off),
                12 => cal_parts_to_ms(ctx.vm, this_id, &CalParts { min: (p.min as i64 + amount as i64).rem_euclid(60) as u32, ..p }, off),
                13 => cal_parts_to_ms(ctx.vm, this_id, &CalParts { sec: (p.sec as i64 + amount as i64).rem_euclid(60) as u32, ..p }, off),
                _ => ms,
            };

            cal_store_millis(ctx.vm, this_id, new_ms);
            Some(ctx.ok_void())
        }

        ("java/util/Calendar", crate::vm::METHOD_COMPARE_TO) | ("java/util/GregorianCalendar", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.this();
            cal_materialize(ctx.vm, this_id);
            let other_id = ctx.arg(1);
            let t1 = cal_get_millis(ctx.vm, this_id);
            let t2 = cal_get_millis(ctx.vm, other_id);
            let cmp = if t1 < t2 { -1i32 } else if t1 > t2 { 1i32 } else { 0i32 };

            Some(ctx.ok_val(cmp as u32 as u64))
        }

        ("java/util/Calendar", "getActualMaximum") | ("java/util/GregorianCalendar", "getActualMaximum") => {
            let this_id = ctx.this();
            let field = ctx.arg(1);
            let max_ms = cal_get_millis(ctx.vm, this_id);
            let (max_off, _, _) = cal_effective_offset(ctx.vm, this_id, max_ms);
            let p = cal_parts(max_ms, max_off);
            let val: u32 = match field {
                0 => 1,
                1 => cal_actual_max_year(&p, max_off),
                3 => cal_weeks_in_year(p.year),
                4 => cal_week_of_month(p.year, p.month, month_len(p.year, p.month)),
                5 => month_len(p.year, p.month),
                6 => if is_leap_year(p.year) { 366 } else { 365 },
                7 => 7,
                8 => (month_len(p.year, p.month) - ((p.day - 1) % 7 + 1)) / 7 + 1,
                11 => 23,
                12 | 13 => 59,
                14 => 999,
                _ => 0,
            };

            Some(ctx.ok_val(val as u64))
        }

        ("java/util/Calendar", "getActualMinimum") | ("java/util/GregorianCalendar", "getActualMinimum") => {
            let field = ctx.arg(1);
            let val: u32 = match field {
                5 | 6 => 1,
                1 => 1,
                _ => 0,
            };

            Some(ctx.ok_val(val as u64))
        }

        ("java/util/Date", "toInstant") | ("java/util/Calendar", "toInstant") | ("java/util/GregorianCalendar", "toInstant") => {
            let ms = cal_get_millis(ctx.vm, ctx.this());
            let id = crate::native::time::alloc_instant(ctx.vm, ms.div_euclid(1000), (ms.rem_euclid(1000) * 1000000) as u32);
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Date", "from") => {
            let (sec, nano) = crate::native::time::read_instant(ctx.vm, ctx.arg(0));
            let ms = sec * 1000 + (nano / 1000000) as i64;
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
            fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Date;"),
                fields: fields.into(),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Calendar", "setLenient") | ("java/util/GregorianCalendar", "setLenient") => {
            let this_id = ctx.this();
            set_field(ctx.vm, this_id, "lenient", if ctx.arg(1) != 0 { 1 } else { 2 });
            Some(ctx.ok_void())
        }

        ("java/util/Calendar", "isLenient") | ("java/util/GregorianCalendar", "isLenient") => {
            let stored = field_u32(ctx.vm, ctx.this(), "lenient");
            Some(ctx.ok_bool(stored != 2))
        }

        ("java/util/GregorianCalendar", "setGregorianChange") => {
            let date_id = ctx.arg(1);
            if date_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let ms = cal_get_millis(ctx.vm, date_id);
            set_field(ctx.vm, ctx.this(), "gregorian_change_low", ms as u32);
            set_field(ctx.vm, ctx.this(), "gregorian_change_high", (ms >> 32) as u32);
            set_field(ctx.vm, ctx.this(), "gregorian_change_set", 1);
            Some(ctx.ok_void())
        }

        ("java/util/GregorianCalendar", "getGregorianChange") => {
            let this_id = ctx.this();
            // Default cutover is 1582-10-15T00:00:00Z in the JDK.
            let ms = if field_u32(ctx.vm, this_id, "gregorian_change_set") == 1 {
                let low = field_u32(ctx.vm, this_id, "gregorian_change_low") as u64;
                let high = field_u32(ctx.vm, this_id, "gregorian_change_high") as u64;
                low | (high << 32)
            } else {
                (-12219292800000i64) as u64
            };
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
            fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Date;"),
                fields: fields.into(),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Calendar", "getTimeZone") | ("java/util/GregorianCalendar", "getTimeZone") => {
            let this_id = ctx.this();
            let zid = cal_tz_id(ctx.vm, this_id).unwrap_or_else(|| "GMT".to_string());
            let (offset, out_id) = tz_parse(&zid);
            let sid = ctx.vm.heap.alloc_string(&out_id);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TZ_ID.to_string(), sid);
            fields.insert(crate::vm::FIELD_RAW_OFFSET.to_string(), offset as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/TimeZone;"),
                fields: fields.into(),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/GregorianCalendar", "toZonedDateTime") => {
            let this_id = ctx.this();
            cal_materialize(ctx.vm, this_id);
            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let zid = cal_tz_id(ctx.vm, this_id).unwrap_or_else(|| "GMT".to_string());
            let id = crate::native::time::alloc_zoned(ctx.vm, (p.year, p.month + 1, p.day), (p.hour, p.min, p.sec, p.millis * 1000000), (off / 1000) as i32, &zid);
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/GregorianCalendar", "from") => {
            let (ms, zid, offset) = crate::native::time::read_zoned_ms_zone(ctx.vm, ctx.arg(0));
            let sid = ctx.vm.heap.alloc_string(&zid);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
            fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            fields.insert("tz_offset".to_string(), (offset * 1000) as u32);
            fields.insert(crate::vm::FIELD_TZ_ID.to_string(), sid);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/GregorianCalendar;"),
                fields: fields.into(),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/TimeZone", "useDaylightTime") | ("java/util/TimeZone", "observesDaylightTime") => {
            let this_id = ctx.this();
            let uses = cal_tz_id(ctx.vm, this_id).is_some_and(|zid| {
                (0..12).any(|m| iana_offsets_at(&zid, days_from_civil(2024, m, 15) * 86400000).is_some_and(|(_, dst)| dst != 0))
            });
            Some(ctx.ok_bool(uses))
        }

        ("java/util/TimeZone", "inDaylightTime") => {
            let this_id = ctx.this();
            let ms = cal_get_millis(ctx.vm, ctx.arg(1));
            let in_dst = cal_tz_id(ctx.vm, this_id).is_some_and(|zid| iana_offsets_at(&zid, ms).is_some_and(|(_, dst)| dst != 0));
            Some(ctx.ok_bool(in_dst))
        }

        ("java/util/TimeZone", "getDSTSavings") => {
            let this_id = ctx.this();
            let savings = cal_tz_id(ctx.vm, this_id)
                .map(|zid| (0..12).filter_map(|m| iana_offsets_at(&zid, days_from_civil(2024, m, 15) * 86400000)).map(|(_, dst)| dst).max().unwrap_or(0))
                .unwrap_or(0);
            Some(ctx.ok_val(savings as u32 as u64))
        }

        ("java/util/TimeZone", "toZoneId") => {
            let zid = cal_tz_id(ctx.vm, ctx.this()).unwrap_or_else(|| "GMT".to_string());
            let id = crate::native::time::alloc_zone_id(ctx.vm, &zid);
            Some(ctx.ok_val(id as u64))
        }

        _ => None,
    }
}
