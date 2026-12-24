use super::call::NativeCall;
use super::common::{clean_class_name, field_u32};
use super::util::{civil_from_days, days_from_civil, is_leap_year, month_len, parse_offset_seconds, zone_local_to_epoch, zone_offset_seconds};
use crate::vm::{DalvikObject, Vm};

// Core java.time plus java.sql.Date. Values live in instance fields
// like the Calendar natives: date and time components under their
// Java names, epoch seconds split low/high, zone and pattern as
// string ids. Named zones resolve through chrono-tz (already a
// dependency for Calendar), so every IANA id the tz database knows
// works; unknown ids throw ZoneRulesException like the JDK.

pub(crate) type Date = (i32, u32, u32);
pub(crate) type Time = (u32, u32, u32, u32);

const MONTH_NAMES: [&str; 12] = ["JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER"];
const MONTH_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTH_FULL: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DOW_NAMES: [&str; 7] = ["MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY", "SUNDAY"];
const DOW_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const DOW_FULL: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const INSTANT_MIN_SEC: i64 = -31557014167219200;
const INSTANT_MAX_SEC: i64 = 31556889864403199;

fn dte(message: String) -> String {
    format!("java.time.DateTimeException: {}", message)
}

fn parse_error(text: &str, detail: &str) -> String {
    format!("java.time.format.DateTimeParseException: Text '{}' could not be parsed{}", text, detail)
}

fn alloc(vm: &mut Vm, class: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = crate::hash::InternalMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name(&format!("L{};", class)), fields: map.into() })
}

fn alloc_with_zone(vm: &mut Vm, class: &str, fields: &[(&str, u32)], zone_id: &str) -> u32 {
    let sid = vm.heap.alloc_string(zone_id);
    let mut all: Vec<(&str, u32)> = fields.to_vec();
    all.push(("zone_id", sid));
    alloc(vm, class, &all)
}

fn class_of(vm: &Vm, id: u32) -> String {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, .. }) => clean_class_name(class_name).to_string(),
        _ => String::new(),
    }
}

fn f(vm: &Vm, id: u32, name: &str) -> i32 {
    field_u32(vm, id, name) as i32
}

fn date_fields(date: Date) -> [(&'static str, u32); 3] {
    [("year", date.0 as u32), ("month", date.1), ("day", date.2)]
}

fn time_fields(time: Time) -> [(&'static str, u32); 4] {
    [("hour", time.0), ("minute", time.1), ("second", time.2), ("nano", time.3)]
}

fn date_time_fields(date: Date, time: Time) -> Vec<(&'static str, u32)> {
    date_fields(date).into_iter().chain(time_fields(time)).collect()
}

fn read_date(vm: &Vm, id: u32) -> Date {
    (f(vm, id, "year"), field_u32(vm, id, "month"), field_u32(vm, id, "day"))
}

fn read_time(vm: &Vm, id: u32) -> Time {
    (field_u32(vm, id, "hour"), field_u32(vm, id, "minute"), field_u32(vm, id, "second"), field_u32(vm, id, "nano"))
}

fn alloc_date(vm: &mut Vm, date: Date) -> u32 {
    alloc(vm, "java/time/LocalDate", &date_fields(date))
}

fn alloc_time(vm: &mut Vm, time: Time) -> u32 {
    alloc(vm, "java/time/LocalTime", &time_fields(time))
}

fn alloc_date_time(vm: &mut Vm, date: Date, time: Time) -> u32 {
    alloc(vm, "java/time/LocalDateTime", &date_time_fields(date, time))
}

pub(crate) fn alloc_instant(vm: &mut Vm, sec: i64, nano: u32) -> u32 {
    alloc(vm, "java/time/Instant", &[("seconds_low", sec as u32), ("seconds_high", (sec >> 32) as u32), ("nano", nano)])
}

pub(crate) fn read_instant(vm: &Vm, id: u32) -> (i64, u32) {
    let low = field_u32(vm, id, "seconds_low") as u64;
    let high = field_u32(vm, id, "seconds_high") as u64;
    ((low | (high << 32)) as i64, field_u32(vm, id, "nano"))
}

fn alloc_duration(vm: &mut Vm, sec: i64, nano: u32) -> u32 {
    alloc(vm, "java/time/Duration", &[("seconds_low", sec as u32), ("seconds_high", (sec >> 32) as u32), ("nano", nano)])
}

fn read_duration(vm: &Vm, id: u32) -> (i64, u32) {
    read_instant(vm, id)
}

fn alloc_period(vm: &mut Vm, years: i32, months: i32, days: i32) -> u32 {
    alloc(vm, "java/time/Period", &[("years", years as u32), ("months", months as u32), ("days", days as u32)])
}

fn read_period(vm: &Vm, id: u32) -> (i32, i32, i32) {
    (f(vm, id, "years"), f(vm, id, "months"), f(vm, id, "days"))
}

pub(crate) fn alloc_zone_id(vm: &mut Vm, zone_id: &str) -> u32 {
    alloc_with_zone(vm, "java/time/ZoneId", &[], zone_id)
}

fn alloc_zone_offset(vm: &mut Vm, offset: i32) -> u32 {
    alloc_with_zone(vm, "java/time/ZoneOffset", &[("offset", offset as u32)], &offset_id(offset))
}

pub(crate) fn read_zone_id_string(vm: &Vm, id: u32) -> String {
    let sid = field_u32(vm, id, "zone_id");
    if sid != 0 && let Some(text) = vm.heap.get_string(sid) {
        return text.to_string();
    }

    if class_of(vm, id) == "java/time/ZoneOffset" {
        return offset_id(f(vm, id, "offset"));
    }

    "UTC".to_string()
}

pub(crate) fn alloc_zoned(vm: &mut Vm, date: Date, time: Time, offset: i32, zone_id: &str) -> u32 {
    let mut fields = date_time_fields(date, time);
    fields.push(("offset", offset as u32));
    alloc_with_zone(vm, "java/time/ZonedDateTime", &fields, zone_id)
}

fn alloc_offset_date_time(vm: &mut Vm, date: Date, time: Time, offset: i32) -> u32 {
    let mut fields = date_time_fields(date, time);
    fields.push(("offset", offset as u32));
    alloc(vm, "java/time/OffsetDateTime", &fields)
}

pub(crate) fn read_zoned_ms_zone(vm: &Vm, id: u32) -> (i64, String, i32) {
    let date = read_date(vm, id);
    let time = read_time(vm, id);
    let offset = f(vm, id, "offset");
    let epoch_sec = date_time_epoch_second(date, time) - offset as i64;
    (epoch_sec * 1000 + (time.3 / 1000000) as i64, read_zone_id_string(vm, id), offset)
}

fn enum_id(vm: &mut Vm, class: &str, name: &str) -> u32 {
    vm.get_static_field(&format!("L{};", class), name) as u32
}

fn enum_name(vm: &Vm, id: u32) -> String {
    let sid = field_u32(vm, id, crate::vm::FIELD_NAME);
    vm.heap.get_string(sid).unwrap_or("").to_string()
}

fn valid_date(year: i32, month: u32, day: u32) -> Result<Date, String> {
    if !(-999999999..=999999999).contains(&year) {
        return Err(dte(format!("Invalid value for Year (valid values -999999999 - 999999999): {}", year)));
    }

    if !(1..=12).contains(&month) {
        return Err(dte(format!("Invalid value for MonthOfYear (valid values 1 - 12): {}", month)));
    }

    if day < 1 || day > month_len(year, month - 1) {
        return Err(dte(format!("Invalid date '{} {}'", MONTH_NAMES[(month - 1) as usize], day)));
    }

    Ok((year, month, day))
}

fn valid_time(hour: u32, minute: u32, second: u32, nano: u32) -> Result<Time, String> {
    if hour > 23 {
        return Err(dte(format!("Invalid value for HourOfDay (valid values 0 - 23): {}", hour)));
    }

    if minute > 59 {
        return Err(dte(format!("Invalid value for MinuteOfHour (valid values 0 - 59): {}", minute)));
    }

    if second > 59 {
        return Err(dte(format!("Invalid value for SecondOfMinute (valid values 0 - 59): {}", second)));
    }

    if nano > 999999999 {
        return Err(dte(format!("Invalid value for NanoOfSecond (valid values 0 - 999999999): {}", nano)));
    }

    Ok((hour, minute, second, nano))
}

fn epoch_day(date: Date) -> i64 {
    days_from_civil(date.0, date.1 - 1, date.2)
}

fn date_from_epoch_day(days: i64) -> Result<Date, String> {
    let (year, month0, day) = civil_from_days(days);
    valid_date(year, month0 + 1, day)
}

fn day_of_week_value(date: Date) -> u32 {
    (epoch_day(date) + 3).rem_euclid(7) as u32 + 1
}

fn day_of_year(date: Date) -> u32 {
    (epoch_day(date) - days_from_civil(date.0, 0, 1) + 1) as u32
}

fn plus_months(date: Date, months: i64) -> Result<Date, String> {
    let total = date.0 as i64 * 12 + (date.1 as i64 - 1) + months;
    let year = total.div_euclid(12);
    if !(-999999999..=999999999).contains(&year) {
        return Err(dte(format!("Invalid value for Year (valid values -999999999 - 999999999): {}", year)));
    }

    let month = total.rem_euclid(12) as u32 + 1;
    let day = date.2.min(month_len(year as i32, month - 1));
    Ok((year as i32, month, day))
}

fn plus_days(date: Date, days: i64) -> Result<Date, String> {
    let target = epoch_day(date).checked_add(days).ok_or_else(|| dte("Overflow".to_string()))?;
    date_from_epoch_day(target)
}

fn time_nano_of_day(time: Time) -> i64 {
    ((time.0 as i64 * 3600 + time.1 as i64 * 60 + time.2 as i64) * 1000000000) + time.3 as i64
}

fn time_from_nano_of_day(nanos: i64) -> Time {
    let wrapped = nanos.rem_euclid(86400000000000);
    let sec = wrapped / 1000000000;
    ((sec / 3600) as u32, ((sec % 3600) / 60) as u32, (sec % 60) as u32, (wrapped % 1000000000) as u32)
}

fn date_time_epoch_second(date: Date, time: Time) -> i64 {
    epoch_day(date) * 86400 + time.0 as i64 * 3600 + time.1 as i64 * 60 + time.2 as i64
}

fn date_time_from_epoch_second(sec: i64, nano: u32) -> Result<(Date, Time), String> {
    let days = sec.div_euclid(86400);
    let rem = sec.rem_euclid(86400);
    let date = date_from_epoch_day(days)?;
    Ok((date, ((rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32, nano)))
}

fn format_year(year: i32) -> String {
    if (0..=9999).contains(&year) {
        format!("{:04}", year)
    } else if year > 9999 {
        format!("+{}", year)
    } else {
        format!("-{:04}", year.unsigned_abs())
    }
}

fn format_date(date: Date) -> String {
    format!("{}-{:02}-{:02}", format_year(date.0), date.1, date.2)
}

fn fraction_text(nano: u32) -> String {
    if nano == 0 {
        return String::new();
    }

    let full = format!("{:09}", nano);
    let trimmed = full.trim_end_matches('0');
    let len = trimmed.len().div_ceil(3) * 3;
    format!(".{}", &full[..len])
}

fn format_time(time: Time) -> String {
    if time.2 == 0 && time.3 == 0 {
        format!("{:02}:{:02}", time.0, time.1)
    } else {
        format!("{:02}:{:02}:{:02}{}", time.0, time.1, time.2, fraction_text(time.3))
    }
}

fn format_date_time(date: Date, time: Time) -> String {
    format!("{}T{}", format_date(date), format_time(time))
}

fn offset_id(offset: i32) -> String {
    if offset == 0 {
        return "Z".to_string();
    }

    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.abs();
    if abs % 60 == 0 {
        format!("{}{:02}:{:02}", sign, abs / 3600, (abs % 3600) / 60)
    } else {
        format!("{}{:02}:{:02}:{:02}", sign, abs / 3600, (abs % 3600) / 60, abs % 60)
    }
}

fn date_hash(date: Date) -> i32 {
    (date.0 & -2048) ^ ((date.0 << 11) + ((date.1 as i32) << 6) + date.2 as i32)
}

fn time_hash(time: Time) -> i32 {
    let nanos = time_nano_of_day(time);
    (nanos ^ (nanos >> 32)) as i32
}

fn now_epoch() -> (i64, u32) {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(e) => {
            let d = e.duration();
            if d.subsec_nanos() == 0 {
                (-(d.as_secs() as i64), 0)
            } else {
                (-(d.as_secs() as i64) - 1, 1000000000 - d.subsec_nanos())
            }
        }
    }
}

// Resolver styles: 0 STRICT, 1 SMART, 2 LENIENT (enum ordinals).
fn resolve_date(text: &str, year: i32, month: u32, day: u32, style: u32) -> Result<Date, String> {
    if !(1..=12).contains(&month) {
        return Err(parse_error(text, &format!(": Invalid value for MonthOfYear (valid values 1 - 12): {}", month)));
    }

    let len = month_len(year, month - 1);
    if day >= 1 && day <= len {
        return valid_date(year, month, day).map_err(|e| parse_error(text, &format!(": {}", e.split_once(": ").map(|(_, m)| m).unwrap_or(&e))));
    }

    match style {
        1 if day > len && day <= 31 => Ok((year, month, len)),
        2 => {
            let days = days_from_civil(year, month - 1, 1) + day as i64 - 1;
            date_from_epoch_day(days).map_err(|_| parse_error(text, " at index 0"))
        }
        _ => {
            if month == 2 && day == 29 {
                Err(parse_error(text, &format!(": Invalid date 'February 29' as '{}' is not a leap year", year)))
            } else {
                Err(parse_error(text, &format!(": Invalid date '{} {}'", MONTH_FULL[(month - 1) as usize], day)))
            }
        }
    }
}

fn digits(text: &str, start: usize, count: usize) -> Option<u32> {
    let slice = text.get(start..start + count)?;
    if slice.bytes().all(|b| b.is_ascii_digit()) {
        slice.parse().ok()
    } else {
        None
    }
}

// Parses an ISO date at the start of text, returning the date and
// bytes consumed. Year is four digits, or signed with more digits.
fn parse_iso_date_prefix(text: &str, style: u32) -> Result<(Date, usize), String> {
    let bytes = text.as_bytes();
    let mut pos = 0;
    let mut sign = 1i64;
    if pos < bytes.len() && (bytes[pos] == b'+' || bytes[pos] == b'-') {
        sign = if bytes[pos] == b'-' { -1 } else { 1 };
        pos += 1;
    }

    let year_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }

    if pos - year_start < 4 || pos >= bytes.len() || bytes[pos] != b'-' {
        return Err(parse_error(text, " at index 0"));
    }

    let year: i64 = sign * text[year_start..pos].parse::<i64>().map_err(|_| parse_error(text, " at index 0"))?;
    if !(-999999999..=999999999).contains(&year) {
        return Err(parse_error(text, &format!(": Invalid value for Year (valid values -999999999 - 999999999): {}", year)));
    }

    let month = digits(text, pos + 1, 2).ok_or_else(|| parse_error(text, &format!(" at index {}", pos + 1)))?;
    if bytes.get(pos + 3) != Some(&b'-') {
        return Err(parse_error(text, &format!(" at index {}", pos + 3)));
    }

    let day = digits(text, pos + 4, 2).ok_or_else(|| parse_error(text, &format!(" at index {}", pos + 4)))?;
    let date = resolve_date(text, year as i32, month, day, style)?;
    Ok((date, pos + 6))
}

fn parse_iso_date(text: &str, style: u32) -> Result<Date, String> {
    let (date, used) = parse_iso_date_prefix(text, style)?;
    if used != text.len() {
        return Err(parse_error(text, &format!(" at index {}", used)));
    }

    Ok(date)
}

fn parse_iso_time_prefix(text: &str, whole: &str) -> Result<(Time, usize), String> {
    let hour = digits(text, 0, 2).ok_or_else(|| parse_error(whole, " at index 0"))?;
    if text.as_bytes().get(2) != Some(&b':') {
        return Err(parse_error(whole, " at index 2"));
    }

    let minute = digits(text, 3, 2).ok_or_else(|| parse_error(whole, " at index 3"))?;
    let mut pos = 5;
    let mut second = 0;
    let mut nano = 0;
    if text.as_bytes().get(pos) == Some(&b':') {
        second = digits(text, pos + 1, 2).ok_or_else(|| parse_error(whole, &format!(" at index {}", pos + 1)))?;
        pos += 3;
        if text.as_bytes().get(pos) == Some(&b'.') {
            let start = pos + 1;
            let mut end = start;
            while end < text.len() && text.as_bytes()[end].is_ascii_digit() && end - start < 9 {
                end += 1;
            }

            if end == start {
                return Err(parse_error(whole, &format!(" at index {}", start)));
            }

            let frac = &text[start..end];
            nano = frac.parse::<u32>().unwrap_or(0) * 10u32.pow(9 - frac.len() as u32);
            pos = end;
        }
    }

    if hour > 23 {
        return Err(parse_error(whole, &format!(": Invalid value for HourOfDay (valid values 0 - 23): {}", hour)));
    }

    if minute > 59 {
        return Err(parse_error(whole, &format!(": Invalid value for MinuteOfHour (valid values 0 - 59): {}", minute)));
    }

    if second > 59 {
        return Err(parse_error(whole, &format!(": Invalid value for SecondOfMinute (valid values 0 - 59): {}", second)));
    }

    Ok(((hour, minute, second, nano), pos))
}

fn parse_iso_time(text: &str) -> Result<Time, String> {
    let (time, used) = parse_iso_time_prefix(text, text)?;
    if used != text.len() {
        return Err(parse_error(text, &format!(" at index {}", used)));
    }

    Ok(time)
}

// Offset suffix: Z or a signed offset, consuming the rest of text.
fn parse_offset_suffix(text: &str, whole: &str, index: usize) -> Result<i32, String> {
    if text == "Z" || text == "z" {
        return Ok(0);
    }

    parse_offset_seconds(text).ok_or_else(|| parse_error(whole, &format!(" at index {}", index)))
}

fn parse_iso_date_time(text: &str, style: u32) -> Result<(Date, Time, usize), String> {
    let (date, used) = parse_iso_date_prefix(text, style)?;
    if text.as_bytes().get(used) != Some(&b'T') && text.as_bytes().get(used) != Some(&b't') {
        return Err(parse_error(text, &format!(" at index {}", used)));
    }

    let (time, time_used) = parse_iso_time_prefix(&text[used + 1..], text)?;
    Ok((date, time, used + 1 + time_used))
}

fn check_instant_range(sec: i64, nano: u32) -> Result<(i64, u32), String> {
    if sec < INSTANT_MIN_SEC || sec > INSTANT_MAX_SEC {
        return Err(dte("Instant exceeds minimum or maximum instant".to_string()));
    }

    Ok((sec, nano))
}

fn instant_from_epoch(sec: i64, nano_adjust: i64) -> Result<(i64, u32), String> {
    let extra_sec = nano_adjust.div_euclid(1000000000);
    let nano = nano_adjust.rem_euclid(1000000000) as u32;
    let total = sec.checked_add(extra_sec).ok_or_else(|| dte("Instant exceeds minimum or maximum instant".to_string()))?;
    check_instant_range(total, nano)
}

fn format_instant(sec: i64, nano: u32) -> String {
    match date_time_from_epoch_second(sec, nano) {
        Ok((date, time)) => {
            if time.2 == 0 && nano == 0 {
                format!("{}T{:02}:{:02}:00Z", format_date(date), time.0, time.1)
            } else {
                format!("{}T{:02}:{:02}:{:02}{}Z", format_date(date), time.0, time.1, time.2, fraction_text(nano))
            }
        }
        Err(_) => format!("{}Z", sec),
    }
}

fn duration_text(sec: i64, nano: u32) -> String {
    if sec == 0 && nano == 0 {
        return "PT0S".to_string();
    }

    let hours = sec / 3600;
    let minutes = (sec % 3600) / 60;
    let mut seconds = sec % 60;
    let mut out = String::from("PT");
    if hours != 0 {
        out.push_str(&format!("{}H", hours));
    }

    if minutes != 0 {
        out.push_str(&format!("{}M", minutes));
    }

    if seconds == 0 && nano == 0 {
        if hours == 0 && minutes == 0 {
            out.push_str("0S");
        }
    } else {
        if seconds < 0 && nano > 0 {
            if seconds == -1 {
                out.push_str("-0");
            } else {
                out.push_str(&(seconds + 1).to_string());
            }

            let frac = format!("{:09}", 1000000000 - nano);
            out.push_str(&format!(".{}S", frac.trim_end_matches('0')));
        } else {
            if seconds == 0 && sec < 0 {
                out.push_str("-0");
            } else {
                out.push_str(&seconds.to_string());
            }

            if nano > 0 {
                let frac = format!("{:09}", nano);
                out.push_str(&format!(".{}", frac.trim_end_matches('0')));
            }

            out.push('S');
        }
    }

    let _ = &mut seconds;
    out
}

fn period_text(years: i32, months: i32, days: i32) -> String {
    if years == 0 && months == 0 && days == 0 {
        return "P0D".to_string();
    }

    let mut out = String::from("P");
    if years != 0 {
        out.push_str(&format!("{}Y", years));
    }

    if months != 0 {
        out.push_str(&format!("{}M", months));
    }

    if days != 0 {
        out.push_str(&format!("{}D", days));
    }

    out
}

// Signed decimal component like -2, +3, 1.5 returning value scaled
// by 1e9 as i128, or None.
fn parse_scaled(text: &str) -> Option<i128> {
    let (sign, rest) = if let Some(r) = text.strip_prefix('-') {
        (-1i128, r)
    } else if let Some(r) = text.strip_prefix('+') {
        (1i128, r)
    } else {
        (1i128, text)
    };
    let (whole, frac) = match rest.split_once(['.', ',']) {
        Some((w, fr)) => (w, fr),
        None => (rest, ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return None;
    }

    if !whole.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) || frac.len() > 9 {
        return None;
    }

    let whole_val: i128 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let frac_val: i128 = if frac.is_empty() { 0 } else { frac.parse::<i128>().ok()? * 10i128.pow(9 - frac.len() as u32) };
    Some(sign * (whole_val * 1000000000 + frac_val))
}

fn parse_duration(text: &str) -> Result<(i64, u32), String> {
    let fail = || format!("java.time.format.DateTimeParseException: Text cannot be parsed to a Duration");
    let (negate, body) = if let Some(r) = text.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = text.strip_prefix('+') {
        (false, r)
    } else {
        (false, text)
    };
    let body = body.strip_prefix('P').ok_or_else(fail)?;
    let (date_part, time_part) = match body.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (body, None),
    };
    let mut total_nanos: i128 = 0;
    let mut any = false;
    let mut rest = date_part;
    while !rest.is_empty() {
        let end = rest.find(|c: char| c.is_ascii_alphabetic()).ok_or_else(fail)?;
        let (num, tail) = rest.split_at(end);
        let unit = tail.chars().next().ok_or_else(fail)?;
        if unit != 'D' {
            return Err(fail());
        }

        total_nanos += parse_scaled(num).ok_or_else(fail)? * 86400;
        any = true;
        rest = &tail[unit.len_utf8()..];
    }

    if let Some(time) = time_part {
        if time.is_empty() {
            return Err(fail());
        }

        let mut rest = time;
        while !rest.is_empty() {
            let end = rest.find(|c: char| c.is_ascii_alphabetic()).ok_or_else(fail)?;
            let (num, tail) = rest.split_at(end);
            let unit = tail.chars().next().ok_or_else(fail)?;
            let factor = match unit {
                'H' => 3600i128,
                'M' => 60,
                'S' => 1,
                _ => return Err(fail()),
            };
            total_nanos += parse_scaled(num).ok_or_else(fail)? * factor;
            any = true;
            rest = &tail[unit.len_utf8()..];
        }
    }

    if !any {
        return Err(fail());
    }

    if negate {
        total_nanos = -total_nanos;
    }

    let sec = total_nanos.div_euclid(1000000000);
    let nano = total_nanos.rem_euclid(1000000000) as u32;
    let sec = i64::try_from(sec).map_err(|_| dte("Duration exceeds minimum or maximum".to_string()))?;
    Ok((sec, nano))
}

fn parse_period(text: &str) -> Result<(i32, i32, i32), String> {
    let fail = || parse_error(text, " at index 0");
    let (negate, body) = if let Some(r) = text.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = text.strip_prefix('+') {
        (false, r)
    } else {
        (false, text)
    };
    let body = body.strip_prefix('P').ok_or_else(fail)?;
    if body.is_empty() || body.contains('T') {
        return Err(fail());
    }

    let (mut years, mut months, mut days) = (0i64, 0i64, 0i64);
    let mut any = false;
    let mut rest = body;
    while !rest.is_empty() {
        let end = rest.find(|c: char| c.is_ascii_alphabetic()).ok_or_else(fail)?;
        let (num, tail) = rest.split_at(end);
        let unit = tail.chars().next().ok_or_else(fail)?;
        let value: i64 = num.parse().map_err(|_| fail())?;
        match unit {
            'Y' => years = value,
            'M' => months = value,
            'W' => days = value.checked_mul(7).ok_or_else(fail)?,
            'D' => days = value,
            _ => return Err(fail()),
        }

        any = true;
        rest = &tail[unit.len_utf8()..];
    }

    if !any {
        return Err(fail());
    }

    if negate {
        years = -years;
        months = -months;
        days = -days;
    }

    Ok((i32::try_from(years).map_err(|_| fail())?, i32::try_from(months).map_err(|_| fail())?, i32::try_from(days).map_err(|_| fail())?))
}

fn period_between(start: Date, end: Date) -> (i32, i32, i32) {
    let mut total_months = (end.0 as i64 * 12 + end.1 as i64 - 1) - (start.0 as i64 * 12 + start.1 as i64 - 1);
    let mut days = end.2 as i64 - start.2 as i64;
    if total_months > 0 && days < 0 {
        total_months -= 1;
        let shifted = plus_months(start, total_months).unwrap_or(start);
        days = epoch_day(end) - epoch_day(shifted);
    } else if total_months < 0 && days > 0 {
        total_months += 1;
        days -= month_len(end.0, end.1 - 1) as i64;
    }

    ((total_months / 12) as i32, (total_months % 12) as i32, days as i32)
}

fn zone_id_valid(id: &str) -> bool {
    if matches!(id, "UTC" | "UT" | "GMT" | "Z" | "Etc/UTC" | "Etc/GMT" | "Greenwich") {
        return true;
    }

    if parse_offset_seconds(id).is_some() {
        return true;
    }

    for prefix in ["UTC", "GMT", "UT"] {
        if let Some(rest) = id.strip_prefix(prefix) && (rest.starts_with('+') || rest.starts_with('-')) && parse_offset_seconds(rest).is_some() {
            return true;
        }
    }

    id.parse::<chrono_tz::Tz>().is_ok()
}

fn normalize_zone_id(id: &str) -> String {
    if id == "Z" {
        return "Z".to_string();
    }

    for prefix in ["UTC", "GMT", "UT"] {
        if let Some(rest) = id.strip_prefix(prefix) && (rest.starts_with('+') || rest.starts_with('-')) && let Some(offset) = parse_offset_seconds(rest) {
            return format!("{}{}", prefix, offset_id(offset));
        }
    }

    if let Some(offset) = parse_offset_seconds(id) {
        return offset_id(offset);
    }

    id.to_string()
}

// Local date-time in a zone to (epoch second, offset, adjusted
// local date-time). Gap shifts local forward; overlap keeps the
// earlier offset unless a preferred offset is given and valid.
fn resolve_local(zone_id: &str, date: Date, time: Time, preferred: Option<i32>) -> Result<(i64, i32, Date, Time), String> {
    let local_sec = date_time_epoch_second(date, time);
    if let Some(want) = preferred && zone_offset_seconds(zone_id, local_sec - want as i64) == Some(want) {
        return Ok((local_sec - want as i64, want, date, time));
    }

    let (epoch_sec, offset) = zone_local_to_epoch(zone_id, local_sec, true)
        .ok_or_else(|| dte(format!("Invalid local date-time in zone {}", zone_id)))?;
    let (adj_date, adj_time) = date_time_from_epoch_second(epoch_sec + offset as i64, time.3)?;
    Ok((epoch_sec, offset, adj_date, adj_time))
}

fn zoned_from_epoch(zone_id: &str, epoch_sec: i64, nano: u32) -> Result<(Date, Time, i32), String> {
    let offset = zone_offset_seconds(zone_id, epoch_sec)
        .ok_or_else(|| dte(format!("Invalid instant in zone {}", zone_id)))?;
    let (date, time) = date_time_from_epoch_second(epoch_sec + offset as i64, nano)?;
    Ok((date, time, offset))
}

#[derive(Default, Clone, Copy)]
struct ParsedFields {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
    day_of_year: Option<u32>,
    hour: Option<u32>,
    minute: Option<u32>,
    second: Option<u32>,
    nano: Option<u32>,
    offset: Option<i32>,
}

enum PatternTok {
    Lit(String),
    Field(char, usize),
}

fn tokenize_pattern(pattern: &str) -> Result<Vec<PatternTok>, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            if chars.get(i + 1) == Some(&'\'') {
                toks.push(PatternTok::Lit("'".to_string()));
                i += 2;
                continue;
            }

            let mut lit = String::new();
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                lit.push(chars[i]);
                i += 1;
            }

            if i >= chars.len() {
                return Err(format!("java.lang.IllegalArgumentException: Pattern ends with an incomplete string literal: {}", pattern));
            }

            i += 1;
            toks.push(PatternTok::Lit(lit));
        } else if c.is_ascii_alphabetic() {
            let mut count = 0;
            while i < chars.len() && chars[i] == c {
                count += 1;
                i += 1;
            }

            if !"yuMLdDEeHhKkmsSaAXxZzO".contains(c) {
                return Err(format!("java.lang.IllegalArgumentException: Unknown pattern letter: {}", c));
            }

            toks.push(PatternTok::Field(c, count));
        } else {
            toks.push(PatternTok::Lit(c.to_string()));
            i += 1;
        }
    }

    Ok(toks)
}

fn pad(value: u32, count: usize) -> String {
    format!("{:0width$}", value, width = count)
}

fn format_pattern(pattern: &str, date: Option<Date>, time: Option<Time>, offset: Option<i32>, zone_id: Option<&str>) -> Result<String, String> {
    let mut out = String::new();
    for tok in tokenize_pattern(pattern)? {
        match tok {
            PatternTok::Lit(lit) => out.push_str(&lit),
            PatternTok::Field(c, count) => {
                let need_date = || -> Result<Date, String> {
                    date.ok_or_else(|| dte(format!("Unsupported field: {}", c)))
                };
                match c {
                    'y' | 'u' => {
                        let d = need_date()?;
                        if count == 2 {
                            out.push_str(&pad(d.0.rem_euclid(100) as u32, 2));
                        } else if d.0 < 0 {
                            out.push_str(&format!("-{}", pad(d.0.unsigned_abs(), count)));
                        } else {
                            out.push_str(&pad(d.0 as u32, count));
                        }
                    }
                    'M' | 'L' => {
                        let d = need_date()?;
                        match count {
                            1 => out.push_str(&d.1.to_string()),
                            2 => out.push_str(&pad(d.1, 2)),
                            3 => out.push_str(MONTH_SHORT[(d.1 - 1) as usize]),
                            _ => out.push_str(MONTH_FULL[(d.1 - 1) as usize]),
                        }
                    }
                    'd' => out.push_str(&pad(need_date()?.2, count)),
                    'D' => out.push_str(&pad(day_of_year(need_date()?), count)),
                    'E' => {
                        let dow = day_of_week_value(need_date()?) as usize - 1;
                        out.push_str(if count >= 4 { DOW_FULL[dow] } else { DOW_SHORT[dow] });
                    }
                    'e' => out.push_str(&pad(day_of_week_value(need_date()?), count)),
                    'H' => out.push_str(&pad(time.map(|t| t.0).unwrap_or(0), count)),
                    'h' => {
                        let h = time.map(|t| t.0).unwrap_or(0);
                        out.push_str(&pad(if h % 12 == 0 { 12 } else { h % 12 }, count));
                    }
                    'K' => out.push_str(&pad(time.map(|t| t.0 % 12).unwrap_or(0), count)),
                    'k' => {
                        let h = time.map(|t| t.0).unwrap_or(0);
                        out.push_str(&pad(if h == 0 { 24 } else { h }, count));
                    }
                    'm' => out.push_str(&pad(time.map(|t| t.1).unwrap_or(0), count)),
                    's' => out.push_str(&pad(time.map(|t| t.2).unwrap_or(0), count)),
                    'S' => {
                        let full = format!("{:09}", time.map(|t| t.3).unwrap_or(0));
                        if count <= 9 {
                            out.push_str(&full[..count]);
                        } else {
                            out.push_str(&full);
                            out.push_str(&"0".repeat(count - 9));
                        }
                    }
                    'a' => out.push_str(if time.map(|t| t.0).unwrap_or(0) < 12 { "AM" } else { "PM" }),
                    'X' | 'x' => out.push_str(&offset_id(offset.unwrap_or(0))),
                    'Z' => {
                        let off = offset.unwrap_or(0);
                        let sign = if off < 0 { '-' } else { '+' };
                        out.push_str(&format!("{}{:02}{:02}", sign, off.abs() / 3600, (off.abs() % 3600) / 60));
                    }
                    'z' | 'O' => out.push_str(zone_id.unwrap_or("UTC")),
                    _ => out.push(c),
                }
            }
        }
    }

    Ok(out)
}

fn parse_pattern(pattern: &str, text: &str) -> Result<ParsedFields, String> {
    let toks = tokenize_pattern(pattern).map_err(|_| parse_error(text, " at index 0"))?;
    let input: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let mut fields = ParsedFields::default();
    let mut pm: Option<bool> = None;
    let mut hour12 = false;
    for (ti, tok) in toks.iter().enumerate() {
        match tok {
            PatternTok::Lit(lit) => {
                for lc in lit.chars() {
                    if input.get(pos) != Some(&lc) {
                        return Err(parse_error(text, &format!(" at index {}", pos)));
                    }

                    pos += 1;
                }
            }
            PatternTok::Field(c, count) => {
                let rest: String = input[pos..].iter().collect();
                let match_name = |names: &[&str]| -> Option<(usize, usize)> {
                    names.iter().enumerate().filter(|(_, name)| rest.len() >= name.len() && rest[..name.len()].eq_ignore_ascii_case(name)).max_by_key(|(_, name)| name.len()).map(|(i, name)| (i, name.len()))
                };
                match c {
                    'M' | 'L' if *count >= 3 => {
                        let found = match_name(&MONTH_FULL).or_else(|| match_name(&MONTH_SHORT))
                            .ok_or_else(|| parse_error(text, &format!(" at index {}", pos)))?;
                        fields.month = Some(found.0 as u32 + 1);
                        pos += found.1;
                    }
                    'E' => {
                        let found = match_name(&DOW_FULL).or_else(|| match_name(&DOW_SHORT))
                            .ok_or_else(|| parse_error(text, &format!(" at index {}", pos)))?;
                        pos += found.1;
                    }
                    'a' => {
                        if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case("PM") {
                            pm = Some(true);
                        } else if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case("AM") {
                            pm = Some(false);
                        } else {
                            return Err(parse_error(text, &format!(" at index {}", pos)));
                        }

                        pos += 2;
                    }
                    'X' | 'x' | 'Z' => {
                        if rest.starts_with('Z') {
                            fields.offset = Some(0);
                            pos += 1;
                        } else {
                            let mut end = 1;
                            while end < rest.len() && (rest.as_bytes()[end].is_ascii_digit() || rest.as_bytes()[end] == b':') {
                                end += 1;
                            }

                            fields.offset = Some(parse_offset_seconds(&rest[..end]).ok_or_else(|| parse_error(text, &format!(" at index {}", pos)))?);
                            pos += end;
                        }
                    }
                    _ => {
                        let next_is_field = matches!(toks.get(ti + 1), Some(PatternTok::Field(..)));
                        let max_digits = if next_is_field { *count } else { 10 };
                        let start = pos;
                        let mut negative = false;
                        if input.get(pos) == Some(&'-') && matches!(c, 'y' | 'u') {
                            negative = true;
                            pos += 1;
                        }

                        let mut value: i64 = 0;
                        let mut ndig = 0;
                        while pos < input.len() && input[pos].is_ascii_digit() && ndig < max_digits {
                            value = value * 10 + (input[pos] as i64 - '0' as i64);
                            pos += 1;
                            ndig += 1;
                        }

                        if ndig == 0 {
                            return Err(parse_error(text, &format!(" at index {}", start)));
                        }

                        if negative {
                            value = -value;
                        }

                        match c {
                            'y' | 'u' => fields.year = Some(if *count == 2 && !negative { 2000 + value as i32 } else { value as i32 }),
                            'M' | 'L' => fields.month = Some(value as u32),
                            'd' => fields.day = Some(value as u32),
                            'D' => fields.day_of_year = Some(value as u32),
                            'H' | 'k' => fields.hour = Some(value as u32),
                            'h' | 'K' => {
                                fields.hour = Some(value as u32);
                                hour12 = true;
                            }
                            'm' => fields.minute = Some(value as u32),
                            's' => fields.second = Some(value as u32),
                            'S' => {
                                let scale = 10u32.pow(9u32.saturating_sub(ndig as u32));
                                fields.nano = Some(value as u32 * scale);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    if pos != input.len() {
        return Err(parse_error(text, &format!(" at index {}", pos)));
    }

    if hour12 {
        let h = fields.hour.unwrap_or(0) % 12;
        fields.hour = Some(h + if pm == Some(true) { 12 } else { 0 });
    }

    Ok(fields)
}

fn fields_to_date(fields: &ParsedFields, text: &str, style: u32) -> Result<Date, String> {
    let year = fields.year.ok_or_else(|| parse_error(text, ": Unable to obtain LocalDate from TemporalAccessor"))?;
    if let Some(doy) = fields.day_of_year {
        let days = days_from_civil(year, 0, 1) + doy as i64 - 1;
        return date_from_epoch_day(days).map_err(|_| parse_error(text, " at index 0"));
    }

    let month = fields.month.ok_or_else(|| parse_error(text, ": Unable to obtain LocalDate from TemporalAccessor"))?;
    let day = fields.day.ok_or_else(|| parse_error(text, ": Unable to obtain LocalDate from TemporalAccessor"))?;
    resolve_date(text, year, month, day, style)
}

fn fields_to_time(fields: &ParsedFields, text: &str) -> Result<Time, String> {
    let hour = fields.hour.ok_or_else(|| parse_error(text, ": Unable to obtain LocalTime from TemporalAccessor"))?;
    valid_time(hour, fields.minute.unwrap_or(0), fields.second.unwrap_or(0), fields.nano.unwrap_or(0))
        .map_err(|e| parse_error(text, &format!(": {}", e.split_once(": ").map(|(_, m)| m).unwrap_or(&e))))
}

fn formatter_parts(vm: &Vm, id: u32) -> (String, u32, u32) {
    let pid = field_u32(vm, id, crate::vm::FIELD_PATTERN);
    let pattern = vm.heap.get_string(pid).unwrap_or("").to_string();
    (pattern, field_u32(vm, id, "resolver"), field_u32(vm, id, "kind"))
}

fn alloc_formatter(vm: &mut Vm, pattern: &str, resolver: u32, kind: u32) -> u32 {
    let pid = vm.heap.alloc_string(pattern);
    alloc(vm, "java/time/format/DateTimeFormatter", &[(crate::vm::FIELD_PATTERN, pid), ("resolver", resolver), ("kind", kind)])
}

// Temporal components of any supported temporal object, for
// formatting and field access.
fn temporal_parts(vm: &Vm, id: u32) -> (Option<Date>, Option<Time>, Option<i32>, Option<String>) {
    match class_of(vm, id).as_str() {
        "java/time/LocalDate" | "java/time/YearMonth" | "java/time/MonthDay" | "java/time/Year" => (Some(read_date(vm, id)), None, None, None),
        "java/time/LocalTime" => (None, Some(read_time(vm, id)), None, None),
        "java/time/LocalDateTime" => (Some(read_date(vm, id)), Some(read_time(vm, id)), None, None),
        "java/time/OffsetDateTime" => (Some(read_date(vm, id)), Some(read_time(vm, id)), Some(f(vm, id, "offset")), None),
        "java/time/ZonedDateTime" => (Some(read_date(vm, id)), Some(read_time(vm, id)), Some(f(vm, id, "offset")), Some(read_zone_id_string(vm, id))),
        "java/time/Instant" => {
            let (sec, nano) = read_instant(vm, id);
            match date_time_from_epoch_second(sec, nano) {
                Ok((date, time)) => (Some(date), Some(time), Some(0), Some("Z".to_string())),
                Err(_) => (None, None, Some(0), None),
            }
        }
        _ => (None, None, None, None),
    }
}

fn format_with_formatter(vm: &Vm, formatter_id: u32, temporal_id: u32) -> Result<String, String> {
    let (pattern, _, kind) = formatter_parts(vm, formatter_id);
    let (date, time, offset, zone) = temporal_parts(vm, temporal_id);
    if kind == 0 {
        return format_pattern(&pattern, date, time, offset, zone.as_deref());
    }

    let text = match kind {
        1 => date.map(format_date),
        2 => time.map(format_time),
        3 => match (date, time) {
            (Some(d), Some(t)) => Some(format_date_time(d, t)),
            _ => None,
        },
        4 => {
            let (sec, nano) = read_instant(vm, temporal_id);
            Some(format_instant(sec, nano))
        }
        5 => match (date, time, offset) {
            (Some(d), Some(t), Some(o)) => Some(format!("{}{}", format_date_time(d, t), offset_id(o))),
            _ => None,
        },
        6 => match (date, time, offset, zone.as_deref()) {
            (Some(d), Some(t), Some(o), Some(z)) => Some(format!("{}{}[{}]", format_date_time(d, t), offset_id(o), z)),
            _ => None,
        },
        _ => match (date, time) {
            (Some(d), Some(t)) => Some(format_date_time(d, t)),
            (Some(d), None) => Some(format_date(d)),
            (None, Some(t)) => Some(format_time(t)),
            _ => None,
        },
    };
    text.ok_or_else(|| dte("Unable to format temporal".to_string()))
}

fn unit_name(vm: &Vm, id: u32) -> String {
    enum_name(vm, id)
}

fn unsupported_unit(unit: &str) -> String {
    format!("java.time.temporal.UnsupportedTemporalTypeException: Unsupported unit: {}", unit)
}

fn plus_date_unit(date: Date, amount: i64, unit: &str) -> Result<Date, String> {
    match unit {
        "DAYS" => plus_days(date, amount),
        "WEEKS" => plus_days(date, amount.checked_mul(7).ok_or_else(|| dte("Overflow".to_string()))?),
        "MONTHS" => plus_months(date, amount),
        "YEARS" => plus_months(date, amount.checked_mul(12).ok_or_else(|| dte("Overflow".to_string()))?),
        "DECADES" => plus_months(date, amount.checked_mul(120).ok_or_else(|| dte("Overflow".to_string()))?),
        "CENTURIES" => plus_months(date, amount.checked_mul(1200).ok_or_else(|| dte("Overflow".to_string()))?),
        "MILLENNIA" => plus_months(date, amount.checked_mul(12000).ok_or_else(|| dte("Overflow".to_string()))?),
        "ERAS" => plus_months(date, amount.checked_mul(12000000000).ok_or_else(|| dte("Overflow".to_string()))?),
        _ => Err(unsupported_unit(unit)),
    }
}

fn unit_nanos(unit: &str) -> Option<i128> {
    Some(match unit {
        "NANOS" => 1,
        "MICROS" => 1000,
        "MILLIS" => 1000000,
        "SECONDS" => 1000000000,
        "MINUTES" => 60000000000,
        "HOURS" => 3600000000000,
        "HALF_DAYS" => 43200000000000,
        "DAYS" => 86400000000000,
        "WEEKS" => 604800000000000,
        _ => return None,
    })
}

fn date_until(start: Date, end: Date, unit: &str) -> Result<i64, String> {
    match unit {
        "DAYS" => Ok(epoch_day(end) - epoch_day(start)),
        "WEEKS" => Ok((epoch_day(end) - epoch_day(start)) / 7),
        "MONTHS" | "YEARS" | "DECADES" | "CENTURIES" | "MILLENNIA" => {
            let period = period_between(start, end);
            let months = period.0 as i64 * 12 + period.1 as i64;
            Ok(match unit {
                "MONTHS" => months,
                "YEARS" => months / 12,
                "DECADES" => months / 120,
                "CENTURIES" => months / 1200,
                _ => months / 12000,
            })
        }
        _ => Err(unsupported_unit(unit)),
    }
}

fn truncate_time(time: Time, unit: &str) -> Result<Time, String> {
    let nanos = time_nano_of_day(time) as i128;
    let step = unit_nanos(unit).ok_or_else(|| unsupported_unit(unit))?;
    if step > 86400000000000 {
        return Err(unsupported_unit(unit));
    }

    Ok(time_from_nano_of_day((nanos / step * step) as i64))
}

// Adjuster kinds: 1 firstDayOfMonth, 2 lastDayOfMonth,
// 3 firstDayOfYear, 4 lastDayOfYear, 5 next, 6 nextOrSame,
// 7 previous, 8 previousOrSame, 9 firstInMonth, 10 lastInMonth,
// 11 dayOfWeekInMonth (param ordinal, dow value).
fn apply_adjuster(vm: &Vm, adjuster_id: u32, date: Date) -> Result<Date, String> {
    let class = class_of(vm, adjuster_id);
    if class == "java/time/LocalDate" {
        return Ok(read_date(vm, adjuster_id));
    }

    let kind = field_u32(vm, adjuster_id, "kind");
    let dow = field_u32(vm, adjuster_id, "dow");
    let current = day_of_week_value(date);
    match kind {
        1 => Ok((date.0, date.1, 1)),
        2 => Ok((date.0, date.1, month_len(date.0, date.1 - 1))),
        3 => Ok((date.0, 1, 1)),
        4 => Ok((date.0, 12, 31)),
        5 => {
            let diff = (dow as i64 - current as i64).rem_euclid(7);
            plus_days(date, if diff == 0 { 7 } else { diff })
        }
        6 => plus_days(date, (dow as i64 - current as i64).rem_euclid(7)),
        7 => {
            let diff = (current as i64 - dow as i64).rem_euclid(7);
            plus_days(date, -if diff == 0 { 7 } else { diff })
        }
        8 => plus_days(date, -(current as i64 - dow as i64).rem_euclid(7)),
        9 => apply_adjuster_dow_in_month(date, 1, dow),
        10 => {
            let last = (date.0, date.1, month_len(date.0, date.1 - 1));
            plus_days(last, -(day_of_week_value(last) as i64 - dow as i64).rem_euclid(7))
        }
        11 => apply_adjuster_dow_in_month(date, f(vm, adjuster_id, "ordinal"), dow),
        _ => Err(dte("Unsupported adjuster".to_string())),
    }
}

fn apply_adjuster_dow_in_month(date: Date, ordinal: i32, dow: u32) -> Result<Date, String> {
    if ordinal > 0 {
        let first = (date.0, date.1, 1);
        let offset = (dow as i64 - day_of_week_value(first) as i64).rem_euclid(7) + (ordinal as i64 - 1) * 7;
        plus_days(first, offset)
    } else if ordinal < 0 {
        let last = (date.0, date.1, month_len(date.0, date.1 - 1));
        let offset = (day_of_week_value(last) as i64 - dow as i64).rem_euclid(7) + (-ordinal as i64 - 1) * 7;
        plus_days(last, -offset)
    } else {
        Err(dte("Invalid ordinal".to_string()))
    }
}

fn week_field_value(date: Date, first_dow: u32, min_days: u32, which: u32) -> i64 {
    let week_one_start = |year: i32| -> i64 {
        let jan1 = days_from_civil(year, 0, 1);
        let jan1_dow = (jan1 + 3).rem_euclid(7) as u32 + 1;
        let back = (jan1_dow as i64 - first_dow as i64).rem_euclid(7);
        let start = jan1 - back;
        if 7 - back < min_days as i64 {
            start + 7
        } else {
            start
        }
    };
    let days = epoch_day(date);
    let mut week_year = date.0;
    if days < week_one_start(week_year) {
        week_year -= 1;
    } else if days >= week_one_start(week_year + 1) {
        week_year += 1;
    }

    match which {
        1 => week_year as i64,
        2 => (day_of_week_value(date) as i64 - first_dow as i64).rem_euclid(7) + 1,
        _ => (days - week_one_start(week_year)) / 7 + 1,
    }
}

fn chrono_field_value(vm: &Vm, id: u32, field: &str) -> Result<i64, String> {
    let (date, time, offset, _) = temporal_parts(vm, id);
    let need_date = || date.ok_or_else(|| unsupported_unit(field));
    let need_time = || time.ok_or_else(|| unsupported_unit(field));
    Ok(match field {
        "YEAR" => need_date()?.0 as i64,
        "MONTH_OF_YEAR" => need_date()?.1 as i64,
        "DAY_OF_MONTH" => need_date()?.2 as i64,
        "DAY_OF_YEAR" => day_of_year(need_date()?) as i64,
        "DAY_OF_WEEK" => day_of_week_value(need_date()?) as i64,
        "ERA" => if need_date()?.0 >= 1 { 1 } else { 0 },
        "YEAR_OF_ERA" => {
            let y = need_date()?.0;
            if y >= 1 { y as i64 } else { 1 - y as i64 }
        }
        "PROLEPTIC_MONTH" => {
            let d = need_date()?;
            d.0 as i64 * 12 + d.1 as i64 - 1
        }
        "ALIGNED_WEEK_OF_YEAR" => ((day_of_year(need_date()?) as i64 - 1) / 7) + 1,
        "ALIGNED_WEEK_OF_MONTH" => ((need_date()?.2 as i64 - 1) / 7) + 1,
        "ALIGNED_DAY_OF_WEEK_IN_MONTH" => ((need_date()?.2 as i64 - 1) % 7) + 1,
        "ALIGNED_DAY_OF_WEEK_IN_YEAR" => ((day_of_year(need_date()?) as i64 - 1) % 7) + 1,
        "HOUR_OF_DAY" => need_time()?.0 as i64,
        "CLOCK_HOUR_OF_DAY" => {
            let h = need_time()?.0;
            if h == 0 { 24 } else { h as i64 }
        }
        "HOUR_OF_AMPM" => (need_time()?.0 % 12) as i64,
        "CLOCK_HOUR_OF_AMPM" => {
            let h = need_time()?.0 % 12;
            if h == 0 { 12 } else { h as i64 }
        }
        "AMPM_OF_DAY" => (need_time()?.0 / 12) as i64,
        "MINUTE_OF_HOUR" => need_time()?.1 as i64,
        "MINUTE_OF_DAY" => need_time()?.0 as i64 * 60 + need_time()?.1 as i64,
        "SECOND_OF_MINUTE" => need_time()?.2 as i64,
        "SECOND_OF_DAY" => need_time()?.0 as i64 * 3600 + need_time()?.1 as i64 * 60 + need_time()?.2 as i64,
        "MILLI_OF_SECOND" => (need_time()?.3 / 1000000) as i64,
        "MICRO_OF_SECOND" => (need_time()?.3 / 1000) as i64,
        "NANO_OF_SECOND" => need_time()?.3 as i64,
        "MILLI_OF_DAY" => time_nano_of_day(need_time()?) / 1000000,
        "MICRO_OF_DAY" => time_nano_of_day(need_time()?) / 1000,
        "NANO_OF_DAY" => time_nano_of_day(need_time()?),
        "EPOCH_DAY" => epoch_day(need_date()?),
        "INSTANT_SECONDS" => {
            if class_of(vm, id) == "java/time/Instant" {
                read_instant(vm, id).0
            } else if let (Some(d), Some(t), Some(o)) = (date, time, offset) {
                date_time_epoch_second(d, t) - o as i64
            } else {
                return Err(unsupported_unit(field));
            }
        }
        "OFFSET_SECONDS" => offset.ok_or_else(|| unsupported_unit(field))? as i64,
        _ => return Err(unsupported_unit(field)),
    })
}

fn get_field_value(vm: &Vm, id: u32, field_id: u32) -> Result<i64, String> {
    let class = class_of(vm, field_id);
    if class == "java/time/temporal/WeekFields$ComputedDayOfField" {
        let (date, _, _, _) = temporal_parts(vm, id);
        let date = date.ok_or_else(|| unsupported_unit("week field"))?;
        return Ok(week_field_value(date, field_u32(vm, field_id, "first_dow"), field_u32(vm, field_id, "min_days"), field_u32(vm, field_id, "which")));
    }

    chrono_field_value(vm, id, &enum_name(vm, field_id))
}

fn rebuild_date_time(vm: &mut Vm, orig_id: u32, date: Date, time: Time) -> Result<u32, String> {
    match class_of(vm, orig_id).as_str() {
        "java/time/OffsetDateTime" => Ok(alloc_offset_date_time(vm, date, time, f(vm, orig_id, "offset"))),
        "java/time/ZonedDateTime" => {
            let zone = read_zone_id_string(vm, orig_id);
            let (_, offset, adj_date, adj_time) = resolve_local(&zone, date, time, Some(f(vm, orig_id, "offset")))?;
            Ok(alloc_zoned(vm, adj_date, adj_time, offset, &zone))
        }
        _ => Ok(alloc_date_time(vm, date, time)),
    }
}

fn date_time_plus_nanos(vm: &mut Vm, orig_id: u32, date: Date, time: Time, nanos: i128) -> Result<u32, String> {
    if class_of(vm, orig_id) == "java/time/ZonedDateTime" {
        let zone = read_zone_id_string(vm, orig_id);
        let epoch_sec = date_time_epoch_second(date, time) - f(vm, orig_id, "offset") as i64;
        let total = epoch_sec as i128 * 1000000000 + time.3 as i128 + nanos;
        let new_sec = total.div_euclid(1000000000) as i64;
        let new_nano = total.rem_euclid(1000000000) as u32;
        let (d, t, offset) = zoned_from_epoch(&zone, new_sec, new_nano)?;
        return Ok(alloc_zoned(vm, d, t, offset, &zone));
    }

    let total = date_time_epoch_second(date, time) as i128 * 1000000000 + time.3 as i128 + nanos;
    let new_sec = total.div_euclid(1000000000) as i64;
    let new_nano = total.rem_euclid(1000000000) as u32;
    let (d, t) = date_time_from_epoch_second(new_sec, new_nano)?;
    rebuild_date_time(vm, orig_id, d, t)
}

fn amount_parts(vm: &Vm, amount_id: u32) -> Result<(i32, i32, i32, i64, u32), String> {
    match class_of(vm, amount_id).as_str() {
        "java/time/Period" => {
            let (y, m, d) = read_period(vm, amount_id);
            Ok((y, m, d, 0, 0))
        }
        "java/time/Duration" => {
            let (sec, nano) = read_duration(vm, amount_id);
            Ok((0, 0, 0, sec, nano))
        }
        _ => Err(dte("Unsupported temporal amount".to_string())),
    }
}

fn apply_amount_date(date: Date, amount: (i32, i32, i32, i64, u32), sign: i64) -> Result<Date, String> {
    let months = (amount.0 as i64 * 12 + amount.1 as i64) * sign;
    let shifted = plus_months(date, months)?;
    plus_days(shifted, amount.2 as i64 * sign)
}

fn apply_amount_date_time(vm: &mut Vm, orig_id: u32, date: Date, time: Time, amount: (i32, i32, i32, i64, u32), sign: i64) -> Result<u32, String> {
    let shifted = apply_amount_date(date, amount, sign)?;
    let nanos = (amount.3 as i128 * 1000000000 + amount.4 as i128) * sign as i128;
    if nanos == 0 {
        rebuild_date_time(vm, orig_id, shifted, time)
    } else {
        date_time_plus_nanos(vm, orig_id, shifted, time, nanos)
    }
}

type NativeResult = Option<Result<Option<u64>, String>>;

fn ok_id(id: u32) -> NativeResult {
    Some(Ok(Some(id as u64)))
}

fn ok_long(value: i64) -> NativeResult {
    Some(Ok(Some(value as u64)))
}

fn ok_int(value: i32) -> NativeResult {
    Some(Ok(Some(value as u32 as u64)))
}

fn ok_bool(value: bool) -> NativeResult {
    Some(Ok(Some(if value { 1 } else { 0 })))
}

fn err_result(error: String) -> NativeResult {
    Some(Err(error))
}

fn ok_string(ctx: &mut NativeCall, text: &str) -> NativeResult {
    let id = ctx.vm.heap.alloc_string(text);
    ok_id(id)
}

pub fn invoke(ctx: &mut NativeCall) -> NativeResult {
    let class = ctx.class_name().to_string();
    let method = ctx.method;
    let this = ctx.this();
    match (class.as_str(), method) {
        ("java/time/LocalDate", "of") => {
            let month = if ctx.sig_is(&["(ILjava/time/Month;I)Ljava/time/LocalDate;"]) {
                field_u32(ctx.vm, ctx.arg(1), crate::vm::FIELD_ORDINAL) + 1
            } else {
                ctx.arg(1)
            };
            match valid_date(ctx.arg_i32(0), month, ctx.arg(2)) {
                Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalDate", "parse") => {
            let text = ctx.string_arg(0);
            let parsed = if ctx.args.len() > 1 {
                let (pattern, resolver, kind) = formatter_parts(ctx.vm, ctx.arg(1));
                if kind == 0 {
                    parse_pattern(&pattern, &text).and_then(|fields| fields_to_date(&fields, &text, resolver))
                } else {
                    parse_iso_date(&text, resolver)
                }
            } else {
                parse_iso_date(&text, 0)
            };
            match parsed {
                Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalDate", "now") => {
            let (sec, nano) = now_epoch();
            let offset = if ctx.args.is_empty() { 0 } else { zone_offset_seconds(&read_zone_id_string(ctx.vm, ctx.arg(0)), sec).unwrap_or(0) };
            match date_time_from_epoch_second(sec + offset as i64, nano) {
                Ok((date, _)) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalDate", "ofEpochDay") => match date_from_epoch_day(ctx.arg_u64(0) as i64) {
            Ok(date) => ok_id(alloc_date(ctx.vm, date)),
            Err(e) => err_result(e),
        },
        ("java/time/LocalDate", "ofYearDay") => {
            let year = ctx.arg_i32(0);
            let doy = ctx.arg_i32(1);
            let len = if is_leap_year(year) { 366 } else { 365 };
            if doy < 1 || doy > len {
                err_result(dte(format!("Invalid value for DayOfYear (valid values 1 - {}): {}", len, doy)))
            } else {
                match date_from_epoch_day(days_from_civil(year, 0, 1) + doy as i64 - 1) {
                    Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                    Err(e) => err_result(e),
                }
            }
        }
        ("java/time/LocalDate", "from") => {
            let (date, _, _, _) = temporal_parts(ctx.vm, ctx.arg(0));
            match date {
                Some(date) => ok_id(alloc_date(ctx.vm, date)),
                None => err_result(dte("Unable to obtain LocalDate from TemporalAccessor".to_string())),
            }
        }
        ("java/time/LocalDate", "getYear") => ok_int(read_date(ctx.vm, this).0),
        ("java/time/LocalDate", "getMonthValue") => ok_int(read_date(ctx.vm, this).1 as i32),
        ("java/time/LocalDate", "getMonth") => {
            let month = read_date(ctx.vm, this).1;
            ok_id(enum_id(ctx.vm, "java/time/Month", MONTH_NAMES[(month - 1) as usize]))
        }
        ("java/time/LocalDate", "getDayOfMonth") => ok_int(read_date(ctx.vm, this).2 as i32),
        ("java/time/LocalDate", "getDayOfYear") => ok_int(day_of_year(read_date(ctx.vm, this)) as i32),
        ("java/time/LocalDate", "getDayOfWeek") => {
            let dow = day_of_week_value(read_date(ctx.vm, this));
            ok_id(enum_id(ctx.vm, "java/time/DayOfWeek", DOW_NAMES[(dow - 1) as usize]))
        }
        ("java/time/LocalDate", "lengthOfMonth") => {
            let date = read_date(ctx.vm, this);
            ok_int(month_len(date.0, date.1 - 1) as i32)
        }
        ("java/time/LocalDate", "lengthOfYear") => ok_int(if is_leap_year(read_date(ctx.vm, this).0) { 366 } else { 365 }),
        ("java/time/LocalDate", "isLeapYear") => ok_bool(is_leap_year(read_date(ctx.vm, this).0)),
        ("java/time/LocalDate", "toEpochDay") => ok_long(epoch_day(read_date(ctx.vm, this))),
        ("java/time/LocalDate", "plusDays") | ("java/time/LocalDate", "plusWeeks") | ("java/time/LocalDate", "plusMonths") | ("java/time/LocalDate", "plusYears")
        | ("java/time/LocalDate", "minusDays") | ("java/time/LocalDate", "minusWeeks") | ("java/time/LocalDate", "minusMonths") | ("java/time/LocalDate", "minusYears") => {
            let amount = ctx.arg_u64(1) as i64 * if method.starts_with("minus") { -1 } else { 1 };
            let unit = match method {
                "plusDays" | "minusDays" => "DAYS",
                "plusWeeks" | "minusWeeks" => "WEEKS",
                "plusMonths" | "minusMonths" => "MONTHS",
                _ => "YEARS",
            };
            match plus_date_unit(read_date(ctx.vm, this), amount, unit) {
                Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalDate", "plus") | ("java/time/LocalDate", "minus") => {
            let sign = if method == "minus" { -1 } else { 1 };
            let result = if ctx.sig_is(&["(JLjava/time/temporal/TemporalUnit;)Ljava/time/LocalDate;"]) {
                plus_date_unit(read_date(ctx.vm, this), ctx.arg_u64(1) as i64 * sign, &unit_name(ctx.vm, ctx.arg(3)))
            } else {
                amount_parts(ctx.vm, ctx.arg(1)).and_then(|amount| apply_amount_date(read_date(ctx.vm, this), amount, sign))
            };
            match result {
                Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalDate", "until") => {
            let end = read_date(ctx.vm, ctx.arg(1));
            if ctx.args.len() > 2 {
                match date_until(read_date(ctx.vm, this), end, &unit_name(ctx.vm, ctx.arg(2))) {
                    Ok(value) => ok_long(value),
                    Err(e) => err_result(e),
                }
            } else {
                let (y, m, d) = period_between(read_date(ctx.vm, this), end);
                ok_id(alloc_period(ctx.vm, y, m, d))
            }
        }
        ("java/time/LocalDate", "isBefore") => ok_bool(epoch_day(read_date(ctx.vm, this)) < epoch_day(read_date(ctx.vm, ctx.arg(1)))),
        ("java/time/LocalDate", "isAfter") => ok_bool(epoch_day(read_date(ctx.vm, this)) > epoch_day(read_date(ctx.vm, ctx.arg(1)))),
        ("java/time/LocalDate", "isEqual") => ok_bool(read_date(ctx.vm, this) == read_date(ctx.vm, ctx.arg(1))),
        ("java/time/LocalDate", "atTime") => {
            let date = read_date(ctx.vm, this);
            let time = if ctx.sig_is(&["(Ljava/time/LocalTime;)Ljava/time/LocalDateTime;"]) {
                read_time(ctx.vm, ctx.arg(1))
            } else {
                match valid_time(ctx.arg(1), ctx.arg(2), ctx.arg(3), ctx.arg(4)) {
                    Ok(time) => time,
                    Err(e) => return err_result(e),
                }
            };
            ok_id(alloc_date_time(ctx.vm, date, time))
        }
        ("java/time/LocalDate", "atStartOfDay") => {
            let date = read_date(ctx.vm, this);
            if ctx.args.len() > 1 {
                let zone = read_zone_id_string(ctx.vm, ctx.arg(1));
                match resolve_local(&zone, date, (0, 0, 0, 0), None) {
                    Ok((_, offset, adj_date, adj_time)) => ok_id(alloc_zoned(ctx.vm, adj_date, adj_time, offset, &zone)),
                    Err(e) => err_result(e),
                }
            } else {
                ok_id(alloc_date_time(ctx.vm, date, (0, 0, 0, 0)))
            }
        }
        ("java/time/LocalDate", "with") => {
            let date = read_date(ctx.vm, this);
            let result = if ctx.args.len() > 2 {
                let field = enum_name(ctx.vm, ctx.arg(1));
                let value = ctx.arg_u64(2) as i64;
                match field.as_str() {
                    "YEAR" => valid_date(value as i32, date.1, date.2.min(month_len(value as i32, date.1 - 1))),
                    "MONTH_OF_YEAR" => valid_date(date.0, value as u32, date.2.min(month_len(date.0, (value as u32).saturating_sub(1).min(11)))),
                    "DAY_OF_MONTH" => valid_date(date.0, date.1, value as u32),
                    "DAY_OF_YEAR" => date_from_epoch_day(days_from_civil(date.0, 0, 1) + value - 1),
                    "EPOCH_DAY" => date_from_epoch_day(value),
                    _ => Err(unsupported_unit(&field)),
                }
            } else {
                apply_adjuster(ctx.vm, ctx.arg(1), date)
            };
            match result {
                Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalDate", "withYear") | ("java/time/LocalDate", "withMonth") | ("java/time/LocalDate", "withDayOfMonth") | ("java/time/LocalDate", "withDayOfYear") => {
            let date = read_date(ctx.vm, this);
            let value = ctx.arg_i32(1);
            let result = match method {
                "withYear" => valid_date(value, date.1, date.2.min(month_len(value, date.1 - 1))),
                "withMonth" => {
                    if (1..=12).contains(&value) {
                        valid_date(date.0, value as u32, date.2.min(month_len(date.0, value as u32 - 1)))
                    } else {
                        valid_date(date.0, value as u32, date.2)
                    }
                }
                "withDayOfMonth" => valid_date(date.0, date.1, value as u32),
                _ => date_from_epoch_day(days_from_civil(date.0, 0, 1) + value as i64 - 1),
            };
            match result {
                Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalTime", "of") => match valid_time(ctx.arg(0), ctx.arg(1), ctx.arg(2), ctx.arg(3)) {
            Ok(time) => ok_id(alloc_time(ctx.vm, time)),
            Err(e) => err_result(e),
        },
        ("java/time/LocalTime", "parse") => {
            let text = ctx.string_arg(0);
            let parsed = if ctx.args.len() > 1 {
                let (pattern, _, kind) = formatter_parts(ctx.vm, ctx.arg(1));
                if kind == 0 {
                    parse_pattern(&pattern, &text).and_then(|fields| fields_to_time(&fields, &text))
                } else {
                    parse_iso_time(&text)
                }
            } else {
                parse_iso_time(&text)
            };
            match parsed {
                Ok(time) => ok_id(alloc_time(ctx.vm, time)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalTime", "now") => {
            let (sec, nano) = now_epoch();
            let offset = if ctx.args.is_empty() { 0 } else { zone_offset_seconds(&read_zone_id_string(ctx.vm, ctx.arg(0)), sec).unwrap_or(0) };
            match date_time_from_epoch_second(sec + offset as i64, nano) {
                Ok((_, time)) => ok_id(alloc_time(ctx.vm, time)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/LocalTime", "ofSecondOfDay") => {
            let sec = ctx.arg_u64(0) as i64;
            if !(0..86400).contains(&sec) {
                err_result(dte(format!("Invalid value for SecondOfDay (valid values 0 - 86399): {}", sec)))
            } else {
                ok_id(alloc_time(ctx.vm, time_from_nano_of_day(sec * 1000000000)))
            }
        }
        ("java/time/LocalTime", "ofNanoOfDay") => {
            let nanos = ctx.arg_u64(0) as i64;
            if !(0..86400000000000).contains(&nanos) {
                err_result(dte(format!("Invalid value for NanoOfDay (valid values 0 - 86399999999999): {}", nanos)))
            } else {
                ok_id(alloc_time(ctx.vm, time_from_nano_of_day(nanos)))
            }
        }
        ("java/time/LocalTime", "from") => {
            let (_, time, _, _) = temporal_parts(ctx.vm, ctx.arg(0));
            match time {
                Some(time) => ok_id(alloc_time(ctx.vm, time)),
                None => err_result(dte("Unable to obtain LocalTime from TemporalAccessor".to_string())),
            }
        }
        ("java/time/LocalTime", "getHour") => ok_int(read_time(ctx.vm, this).0 as i32),
        ("java/time/LocalTime", "getMinute") => ok_int(read_time(ctx.vm, this).1 as i32),
        ("java/time/LocalTime", "getSecond") => ok_int(read_time(ctx.vm, this).2 as i32),
        ("java/time/LocalTime", "getNano") => ok_int(read_time(ctx.vm, this).3 as i32),
        ("java/time/LocalTime", "toSecondOfDay") => ok_int((time_nano_of_day(read_time(ctx.vm, this)) / 1000000000) as i32),
        ("java/time/LocalTime", "toNanoOfDay") => ok_long(time_nano_of_day(read_time(ctx.vm, this))),
        ("java/time/LocalTime", "plusHours") | ("java/time/LocalTime", "plusMinutes") | ("java/time/LocalTime", "plusSeconds") | ("java/time/LocalTime", "plusNanos")
        | ("java/time/LocalTime", "minusHours") | ("java/time/LocalTime", "minusMinutes") | ("java/time/LocalTime", "minusSeconds") | ("java/time/LocalTime", "minusNanos") => {
            let amount = ctx.arg_u64(1) as i64 * if method.starts_with("minus") { -1 } else { 1 };
            let factor: i128 = match method {
                "plusHours" | "minusHours" => 3600000000000,
                "plusMinutes" | "minusMinutes" => 60000000000,
                "plusSeconds" | "minusSeconds" => 1000000000,
                _ => 1,
            };
            let nanos = time_nano_of_day(read_time(ctx.vm, this)) as i128 + amount as i128 * factor;
            ok_id(alloc_time(ctx.vm, time_from_nano_of_day(nanos.rem_euclid(86400000000000) as i64)))
        }
        ("java/time/LocalTime", "plus") | ("java/time/LocalTime", "minus") => {
            let sign = if method == "minus" { -1i128 } else { 1 };
            let nanos = if ctx.sig_is(&["(JLjava/time/temporal/TemporalUnit;)Ljava/time/LocalTime;"]) {
                let unit = unit_name(ctx.vm, ctx.arg(3));
                match unit_nanos(&unit) {
                    Some(step) => ctx.arg_u64(1) as i64 as i128 * step * sign,
                    None => return err_result(unsupported_unit(&unit)),
                }
            } else {
                match amount_parts(ctx.vm, ctx.arg(1)) {
                    Ok(amount) => (amount.3 as i128 * 1000000000 + amount.4 as i128) * sign,
                    Err(e) => return err_result(e),
                }
            };
            let total = time_nano_of_day(read_time(ctx.vm, this)) as i128 + nanos;
            ok_id(alloc_time(ctx.vm, time_from_nano_of_day(total.rem_euclid(86400000000000) as i64)))
        }
        ("java/time/LocalTime", "until") => {
            let unit = unit_name(ctx.vm, ctx.arg(2));
            let diff = time_nano_of_day(read_time(ctx.vm, ctx.arg(1))) as i128 - time_nano_of_day(read_time(ctx.vm, this)) as i128;
            match unit_nanos(&unit) {
                Some(step) => ok_long((diff / step) as i64),
                None => err_result(unsupported_unit(&unit)),
            }
        }
        ("java/time/LocalTime", "truncatedTo") => match truncate_time(read_time(ctx.vm, this), &unit_name(ctx.vm, ctx.arg(1))) {
            Ok(time) => ok_id(alloc_time(ctx.vm, time)),
            Err(e) => err_result(e),
        },
        ("java/time/LocalTime", "isBefore") => ok_bool(time_nano_of_day(read_time(ctx.vm, this)) < time_nano_of_day(read_time(ctx.vm, ctx.arg(1)))),
        ("java/time/LocalTime", "isAfter") => ok_bool(time_nano_of_day(read_time(ctx.vm, this)) > time_nano_of_day(read_time(ctx.vm, ctx.arg(1)))),
        ("java/time/LocalTime", "atDate") => ok_id(alloc_date_time(ctx.vm, read_date(ctx.vm, ctx.arg(1)), read_time(ctx.vm, this))),
        ("java/time/LocalTime", "withHour") | ("java/time/LocalTime", "withMinute") | ("java/time/LocalTime", "withSecond") | ("java/time/LocalTime", "withNano") => {
            let mut time = read_time(ctx.vm, this);
            match method {
                "withHour" => time.0 = ctx.arg(1),
                "withMinute" => time.1 = ctx.arg(1),
                "withSecond" => time.2 = ctx.arg(1),
                _ => time.3 = ctx.arg(1),
            }

            match valid_time(time.0, time.1, time.2, time.3) {
                Ok(time) => ok_id(alloc_time(ctx.vm, time)),
                Err(e) => err_result(e),
            }
        }
        _ => return invoke_date_time(ctx, &class, method, this),
    }
}

fn invoke_date_time(ctx: &mut NativeCall, class: &str, method: &str, this: u32) -> NativeResult {
    let is_date_time = matches!(class, "java/time/LocalDateTime" | "java/time/OffsetDateTime" | "java/time/ZonedDateTime");
    if is_date_time {
        match method {
            "of" if class == "java/time/LocalDateTime" => {
                if ctx.sig_is(&["(Ljava/time/LocalDate;Ljava/time/LocalTime;)Ljava/time/LocalDateTime;"]) {
                    return ok_id(alloc_date_time(ctx.vm, read_date(ctx.vm, ctx.arg(0)), read_time(ctx.vm, ctx.arg(1))));
                }

                let month = if ctx.sig_is(&["(ILjava/time/Month;IIIII)Ljava/time/LocalDateTime;", "(ILjava/time/Month;IIII)Ljava/time/LocalDateTime;", "(ILjava/time/Month;III)Ljava/time/LocalDateTime;"]) {
                    field_u32(ctx.vm, ctx.arg(1), crate::vm::FIELD_ORDINAL) + 1
                } else {
                    ctx.arg(1)
                };
                let date = match valid_date(ctx.arg_i32(0), month, ctx.arg(2)) {
                    Ok(date) => date,
                    Err(e) => return err_result(e),
                };
                return match valid_time(ctx.arg(3), ctx.arg(4), ctx.arg(5), ctx.arg(6)) {
                    Ok(time) => ok_id(alloc_date_time(ctx.vm, date, time)),
                    Err(e) => err_result(e),
                };
            }
            "of" if class == "java/time/ZonedDateTime" => {
                if ctx.sig_is(&["(Ljava/time/LocalDateTime;Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;"]) {
                    let date = read_date(ctx.vm, ctx.arg(0));
                    let time = read_time(ctx.vm, ctx.arg(0));
                    let zone = read_zone_id_string(ctx.vm, ctx.arg(1));
                    return match resolve_local(&zone, date, time, None) {
                        Ok((_, offset, adj_date, adj_time)) => ok_id(alloc_zoned(ctx.vm, adj_date, adj_time, offset, &zone)),
                        Err(e) => err_result(e),
                    };
                }

                if ctx.sig_is(&["(Ljava/time/LocalDate;Ljava/time/LocalTime;Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;"]) {
                    let zone = read_zone_id_string(ctx.vm, ctx.arg(2));
                    return match resolve_local(&zone, read_date(ctx.vm, ctx.arg(0)), read_time(ctx.vm, ctx.arg(1)), None) {
                        Ok((_, offset, adj_date, adj_time)) => ok_id(alloc_zoned(ctx.vm, adj_date, adj_time, offset, &zone)),
                        Err(e) => err_result(e),
                    };
                }

                let date = match valid_date(ctx.arg_i32(0), ctx.arg(1), ctx.arg(2)) {
                    Ok(date) => date,
                    Err(e) => return err_result(e),
                };
                let time = match valid_time(ctx.arg(3), ctx.arg(4), ctx.arg(5), ctx.arg(6)) {
                    Ok(time) => time,
                    Err(e) => return err_result(e),
                };
                let zone = read_zone_id_string(ctx.vm, ctx.arg(7));
                return match resolve_local(&zone, date, time, None) {
                    Ok((_, offset, adj_date, adj_time)) => ok_id(alloc_zoned(ctx.vm, adj_date, adj_time, offset, &zone)),
                    Err(e) => err_result(e),
                };
            }
            "of" if class == "java/time/OffsetDateTime" => {
                if ctx.sig_is(&["(Ljava/time/LocalDateTime;Ljava/time/ZoneOffset;)Ljava/time/OffsetDateTime;"]) {
                    return ok_id(alloc_offset_date_time(ctx.vm, read_date(ctx.vm, ctx.arg(0)), read_time(ctx.vm, ctx.arg(0)), f(ctx.vm, ctx.arg(1), "offset")));
                }

                if ctx.sig_is(&["(Ljava/time/LocalDate;Ljava/time/LocalTime;Ljava/time/ZoneOffset;)Ljava/time/OffsetDateTime;"]) {
                    return ok_id(alloc_offset_date_time(ctx.vm, read_date(ctx.vm, ctx.arg(0)), read_time(ctx.vm, ctx.arg(1)), f(ctx.vm, ctx.arg(2), "offset")));
                }

                let date = match valid_date(ctx.arg_i32(0), ctx.arg(1), ctx.arg(2)) {
                    Ok(date) => date,
                    Err(e) => return err_result(e),
                };
                let time = match valid_time(ctx.arg(3), ctx.arg(4), ctx.arg(5), ctx.arg(6)) {
                    Ok(time) => time,
                    Err(e) => return err_result(e),
                };
                return ok_id(alloc_offset_date_time(ctx.vm, date, time, f(ctx.vm, ctx.arg(7), "offset")));
            }
            "ofInstant" => {
                let (sec, nano) = read_instant(ctx.vm, ctx.arg(0));
                if class == "java/time/ZonedDateTime" {
                    let zone = read_zone_id_string(ctx.vm, ctx.arg(1));
                    return match zoned_from_epoch(&zone, sec, nano) {
                        Ok((date, time, offset)) => ok_id(alloc_zoned(ctx.vm, date, time, offset, &zone)),
                        Err(e) => err_result(e),
                    };
                }

                let offset = f(ctx.vm, ctx.arg(1), "offset");
                return match date_time_from_epoch_second(sec + offset as i64, nano) {
                    Ok((date, time)) => ok_id(alloc_offset_date_time(ctx.vm, date, time, offset)),
                    Err(e) => err_result(e),
                };
            }
            "parse" => {
                let text = ctx.string_arg(0);
                if ctx.args.len() > 1 {
                    let (pattern, resolver, kind) = formatter_parts(ctx.vm, ctx.arg(1));
                    if kind == 0 {
                        let fields = match parse_pattern(&pattern, &text) {
                            Ok(fields) => fields,
                            Err(e) => return err_result(e),
                        };
                        let date = match fields_to_date(&fields, &text, resolver) {
                            Ok(date) => date,
                            Err(e) => return err_result(e),
                        };
                        let time = match fields_to_time(&fields, &text) {
                            Ok(time) => time,
                            Err(e) => return err_result(e),
                        };
                        return match rebuild_date_time(ctx.vm, this, date, time) {
                            Ok(id) => ok_id(id),
                            Err(e) => err_result(e),
                        };
                    }
                }

                let style = if ctx.args.len() > 1 { formatter_parts(ctx.vm, ctx.arg(1)).1 } else { 0 };
                let (date, time, used) = match parse_iso_date_time(&text, style) {
                    Ok(parts) => parts,
                    Err(e) => return err_result(e),
                };
                if class == "java/time/LocalDateTime" {
                    if used != text.len() {
                        return err_result(parse_error(&text, &format!(" at index {}", used)));
                    }

                    return ok_id(alloc_date_time(ctx.vm, date, time));
                }

                let rest = &text[used..];
                if class == "java/time/OffsetDateTime" {
                    return match parse_offset_suffix(rest, &text, used) {
                        Ok(offset) => ok_id(alloc_offset_date_time(ctx.vm, date, time, offset)),
                        Err(e) => err_result(e),
                    };
                }

                let (offset_part, zone_part) = match rest.split_once('[') {
                    Some((o, z)) => (o, Some(z.trim_end_matches(']'))),
                    None => (rest, None),
                };
                let offset = match parse_offset_suffix(offset_part, &text, used) {
                    Ok(offset) => offset,
                    Err(e) => return err_result(e),
                };
                let zone = zone_part.map(|z| z.to_string()).unwrap_or_else(|| offset_id(offset));
                if !zone_id_valid(&zone) {
                    return err_result(format!("java.time.zone.ZoneRulesException: Unknown time-zone ID: {}", zone));
                }

                return ok_id(alloc_zoned(ctx.vm, date, time, offset, &normalize_zone_id(&zone)));
            }
            "now" => {
                let (sec, nano) = now_epoch();
                if class == "java/time/ZonedDateTime" {
                    let zone = if ctx.args.is_empty() { "UTC".to_string() } else { read_zone_id_string(ctx.vm, ctx.arg(0)) };
                    return match zoned_from_epoch(&zone, sec, nano) {
                        Ok((date, time, offset)) => ok_id(alloc_zoned(ctx.vm, date, time, offset, &zone)),
                        Err(e) => err_result(e),
                    };
                }

                let offset = if ctx.args.is_empty() { 0 } else if class_of(ctx.vm, ctx.arg(0)) == "java/time/ZoneOffset" { f(ctx.vm, ctx.arg(0), "offset") } else { zone_offset_seconds(&read_zone_id_string(ctx.vm, ctx.arg(0)), sec).unwrap_or(0) };
                return match date_time_from_epoch_second(sec + offset as i64, nano) {
                    Ok((date, time)) => {
                        if class == "java/time/OffsetDateTime" {
                            ok_id(alloc_offset_date_time(ctx.vm, date, time, offset))
                        } else {
                            ok_id(alloc_date_time(ctx.vm, date, time))
                        }
                    }
                    Err(e) => err_result(e),
                };
            }
            "from" => {
                let (date, time, offset, zone) = temporal_parts(ctx.vm, ctx.arg(0));
                return match (date, time) {
                    (Some(date), Some(time)) => {
                        if class == "java/time/ZonedDateTime" {
                            let zone = zone.unwrap_or_else(|| offset_id(offset.unwrap_or(0)));
                            ok_id(alloc_zoned(ctx.vm, date, time, offset.unwrap_or(0), &zone))
                        } else if class == "java/time/OffsetDateTime" {
                            ok_id(alloc_offset_date_time(ctx.vm, date, time, offset.unwrap_or(0)))
                        } else {
                            ok_id(alloc_date_time(ctx.vm, date, time))
                        }
                    }
                    _ => err_result(dte("Unable to obtain date-time from TemporalAccessor".to_string())),
                };
            }
            _ => {}
        }

        let date = read_date(ctx.vm, this);
        let time = read_time(ctx.vm, this);
        match method {
            "toLocalDate" => return ok_id(alloc_date(ctx.vm, date)),
            "toLocalTime" => return ok_id(alloc_time(ctx.vm, time)),
            "toLocalDateTime" => return ok_id(alloc_date_time(ctx.vm, date, time)),
            "getYear" => return ok_int(date.0),
            "getMonthValue" => return ok_int(date.1 as i32),
            "getMonth" => return ok_id(enum_id(ctx.vm, "java/time/Month", MONTH_NAMES[(date.1 - 1) as usize])),
            "getDayOfMonth" => return ok_int(date.2 as i32),
            "getDayOfYear" => return ok_int(day_of_year(date) as i32),
            "getDayOfWeek" => return ok_id(enum_id(ctx.vm, "java/time/DayOfWeek", DOW_NAMES[(day_of_week_value(date) - 1) as usize])),
            "getHour" => return ok_int(time.0 as i32),
            "getMinute" => return ok_int(time.1 as i32),
            "getSecond" => return ok_int(time.2 as i32),
            "getNano" => return ok_int(time.3 as i32),
            "getOffset" => return ok_id(alloc_zone_offset(ctx.vm, f(ctx.vm, this, "offset"))),
            "getZone" => {
                if class == "java/time/ZonedDateTime" {
                    let zone = read_zone_id_string(ctx.vm, this);
                    if parse_offset_seconds(&zone).is_some() || zone == "Z" {
                        return ok_id(alloc_zone_offset(ctx.vm, f(ctx.vm, this, "offset")));
                    }

                    return ok_id(alloc_zone_id(ctx.vm, &zone));
                }

                return ok_id(alloc_zone_offset(ctx.vm, f(ctx.vm, this, "offset")));
            }
            "toEpochSecond" => {
                let offset = if ctx.args.len() > 1 { f(ctx.vm, ctx.arg(1), "offset") } else { f(ctx.vm, this, "offset") };
                return ok_long(date_time_epoch_second(date, time) - offset as i64);
            }
            "toInstant" => {
                let sec = date_time_epoch_second(date, time) - f(ctx.vm, this, "offset") as i64;
                return match check_instant_range(sec, time.3) {
                    Ok((sec, nano)) => ok_id(alloc_instant(ctx.vm, sec, nano)),
                    Err(e) => err_result(e),
                };
            }
            "atZone" => {
                let zone = read_zone_id_string(ctx.vm, ctx.arg(1));
                return match resolve_local(&zone, date, time, None) {
                    Ok((_, offset, adj_date, adj_time)) => ok_id(alloc_zoned(ctx.vm, adj_date, adj_time, offset, &zone)),
                    Err(e) => err_result(e),
                };
            }
            "atOffset" => return ok_id(alloc_offset_date_time(ctx.vm, date, time, f(ctx.vm, ctx.arg(1), "offset"))),
            "withOffsetSameInstant" => {
                let offset = f(ctx.vm, ctx.arg(1), "offset");
                let sec = date_time_epoch_second(date, time) - f(ctx.vm, this, "offset") as i64 + offset as i64;
                return match date_time_from_epoch_second(sec, time.3) {
                    Ok((d, t)) => ok_id(alloc_offset_date_time(ctx.vm, d, t, offset)),
                    Err(e) => err_result(e),
                };
            }
            "withOffsetSameLocal" => return ok_id(alloc_offset_date_time(ctx.vm, date, time, f(ctx.vm, ctx.arg(1), "offset"))),
            "withZoneSameInstant" => {
                let zone = read_zone_id_string(ctx.vm, ctx.arg(1));
                let sec = date_time_epoch_second(date, time) - f(ctx.vm, this, "offset") as i64;
                return match zoned_from_epoch(&zone, sec, time.3) {
                    Ok((d, t, offset)) => ok_id(alloc_zoned(ctx.vm, d, t, offset, &zone)),
                    Err(e) => err_result(e),
                };
            }
            "withZoneSameLocal" => {
                let zone = read_zone_id_string(ctx.vm, ctx.arg(1));
                return match resolve_local(&zone, date, time, None) {
                    Ok((_, offset, adj_date, adj_time)) => ok_id(alloc_zoned(ctx.vm, adj_date, adj_time, offset, &zone)),
                    Err(e) => err_result(e),
                };
            }
            "atZoneSameInstant" => {
                let zone = read_zone_id_string(ctx.vm, ctx.arg(1));
                let sec = date_time_epoch_second(date, time) - f(ctx.vm, this, "offset") as i64;
                return match zoned_from_epoch(&zone, sec, time.3) {
                    Ok((d, t, offset)) => ok_id(alloc_zoned(ctx.vm, d, t, offset, &zone)),
                    Err(e) => err_result(e),
                };
            }
            "withEarlierOffsetAtOverlap" | "withLaterOffsetAtOverlap" => {
                let zone = read_zone_id_string(ctx.vm, this);
                let local_sec = date_time_epoch_second(date, time);
                let mut offsets: Vec<i32> = Vec::new();
                for sample in [local_sec - 172800, local_sec, local_sec + 172800] {
                    if let Some(off) = zone_offset_seconds(&zone, sample) && !offsets.contains(&off) && zone_offset_seconds(&zone, local_sec - off as i64) == Some(off) {
                        offsets.push(off);
                    }
                }

                offsets.sort_unstable();
                let chosen = if method == "withEarlierOffsetAtOverlap" { offsets.last() } else { offsets.first() }.copied().unwrap_or_else(|| f(ctx.vm, this, "offset"));
                return ok_id(alloc_zoned(ctx.vm, date, time, chosen, &zone));
            }
            "plusYears" | "plusMonths" | "plusWeeks" | "plusDays" | "minusYears" | "minusMonths" | "minusWeeks" | "minusDays" => {
                let amount = ctx.arg_u64(1) as i64 * if method.starts_with("minus") { -1 } else { 1 };
                let unit = match method {
                    "plusYears" | "minusYears" => "YEARS",
                    "plusMonths" | "minusMonths" => "MONTHS",
                    "plusWeeks" | "minusWeeks" => "WEEKS",
                    _ => "DAYS",
                };
                return match plus_date_unit(date, amount, unit).and_then(|d| rebuild_date_time(ctx.vm, this, d, time)) {
                    Ok(id) => ok_id(id),
                    Err(e) => err_result(e),
                };
            }
            "plusHours" | "plusMinutes" | "plusSeconds" | "plusNanos" | "minusHours" | "minusMinutes" | "minusSeconds" | "minusNanos" => {
                let amount = ctx.arg_u64(1) as i64 * if method.starts_with("minus") { -1 } else { 1 };
                let factor: i128 = match method {
                    "plusHours" | "minusHours" => 3600000000000,
                    "plusMinutes" | "minusMinutes" => 60000000000,
                    "plusSeconds" | "minusSeconds" => 1000000000,
                    _ => 1,
                };
                return match date_time_plus_nanos(ctx.vm, this, date, time, amount as i128 * factor) {
                    Ok(id) => ok_id(id),
                    Err(e) => err_result(e),
                };
            }
            "plus" | "minus" => {
                let sign = if method == "minus" { -1 } else { 1 };
                if ctx.sig.as_deref().is_some_and(|sig| sig.starts_with("(JLjava/time/temporal/TemporalUnit;)")) {
                    let unit = unit_name(ctx.vm, ctx.arg(3));
                    let amount = ctx.arg_u64(1) as i64 * sign;
                    if let Some(step) = unit_nanos(&unit) {
                        if matches!(unit.as_str(), "DAYS" | "WEEKS") && class == "java/time/ZonedDateTime" {
                            return match plus_date_unit(date, amount, &unit).and_then(|d| rebuild_date_time(ctx.vm, this, d, time)) {
                                Ok(id) => ok_id(id),
                                Err(e) => err_result(e),
                            };
                        }

                        return match date_time_plus_nanos(ctx.vm, this, date, time, amount as i128 * step) {
                            Ok(id) => ok_id(id),
                            Err(e) => err_result(e),
                        };
                    }

                    return match plus_date_unit(date, amount, &unit).and_then(|d| rebuild_date_time(ctx.vm, this, d, time)) {
                        Ok(id) => ok_id(id),
                        Err(e) => err_result(e),
                    };
                }

                return match amount_parts(ctx.vm, ctx.arg(1)).and_then(|amount| apply_amount_date_time(ctx.vm, this, date, time, amount, sign)) {
                    Ok(id) => ok_id(id),
                    Err(e) => err_result(e),
                };
            }
            "until" => {
                let end_date = read_date(ctx.vm, ctx.arg(1));
                let end_time = read_time(ctx.vm, ctx.arg(1));
                let unit = unit_name(ctx.vm, ctx.arg(2));
                if let Some(step) = unit_nanos(&unit) {
                    let start_nanos = date_time_epoch_second(date, time) as i128 * 1000000000 + time.3 as i128;
                    let end_nanos = date_time_epoch_second(end_date, end_time) as i128 * 1000000000 + end_time.3 as i128;
                    return ok_long(((end_nanos - start_nanos) / step) as i64);
                }

                return match date_until(date, end_date, &unit) {
                    Ok(value) => ok_long(value),
                    Err(e) => err_result(e),
                };
            }
            "truncatedTo" => {
                let unit = unit_name(ctx.vm, ctx.arg(1));
                if unit == "DAYS" {
                    return match rebuild_date_time(ctx.vm, this, date, (0, 0, 0, 0)) {
                        Ok(id) => ok_id(id),
                        Err(e) => err_result(e),
                    };
                }

                return match truncate_time(time, &unit).and_then(|t| rebuild_date_time(ctx.vm, this, date, t)) {
                    Ok(id) => ok_id(id),
                    Err(e) => err_result(e),
                };
            }
            "isBefore" | "isAfter" | "isEqual" => {
                let other = ctx.arg(1);
                let start = date_time_epoch_second(date, time) as i128 * 1000000000 + time.3 as i128 - f(ctx.vm, this, "offset") as i128 * 1000000000;
                let end = date_time_epoch_second(read_date(ctx.vm, other), read_time(ctx.vm, other)) as i128 * 1000000000 + read_time(ctx.vm, other).3 as i128 - f(ctx.vm, other, "offset") as i128 * 1000000000;
                return ok_bool(match method {
                    "isBefore" => start < end,
                    "isAfter" => start > end,
                    _ => start == end,
                });
            }
            "with" => {
                if ctx.args.len() > 2 {
                    let field = enum_name(ctx.vm, ctx.arg(1));
                    let value = ctx.arg_u64(2) as i64;
                    let result = match field.as_str() {
                        "YEAR" => valid_date(value as i32, date.1, date.2.min(month_len(value as i32, date.1 - 1))).map(|d| (d, time)),
                        "MONTH_OF_YEAR" => valid_date(date.0, value as u32, date.2.min(month_len(date.0, (value as u32).saturating_sub(1).min(11)))).map(|d| (d, time)),
                        "DAY_OF_MONTH" => valid_date(date.0, date.1, value as u32).map(|d| (d, time)),
                        "HOUR_OF_DAY" => valid_time(value as u32, time.1, time.2, time.3).map(|t| (date, t)),
                        "MINUTE_OF_HOUR" => valid_time(time.0, value as u32, time.2, time.3).map(|t| (date, t)),
                        "SECOND_OF_MINUTE" => valid_time(time.0, time.1, value as u32, time.3).map(|t| (date, t)),
                        "NANO_OF_SECOND" => valid_time(time.0, time.1, time.2, value as u32).map(|t| (date, t)),
                        _ => Err(unsupported_unit(&field)),
                    };
                    return match result.and_then(|(d, t)| rebuild_date_time(ctx.vm, this, d, t)) {
                        Ok(id) => ok_id(id),
                        Err(e) => err_result(e),
                    };
                }

                if class_of(ctx.vm, ctx.arg(1)) == "java/time/LocalDate" {
                    return match rebuild_date_time(ctx.vm, this, read_date(ctx.vm, ctx.arg(1)), time) {
                        Ok(id) => ok_id(id),
                        Err(e) => err_result(e),
                    };
                }

                if class_of(ctx.vm, ctx.arg(1)) == "java/time/LocalTime" {
                    return match rebuild_date_time(ctx.vm, this, date, read_time(ctx.vm, ctx.arg(1))) {
                        Ok(id) => ok_id(id),
                        Err(e) => err_result(e),
                    };
                }

                return match apply_adjuster(ctx.vm, ctx.arg(1), date).and_then(|d| rebuild_date_time(ctx.vm, this, d, time)) {
                    Ok(id) => ok_id(id),
                    Err(e) => err_result(e),
                };
            }
            "withYear" | "withMonth" | "withDayOfMonth" | "withDayOfYear" | "withHour" | "withMinute" | "withSecond" | "withNano" => {
                let value = ctx.arg_i32(1);
                let result = match method {
                    "withYear" => valid_date(value, date.1, date.2.min(month_len(value, date.1 - 1))).map(|d| (d, time)),
                    "withMonth" => valid_date(date.0, value as u32, date.2.min(month_len(date.0, (value as u32).saturating_sub(1).min(11)))).map(|d| (d, time)),
                    "withDayOfMonth" => valid_date(date.0, date.1, value as u32).map(|d| (d, time)),
                    "withDayOfYear" => date_from_epoch_day(days_from_civil(date.0, 0, 1) + value as i64 - 1).map(|d| (d, time)),
                    "withHour" => valid_time(value as u32, time.1, time.2, time.3).map(|t| (date, t)),
                    "withMinute" => valid_time(time.0, value as u32, time.2, time.3).map(|t| (date, t)),
                    "withSecond" => valid_time(time.0, time.1, value as u32, time.3).map(|t| (date, t)),
                    _ => valid_time(time.0, time.1, time.2, value as u32).map(|t| (date, t)),
                };
                return match result.and_then(|(d, t)| rebuild_date_time(ctx.vm, this, d, t)) {
                    Ok(id) => ok_id(id),
                    Err(e) => err_result(e),
                };
            }
            _ => {}
        }
    }

    invoke_instant(ctx, class, method, this)
}

fn invoke_instant(ctx: &mut NativeCall, class: &str, method: &str, this: u32) -> NativeResult {
    match (class, method) {
        ("java/time/Instant", "ofEpochSecond") => {
            let nano = if ctx.args.len() > 2 { ctx.arg_u64(2) as i64 } else { 0 };
            match instant_from_epoch(ctx.arg_u64(0) as i64, nano) {
                Ok((sec, nano)) => ok_id(alloc_instant(ctx.vm, sec, nano)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Instant", "ofEpochMilli") => {
            let ms = ctx.arg_u64(0) as i64;
            match instant_from_epoch(ms.div_euclid(1000), ms.rem_euclid(1000) * 1000000) {
                Ok((sec, nano)) => ok_id(alloc_instant(ctx.vm, sec, nano)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Instant", "parse") => {
            let text = ctx.string_arg(0);
            let parsed = (|| -> Result<(i64, u32), String> {
                let (date, time, used) = parse_iso_date_time(&text, 0)?;
                if used >= text.len() {
                    return Err(parse_error(&text, &format!(" at index {}", used)));
                }

                let offset = parse_offset_suffix(&text[used..], &text, used)?;
                let sec = date_time_epoch_second(date, time) - offset as i64;
                check_instant_range(sec, time.3).map_err(|_| parse_error(&text, ": Instant exceeds minimum or maximum instant"))
            })();
            match parsed {
                Ok((sec, nano)) => ok_id(alloc_instant(ctx.vm, sec, nano)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Instant", "now") => {
            let (sec, nano) = now_epoch();
            ok_id(alloc_instant(ctx.vm, sec, nano))
        }
        ("java/time/Instant", "from") => {
            let other = ctx.arg(0);
            if class_of(ctx.vm, other) == "java/time/Instant" {
                let (sec, nano) = read_instant(ctx.vm, other);
                ok_id(alloc_instant(ctx.vm, sec, nano))
            } else {
                let (date, time, offset, _) = temporal_parts(ctx.vm, other);
                match (date, time, offset) {
                    (Some(date), Some(time), Some(offset)) => ok_id(alloc_instant(ctx.vm, date_time_epoch_second(date, time) - offset as i64, time.3)),
                    _ => err_result(dte("Unable to obtain Instant from TemporalAccessor".to_string())),
                }
            }
        }
        ("java/time/Instant", "getEpochSecond") => ok_long(read_instant(ctx.vm, this).0),
        ("java/time/Instant", "getNano") => ok_int(read_instant(ctx.vm, this).1 as i32),
        ("java/time/Instant", "toEpochMilli") => {
            let (sec, nano) = read_instant(ctx.vm, this);
            match sec.checked_mul(1000).and_then(|ms| ms.checked_add((nano / 1000000) as i64)) {
                Some(ms) => ok_long(ms),
                None => err_result("java.lang.ArithmeticException: long overflow".to_string()),
            }
        }
        ("java/time/Instant", "plusSeconds") | ("java/time/Instant", "plusMillis") | ("java/time/Instant", "plusNanos")
        | ("java/time/Instant", "minusSeconds") | ("java/time/Instant", "minusMillis") | ("java/time/Instant", "minusNanos") => {
            let amount = ctx.arg_u64(1) as i64 * if method.starts_with("minus") { -1 } else { 1 };
            let (sec, nano) = read_instant(ctx.vm, this);
            let nanos = sec as i128 * 1000000000 + nano as i128 + amount as i128 * match method {
                "plusSeconds" | "minusSeconds" => 1000000000,
                "plusMillis" | "minusMillis" => 1000000,
                _ => 1,
            };
            match instant_from_epoch(nanos.div_euclid(1000000000) as i64, nanos.rem_euclid(1000000000) as i64) {
                Ok((sec, nano)) => ok_id(alloc_instant(ctx.vm, sec, nano)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Instant", "plus") | ("java/time/Instant", "minus") => {
            let sign = if method == "minus" { -1i128 } else { 1 };
            let nanos = if ctx.sig.as_deref().is_some_and(|sig| sig.starts_with("(JLjava/time/temporal/TemporalUnit;)")) {
                let unit = unit_name(ctx.vm, ctx.arg(3));
                match unit_nanos(&unit) {
                    Some(step) => ctx.arg_u64(1) as i64 as i128 * step * sign,
                    None => return err_result(unsupported_unit(&unit)),
                }
            } else {
                match amount_parts(ctx.vm, ctx.arg(1)) {
                    Ok(amount) if amount.0 == 0 && amount.1 == 0 && amount.2 == 0 => (amount.3 as i128 * 1000000000 + amount.4 as i128) * sign,
                    Ok(_) => return err_result(unsupported_unit("Period")),
                    Err(e) => return err_result(e),
                }
            };
            let (sec, nano) = read_instant(ctx.vm, this);
            let total = sec as i128 * 1000000000 + nano as i128 + nanos;
            match instant_from_epoch(total.div_euclid(1000000000) as i64, total.rem_euclid(1000000000) as i64) {
                Ok((sec, nano)) => ok_id(alloc_instant(ctx.vm, sec, nano)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Instant", "until") => {
            let unit = unit_name(ctx.vm, ctx.arg(2));
            let (sec, nano) = read_instant(ctx.vm, this);
            let (end_sec, end_nano) = read_instant(ctx.vm, ctx.arg(1));
            let diff = (end_sec as i128 - sec as i128) * 1000000000 + end_nano as i128 - nano as i128;
            match unit_nanos(&unit) {
                Some(step) => ok_long((diff / step) as i64),
                None => err_result(unsupported_unit(&unit)),
            }
        }
        ("java/time/Instant", "truncatedTo") => {
            let unit = unit_name(ctx.vm, ctx.arg(1));
            let (sec, nano) = read_instant(ctx.vm, this);
            match unit_nanos(&unit) {
                Some(step) if step <= 86400000000000 => {
                    let total = sec as i128 * 1000000000 + nano as i128;
                    let truncated = total.div_euclid(step) * step;
                    ok_id(alloc_instant(ctx.vm, truncated.div_euclid(1000000000) as i64, truncated.rem_euclid(1000000000) as u32))
                }
                _ => err_result(unsupported_unit(&unit)),
            }
        }
        ("java/time/Instant", "atZone") => {
            let (sec, nano) = read_instant(ctx.vm, this);
            let zone = read_zone_id_string(ctx.vm, ctx.arg(1));
            match zoned_from_epoch(&zone, sec, nano) {
                Ok((date, time, offset)) => ok_id(alloc_zoned(ctx.vm, date, time, offset, &zone)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Instant", "atOffset") => {
            let (sec, nano) = read_instant(ctx.vm, this);
            let offset = f(ctx.vm, ctx.arg(1), "offset");
            match date_time_from_epoch_second(sec + offset as i64, nano) {
                Ok((date, time)) => ok_id(alloc_offset_date_time(ctx.vm, date, time, offset)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Instant", "isBefore") => {
            let (sec, nano) = read_instant(ctx.vm, this);
            let (other_sec, other_nano) = read_instant(ctx.vm, ctx.arg(1));
            ok_bool((sec, nano) < (other_sec, other_nano))
        }
        ("java/time/Instant", "isAfter") => {
            let (sec, nano) = read_instant(ctx.vm, this);
            let (other_sec, other_nano) = read_instant(ctx.vm, ctx.arg(1));
            ok_bool((sec, nano) > (other_sec, other_nano))
        }
        ("java/time/Duration", "ofDays") | ("java/time/Duration", "ofHours") | ("java/time/Duration", "ofMinutes") | ("java/time/Duration", "ofSeconds") | ("java/time/Duration", "ofMillis") | ("java/time/Duration", "ofNanos") => {
            let amount = ctx.arg_u64(0) as i64;
            let nanos = amount as i128 * match method {
                "ofDays" => 86400000000000,
                "ofHours" => 3600000000000,
                "ofMinutes" => 60000000000,
                "ofSeconds" => 1000000000,
                "ofMillis" => 1000000,
                _ => 1,
            } + if method == "ofSeconds" && ctx.args.len() > 2 { ctx.arg_u64(2) as i64 as i128 } else { 0 };
            ok_id(alloc_duration(ctx.vm, nanos.div_euclid(1000000000) as i64, nanos.rem_euclid(1000000000) as u32))
        }
        ("java/time/Duration", "of") => {
            let unit = unit_name(ctx.vm, ctx.arg(2));
            match unit_nanos(&unit) {
                Some(step) => {
                    let nanos = ctx.arg_u64(0) as i64 as i128 * step;
                    ok_id(alloc_duration(ctx.vm, nanos.div_euclid(1000000000) as i64, nanos.rem_euclid(1000000000) as u32))
                }
                None => err_result(unsupported_unit(&unit)),
            }
        }
        ("java/time/Duration", "parse") => match parse_duration(&ctx.string_arg(0)) {
            Ok((sec, nano)) => ok_id(alloc_duration(ctx.vm, sec, nano)),
            Err(e) => err_result(e),
        },
        ("java/time/Duration", "between") => {
            let start = ctx.arg(0);
            let end = ctx.arg(1);
            let to_nanos = |id: u32| -> Option<i128> {
                if class_of(ctx.vm, id) == "java/time/Instant" {
                    let (sec, nano) = read_instant(ctx.vm, id);
                    Some(sec as i128 * 1000000000 + nano as i128)
                } else {
                    let (date, time, offset, _) = temporal_parts(ctx.vm, id);
                    match (date, time) {
                        (Some(date), Some(time)) => Some((date_time_epoch_second(date, time) - offset.unwrap_or(0) as i64) as i128 * 1000000000 + time.3 as i128),
                        _ => None,
                    }
                }
            };
            match (to_nanos(start), to_nanos(end)) {
                (Some(a), Some(b)) => {
                    let diff = b - a;
                    ok_id(alloc_duration(ctx.vm, diff.div_euclid(1000000000) as i64, diff.rem_euclid(1000000000) as u32))
                }
                _ => err_result(dte("Unable to obtain Duration from TemporalAccessor".to_string())),
            }
        }
        ("java/time/Duration", "from") => {
            let (sec, nano) = read_duration(ctx.vm, ctx.arg(0));
            ok_id(alloc_duration(ctx.vm, sec, nano))
        }
        ("java/time/Duration", "getSeconds") => ok_long(read_duration(ctx.vm, this).0),
        ("java/time/Duration", "getNano") => ok_int(read_duration(ctx.vm, this).1 as i32),
        ("java/time/Duration", "isZero") => {
            let (sec, nano) = read_duration(ctx.vm, this);
            ok_bool(sec == 0 && nano == 0)
        }
        ("java/time/Duration", "isNegative") => ok_bool(read_duration(ctx.vm, this).0 < 0),
        ("java/time/Duration", "negated") | ("java/time/Duration", "abs") => {
            let (sec, nano) = read_duration(ctx.vm, this);
            let total = sec as i128 * 1000000000 + nano as i128;
            let value = if method == "abs" { total.abs() } else { -total };
            ok_id(alloc_duration(ctx.vm, value.div_euclid(1000000000) as i64, value.rem_euclid(1000000000) as u32))
        }
        ("java/time/Duration", "plus") | ("java/time/Duration", "minus") => {
            let (sec, nano) = read_duration(ctx.vm, this);
            let total = sec as i128 * 1000000000 + nano as i128;
            let delta = if ctx.sig.as_deref().is_some_and(|sig| sig.starts_with("(JLjava/time/temporal/TemporalUnit;)")) {
                let unit = unit_name(ctx.vm, ctx.arg(3));
                match unit_nanos(&unit) {
                    Some(step) => ctx.arg_u64(1) as i64 as i128 * step,
                    None => return err_result(unsupported_unit(&unit)),
                }
            } else {
                let (other_sec, other_nano) = read_duration(ctx.vm, ctx.arg(1));
                other_sec as i128 * 1000000000 + other_nano as i128
            };
            let value = if method == "minus" { total - delta } else { total + delta };
            ok_id(alloc_duration(ctx.vm, value.div_euclid(1000000000) as i64, value.rem_euclid(1000000000) as u32))
        }
        ("java/time/Duration", "plusDays") | ("java/time/Duration", "plusHours") | ("java/time/Duration", "plusMinutes") | ("java/time/Duration", "plusSeconds") | ("java/time/Duration", "plusMillis") | ("java/time/Duration", "plusNanos")
        | ("java/time/Duration", "minusDays") | ("java/time/Duration", "minusHours") | ("java/time/Duration", "minusMinutes") | ("java/time/Duration", "minusSeconds") | ("java/time/Duration", "minusMillis") | ("java/time/Duration", "minusNanos") => {
            let (sec, nano) = read_duration(ctx.vm, this);
            let amount = ctx.arg_u64(1) as i64 * if method.starts_with("minus") { -1 } else { 1 };
            let factor: i128 = match method {
                "plusDays" | "minusDays" => 86400000000000,
                "plusHours" | "minusHours" => 3600000000000,
                "plusMinutes" | "minusMinutes" => 60000000000,
                "plusSeconds" | "minusSeconds" => 1000000000,
                "plusMillis" | "minusMillis" => 1000000,
                _ => 1,
            };
            let value = sec as i128 * 1000000000 + nano as i128 + amount as i128 * factor;
            ok_id(alloc_duration(ctx.vm, value.div_euclid(1000000000) as i64, value.rem_euclid(1000000000) as u32))
        }
        ("java/time/Duration", "multipliedBy") => {
            let (sec, nano) = read_duration(ctx.vm, this);
            let value = (sec as i128 * 1000000000 + nano as i128) * ctx.arg_u64(1) as i64 as i128;
            ok_id(alloc_duration(ctx.vm, value.div_euclid(1000000000) as i64, value.rem_euclid(1000000000) as u32))
        }
        ("java/time/Duration", "dividedBy") => {
            let (sec, nano) = read_duration(ctx.vm, this);
            let total = sec as i128 * 1000000000 + nano as i128;
            if ctx.sig_is(&["(Ljava/time/Duration;)J"]) {
                let (other_sec, other_nano) = read_duration(ctx.vm, ctx.arg(1));
                let other = other_sec as i128 * 1000000000 + other_nano as i128;
                if other == 0 {
                    return err_result("java.lang.ArithmeticException: Division by zero".to_string());
                }

                return ok_long((total / other) as i64);
            }

            let divisor = ctx.arg_u64(1) as i64;
            if divisor == 0 {
                return err_result("java.lang.ArithmeticException: Division by zero".to_string());
            }

            let value = total / divisor as i128;
            ok_id(alloc_duration(ctx.vm, value.div_euclid(1000000000) as i64, value.rem_euclid(1000000000) as u32))
        }
        ("java/time/Duration", "toDays") | ("java/time/Duration", "toHours") | ("java/time/Duration", "toMinutes") | ("java/time/Duration", "toSeconds") | ("java/time/Duration", "toMillis") | ("java/time/Duration", "toNanos") => {
            let (sec, nano) = read_duration(ctx.vm, this);
            let total = sec as i128 * 1000000000 + nano as i128;
            let step: i128 = match method {
                "toDays" => 86400000000000,
                "toHours" => 3600000000000,
                "toMinutes" => 60000000000,
                "toSeconds" => 1000000000,
                "toMillis" => 1000000,
                _ => 1,
            };
            ok_long((total / step) as i64)
        }
        ("java/time/Duration", "toDaysPart") | ("java/time/Duration", "toHoursPart") | ("java/time/Duration", "toMinutesPart") | ("java/time/Duration", "toSecondsPart") | ("java/time/Duration", "toMillisPart") | ("java/time/Duration", "toNanosPart") => {
            let (sec, nano) = read_duration(ctx.vm, this);
            let value = match method {
                "toDaysPart" => sec / 86400,
                "toHoursPart" => (sec % 86400) / 3600,
                "toMinutesPart" => (sec % 3600) / 60,
                "toSecondsPart" => sec % 60,
                "toMillisPart" => (nano / 1000000) as i64,
                _ => nano as i64,
            };
            ok_int(value as i32)
        }
        ("java/time/Period", "of") => ok_id(alloc_period(ctx.vm, ctx.arg_i32(0), ctx.arg_i32(1), ctx.arg_i32(2))),
        ("java/time/Period", "ofYears") => ok_id(alloc_period(ctx.vm, ctx.arg_i32(0), 0, 0)),
        ("java/time/Period", "ofMonths") => ok_id(alloc_period(ctx.vm, 0, ctx.arg_i32(0), 0)),
        ("java/time/Period", "ofWeeks") => ok_id(alloc_period(ctx.vm, 0, 0, ctx.arg_i32(0) * 7)),
        ("java/time/Period", "ofDays") => ok_id(alloc_period(ctx.vm, 0, 0, ctx.arg_i32(0))),
        ("java/time/Period", "parse") => match parse_period(&ctx.string_arg(0)) {
            Ok((y, m, d)) => ok_id(alloc_period(ctx.vm, y, m, d)),
            Err(e) => err_result(e),
        },
        ("java/time/Period", "between") => {
            let (y, m, d) = period_between(read_date(ctx.vm, ctx.arg(0)), read_date(ctx.vm, ctx.arg(1)));
            ok_id(alloc_period(ctx.vm, y, m, d))
        }
        ("java/time/Period", "from") => {
            let (y, m, d) = read_period(ctx.vm, ctx.arg(0));
            ok_id(alloc_period(ctx.vm, y, m, d))
        }
        ("java/time/Period", "getYears") => ok_int(read_period(ctx.vm, this).0),
        ("java/time/Period", "getMonths") => ok_int(read_period(ctx.vm, this).1),
        ("java/time/Period", "getDays") => ok_int(read_period(ctx.vm, this).2),
        ("java/time/Period", "isZero") => {
            let (y, m, d) = read_period(ctx.vm, this);
            ok_bool(y == 0 && m == 0 && d == 0)
        }
        ("java/time/Period", "isNegative") => {
            let (y, m, d) = read_period(ctx.vm, this);
            ok_bool(y < 0 || m < 0 || d < 0)
        }
        ("java/time/Period", "normalized") => {
            let (y, m, d) = read_period(ctx.vm, this);
            let total_months = y as i64 * 12 + m as i64;
            let mut years = total_months / 12;
            let mut months = total_months % 12;
            if years > 0 && months < 0 {
                years -= 1;
                months += 12;
            } else if years < 0 && months > 0 {
                years += 1;
                months -= 12;
            }

            ok_id(alloc_period(ctx.vm, years as i32, months as i32, d))
        }
        ("java/time/Period", "negated") => {
            let (y, m, d) = read_period(ctx.vm, this);
            ok_id(alloc_period(ctx.vm, -y, -m, -d))
        }
        ("java/time/Period", "plus") | ("java/time/Period", "minus") => {
            let (y, m, d) = read_period(ctx.vm, this);
            let (oy, om, od) = read_period(ctx.vm, ctx.arg(1));
            let sign = if method == "minus" { -1 } else { 1 };
            ok_id(alloc_period(ctx.vm, y + oy * sign, m + om * sign, d + od * sign))
        }
        ("java/time/Period", "plusYears") | ("java/time/Period", "plusMonths") | ("java/time/Period", "plusDays") | ("java/time/Period", "minusYears") | ("java/time/Period", "minusMonths") | ("java/time/Period", "minusDays") => {
            let (y, m, d) = read_period(ctx.vm, this);
            let amount = ctx.arg_u64(1) as i64 * if method.starts_with("minus") { -1 } else { 1 };
            let (y, m, d) = match method {
                "plusYears" | "minusYears" => (y + amount as i32, m, d),
                "plusMonths" | "minusMonths" => (y, m + amount as i32, d),
                _ => (y, m, d + amount as i32),
            };
            ok_id(alloc_period(ctx.vm, y, m, d))
        }
        ("java/time/Period", "multipliedBy") => {
            let (y, m, d) = read_period(ctx.vm, this);
            let factor = ctx.arg_i32(1);
            ok_id(alloc_period(ctx.vm, y * factor, m * factor, d * factor))
        }
        ("java/time/Period", "toTotalMonths") => {
            let (y, m, _) = read_period(ctx.vm, this);
            ok_long(y as i64 * 12 + m as i64)
        }
        ("java/time/Period", "withYears") | ("java/time/Period", "withMonths") | ("java/time/Period", "withDays") => {
            let (y, m, d) = read_period(ctx.vm, this);
            let value = ctx.arg_i32(1);
            let (y, m, d) = match method {
                "withYears" => (value, m, d),
                "withMonths" => (y, value, d),
                _ => (y, m, value),
            };
            ok_id(alloc_period(ctx.vm, y, m, d))
        }
        ("java/time/ZoneId", "of") => {
            let id = ctx.string_arg(0);
            if !zone_id_valid(&id) {
                return err_result(format!("java.time.zone.ZoneRulesException: Unknown time-zone ID: {}", id));
            }

            let normalized = normalize_zone_id(&id);
            if parse_offset_seconds(&normalized).is_some() || normalized == "Z" {
                return ok_id(alloc_zone_offset(ctx.vm, parse_offset_seconds(&normalized).unwrap_or(0)));
            }

            ok_id(alloc_zone_id(ctx.vm, &normalized))
        }
        ("java/time/ZoneId", "systemDefault") => {
            let zone = std::env::var("TZ").ok().filter(|tz| zone_id_valid(tz)).unwrap_or_else(|| "UTC".to_string());
            ok_id(alloc_zone_id(ctx.vm, &normalize_zone_id(&zone)))
        }
        ("java/time/ZoneId", "from") => {
            let zone = read_zone_id_string(ctx.vm, ctx.arg(0));
            ok_id(alloc_zone_id(ctx.vm, &zone))
        }
        ("java/time/ZoneId", "getId") | ("java/time/ZoneOffset", "getId") => ok_string(ctx, &read_zone_id_string(ctx.vm, this)),
        ("java/time/ZoneId", "normalized") => {
            let zone = read_zone_id_string(ctx.vm, this);
            if parse_offset_seconds(&zone).is_some() || zone == "Z" {
                ok_id(alloc_zone_offset(ctx.vm, parse_offset_seconds(&zone).unwrap_or(0)))
            } else {
                ok_id(alloc_zone_id(ctx.vm, &zone))
            }
        }
        ("java/time/ZoneId", "getRules") | ("java/time/ZoneOffset", "getRules") => {
            let zone = read_zone_id_string(ctx.vm, this);
            let sid = ctx.vm.heap.alloc_string(&zone);
            ok_id(alloc(ctx.vm, "java/time/zone/ZoneRules", &[("zone_id", sid), ("offset", f(ctx.vm, this, "offset") as u32)]))
        }
        ("java/time/ZoneOffset", "of") => {
            let text = ctx.string_arg(0);
            if text == "Z" || text == "z" {
                return ok_id(alloc_zone_offset(ctx.vm, 0));
            }

            let hours: Option<i32> = text.get(1..3).and_then(|h| h.parse().ok());
            match parse_offset_seconds(&text) {
                Some(offset) => ok_id(alloc_zone_offset(ctx.vm, offset)),
                None => match hours {
                    Some(h) if h > 18 => err_result(dte(format!("Zone offset hours not in valid range: value {} is not in the range -18 to 18", h))),
                    _ => err_result(dte(format!("Invalid ID for ZoneOffset, invalid format: {}", text))),
                },
            }
        }
        ("java/time/ZoneOffset", "ofHours") | ("java/time/ZoneOffset", "ofMinutes") | ("java/time/ZoneOffset", "ofSeconds") | ("java/time/ZoneOffset", "ofTotalSeconds") => {
            let value = ctx.arg_i32(0);
            let total = match method {
                "ofHours" => value * 3600,
                "ofMinutes" => value * 60,
                _ => value,
            };
            if total.abs() > 18 * 3600 {
                err_result(dte(format!("Zone offset not in valid range: {}", total)))
            } else {
                ok_id(alloc_zone_offset(ctx.vm, total))
            }
        }
        ("java/time/ZoneOffset", "ofHoursMinutes") => {
            let total = ctx.arg_i32(0) * 3600 + ctx.arg_i32(1) * 60;
            if total.abs() > 18 * 3600 {
                err_result(dte(format!("Zone offset not in valid range: {}", total)))
            } else {
                ok_id(alloc_zone_offset(ctx.vm, total))
            }
        }
        ("java/time/ZoneOffset", "ofHoursMinutesSeconds") => {
            let total = ctx.arg_i32(0) * 3600 + ctx.arg_i32(1) * 60 + ctx.arg_i32(2);
            if total.abs() > 18 * 3600 {
                err_result(dte(format!("Zone offset not in valid range: {}", total)))
            } else {
                ok_id(alloc_zone_offset(ctx.vm, total))
            }
        }
        ("java/time/ZoneOffset", "from") => ok_id(alloc_zone_offset(ctx.vm, f(ctx.vm, ctx.arg(0), "offset"))),
        ("java/time/ZoneOffset", "getTotalSeconds") => ok_int(f(ctx.vm, this, "offset")),
        ("java/time/zone/ZoneRules", "getOffset") => {
            let zone = read_zone_id_string(ctx.vm, this);
            let offset = if ctx.sig.as_deref().is_some_and(|sig| sig.contains("Instant")) {
                let (sec, _) = read_instant(ctx.vm, ctx.arg(1));
                zone_offset_seconds(&zone, sec).unwrap_or(0)
            } else {
                let date = read_date(ctx.vm, ctx.arg(1));
                let time = read_time(ctx.vm, ctx.arg(1));
                resolve_local(&zone, date, time, None).map(|(_, offset, _, _)| offset).unwrap_or(0)
            };
            ok_id(alloc_zone_offset(ctx.vm, offset))
        }
        ("java/time/zone/ZoneRules", "isFixedOffset") => {
            let zone = read_zone_id_string(ctx.vm, this);
            ok_bool(parse_offset_seconds(&zone).is_some() || zone == "Z" || matches!(zone.as_str(), "UTC" | "GMT" | "UT"))
        }
        _ => return invoke_rest(ctx, class, method, this),
    }
}

fn invoke_rest(ctx: &mut NativeCall, class: &str, method: &str, this: u32) -> NativeResult {
    match (class, method) {
        ("java/time/format/DateTimeFormatter", "ofPattern") => {
            let pattern = ctx.string_arg(0);
            match tokenize_pattern(&pattern) {
                Ok(_) => ok_id(alloc_formatter(ctx.vm, &pattern, 1, 0)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/format/DateTimeFormatter", "withResolverStyle") => {
            let (pattern, _, kind) = formatter_parts(ctx.vm, this);
            let resolver = field_u32(ctx.vm, ctx.arg(1), crate::vm::FIELD_ORDINAL);
            ok_id(alloc_formatter(ctx.vm, &pattern, resolver, kind))
        }
        ("java/time/format/DateTimeFormatter", "withLocale") => {
            let (pattern, resolver, kind) = formatter_parts(ctx.vm, this);
            ok_id(alloc_formatter(ctx.vm, &pattern, resolver, kind))
        }
        ("java/time/format/DateTimeFormatter", "getResolverStyle") => {
            let (_, resolver, _) = formatter_parts(ctx.vm, this);
            ok_id(enum_id(ctx.vm, "java/time/format/ResolverStyle", ["STRICT", "SMART", "LENIENT"][resolver.min(2) as usize]))
        }
        ("java/time/format/DateTimeFormatter", "format") => match format_with_formatter(ctx.vm, this, ctx.arg(1)) {
            Ok(text) => ok_string(ctx, &text),
            Err(e) => err_result(e),
        },
        ("java/time/format/DateTimeFormatter", "toString") => {
            let (pattern, _, kind) = formatter_parts(ctx.vm, this);
            if kind == 0 {
                ok_string(ctx, &pattern)
            } else {
                ok_string(ctx, "DateTimeFormatter")
            }
        }
        ("java/time/temporal/TemporalAdjusters", "firstDayOfMonth") => ok_id(alloc(ctx.vm, "java/time/temporal/TemporalAdjusters$Adjuster", &[("kind", 1)])),
        ("java/time/temporal/TemporalAdjusters", "lastDayOfMonth") => ok_id(alloc(ctx.vm, "java/time/temporal/TemporalAdjusters$Adjuster", &[("kind", 2)])),
        ("java/time/temporal/TemporalAdjusters", "firstDayOfYear") => ok_id(alloc(ctx.vm, "java/time/temporal/TemporalAdjusters$Adjuster", &[("kind", 3)])),
        ("java/time/temporal/TemporalAdjusters", "lastDayOfYear") => ok_id(alloc(ctx.vm, "java/time/temporal/TemporalAdjusters$Adjuster", &[("kind", 4)])),
        ("java/time/temporal/TemporalAdjusters", "next") | ("java/time/temporal/TemporalAdjusters", "nextOrSame") | ("java/time/temporal/TemporalAdjusters", "previous") | ("java/time/temporal/TemporalAdjusters", "previousOrSame")
        | ("java/time/temporal/TemporalAdjusters", "firstInMonth") | ("java/time/temporal/TemporalAdjusters", "lastInMonth") => {
            let kind = match method {
                "next" => 5,
                "nextOrSame" => 6,
                "previous" => 7,
                "previousOrSame" => 8,
                "firstInMonth" => 9,
                _ => 10,
            };
            let dow = field_u32(ctx.vm, ctx.arg(0), crate::vm::FIELD_ORDINAL) + 1;
            ok_id(alloc(ctx.vm, "java/time/temporal/TemporalAdjusters$Adjuster", &[("kind", kind), ("dow", dow)]))
        }
        ("java/time/temporal/TemporalAdjusters", "dayOfWeekInMonth") => {
            let dow = field_u32(ctx.vm, ctx.arg(1), crate::vm::FIELD_ORDINAL) + 1;
            ok_id(alloc(ctx.vm, "java/time/temporal/TemporalAdjusters$Adjuster", &[("kind", 11), ("dow", dow), ("ordinal", ctx.arg(0))]))
        }
        ("java/time/temporal/WeekFields", "of") => {
            let first_dow = field_u32(ctx.vm, ctx.arg(0), crate::vm::FIELD_ORDINAL) + 1;
            ok_id(alloc(ctx.vm, "java/time/temporal/WeekFields", &[("first_dow", first_dow), ("min_days", ctx.arg(1))]))
        }
        ("java/time/temporal/WeekFields", "weekOfWeekBasedYear") | ("java/time/temporal/WeekFields", "weekBasedYear") | ("java/time/temporal/WeekFields", "dayOfWeek") => {
            let which = match method {
                "weekBasedYear" => 1,
                "dayOfWeek" => 2,
                _ => 0,
            };
            ok_id(alloc(ctx.vm, "java/time/temporal/WeekFields$ComputedDayOfField", &[
                ("first_dow", field_u32(ctx.vm, this, "first_dow")),
                ("min_days", field_u32(ctx.vm, this, "min_days")),
                ("which", which),
            ]))
        }
        ("java/time/temporal/WeekFields", "getFirstDayOfWeek") => {
            let dow = field_u32(ctx.vm, this, "first_dow").clamp(1, 7);
            ok_id(enum_id(ctx.vm, "java/time/DayOfWeek", DOW_NAMES[(dow - 1) as usize]))
        }
        ("java/time/temporal/WeekFields", "getMinimalDaysInFirstWeek") => ok_int(field_u32(ctx.vm, this, "min_days") as i32),
        ("java/time/DayOfWeek", "of") => {
            let value = ctx.arg_i32(0);
            if (1..=7).contains(&value) {
                ok_id(enum_id(ctx.vm, "java/time/DayOfWeek", DOW_NAMES[(value - 1) as usize]))
            } else {
                err_result(dte(format!("Invalid value for DayOfWeek (valid values 1 - 7): {}", value)))
            }
        }
        ("java/time/DayOfWeek", "getValue") => ok_int(field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL) as i32 + 1),
        ("java/time/DayOfWeek", "plus") | ("java/time/DayOfWeek", "minus") => {
            let amount = ctx.arg_u64(1) as i64 * if method == "minus" { -1 } else { 1 };
            let value = (field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL) as i64 + amount).rem_euclid(7);
            ok_id(enum_id(ctx.vm, "java/time/DayOfWeek", DOW_NAMES[value as usize]))
        }
        ("java/time/Month", "of") => {
            let value = ctx.arg_i32(0);
            if (1..=12).contains(&value) {
                ok_id(enum_id(ctx.vm, "java/time/Month", MONTH_NAMES[(value - 1) as usize]))
            } else {
                err_result(dte(format!("Invalid value for MonthOfYear (valid values 1 - 12): {}", value)))
            }
        }
        ("java/time/Month", "getValue") => ok_int(field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL) as i32 + 1),
        ("java/time/Month", "length") => {
            let month = field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL);
            ok_int(month_len(if ctx.arg(1) != 0 { 2024 } else { 2023 }, month) as i32)
        }
        ("java/time/Month", "minLength") => {
            let month = field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL);
            ok_int(month_len(2023, month) as i32)
        }
        ("java/time/Month", "maxLength") => {
            let month = field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL);
            ok_int(month_len(2024, month) as i32)
        }
        ("java/time/Month", "firstDayOfYear") => {
            let month = field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL);
            let year = if ctx.arg(1) != 0 { 2024 } else { 2023 };
            ok_int((days_from_civil(year, month, 1) - days_from_civil(year, 0, 1) + 1) as i32)
        }
        ("java/time/Month", "plus") | ("java/time/Month", "minus") => {
            let amount = ctx.arg_u64(1) as i64 * if method == "minus" { -1 } else { 1 };
            let value = (field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL) as i64 + amount).rem_euclid(12);
            ok_id(enum_id(ctx.vm, "java/time/Month", MONTH_NAMES[value as usize]))
        }
        ("java/time/Year", "of") => {
            let year = ctx.arg_i32(0);
            if (-999999999..=999999999).contains(&year) {
                ok_id(alloc(ctx.vm, "java/time/Year", &[("year", year as u32), ("month", 1), ("day", 1)]))
            } else {
                err_result(dte(format!("Invalid value for Year (valid values -999999999 - 999999999): {}", year)))
            }
        }
        ("java/time/Year", "parse") => {
            let text = ctx.string_arg(0);
            match text.parse::<i32>() {
                Ok(year) if (-999999999..=999999999).contains(&year) => ok_id(alloc(ctx.vm, "java/time/Year", &[("year", year as u32), ("month", 1), ("day", 1)])),
                _ => err_result(parse_error(&text, " at index 0")),
            }
        }
        ("java/time/Year", "now") => {
            let (sec, nano) = now_epoch();
            match date_time_from_epoch_second(sec, nano) {
                Ok((date, _)) => ok_id(alloc(ctx.vm, "java/time/Year", &[("year", date.0 as u32), ("month", 1), ("day", 1)])),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Year", "getValue") => ok_int(f(ctx.vm, this, "year")),
        ("java/time/Year", "isLeap") => ok_bool(is_leap_year(f(ctx.vm, this, "year"))),
        ("java/time/Year", "length") => ok_int(if is_leap_year(f(ctx.vm, this, "year")) { 366 } else { 365 }),
        ("java/time/Year", "atMonth") => {
            let month = if ctx.sig_is(&["(Ljava/time/Month;)Ljava/time/YearMonth;"]) {
                field_u32(ctx.vm, ctx.arg(1), crate::vm::FIELD_ORDINAL) + 1
            } else {
                ctx.arg(1)
            };
            ok_id(alloc(ctx.vm, "java/time/YearMonth", &[("year", f(ctx.vm, this, "year") as u32), ("month", month), ("day", 1)]))
        }
        ("java/time/Year", "atDay") => {
            let year = f(ctx.vm, this, "year");
            match date_from_epoch_day(days_from_civil(year, 0, 1) + ctx.arg_i32(1) as i64 - 1) {
                Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/Year", "plusYears") | ("java/time/Year", "minusYears") => {
            let amount = ctx.arg_u64(1) as i64 * if method == "minusYears" { -1 } else { 1 };
            let year = f(ctx.vm, this, "year") as i64 + amount;
            if (-999999999..=999999999).contains(&year) {
                ok_id(alloc(ctx.vm, "java/time/Year", &[("year", year as i32 as u32), ("month", 1), ("day", 1)]))
            } else {
                err_result(dte(format!("Invalid value for Year (valid values -999999999 - 999999999): {}", year)))
            }
        }
        ("java/time/YearMonth", "of") => {
            let month = if ctx.sig_is(&["(ILjava/time/Month;)Ljava/time/YearMonth;"]) {
                field_u32(ctx.vm, ctx.arg(1), crate::vm::FIELD_ORDINAL) + 1
            } else {
                ctx.arg(1)
            };
            match valid_date(ctx.arg_i32(0), month, 1) {
                Ok(date) => ok_id(alloc(ctx.vm, "java/time/YearMonth", &date_fields(date))),
                Err(e) => err_result(e),
            }
        }
        ("java/time/YearMonth", "parse") => {
            let text = ctx.string_arg(0);
            let parsed = (|| -> Result<Date, String> {
                let (year_part, month_part) = text.rsplit_once('-').ok_or_else(|| parse_error(&text, " at index 0"))?;
                let year: i32 = year_part.parse().map_err(|_| parse_error(&text, " at index 0"))?;
                let month: u32 = month_part.parse().map_err(|_| parse_error(&text, " at index 0"))?;
                valid_date(year, month, 1).map_err(|_| parse_error(&text, " at index 0"))
            })();
            match parsed {
                Ok(date) => ok_id(alloc(ctx.vm, "java/time/YearMonth", &date_fields(date))),
                Err(e) => err_result(e),
            }
        }
        ("java/time/YearMonth", "now") => {
            let (sec, nano) = now_epoch();
            match date_time_from_epoch_second(sec, nano) {
                Ok((date, _)) => ok_id(alloc(ctx.vm, "java/time/YearMonth", &date_fields((date.0, date.1, 1)))),
                Err(e) => err_result(e),
            }
        }
        ("java/time/YearMonth", "getYear") => ok_int(read_date(ctx.vm, this).0),
        ("java/time/YearMonth", "getMonthValue") => ok_int(read_date(ctx.vm, this).1 as i32),
        ("java/time/YearMonth", "getMonth") => ok_id(enum_id(ctx.vm, "java/time/Month", MONTH_NAMES[(read_date(ctx.vm, this).1 - 1) as usize])),
        ("java/time/YearMonth", "lengthOfMonth") => {
            let date = read_date(ctx.vm, this);
            ok_int(month_len(date.0, date.1 - 1) as i32)
        }
        ("java/time/YearMonth", "lengthOfYear") => ok_int(if is_leap_year(read_date(ctx.vm, this).0) { 366 } else { 365 }),
        ("java/time/YearMonth", "isLeapYear") => ok_bool(is_leap_year(read_date(ctx.vm, this).0)),
        ("java/time/YearMonth", "atDay") => {
            let date = read_date(ctx.vm, this);
            match valid_date(date.0, date.1, ctx.arg(1)) {
                Ok(date) => ok_id(alloc_date(ctx.vm, date)),
                Err(e) => err_result(e),
            }
        }
        ("java/time/YearMonth", "atEndOfMonth") => {
            let date = read_date(ctx.vm, this);
            ok_id(alloc_date(ctx.vm, (date.0, date.1, month_len(date.0, date.1 - 1))))
        }
        ("java/time/YearMonth", "plusMonths") | ("java/time/YearMonth", "plusYears") | ("java/time/YearMonth", "minusMonths") | ("java/time/YearMonth", "minusYears") => {
            let amount = ctx.arg_u64(1) as i64 * if method.starts_with("minus") { -1 } else { 1 };
            let months = if method.ends_with("Years") { amount * 12 } else { amount };
            match plus_months(read_date(ctx.vm, this), months) {
                Ok(date) => ok_id(alloc(ctx.vm, "java/time/YearMonth", &date_fields((date.0, date.1, 1)))),
                Err(e) => err_result(e),
            }
        }
        ("java/time/YearMonth", "isBefore") => ok_bool(epoch_day(read_date(ctx.vm, this)) < epoch_day(read_date(ctx.vm, ctx.arg(1)))),
        ("java/time/YearMonth", "isAfter") => ok_bool(epoch_day(read_date(ctx.vm, this)) > epoch_day(read_date(ctx.vm, ctx.arg(1)))),
        ("java/time/MonthDay", "of") => {
            let (month, day) = if ctx.sig_is(&["(Ljava/time/Month;I)Ljava/time/MonthDay;"]) {
                (field_u32(ctx.vm, ctx.arg(0), crate::vm::FIELD_ORDINAL) + 1, ctx.arg(1))
            } else {
                (ctx.arg(0), ctx.arg(1))
            };
            match valid_date(2024, month, day) {
                Ok(_) => ok_id(alloc(ctx.vm, "java/time/MonthDay", &[("year", 2024), ("month", month), ("day", day)])),
                Err(e) => err_result(e),
            }
        }
        ("java/time/MonthDay", "parse") => {
            let text = ctx.string_arg(0);
            let parsed = (|| -> Result<(u32, u32), String> {
                let body = text.strip_prefix("--").ok_or_else(|| parse_error(&text, " at index 0"))?;
                let (month_part, day_part) = body.split_once('-').ok_or_else(|| parse_error(&text, " at index 0"))?;
                let month: u32 = month_part.parse().map_err(|_| parse_error(&text, " at index 0"))?;
                let day: u32 = day_part.parse().map_err(|_| parse_error(&text, " at index 0"))?;
                valid_date(2024, month, day).map_err(|_| parse_error(&text, " at index 0"))?;
                Ok((month, day))
            })();
            match parsed {
                Ok((month, day)) => ok_id(alloc(ctx.vm, "java/time/MonthDay", &[("year", 2024), ("month", month), ("day", day)])),
                Err(e) => err_result(e),
            }
        }
        ("java/time/MonthDay", "getMonthValue") => ok_int(read_date(ctx.vm, this).1 as i32),
        ("java/time/MonthDay", "getDayOfMonth") => ok_int(read_date(ctx.vm, this).2 as i32),
        ("java/time/MonthDay", "getMonth") => ok_id(enum_id(ctx.vm, "java/time/Month", MONTH_NAMES[(read_date(ctx.vm, this).1 - 1) as usize])),
        ("java/time/MonthDay", "isValidYear") => {
            let date = read_date(ctx.vm, this);
            ok_bool(date.2 <= month_len(ctx.arg_i32(1), date.1 - 1))
        }
        ("java/time/MonthDay", "atYear") => {
            let date = read_date(ctx.vm, this);
            let year = ctx.arg_i32(1);
            let day = date.2.min(month_len(year, date.1 - 1));
            ok_id(alloc_date(ctx.vm, (year, date.1, day)))
        }
        ("java/time/MonthDay", "withMonth") | ("java/time/MonthDay", "withDayOfMonth") => {
            let date = read_date(ctx.vm, this);
            let (month, day) = if method == "withMonth" { (ctx.arg(1), date.2) } else { (date.1, ctx.arg(1)) };
            match valid_date(2024, month, day) {
                Ok(_) => ok_id(alloc(ctx.vm, "java/time/MonthDay", &[("year", 2024), ("month", month), ("day", day)])),
                Err(e) => err_result(e),
            }
        }
        ("java/time/temporal/ChronoUnit", "getDuration") => {
            let unit = enum_name(ctx.vm, this);
            match unit_nanos(&unit) {
                Some(step) => ok_id(alloc_duration(ctx.vm, (step / 1000000000) as i64, (step % 1000000000) as u32)),
                None => {
                    let sec = match unit.as_str() {
                        "MONTHS" => 2592000,
                        "YEARS" => 31557600,
                        "DECADES" => 315576000,
                        "CENTURIES" => 3155760000,
                        "MILLENNIA" => 31557600000,
                        "ERAS" => 31557600000000000,
                        _ => return err_result(unsupported_unit(&unit)),
                    };
                    ok_id(alloc_duration(ctx.vm, sec, 0))
                }
            }
        }
        ("java/time/temporal/ChronoUnit", "isDateBased") => ok_bool(matches!(enum_name(ctx.vm, this).as_str(), "DAYS" | "WEEKS" | "MONTHS" | "YEARS" | "DECADES" | "CENTURIES" | "MILLENNIA" | "ERAS")),
        ("java/time/temporal/ChronoUnit", "isTimeBased") => ok_bool(matches!(enum_name(ctx.vm, this).as_str(), "NANOS" | "MICROS" | "MILLIS" | "SECONDS" | "MINUTES" | "HOURS" | "HALF_DAYS")),
        ("java/time/temporal/ChronoUnit", "isDurationEstimated") => ok_bool(matches!(enum_name(ctx.vm, this).as_str(), "MONTHS" | "YEARS" | "DECADES" | "CENTURIES" | "MILLENNIA" | "ERAS" | "FOREVER")),
        ("java/time/temporal/ChronoUnit", "between") => {
            let unit = enum_name(ctx.vm, this);
            let start = ctx.arg(1);
            let end = ctx.arg(2);
            if class_of(ctx.vm, start) == "java/time/LocalDate" {
                return match date_until(read_date(ctx.vm, start), read_date(ctx.vm, end), &unit) {
                    Ok(value) => ok_long(value),
                    Err(e) => err_result(e),
                };
            }

            let to_nanos = |id: u32| -> i128 {
                if class_of(ctx.vm, id) == "java/time/Instant" {
                    let (sec, nano) = read_instant(ctx.vm, id);
                    sec as i128 * 1000000000 + nano as i128
                } else {
                    let (date, time, offset, _) = temporal_parts(ctx.vm, id);
                    match (date, time) {
                        (Some(date), Some(time)) => (date_time_epoch_second(date, time) - offset.unwrap_or(0) as i64) as i128 * 1000000000 + time.3 as i128,
                        _ => 0,
                    }
                }
            };
            match unit_nanos(&unit) {
                Some(step) => ok_long(((to_nanos(end) - to_nanos(start)) / step) as i64),
                None => err_result(unsupported_unit(&unit)),
            }
        }
        ("java/sql/Date", "valueOf") => {
            if ctx.sig_is(&["(Ljava/time/LocalDate;)Ljava/sql/Date;"]) {
                let date = read_date(ctx.vm, ctx.arg(0));
                let ms = epoch_day(date) * 86400000;
                return ok_id(alloc(ctx.vm, "java/sql/Date", &[("time_low", ms as u32), ("time_high", (ms >> 32) as u32), ("year", date.0 as u32), ("month", date.1), ("day", date.2)]));
            }

            let text = ctx.string_arg(0);
            let parts: Vec<&str> = text.split('-').collect();
            if parts.len() != 3 {
                return err_result(format!("java.lang.IllegalArgumentException: {}", text));
            }

            let parsed = (|| -> Option<Date> {
                let year: i32 = parts[0].parse().ok()?;
                let month: u32 = parts[1].parse().ok()?;
                let day: u32 = parts[2].parse().ok()?;
                if !(1..=12).contains(&month) {
                    return None;
                }

                let days = days_from_civil(year, month - 1, 1) + day as i64 - 1;
                date_from_epoch_day(days).ok()
            })();
            match parsed {
                Some(date) => {
                    let ms = epoch_day(date) * 86400000;
                    ok_id(alloc(ctx.vm, "java/sql/Date", &[("time_low", ms as u32), ("time_high", (ms >> 32) as u32), ("year", date.0 as u32), ("month", date.1), ("day", date.2)]))
                }
                None => err_result(format!("java.lang.IllegalArgumentException: {}", text)),
            }
        }
        ("java/sql/Date", "<init>") => {
            let ms = ctx.arg_u64(1) as i64;
            let date = date_from_epoch_day(ms.div_euclid(86400000)).unwrap_or((1970, 1, 1));
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this) {
                fields.insert("time_low".to_string(), ms as u32);
                fields.insert("time_high".to_string(), (ms >> 32) as u32);
                fields.insert("year".to_string(), date.0 as u32);
                fields.insert("month".to_string(), date.1);
                fields.insert("day".to_string(), date.2);
            }

            Some(ctx.ok_void())
        }
        ("java/sql/Date", "toLocalDate") => ok_id(alloc_date(ctx.vm, read_date(ctx.vm, this))),
        ("java/sql/Date", "getTime") => {
            let low = field_u32(ctx.vm, this, "time_low") as u64;
            let high = field_u32(ctx.vm, this, "time_high") as u64;
            ok_long((low | (high << 32)) as i64)
        }
        ("java/sql/Date", "setTime") => {
            let ms = ctx.arg_u64(1) as i64;
            let date = date_from_epoch_day(ms.div_euclid(86400000)).unwrap_or((1970, 1, 1));
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this) {
                fields.insert("time_low".to_string(), ms as u32);
                fields.insert("time_high".to_string(), (ms >> 32) as u32);
                fields.insert("year".to_string(), date.0 as u32);
                fields.insert("month".to_string(), date.1);
                fields.insert("day".to_string(), date.2);
            }

            Some(ctx.ok_void())
        }
        ("java/sql/Date", "toInstant") => err_result("java.lang.UnsupportedOperationException".to_string()),
        ("java/sql/Date", "toString") => ok_string(ctx, &format_date(read_date(ctx.vm, this))),
        _ => invoke_common(ctx, class, method, this),
    }
}

fn to_string_value(vm: &Vm, id: u32) -> Option<String> {
    Some(match class_of(vm, id).as_str() {
        "java/time/LocalDate" => format_date(read_date(vm, id)),
        "java/time/LocalTime" => format_time(read_time(vm, id)),
        "java/time/LocalDateTime" => format_date_time(read_date(vm, id), read_time(vm, id)),
        "java/time/OffsetDateTime" => format!("{}{}", format_date_time(read_date(vm, id), read_time(vm, id)), offset_id(f(vm, id, "offset"))),
        "java/time/ZonedDateTime" => {
            let zone = read_zone_id_string(vm, id);
            let base = format!("{}{}", format_date_time(read_date(vm, id), read_time(vm, id)), offset_id(f(vm, id, "offset")));
            if zone == offset_id(f(vm, id, "offset")) {
                base
            } else {
                format!("{}[{}]", base, zone)
            }
        }
        "java/time/Instant" => {
            let (sec, nano) = read_instant(vm, id);
            format_instant(sec, nano)
        }
        "java/time/Duration" => {
            let (sec, nano) = read_duration(vm, id);
            duration_text(sec, nano)
        }
        "java/time/Period" => {
            let (y, m, d) = read_period(vm, id);
            period_text(y, m, d)
        }
        "java/time/ZoneId" => read_zone_id_string(vm, id),
        "java/time/ZoneOffset" => offset_id(f(vm, id, "offset")),
        "java/time/Year" => format_year(f(vm, id, "year")),
        "java/time/YearMonth" => {
            let date = read_date(vm, id);
            format!("{}-{:02}", format_year(date.0), date.1)
        }
        "java/time/MonthDay" => {
            let date = read_date(vm, id);
            format!("--{:02}-{:02}", date.1, date.2)
        }
        "java/time/DayOfWeek" | "java/time/Month" | "java/time/temporal/ChronoUnit" | "java/time/temporal/ChronoField" | "java/time/format/ResolverStyle" => enum_name(vm, id),
        "java/time/temporal/WeekFields" => format!("WeekFields[{},{},{}]", DOW_NAMES[(field_u32(vm, id, "first_dow").clamp(1, 7) - 1) as usize], field_u32(vm, id, "min_days"), "MONDAY"),
        _ => return None,
    })
}

fn equals_value(vm: &Vm, a: u32, b: u32) -> Option<bool> {
    if b == 0 {
        return Some(false);
    }

    let class_a = class_of(vm, a);
    let class_b = class_of(vm, b);
    if class_a == "java/time/ZoneId" || class_a == "java/time/ZoneOffset" {
        if class_b != "java/time/ZoneId" && class_b != "java/time/ZoneOffset" {
            return Some(false);
        }

        return Some(read_zone_id_string(vm, a) == read_zone_id_string(vm, b));
    }

    if class_a != class_b {
        return Some(false);
    }

    Some(match class_a.as_str() {
        "java/time/LocalDate" | "java/time/YearMonth" | "java/time/MonthDay" => read_date(vm, a) == read_date(vm, b),
        "java/time/Year" => f(vm, a, "year") == f(vm, b, "year"),
        "java/time/LocalTime" => read_time(vm, a) == read_time(vm, b),
        "java/time/LocalDateTime" => read_date(vm, a) == read_date(vm, b) && read_time(vm, a) == read_time(vm, b),
        "java/time/OffsetDateTime" => read_date(vm, a) == read_date(vm, b) && read_time(vm, a) == read_time(vm, b) && f(vm, a, "offset") == f(vm, b, "offset"),
        "java/time/ZonedDateTime" => read_date(vm, a) == read_date(vm, b) && read_time(vm, a) == read_time(vm, b) && f(vm, a, "offset") == f(vm, b, "offset") && read_zone_id_string(vm, a) == read_zone_id_string(vm, b),
        "java/time/Instant" | "java/time/Duration" => read_instant(vm, a) == read_instant(vm, b),
        "java/time/Period" => read_period(vm, a) == read_period(vm, b),
        "java/sql/Date" => field_u32(vm, a, "time_low") == field_u32(vm, b, "time_low") && field_u32(vm, a, "time_high") == field_u32(vm, b, "time_high"),
        "java/time/DayOfWeek" | "java/time/Month" | "java/time/temporal/ChronoUnit" | "java/time/temporal/ChronoField" | "java/time/format/ResolverStyle" => a == b,
        "java/time/temporal/WeekFields" => field_u32(vm, a, "first_dow") == field_u32(vm, b, "first_dow") && field_u32(vm, a, "min_days") == field_u32(vm, b, "min_days"),
        _ => return None,
    })
}

fn hash_value(vm: &Vm, id: u32) -> Option<i32> {
    Some(match class_of(vm, id).as_str() {
        "java/time/LocalDate" => date_hash(read_date(vm, id)),
        "java/time/LocalTime" => time_hash(read_time(vm, id)),
        "java/time/LocalDateTime" => date_hash(read_date(vm, id)) ^ time_hash(read_time(vm, id)),
        "java/time/OffsetDateTime" => (date_hash(read_date(vm, id)) ^ time_hash(read_time(vm, id))) ^ f(vm, id, "offset"),
        "java/time/ZonedDateTime" => {
            let zone_hash = crate::vm::java_string_hash(&read_zone_id_string(vm, id));
            (date_hash(read_date(vm, id)) ^ time_hash(read_time(vm, id))) ^ f(vm, id, "offset") ^ zone_hash
        }
        "java/time/Instant" => {
            let (sec, nano) = read_instant(vm, id);
            ((sec ^ (sec >> 32)) as i32).wrapping_add(51i32.wrapping_mul(nano as i32))
        }
        "java/time/Duration" => {
            let (sec, nano) = read_duration(vm, id);
            ((sec ^ (sec >> 32)) as i32).wrapping_add(51i32.wrapping_mul(nano as i32))
        }
        "java/time/Period" => {
            let (y, m, d) = read_period(vm, id);
            y.wrapping_add(m.wrapping_mul(32)).wrapping_add(d.wrapping_mul(8192))
        }
        "java/time/ZoneId" => crate::vm::java_string_hash(&read_zone_id_string(vm, id)),
        "java/time/ZoneOffset" => f(vm, id, "offset"),
        "java/time/Year" => f(vm, id, "year"),
        "java/time/YearMonth" => {
            let date = read_date(vm, id);
            date.0 ^ (date.1 as i32).wrapping_shl(27)
        }
        "java/time/MonthDay" => {
            let date = read_date(vm, id);
            (date.1 as i32).wrapping_shl(6) ^ date.2 as i32
        }
        "java/time/temporal/WeekFields" => (field_u32(vm, id, "first_dow") as i32).wrapping_mul(7).wrapping_add(field_u32(vm, id, "min_days") as i32),
        _ => return None,
    })
}

fn compare_value(vm: &Vm, a: u32, b: u32) -> Option<i32> {
    let class = class_of(vm, a);
    Some(match class.as_str() {
        "java/time/LocalDate" | "java/time/YearMonth" | "java/time/MonthDay" => {
            let (da, db) = (read_date(vm, a), read_date(vm, b));
            if da.0 != db.0 {
                da.0.cmp(&db.0) as i32
            } else if da.1 != db.1 {
                da.1.cmp(&db.1) as i32
            } else {
                da.2.cmp(&db.2) as i32
            }
        }
        "java/time/Year" => f(vm, a, "year").cmp(&f(vm, b, "year")) as i32,
        "java/time/LocalTime" => time_nano_of_day(read_time(vm, a)).cmp(&time_nano_of_day(read_time(vm, b))) as i32,
        "java/time/LocalDateTime" => {
            let da = epoch_day(read_date(vm, a));
            let db = epoch_day(read_date(vm, b));
            if da != db {
                da.cmp(&db) as i32
            } else {
                time_nano_of_day(read_time(vm, a)).cmp(&time_nano_of_day(read_time(vm, b))) as i32
            }
        }
        "java/time/OffsetDateTime" | "java/time/ZonedDateTime" => {
            let epoch = |id: u32| date_time_epoch_second(read_date(vm, id), read_time(vm, id)) - f(vm, id, "offset") as i64;
            let (ea, eb) = (epoch(a), epoch(b));
            if ea != eb {
                ea.cmp(&eb) as i32
            } else if read_time(vm, a).3 != read_time(vm, b).3 {
                read_time(vm, a).3.cmp(&read_time(vm, b).3) as i32
            } else {
                let local_a = date_time_epoch_second(read_date(vm, a), read_time(vm, a));
                let local_b = date_time_epoch_second(read_date(vm, b), read_time(vm, b));
                if local_a != local_b {
                    local_a.cmp(&local_b) as i32
                } else {
                    read_zone_id_string(vm, a).cmp(&read_zone_id_string(vm, b)) as i32
                }
            }
        }
        "java/time/Instant" | "java/time/Duration" => {
            let (sa, na) = read_instant(vm, a);
            let (sb, nb) = read_instant(vm, b);
            if sa != sb {
                sa.cmp(&sb) as i32
            } else {
                na.cmp(&nb) as i32
            }
        }
        "java/time/ZoneOffset" => f(vm, a, "offset").cmp(&f(vm, b, "offset")) as i32,
        "java/time/DayOfWeek" | "java/time/Month" | "java/time/temporal/ChronoUnit" | "java/time/temporal/ChronoField" | "java/time/format/ResolverStyle" => {
            (field_u32(vm, a, crate::vm::FIELD_ORDINAL) as i32 - field_u32(vm, b, crate::vm::FIELD_ORDINAL) as i32).signum()
        }
        "java/sql/Date" => {
            let ms = |id: u32| ((field_u32(vm, id, "time_low") as u64) | ((field_u32(vm, id, "time_high") as u64) << 32)) as i64;
            ms(a).cmp(&ms(b)) as i32
        }
        _ => return None,
    })
}

fn invoke_common(ctx: &mut NativeCall, class: &str, method: &str, this: u32) -> NativeResult {
    if !class.starts_with("java/time/") && class != "java/sql/Date" {
        return None;
    }

    match method {
        crate::vm::METHOD_TO_STRING | "name" => match to_string_value(ctx.vm, this) {
            Some(text) => ok_string(ctx, &text),
            None => None,
        },
        crate::vm::METHOD_EQUALS => match equals_value(ctx.vm, this, ctx.arg(1)) {
            Some(value) => ok_bool(value),
            None => None,
        },
        crate::vm::METHOD_HASH_CODE => match hash_value(ctx.vm, this) {
            Some(value) => ok_int(value),
            None => None,
        },
        crate::vm::METHOD_COMPARE_TO => match compare_value(ctx.vm, this, ctx.arg(1)) {
            Some(value) => ok_int(value),
            None => None,
        },
        "ordinal" => ok_int(field_u32(ctx.vm, this, crate::vm::FIELD_ORDINAL) as i32),
        "get" | "getLong" => match get_field_value(ctx.vm, this, ctx.arg(1)) {
            Ok(value) => {
                if method == "get" {
                    ok_int(value as i32)
                } else {
                    ok_long(value)
                }
            }
            Err(e) => err_result(e),
        },
        "format" => match format_with_formatter(ctx.vm, ctx.arg(1), this) {
            Ok(text) => ok_string(ctx, &text),
            Err(e) => err_result(e),
        },
        "isSupported" => {
            let supported = if class_of(ctx.vm, ctx.arg(1)) == "java/time/temporal/WeekFields$ComputedDayOfField" {
                temporal_parts(ctx.vm, this).0.is_some()
            } else if ctx.sig.as_deref().is_some_and(|sig| sig.contains("TemporalUnit")) {
                let unit = unit_name(ctx.vm, ctx.arg(1));
                match class {
                    "java/time/LocalDate" => matches!(unit.as_str(), "DAYS" | "WEEKS" | "MONTHS" | "YEARS" | "DECADES" | "CENTURIES" | "MILLENNIA" | "ERAS"),
                    "java/time/LocalTime" => unit_nanos(&unit).is_some_and(|step| step <= 43200000000000),
                    "java/time/Instant" => unit_nanos(&unit).is_some(),
                    _ => true,
                }
            } else {
                get_field_value(ctx.vm, this, ctx.arg(1)).is_ok()
            };
            ok_bool(supported)
        }
        _ => None,
    }
}
