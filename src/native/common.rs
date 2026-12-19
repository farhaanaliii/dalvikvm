use std::cmp::Ordering;

use num_bigint::BigUint;
use num_traits::ToPrimitive;

use crate::vm::{ArrayData, Bucket, CollKind, CollState, DalvikObject, Heap, NativeResource, Vm};

pub(crate) use crate::vm::java_string_hash;

pub(crate) fn field_u32(vm: &Vm, id: u32, name: &str) -> u32 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

pub(crate) fn set_field(vm: &mut Vm, id: u32, name: &str, value: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert(name.to_string(), value);
    }
}
// Java Float.compare / Double.compare total order: NaN is greatest
// and equal to itself, and -0.0 sorts below 0.0. partial_cmp with an
// Equal fallback treated NaN as equal to everything.
#[inline]
pub fn java_float_cmp(a: f32, b: f32) -> Ordering {
    if a.is_nan() || b.is_nan() {
        return match (a.is_nan(), b.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            _ => Ordering::Less,
        };
    }

    match a.partial_cmp(&b) {
        Some(Ordering::Equal) => a.is_sign_negative().cmp(&b.is_sign_negative()).reverse(),
        Some(ord) => ord,
        None => Ordering::Equal,
    }
}

#[inline]
pub fn java_double_cmp(a: f64, b: f64) -> Ordering {
    if a.is_nan() || b.is_nan() {
        return match (a.is_nan(), b.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            _ => Ordering::Less,
        };
    }

    match a.partial_cmp(&b) {
        Some(Ordering::Equal) => a.is_sign_negative().cmp(&b.is_sign_negative()).reverse(),
        Some(ord) => ord,
        None => Ordering::Equal,
    }
}

#[inline]
pub fn clean_class_name(s: &str) -> &str {
    let s = s.strip_prefix('L').unwrap_or(s);
    s.strip_suffix(';').unwrap_or(s)
}

pub fn get_file_path(vm: &Vm, this_id: u32) -> Option<String> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&path_id) = fields.get(crate::vm::FIELD_PATH) {
            return vm.heap.get_string(path_id).map(|s| s.to_string());
        }
    }

    None
}

pub fn get_file_path_id(vm: &Vm, this_id: u32) -> Option<u32> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&path_id) = fields.get(crate::vm::FIELD_PATH) {
            return Some(path_id);
        }
    }

    None
}

fn insignificant_digits_for_pow2(p2: i32) -> i32 {
    const TABLE: [i32; 64] = [
        0, 0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3,
        4, 4, 4, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7,
        8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 11, 11, 11,
        12, 12, 12, 12, 13, 13, 13, 14, 14, 14,
        15, 15, 15, 15, 16, 16, 16, 17, 17, 17,
        18, 18, 18, 19
    ];

    if p2 > 1 && (p2 as usize) < TABLE.len() {
        return TABLE[p2 as usize];
    }

    0
}

fn n5bits(i: i32) -> i32 {
    if i >= 27 {
        return i * 3;
    }

    if i == 0 {
        return 0;
    }

    64 - (5u64.pow(i as u32)).leading_zeros() as i32
}

fn estimate_dec_exp(fract_norm: u64, bin_exp: i32) -> i32 {
    let d2 = f64::from_bits(0x3ff0000000000000 | (fract_norm & ((1u64 << 52) - 1)));
    let d = (d2 - 1.5) * 0.289529654 + 0.176091259 + (bin_exp as f64) * 0.301029995663981;
    let dbits = d.to_bits();
    let exponent = ((dbits >> 52) & 0x7ff) as i32 - 1023;
    let negative = (dbits >> 63) & 1 == 1;

    if (0..52).contains(&exponent) {
        let mask = ((1u64 << 52) - 1) >> (exponent as u32);
        let r = (((dbits & ((1u64 << 52) - 1)) | (1u64 << 52)) >> (52 - exponent)) as i32;
        if negative {
            return if mask & dbits == 0 { -r } else { -r - 1 };
        }

        return r;
    }

    if exponent < 0 {
        if dbits & !(1u64 << 63) == 0 {
            return 0;
        }

        return if negative { -1 } else { 0 };
    }

    d as i32
}

fn floating_decimal_digits(sig: u64, k: i32, n_sig_bits: i32) -> (String, i32) {
    let bitlen = 64 - sig.leading_zeros() as i32;
    let tz = sig.trailing_zeros() as i32;
    let n_fract_bits = bitlen - tz;
    let bin_exp = k + bitlen - 1;
    let n_tiny_bits = (n_fract_bits - bin_exp - 1).max(0);

    if (-21..=62).contains(&bin_exp) && n_tiny_bits == 0 {
        let insignificant = if bin_exp > n_sig_bits { insignificant_digits_for_pow2(bin_exp - n_sig_bits - 1) } else { 0 };
        let mut lvalue: u128 = if k >= 0 { (sig as u128) << (k as u32) } else { (sig as u128) >> ((-k) as u32) };
        if insignificant > 0 {
            let pow10: u128 = 10u128.pow(insignificant as u32);
            let residue = lvalue % pow10;
            lvalue /= pow10;

            if residue >= pow10 / 2 {
                lvalue += 1;
            }
        }

        let text = lvalue.to_string();
        let stripped = text.len() - text.trim_end_matches('0').len();
        let exp = (text.len() - stripped - 1) as i32 + insignificant + stripped as i32;

        return (text[..text.len() - stripped].to_string(), exp);
    }

    let fract_norm = sig << (53 - bitlen) as u32;
    let mut dec_exp = estimate_dec_exp(fract_norm, bin_exp);
    let b5 = (-dec_exp).max(0);
    let mut b2 = b5 + n_tiny_bits + bin_exp;
    let s5 = dec_exp.max(0);
    let mut s2 = s5 + n_tiny_bits;
    let m5 = b5;
    let mut m2 = b2 - n_sig_bits;
    let sig_reduced = sig >> (tz as u32);
    b2 -= n_fract_bits - 1;

    let common = b2.min(s2);
    b2 -= common;
    s2 -= common;
    m2 -= common;

    if n_fract_bits == 1 {
        m2 -= 1;
    }

    if m2 < 0 {
        b2 -= m2;
        s2 -= m2;
        m2 = 0;
    }

    let pow5 = |n: i32| BigUint::from(5u32).pow(n as u32);
    let sden = pow5(s5) << (s2 as usize);
    let mut b = (BigUint::from(sig_reduced) * pow5(b5)) << (b2 as usize);
    let m = pow5(m5) << (m2 as usize);
    let big = !(n_fract_bits + b2 + n5bits(b5) < 64 && s2 + 1 + n5bits(s5 + 1) < 64);
    let ten_s = &sden * 10u32;
    let mut m_loop = &m * 10u32;
    let mut digits: Vec<u8> = Vec::new();
    let q = (&b / &sden).to_u32().unwrap() as u8;
    b = (b - &sden * BigUint::from(q)) * 10u32;

    let mut low = b < m_loop;
    let mut high = if big { &b + &m_loop >= ten_s } else { &b + &m_loop > ten_s };

    if q == 0 && !high {
        dec_exp -= 1;
    } else {
        digits.push(q);
    }

    if dec_exp < -3 || dec_exp >= 8 {
        low = false;
        high = false;
    }

    while !low && !high {
        let q = (&b / &sden).to_u32().unwrap() as u8;
        b = (b - &sden * BigUint::from(q)) * 10u32;
        m_loop *= 10u32;
        low = b < m_loop;
        high = if big { &b + &m_loop >= ten_s } else { &b + &m_loop > ten_s };
        digits.push(q);
    }

    if high {
        let roundup = if low {
            match (&b * 2u32).cmp(&ten_s) {
                Ordering::Greater => true,
                Ordering::Equal => digits[digits.len() - 1] % 2 == 1,
                Ordering::Less => false,
            }
        } else {
            true
        };

        if roundup {
            let mut idx = digits.len() - 1;
            loop {
                if digits[idx] == 9 {
                    digits[idx] = 0;
                    if idx == 0 {
                        digits[0] = 1;
                        dec_exp += 1;

                        break;
                    }

                    idx -= 1;
                } else {
                    digits[idx] += 1;
                    break;
                }
            }
        }
    }

    let text: String = digits.iter().map(|d| (b'0' + d) as char).collect();

    (text, dec_exp)
}

fn render_java_float(negative: bool, digits: &str, exp: i32) -> String {
    let mut out = String::new();
    if negative {
        out.push('-');
    }

    if (-3..7).contains(&exp) {
        if exp >= 0 {
            let int_len = (exp + 1) as usize;
            if digits.len() > int_len {
                out.push_str(&digits[..int_len]);
                out.push('.');
                out.push_str(&digits[int_len..]);
            } else {
                out.push_str(digits);
                for _ in 0..(int_len - digits.len()) {
                    out.push('0');
                }

                out.push_str(".0");
            }
        } else {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }

            out.push_str(digits);
        }
    } else {
        out.push_str(&digits[..1]);
        out.push('.');

        if digits.len() > 1 {
            out.push_str(&digits[1..]);
        } else {
            out.push('0');
        }

        out.push('E');
        out.push_str(&exp.to_string());
    }

    out
}

pub fn format_java_double(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }

    if v.is_infinite() {
        return if v > 0.0 { "Infinity".to_string() } else { "-Infinity".to_string() };
    }

    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }

    let bits = v.to_bits();
    let exp_field = ((bits >> 52) & 0x7ff) as i32;
    let mant = bits & ((1u64 << 52) - 1);
    let (sig, k, n_sig_bits) = if exp_field == 0 {
        (mant, -1074, 64 - mant.leading_zeros() as i32)
    } else {
        (mant + (1u64 << 52), exp_field - 1075, 53)
    };

    let (digits, exp) = floating_decimal_digits(sig, k, n_sig_bits);

    render_java_float(v.is_sign_negative(), &digits, exp)
}

pub fn format_java_float(v: f32) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }

    if v.is_infinite() {
        return if v > 0.0 { "Infinity".to_string() } else { "-Infinity".to_string() };
    }

    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }

    let bits = v.to_bits();
    let exp_field = ((bits >> 23) & 0xff) as i32;
    let mant = (bits & ((1u32 << 23) - 1)) as u64;
    let (sig, k, n_sig_bits) = if exp_field == 0 {
        (mant, -149, 64 - mant.leading_zeros() as i32)
    } else {
        (mant + (1u64 << 23), exp_field - 150, 24)
    };

    let (digits, exp) = floating_decimal_digits(sig, k, n_sig_bits);

    render_java_float(v.is_sign_negative(), &digits, exp)
}

pub(crate) fn native_parents(clean: &str) -> &'static [&'static str] {
    match clean {
        "java/lang/Integer" | "java/lang/Long" | "java/lang/Double" | "java/lang/Float" | "java/lang/Short" | "java/lang/Byte" => &["java/lang/Number", "java/lang/Comparable", "java/io/Serializable"],
        "java/lang/Number" => &["java/lang/Object", "java/io/Serializable"],
        "java/lang/Character" | "java/lang/Boolean" => &["java/lang/Object", "java/lang/Comparable", "java/io/Serializable"],
        "java/lang/String" => &["java/lang/Object", "java/lang/CharSequence", "java/lang/Comparable", "java/io/Serializable"],
        "java/lang/StringBuilder" | "java/lang/StringBuffer" => &["java/lang/AbstractStringBuilder", "java/lang/CharSequence", "java/io/Serializable"],
        "java/lang/AbstractStringBuilder" => &["java/lang/Object", "java/lang/CharSequence"],
        "java/lang/Enum" => &["java/lang/Object", "java/lang/Comparable", "java/io/Serializable"],
        "java/lang/Class" => &["java/lang/Object", "java/io/Serializable"],

        "java/util/ArrayList" => &["java/util/AbstractList", "java/util/List", "java/util/RandomAccess", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/LinkedList" => &["java/util/AbstractSequentialList", "java/util/Deque", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/Vector" => &["java/util/AbstractList", "java/util/List", "java/util/RandomAccess", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/Stack" => &["java/util/Vector"],
        "java/util/ArrayDeque" => &["java/util/AbstractCollection", "java/util/Deque", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/HashSet" => &["java/util/AbstractSet", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/LinkedHashSet" => &["java/util/HashSet"],
        "java/util/TreeSet" => &["java/util/AbstractSet", "java/util/NavigableSet", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/concurrent/ConcurrentSkipListSet" => &["java/util/AbstractSet", "java/util/NavigableSet", "java/lang/Cloneable", "java/io/Serializable"],
        "javax/lang/model/SourceVersion" => &["java/lang/Enum", "java/lang/Comparable", "java/io/Serializable"],
        "java/util/AbstractCollection" => &["java/lang/Object", "java/util/Collection"],
        "java/util/AbstractList" => &["java/util/AbstractCollection", "java/util/List"],
        "java/util/AbstractSequentialList" => &["java/util/AbstractList"],
        "java/util/AbstractSet" => &["java/util/AbstractCollection", "java/util/Set"],
        "java/util/HashMap" => &["java/util/AbstractMap", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/LinkedHashMap" => &["java/util/HashMap"],
        "java/util/TreeMap" => &["java/util/AbstractMap", "java/util/NavigableMap", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/Hashtable" => &["java/util/Dictionary", "java/util/Map", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/AbstractMap" => &["java/lang/Object", "java/util/Map"],
        "java/util/Collection" => &["java/lang/Iterable"],
        "java/util/List" => &["java/util/Collection"],
        "java/util/Set" => &["java/util/Collection"],
        "java/util/SortedSet" => &["java/util/Set"],
        "java/util/NavigableSet" => &["java/util/SortedSet"],
        "java/util/Queue" => &["java/util/Collection"],
        "java/util/Deque" => &["java/util/Queue"],
        "java/util/SortedMap" => &["java/util/Map"],
        "java/util/NavigableMap" => &["java/util/SortedMap"],

        "java/util/concurrent/locks/ReentrantLock" => &["java/util/concurrent/locks/AbstractQueuedSynchronizer", "java/util/concurrent/locks/Lock", "java/io/Serializable"],
        "java/util/concurrent/locks/AbstractQueuedSynchronizer" => &["java/lang/Object", "java/io/Serializable"],
        "java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject" => &["java/lang/Object", "java/util/concurrent/locks/Condition"],
        "java/util/concurrent/locks/ReentrantReadWriteLock" => &["java/lang/Object", "java/util/concurrent/locks/ReadWriteLock", "java/io/Serializable"],

        "java/net/Inet4Address" | "java/net/Inet6Address" => &["java/net/InetAddress"],
        "java/net/InetAddress" => &["java/lang/Object", "java/io/Serializable"],
        "java/net/Socket" | "java/net/ServerSocket" => &["java/lang/Object", "java/io/Closeable"],
        "java/net/InetSocketAddress" => &["java/net/SocketAddress"],
        "java/net/SocketAddress" => &["java/lang/Object", "java/io/Serializable"],
        "java/net/URL" | "java/net/URI" => &["java/lang/Object", "java/io/Serializable"],
        "java/net/HttpURLConnection" => &["java/net/URLConnection"],
        "java/net/URLConnection" => &["java/lang/Object"],
        "java/lang/Throwable" => &["java/lang/Object", "java/io/Serializable"],
        "java/lang/Exception" | "java/lang/Error" => &["java/lang/Throwable"],
        "java/lang/RuntimeException" => &["java/lang/Exception"],
        "java/lang/AssertionError" | "java/lang/ExceptionInInitializerError" | "java/lang/NoClassDefFoundError" | "java/lang/UnsatisfiedLinkError" | "java/lang/StackOverflowError" | "java/lang/OutOfMemoryError" => &["java/lang/Error"],
        "java/lang/IllegalArgumentException" | "java/lang/IllegalStateException" | "java/lang/NullPointerException" | "java/lang/ArithmeticException" | "java/lang/ClassCastException" | "java/lang/IndexOutOfBoundsException" | "java/lang/UnsupportedOperationException" | "java/lang/ArrayStoreException" | "java/lang/NegativeArraySizeException" | "java/lang/IllegalMonitorStateException" | "java/util/NoSuchElementException" | "java/util/ConcurrentModificationException" => &["java/lang/RuntimeException"],
        "java/lang/InterruptedException" => &["java/lang/Exception"],
        "java/security/InvalidParameterException" => &["java/lang/IllegalArgumentException"],
        "java/lang/ArrayIndexOutOfBoundsException" | "java/lang/StringIndexOutOfBoundsException" => &["java/lang/IndexOutOfBoundsException"],
        "java/lang/NumberFormatException" => &["java/lang/IllegalArgumentException"],
        "java/lang/ClassNotFoundException" | "java/lang/NoSuchMethodException" | "java/lang/NoSuchFieldException" | "java/lang/InstantiationException" | "java/lang/IllegalAccessException" => &["java/lang/Exception"],
        "java/io/IOException" => &["java/lang/Exception"],
        "java/io/FileNotFoundException" | "java/io/EOFException" | "java/net/SocketException" | "java/net/UnknownHostException" | "java/net/ConnectException" | "java/nio/file/FileSystemException" => &["java/io/IOException"],
        "java/nio/file/NoSuchFileException" => &["java/nio/file/FileSystemException"],
        "java/lang/ref/Reference" => &["java/lang/Object"],
        "java/lang/ref/WeakReference" | "java/lang/ref/SoftReference" | "java/lang/ref/PhantomReference" => &["java/lang/ref/Reference"],
        "java/lang/ref/ReferenceQueue" => &["java/lang/Object"],
        "java/lang/Thread" => &["java/lang/Object", "java/lang/Runnable"],
        "java/lang/ClassLoader" => &["java/lang/Object"],
        "java/lang/reflect/AccessibleObject" => &["java/lang/Object"],
        "java/lang/reflect/Field" | "java/lang/reflect/Method" | "java/lang/reflect/Constructor" => &["java/lang/reflect/AccessibleObject"],
        "java/io/InputStream" | "java/io/OutputStream" | "java/io/Reader" | "java/io/Writer" => &["java/lang/Object", "java/io/Closeable"],
        "java/io/ByteArrayInputStream" | "java/io/FileInputStream" | "java/io/SequenceInputStream" => &["java/io/InputStream"],
        "java/io/FilterInputStream" => &["java/io/InputStream"],
        "java/io/DataInputStream" | "java/io/PushbackInputStream" | "java/net/SocketInputStream" => &["java/io/FilterInputStream"],
        "java/io/ByteArrayOutputStream" | "java/io/FileOutputStream" => &["java/io/OutputStream"],
        "java/io/FilterOutputStream" => &["java/io/OutputStream"],
        "java/io/PrintStream" | "java/net/SocketOutputStream" => &["java/io/FilterOutputStream"],
        "java/io/InputStreamReader" | "java/io/StringReader" => &["java/io/Reader"],
        "java/io/FileReader" => &["java/io/InputStreamReader"],
        "java/io/BufferedReader" => &["java/io/Reader"],
        "java/io/OutputStreamWriter" | "java/io/StringWriter" => &["java/io/Writer"],
        "java/io/FileWriter" => &["java/io/OutputStreamWriter"],
        "java/io/BufferedWriter" | "java/io/PrintWriter" => &["java/io/Writer"],
        "java/nio/Buffer" => &["java/lang/Object"],
        "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" => &["java/nio/Buffer", "java/lang/Comparable"],
        "java/nio/CharBuffer" => &["java/nio/Buffer", "java/lang/CharSequence", "java/lang/Comparable"],
        "java/text/Format" => &["java/lang/Object", "java/io/Serializable"],
        "java/text/DateFormat" | "java/text/NumberFormat" | "java/text/MessageFormat" => &["java/text/Format"],
        "java/text/SimpleDateFormat" => &["java/text/DateFormat"],
        "java/text/DecimalFormat" | "java/text/ChoiceFormat" => &["java/text/NumberFormat"],
        "java/math/BigInteger" | "java/math/BigDecimal" => &["java/lang/Number", "java/lang/Comparable"],
        "java/util/Date" => &["java/lang/Object", "java/lang/Comparable", "java/io/Serializable", "java/lang/Cloneable"],
        "java/util/Calendar" => &["java/lang/Object", "java/lang/Comparable", "java/io/Serializable", "java/lang/Cloneable"],
        "java/util/GregorianCalendar" => &["java/util/Calendar"],
        "java/util/TimeZone" => &["java/lang/Object", "java/io/Serializable", "java/lang/Cloneable"],
        "java/util/Locale" => &["java/lang/Object", "java/lang/Comparable", "java/io/Serializable", "java/lang/Cloneable"],
        "java/util/UUID" => &["java/lang/Object", "java/lang/Comparable", "java/io/Serializable"],
        "java/util/Random" => &["java/lang/Object", "java/io/Serializable"],
        "java/security/SecureRandom" => &["java/util/Random"],
        "java/util/WeakHashMap" => &["java/util/AbstractMap", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/EnumMap" => &["java/util/AbstractMap", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/EnumSet" => &["java/util/AbstractSet", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/PriorityQueue" => &["java/util/AbstractQueue", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/AbstractQueue" => &["java/util/AbstractCollection", "java/util/Queue"],
        "java/util/concurrent/ConcurrentHashMap" => &["java/util/AbstractMap", "java/util/concurrent/ConcurrentMap", "java/io/Serializable"],
        "java/util/IdentityHashMap" => &["java/util/AbstractMap", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/concurrent/ConcurrentSkipListMap" => &["java/util/AbstractMap", "java/util/concurrent/ConcurrentNavigableMap", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/concurrent/ConcurrentHashMap$KeySetView" => &["java/util/AbstractSet"],
        "java/util/concurrent/ConcurrentLinkedQueue" => &["java/util/AbstractQueue"],

        "java/io/ObjectStreamException" | "java/io/UnsupportedEncodingException" | "java/net/MalformedURLException" | "java/net/ProtocolException" | "java/net/UnknownServiceException" | "java/nio/channels/ClosedChannelException" | "java/nio/charset/CharacterCodingException" | "java/util/FormatterClosedException" | "java/util/InvalidPropertiesFormatException" => &["java/io/IOException"],
        "java/io/InvalidClassException" | "java/io/NotSerializableException" | "java/io/StreamCorruptedException" | "java/io/WriteAbortedException" => &["java/io/ObjectStreamException"],
        "java/lang/LinkageError" | "java/lang/VirtualMachineError" => &["java/lang/Error"],
        "java/lang/IncompatibleClassChangeError" => &["java/lang/LinkageError"],
        "java/lang/AbstractMethodError" | "java/lang/NoSuchFieldError" | "java/lang/NoSuchMethodError" => &["java/lang/IncompatibleClassChangeError"],
        "java/lang/InternalError" | "java/lang/UnknownError" => &["java/lang/VirtualMachineError"],
        "java/util/ServiceConfigurationError" => &["java/lang/Error"],
        "java/lang/CloneNotSupportedException" | "java/lang/ReflectiveOperationException" | "java/net/URISyntaxException" | "java/text/ParseException" | "java/util/concurrent/BrokenBarrierException" | "java/util/concurrent/ExecutionException" | "java/util/concurrent/TimeoutException" => &["java/lang/Exception"],
        "java/lang/reflect/InvocationTargetException" => &["java/lang/ReflectiveOperationException"],
        "java/lang/EnumConstantNotPresentException" | "java/lang/SecurityException" | "java/lang/TypeNotPresentException" | "java/lang/reflect/UndeclaredThrowableException" | "java/nio/BufferOverflowException" | "java/nio/BufferUnderflowException" | "java/security/ProviderException" | "java/util/EmptyStackException" | "java/util/MissingResourceException" | "java/util/concurrent/RejectedExecutionException" => &["java/lang/RuntimeException"],
        "java/lang/IllegalThreadStateException" | "java/nio/InvalidMarkException" | "java/nio/charset/IllegalCharsetNameException" | "java/nio/charset/UnsupportedCharsetException" | "java/nio/file/InvalidPathException" | "java/util/IllegalFormatException" => &["java/lang/IllegalArgumentException"],
        "java/util/DuplicateFormatFlagsException" | "java/util/FormatFlagsConversionMismatchException" | "java/util/IllegalFormatCodePointException" | "java/util/IllegalFormatConversionException" | "java/util/IllegalFormatPrecisionException" | "java/util/MissingFormatArgumentException" | "java/util/MissingFormatWidthException" | "java/util/UnknownFormatConversionException" | "java/util/UnknownFormatFlagsException" => &["java/util/IllegalFormatException"],
        "java/nio/ReadOnlyBufferException" => &["java/lang/UnsupportedOperationException"],
        "java/net/BindException" | "java/net/NoRouteToHostException" | "java/net/PortUnreachableException" => &["java/net/SocketException"],
        "java/net/SocketTimeoutException" => &["java/io/IOException"],
        "java/nio/charset/MalformedInputException" | "java/nio/charset/UnmappableCharacterException" => &["java/nio/charset/CharacterCodingException"],
        "java/nio/file/AccessDeniedException" | "java/nio/file/DirectoryNotEmptyException" | "java/nio/file/FileAlreadyExistsException" => &["java/nio/file/FileSystemException"],
        "java/security/GeneralSecurityException" => &["java/lang/Exception"],
        "java/security/DigestException" | "java/security/InvalidAlgorithmParameterException" | "java/security/InvalidKeyException" | "java/security/NoSuchAlgorithmException" | "java/security/NoSuchProviderException" | "java/security/SignatureException" | "java/security/cert/CertificateException" | "java/security/spec/InvalidKeySpecException" | "java/security/spec/InvalidParameterSpecException" | "javax/crypto/BadPaddingException" | "javax/crypto/ExemptionMechanismException" | "javax/crypto/IllegalBlockSizeException" | "javax/crypto/NoSuchPaddingException" | "javax/crypto/ShortBufferException" => &["java/security/GeneralSecurityException"],
        "javax/crypto/AEADBadTagException" => &["javax/crypto/BadPaddingException"],
        "java/security/AccessControlException" => &["java/lang/SecurityException"],
        "java/util/concurrent/CancellationException" => &["java/lang/IllegalStateException"],

        "java/io/Closeable" => &["java/lang/AutoCloseable"],
        "java/nio/channels/Channel" => &["java/io/Closeable"],
        "java/nio/channels/ReadableByteChannel" | "java/nio/channels/WritableByteChannel" => &["java/nio/channels/Channel"],
        "java/nio/channels/ByteChannel" => &["java/nio/channels/ReadableByteChannel", "java/nio/channels/WritableByteChannel"],
        "java/nio/channels/SeekableByteChannel" => &["java/nio/channels/ByteChannel"],
        "java/util/concurrent/ConcurrentMap" => &["java/util/Map"],
        "java/util/concurrent/ConcurrentNavigableMap" => &["java/util/concurrent/ConcurrentMap", "java/util/NavigableMap"],
        "java/util/concurrent/ExecutorService" => &["java/util/concurrent/Executor"],
        "java/util/concurrent/ScheduledExecutorService" => &["java/util/concurrent/ExecutorService"],
        "java/lang/reflect/ParameterizedType" => &["java/lang/reflect/Type"],
        "java/security/Key" => &["java/io/Serializable"],
        "java/security/PrivateKey" | "java/security/PublicKey" | "java/security/interfaces/RSAKey" => &["java/security/Key"],
        "java/security/interfaces/RSAPrivateKey" => &["java/security/PrivateKey", "java/security/interfaces/RSAKey"],
        "java/security/interfaces/RSAPublicKey" => &["java/security/PublicKey", "java/security/interfaces/RSAKey"],
        "java/util/stream/BaseStream" => &["java/lang/AutoCloseable"],
        "java/util/stream/Stream" | "java/util/stream/IntStream" | "java/util/stream/LongStream" | "java/util/stream/DoubleStream" => &["java/util/stream/BaseStream"],
        "java/util/stream/Stream$Builder" => &["java/util/function/Consumer"],
        "java/util/stream/IntStream$Builder" => &["java/util/function/IntConsumer"],
        "java/util/stream/LongStream$Builder" => &["java/util/function/LongConsumer"],
        "java/util/stream/DoubleStream$Builder" => &["java/util/function/DoubleConsumer"],
        "java/util/function/BinaryOperator" => &["java/util/function/BiFunction"],
        "java/util/function/UnaryOperator" => &["java/util/function/Function"],

        "java/util/Properties" => &["java/util/Hashtable"],
        "java/util/BitSet" => &["java/lang/Object", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/Dictionary" | "java/util/StringJoiner" | "java/util/StringTokenizer" | "java/util/ResourceBundle" | "java/util/Arrays" | "java/util/Collections" | "java/util/Objects" | "java/util/Base64" | "java/util/Base64$Decoder" | "java/util/Base64$Encoder" => &["java/lang/Object"],
        "java/util/Optional" | "java/util/OptionalInt" | "java/util/OptionalLong" | "java/util/OptionalDouble" => &["java/lang/Object", "java/io/Serializable"],
        "java/util/AbstractMap$SimpleEntry" | "java/util/AbstractMap$SimpleImmutableEntry" => &["java/lang/Object", "java/util/Map$Entry", "java/io/Serializable"],
        "java/util/Collections$UnmodifiableCollection" => &["java/lang/Object", "java/util/Collection", "java/io/Serializable"],
        "java/util/Collections$UnmodifiableSet" => &["java/util/Collections$UnmodifiableCollection", "java/util/Set", "java/io/Serializable"],
        "java/util/Collections$UnmodifiableSortedSet" => &["java/util/Collections$UnmodifiableSet", "java/util/SortedSet", "java/io/Serializable"],
        "java/util/Collections$UnmodifiableNavigableSet" => &["java/util/Collections$UnmodifiableSortedSet", "java/util/NavigableSet", "java/io/Serializable"],
        "java/util/Collections$UnmodifiableList" => &["java/util/Collections$UnmodifiableCollection", "java/util/List", "java/io/Serializable"],
        "java/util/Collections$UnmodifiableMap" => &["java/lang/Object", "java/util/Map", "java/io/Serializable"],
        "java/util/Collections$UnmodifiableSortedMap" => &["java/util/Collections$UnmodifiableMap", "java/util/SortedMap", "java/io/Serializable"],
        "java/util/Collections$UnmodifiableNavigableMap" => &["java/util/Collections$UnmodifiableSortedMap", "java/util/NavigableMap", "java/io/Serializable"],
        "java/util/Collections$SynchronizedCollection" => &["java/lang/Object", "java/util/Collection", "java/io/Serializable"],
        "java/util/Collections$SynchronizedSet" => &["java/util/Collections$SynchronizedCollection", "java/util/Set", "java/io/Serializable"],
        "java/util/Collections$SynchronizedSortedSet" => &["java/util/Collections$SynchronizedSet", "java/util/SortedSet", "java/io/Serializable"],
        "java/util/Collections$SynchronizedNavigableSet" => &["java/util/Collections$SynchronizedSortedSet", "java/util/NavigableSet", "java/io/Serializable"],
        "java/util/Collections$SynchronizedList" => &["java/util/Collections$SynchronizedCollection", "java/util/List", "java/io/Serializable"],
        "java/util/Collections$SynchronizedMap" => &["java/lang/Object", "java/util/Map", "java/io/Serializable"],
        "java/util/Collections$SynchronizedSortedMap" => &["java/util/Collections$SynchronizedMap", "java/util/SortedMap", "java/io/Serializable"],
        "java/util/Collections$SynchronizedNavigableMap" => &["java/util/Collections$SynchronizedSortedMap", "java/util/NavigableMap", "java/io/Serializable"],
        "java/util/concurrent/ArrayBlockingQueue" => &["java/util/AbstractQueue", "java/io/Serializable"],
        "java/util/concurrent/AbstractExecutorService" => &["java/lang/Object", "java/util/concurrent/ExecutorService"],
        "java/util/concurrent/ThreadPoolExecutor" => &["java/util/concurrent/AbstractExecutorService"],
        "java/util/concurrent/ScheduledThreadPoolExecutor" => &["java/util/concurrent/ThreadPoolExecutor", "java/util/concurrent/ScheduledExecutorService"],
        "java/util/concurrent/FutureTask" => &["java/lang/Object", "java/lang/Runnable", "java/util/concurrent/Future"],
        "java/util/concurrent/CountDownLatch" | "java/util/concurrent/Phaser" => &["java/lang/Object"],
        "java/util/concurrent/Semaphore" => &["java/lang/Object", "java/io/Serializable"],
        "java/util/concurrent/atomic/AtomicInteger" | "java/util/concurrent/atomic/AtomicLong" => &["java/lang/Number", "java/io/Serializable"],
        "java/util/concurrent/atomic/AtomicBoolean" | "java/util/concurrent/atomic/AtomicReference" | "java/util/concurrent/atomic/AtomicIntegerArray" | "java/util/concurrent/atomic/AtomicLongArray" | "java/util/concurrent/atomic/AtomicReferenceArray" => &["java/lang/Object", "java/io/Serializable"],

        // Remaining registered classes, completed from the real
        // hierarchy: every class names its superclass and direct
        // interfaces, Object-only classes say so explicitly, and
        // only root interfaces (and Object) stay absent below.
        "android/content/Intent" => &["java/lang/Object", "android/os/Parcelable", "java/lang/Cloneable"],
        "android/os/Bundle" => &["java/lang/Object", "java/lang/Cloneable", "android/os/Parcelable"],
        "android/util/Log" | "java/lang/Math" | "java/lang/Process" | "java/lang/ProcessBuilder" | "java/lang/Runtime" | "java/lang/StrictMath" | "java/lang/System" | "java/lang/ThreadLocal" | "java/lang/Void" | "java/lang/reflect/Array" | "java/lang/reflect/Modifier" | "java/net/Proxy" | "java/net/URLDecoder" | "java/net/URLEncoder" | "java/nio/ByteOrder" | "java/nio/channels/FileChannel$MapMode" | "java/nio/charset/CharsetDecoder" | "java/nio/charset/CharsetEncoder" | "java/nio/charset/CodingErrorAction" | "java/nio/charset/StandardCharsets" | "java/nio/file/Files" | "java/nio/file/Paths" | "java/security/AccessController" | "java/security/KeyFactory" | "java/security/Security" | "java/security/cert/CertificateFactory" | "java/text/FieldPosition" | "java/text/ParsePosition" | "java/util/Spliterators" | "java/util/concurrent/Executors" | "java/util/concurrent/locks/LockSupport" | "java/util/jar/Attributes$Name" | "java/util/logging/Logger" | "java/util/stream/Collectors" | "java/util/stream/StreamSupport" | "java/util/zip/Deflater" | "java/util/zip/Inflater" | "javax/crypto/Cipher" | "javax/crypto/EncryptedPrivateKeyInfo" | "javax/crypto/KeyGenerator" | "javax/crypto/SecretKeyFactory" | "java/security/MessageDigestSpi" | "java/security/SignatureSpi" => &["java/lang/Object"],
        "java/io/DataOutputStream" => &["java/io/FilterOutputStream", "java/io/DataOutput"],
        "java/io/Externalizable" => &["java/io/Serializable"],
        "java/io/File" => &["java/lang/Object", "java/io/Serializable", "java/lang/Comparable"],
        "java/io/RandomAccessFile" => &["java/lang/Object", "java/io/DataOutput", "java/io/DataInput", "java/io/Closeable"],
        "java/lang/Deprecated" | "java/lang/FunctionalInterface" | "java/lang/Override" | "java/lang/SafeVarargs" | "java/lang/SuppressWarnings" | "java/lang/annotation/Documented" | "java/lang/annotation/Inherited" | "java/lang/annotation/Repeatable" | "java/lang/annotation/Retention" | "java/lang/annotation/Target" => &["java/lang/annotation/Annotation"],
        "java/lang/InheritableThreadLocal" => &["java/lang/ThreadLocal"],
        "java/lang/Package" => &["java/lang/Object", "java/lang/reflect/AnnotatedElement"],
        "java/lang/StackTraceElement" | "java/math/MathContext" | "java/security/KeyPair" | "java/security/cert/Certificate" | "java/util/logging/Level" | "java/util/regex/Pattern" => &["java/lang/Object", "java/io/Serializable"],
        "java/lang/Thread$State" | "java/lang/annotation/ElementType" | "java/lang/annotation/RetentionPolicy" | "java/math/RoundingMode" | "java/nio/file/FileVisitResult" | "java/nio/file/attribute/PosixFilePermission" | "java/security/cert/PKIXRevocationChecker$Option" | "java/util/concurrent/TimeUnit" => &["java/lang/Enum"],
        "java/lang/ThreadGroup" => &["java/lang/Object", "java/lang/Thread$UncaughtExceptionHandler"],
        "java/lang/reflect/GenericDeclaration" => &["java/lang/reflect/AnnotatedElement"],
        "java/nio/channels/FileChannel" => &["java/nio/channels/spi/AbstractInterruptibleChannel", "java/nio/channels/SeekableByteChannel", "java/nio/channels/GatheringByteChannel", "java/nio/channels/ScatteringByteChannel"],
        "java/nio/charset/Charset" => &["java/lang/Object", "java/lang/Comparable"],
        "java/nio/file/Path" => &["java/lang/Comparable", "java/lang/Iterable", "java/nio/file/Watchable"],
        "java/nio/file/StandardCopyOption" => &["java/lang/Enum", "java/nio/file/CopyOption"],
        "java/nio/file/StandardOpenOption" => &["java/lang/Enum", "java/nio/file/OpenOption"],
        "java/security/MessageDigest" => &["java/security/MessageDigestSpi"],
        "java/security/Provider" => &["java/util/Properties"],
        "java/security/Signature" => &["java/security/SignatureSpi"],
        "java/security/cert/X509Certificate" => &["java/security/cert/Certificate", "java/security/cert/X509Extension"],
        "java/security/spec/MGF1ParameterSpec" | "java/security/spec/PSSParameterSpec" | "javax/crypto/spec/IvParameterSpec" | "javax/crypto/spec/PBEParameterSpec" => &["java/lang/Object", "java/security/spec/AlgorithmParameterSpec"],
        "java/security/spec/PKCS8EncodedKeySpec" | "java/security/spec/X509EncodedKeySpec" => &["java/security/spec/EncodedKeySpec"],
        "java/text/DateFormatSymbols" => &["java/lang/Object", "java/io/Serializable", "java/lang/Cloneable"],
        "java/text/DecimalFormatSymbols" => &["java/lang/Object", "java/lang/Cloneable", "java/io/Serializable"],
        "java/util/Comparator$Comparing" | "java/util/Comparator$NaturalOrder" | "java/util/Comparator$ReverseOrder" | "java/util/Comparator$ThenComparing" => &["java/lang/Object", "java/util/Comparator"],
        "java/util/ListIterator" => &["java/util/Iterator"],
        "java/util/ResourceBundle$KeyEnumeration" | "java/util/zip/ZipFile$ZipFileEnumeration" => &["java/lang/Object", "java/util/Enumeration"],
        "java/util/concurrent/CompletableFuture" => &["java/lang/Object", "java/util/concurrent/Future", "java/util/concurrent/CompletionStage"],
        "java/util/concurrent/Delayed" => &["java/lang/Comparable"],
        "java/util/concurrent/ForkJoinPool" => &["java/util/concurrent/AbstractExecutorService"],
        "java/util/concurrent/ScheduledFuture" => &["java/util/concurrent/Delayed", "java/util/concurrent/Future"],
        "java/util/concurrent/ThreadPoolExecutor$CallerRunsPolicy" => &["java/lang/Object", "java/util/concurrent/RejectedExecutionHandler"],
        "java/util/function/BiConsumer$AndThen" => &["java/lang/Object", "java/util/function/BiConsumer"],
        "java/util/function/Consumer$AndThen" | "java/util/function/Consumer$Collect" => &["java/lang/Object", "java/util/function/Consumer"],
        "java/util/function/Function$AndThen" | "java/util/function/Function$Identity" => &["java/lang/Object", "java/util/function/Function"],
        "java/util/function/Predicate$And" | "java/util/function/Predicate$Not" | "java/util/function/Predicate$Or" => &["java/lang/Object", "java/util/function/Predicate"],
        "java/util/jar/Attributes" => &["java/lang/Object", "java/util/Map", "java/lang/Cloneable"],
        "java/util/jar/Manifest" | "java/util/zip/ZipEntry" | "javax/crypto/Mac" => &["java/lang/Object", "java/lang/Cloneable"],
        "java/util/regex/Matcher" => &["java/lang/Object", "java/util/regex/MatchResult"],
        "java/util/stream/Collectors$Counting" | "java/util/stream/Collectors$GroupingBy" | "java/util/stream/Collectors$Joining" | "java/util/stream/Collectors$ToCollection" | "java/util/stream/Collectors$ToList" | "java/util/stream/Collectors$ToMap" | "java/util/stream/Collectors$ToSet" => &["java/lang/Object", "java/util/stream/Collector"],
        "java/util/zip/Adler32" | "java/util/zip/CRC32" => &["java/lang/Object", "java/util/zip/Checksum"],
        "java/util/zip/ZipFile" => &["java/lang/Object", "java/io/Closeable"],
        "javax/crypto/SecretKey" => &["java/security/Key", "javax/security/auth/Destroyable"],
        "javax/crypto/spec/DESKeySpec" | "javax/crypto/spec/DESedeKeySpec" | "javax/crypto/spec/PBEKeySpec" | "java/security/spec/EncodedKeySpec" => &["java/lang/Object", "java/security/spec/KeySpec"],
        "javax/crypto/spec/SecretKeySpec" => &["java/lang/Object", "java/security/spec/KeySpec", "javax/crypto/SecretKey"],
        "javax/security/auth/x500/X500Principal" => &["java/lang/Object", "java/security/Principal", "java/io/Serializable"],
        "sun/net/www/protocol/http/HttpURLConnection" => &["java/net/HttpURLConnection"],
        "java/nio/channels/GatheringByteChannel" => &["java/nio/channels/WritableByteChannel"],
        "java/nio/channels/ScatteringByteChannel" => &["java/nio/channels/ReadableByteChannel"],
        "java/nio/channels/spi/AbstractInterruptibleChannel" => &["java/lang/Object", "java/nio/channels/Channel"],

        _ => &[],
    }
}

// One hierarchy walk for the callers that used to copy-paste the
// frontier/seen/dex-superclass/interfaces/native-parents loop. The
// options preserve each caller's exact semantics: whether interfaces
// and the native parent table are followed, whether a dex class with
// no superclass index falls back to Object, the seen-set cap, and
// whether the visitor runs before or after the seen check (predicate
// callers test every popped name, including repeats; the field caller
// only tests first visits). The visitor returns true to stop the
// walk; walk_hierarchy returns whether it stopped that way. Object is
// visited but never expanded.
pub(crate) struct HierarchyWalk {
    pub interfaces: bool,
    pub native_parents: bool,
    pub object_fallback: bool,
    pub limit: Option<usize>,
    pub check_seen_first: bool,
}

pub(crate) fn walk_hierarchy(vm: &Vm, start: &str, walk: HierarchyWalk, mut visit: impl FnMut(&str, Option<(&crate::dex::DexFile, &crate::dex::ClassDef)>) -> bool) -> bool {
    let mut frontier: Vec<String> = vec![start.to_string()];
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    while let Some(cur) = frontier.pop() {
        let desc = format!("L{};", cur);
        let dex_def = vm.dex_files.iter().find_map(|dex| dex.find_class(&desc).map(|def| (&**dex, def)));

        if walk.check_seen_first {
            if seen.contains(&cur) || walk.limit.map_or(false, |limit| seen.len() > limit) {
                continue;
            }

            seen.insert(cur.clone());
            if visit(&cur, dex_def) {
                return true;
            }
        } else {
            if visit(&cur, dex_def) {
                return true;
            }

            if seen.contains(&cur) || walk.limit.map_or(false, |limit| seen.len() > limit) {
                continue;
            }

            seen.insert(cur.clone());
        }

        if cur == "java/lang/Object" {
            continue;
        }

        if let Some((dex, def)) = dex_def {
            if walk.object_fallback && (def.superclass_idx == 0 || def.superclass_idx == u32::MAX) {
                frontier.push("java/lang/Object".to_string());
            } else if def.superclass_idx != u32::MAX {
                if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                    frontier.push(clean_class_name(super_name).to_string());
                }
            }

            if walk.interfaces {
                for &iface_idx in &def.interfaces {
                    if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                        frontier.push(clean_class_name(iface_name).to_string());
                    }
                }
            }
        }

        if walk.native_parents {
            for parent in native_parents(&cur) {
                frontier.push(parent.to_string());
            }
        }
    }

    false
}

fn store_compatible(vm: &Vm, actual: &str, target: &str) -> bool {
    if actual == target {
        return true;
    }

    let target_clean = clean_class_name(target).to_string();

    if target_clean == "java/lang/Object" {
        return true;
    }

    if crate::interp::is_type_compatible(vm, actual, target) {
        return true;
    }

    let mut reached_object = false;
    let walk = HierarchyWalk { interfaces: true, native_parents: true, object_fallback: false, limit: None, check_seen_first: false };
    let found = walk_hierarchy(vm, clean_class_name(actual), walk, |cur, _| {
        if cur == target_clean {
            return true;
        }

        if cur == "java/lang/Object" {
            reached_object = true;
        }

        false
    });

    found || !reached_object
}

fn array_elem_assignable(vm: &Vm, actual: &str, target: &str) -> bool {
    if actual == target {
        return true;
    }

    if target.starts_with('[') {
        if !actual.starts_with('[') {
            return false;
        }

        let a_comp = &actual[1..];
        let t_comp = &target[1..];

        if a_comp.len() == 1 || t_comp.len() == 1 {
            return a_comp == t_comp;
        }

        return array_elem_assignable(vm, a_comp, t_comp);
    }

    if actual.starts_with('[') {
        let t = clean_class_name(target);
        return t == "java/lang/Object" || t == "java/lang/Cloneable" || t == "java/io/Serializable";
    }

    store_compatible(vm, actual, target)
}

pub fn arraycopy_checked(vm: &mut Vm, src_id: u32, src_pos: usize, dst_id: u32, dst_pos: usize, length: usize) -> Result<(), String> {
    if src_id != 0 && dst_id != 0 && length > 0 {
        let store_check = match (vm.heap.get(src_id), vm.heap.get(dst_id)) {
            (Some(DalvikObject::Array { element_type: src_elem, data: ArrayData::Object(src_items), .. }), Some(DalvikObject::Array { element_type: dst_elem, data: ArrayData::Object(_), .. })) if src_elem != dst_elem => {
                let component: &str = dst_elem;
                let needs_check = (component.starts_with('L') && component != "Ljava/lang/Object;") || component.starts_with('[');
                if needs_check {
                    let range_end = (src_pos + length).min(src_items.len());
                    Some((src_items[src_pos.min(src_items.len())..range_end].to_vec(), component.to_string()))
                } else {
                    None
                }
            }
            _ => None,
        };

        if let Some((src_range, dst_elem)) = store_check {
            let mut bad: Option<usize> = None;
            let mut verdicts: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
            for (i, &el) in src_range.iter().enumerate() {
                if el == 0 {
                    continue;
                }

                let actual = match vm.heap.get(el) {
                    Some(DalvikObject::Instance { class_name, .. }) => format!("L{};", clean_class_name(class_name)),
                    Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
                    Some(DalvikObject::Array { element_type, .. }) => format!("[{}", element_type),
                    _ => continue,
                };

                let ok = match verdicts.get(&actual) {
                    Some(&v) => v,
                    None => {
                        let v = array_elem_assignable(vm, &actual, &dst_elem);
                        verdicts.insert(actual, v);

                        v
                    }
                };

                if !ok {
                    bad = Some(i);
                    break;
                }
            }

            if let Some(k) = bad {
                if k > 0 {
                    vm.heap.arraycopy(src_id, src_pos, dst_id, dst_pos, k)?;
                }

                return Err("java.lang.ArrayStoreException".to_string());
            }
        }
    }

    vm.heap.arraycopy(src_id, src_pos, dst_id, dst_pos, length)
}

pub fn format_arg(vm: &Vm, shorty: &str, args: &[u32]) -> String {
    let param_type = shorty.chars().nth(1).unwrap_or('L');
    match param_type {
        'Z' => {
            if args.first().copied().unwrap_or(0) != 0 {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }

        'B' | 'S' | 'I' => (args.first().copied().unwrap_or(0) as i32).to_string(),

        'J' => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = (low | (high << 32)) as i64;

            val.to_string()
        }

        'F' => {
            let bits = args.first().copied().unwrap_or(0);
            format_java_float(f32::from_bits(bits))
        }

        'D' => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = f64::from_bits(low | (high << 32));

            format_java_double(val)
        }

        'C' => {
            let code = args.first().copied().unwrap_or(0);
            char::from_u32(code).unwrap_or('?').to_string()
        }

        'L' => {
            let id = args.first().copied().unwrap_or(0);
            if id == 0 {
                "null".to_string()
            } else {
                match vm.heap.get(id) {
                    Some(DalvikObject::String(s)) => s.clone(),

                    Some(DalvikObject::Instance { class_name, .. }) => {
                        format!("{}@{:x}", class_name, id)
                    }

                    Some(DalvikObject::Array { element_type, data }) if &**element_type == "C" || &**element_type == "[C" => {
                        match data {
                            ArrayData::Char(chars) => chars
                                .iter()
                                .map(|&c| char::from_u32(c as u32).unwrap_or('?'))
                                .collect(),
                            ArrayData::Short(s) => s
                                .iter()
                                .map(|&c| char::from_u32((c as u16) as u32).unwrap_or('?'))
                                .collect(),
                            _ => "".to_string(),
                        }
                    }

                    Some(DalvikObject::Array { element_type, data }) => {
                        format!("[{}@{:x} (len={})", element_type, id, data.len())
                    }

                    Some(DalvikObject::Class(name)) => format!("class {}", name),

                    Some(DalvikObject::Native(NativeResource::Hasher(algo, _))) => {
                        format!("MessageDigest<{}>@{:x}", algo, id)
                    }

                    Some(DalvikObject::Native(NativeResource::Buffer(b))) => {
                        format!("NativeBuffer(len={})@{:x}", b.len(), id)
                    }

                    Some(DalvikObject::Native(NativeResource::Stream(s))) => {
                        format!("Stream(len={})@{:x}", s.len(), id)
                    }

                    Some(DalvikObject::Native(NativeResource::IntStream(s))) => {
                        format!("IntStream(len={})@{:x}", s.len(), id)
                    }

                    Some(DalvikObject::Native(NativeResource::LongStream(s))) => {
                        format!("LongStream(len={})@{:x}", s.len(), id)
                    }

                    Some(DalvikObject::Native(NativeResource::DoubleStream(s))) => {
                        format!("DoubleStream(len={})@{:x}", s.len(), id)
                    }

                    Some(DalvikObject::Native(NativeResource::Crc32(_))) => {
                        format!("CRC32@{:x}", id)
                    }

                    Some(DalvikObject::Native(NativeResource::Deflater(_))) => {
                        format!("Deflater@{:x}", id)
                    }

                    Some(DalvikObject::Native(NativeResource::Inflater(_))) => {
                        format!("Inflater@{:x}", id)
                    }

                    None => "null".to_string(),
                }
            }
        }

        _ => "".to_string(),
    }
}

pub fn to_i8_vec(u: &[u8]) -> Vec<i8> {
    u.iter().map(|&b| b as i8).collect()
}

pub fn to_u8_vec(i: &[i8]) -> Vec<u8> {
    i.iter().map(|&b| b as u8).collect()
}

pub fn objects_equal(vm: &Vm, a: u32, b: u32) -> bool {
    objects_equal_heap(&vm.heap, a, b)
}

pub fn arrays_equal(vm: &Vm, a_id: u32, b_id: u32) -> bool {
    if a_id == b_id {
        return true;
    }

    if a_id == 0 || b_id == 0 {
        return false;
    }

    match (vm.heap.get(a_id), vm.heap.get(b_id)) {
        (Some(DalvikObject::Array { data: d1, .. }), Some(DalvikObject::Array { data: d2, .. })) => match (d1, d2) {
            (ArrayData::Byte(b1), ArrayData::Byte(b2)) => b1 == b2,
            (ArrayData::Char(c1), ArrayData::Char(c2)) => c1 == c2,
            (ArrayData::Int(i1), ArrayData::Int(i2)) => i1 == i2,
            (ArrayData::Long(l1), ArrayData::Long(l2)) => l1 == l2,
            (ArrayData::Boolean(b1), ArrayData::Boolean(b2)) => b1 == b2,
            (ArrayData::Short(s1), ArrayData::Short(s2)) => s1 == s2,
            (ArrayData::Char(c1), ArrayData::Short(s2)) => c1.len() == s2.len() && c1.iter().zip(s2.iter()).all(|(&c, &s)| c == s as u16),
            (ArrayData::Short(s1), ArrayData::Char(c2)) => s1.len() == c2.len() && s1.iter().zip(c2.iter()).all(|(&s, &c)| s as u16 == c),
            (ArrayData::Float(f1), ArrayData::Float(f2)) => f1 == f2,
            (ArrayData::Double(d1), ArrayData::Double(d2)) => d1 == d2,
            (ArrayData::Object(o1), ArrayData::Object(o2)) => o1.len() == o2.len() && o1.iter().zip(o2.iter()).all(|(&x, &y)| x == y || objects_equal(vm, x, y)),
            _ => false,
        },
        _ => false,
    }
}

pub fn arrays_deep_equal(vm: &Vm, a_id: u32, b_id: u32) -> bool {
    if a_id == b_id {
        return true;
    }

    if a_id == 0 || b_id == 0 {
        return false;
    }

    match (vm.heap.get(a_id), vm.heap.get(b_id)) {
        (Some(DalvikObject::Array { data: ArrayData::Object(o1), .. }), Some(DalvikObject::Array { data: ArrayData::Object(o2), .. })) => {
            o1.len() == o2.len() && o1.iter().zip(o2.iter()).all(|(&x, &y)| objects_deep_equal(vm, x, y))
        }
        _ => arrays_equal(vm, a_id, b_id),
    }
}

pub fn objects_deep_equal(vm: &Vm, a: u32, b: u32) -> bool {
    if a == b {
        return true;
    }

    if a == 0 || b == 0 {
        return false;
    }

    let a_is_array = matches!(vm.heap.get(a), Some(DalvikObject::Array { .. }));
    let b_is_array = matches!(vm.heap.get(b), Some(DalvikObject::Array { .. }));
    if a_is_array || b_is_array {
        return a_is_array && b_is_array && arrays_deep_equal(vm, a, b);
    }

    objects_equal(vm, a, b)
}

pub fn object_deep_hash(vm: &Vm, id: u32) -> u32 {
    if id == 0 {
        return 0;
    }

    match vm.heap.get(id) {
        Some(DalvikObject::Array { data, .. }) => match data {
            ArrayData::Byte(b) => b.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v as i32)) as u32,
            ArrayData::Char(c) => c.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v as i32)) as u32,
            ArrayData::Short(s) => s.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v as i32)) as u32,
            ArrayData::Int(i) => i.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v)) as u32,
            ArrayData::Long(l) => l.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add((v ^ ((v as u64 >> 32) as i64)) as i32)) as u32,
            ArrayData::Boolean(b) => b.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(if v != 0 { 1231 } else { 1237 })) as u32,
            ArrayData::Float(f) => f.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v.to_bits() as i32)) as u32,
            ArrayData::Double(d) => d.iter().fold(1i32, |r, &v| { let bits = v.to_bits(); r.wrapping_mul(31).wrapping_add((bits ^ (bits >> 32)) as i32) }) as u32,
            ArrayData::Object(objs) => objs.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(object_deep_hash(vm, v) as i32)) as u32,
        },
        _ => object_hash(vm, id),
    }
}

pub fn objects_equal_heap(heap: &Heap, a: u32, b: u32) -> bool {
    objects_equal_depth(heap, a, b, 0)
}

fn coll_state(heap: &Heap, id: u32) -> Option<&CollState> {
    match heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.coll.as_deref(),
        _ => None,
    }
}

pub fn coll_equals(heap: &Heap, a: u32, b: u32) -> Option<bool> {
    coll_equals_depth(heap, a, b, 0)
}

fn coll_find_equal(heap: &Heap, coll2: &CollState, items: &[u32], probe: u32, used: &[bool], depth: usize) -> Option<usize> {
    if coll2.ensured && !coll2.sorted && !coll2.is_identity && coll2.entry_hashes.len() == items.len() {
        let hash = match heap.string_hash_cached(probe) {
            Some(hash) => hash as u32,
            None => object_hash_depth(heap, probe, depth + 1),
        };

        let equal_at = |j: usize| j < used.len() && !used[j] && objects_equal_depth(heap, probe, items[j], depth + 1);
        let found = if coll2.buckets.is_empty() {
            coll2.entry_hashes.iter().enumerate().filter(|&(_, &entry_hash)| entry_hash == hash).map(|(j, _)| j).find(|&j| equal_at(j))
        } else {
            match coll2.buckets.get(&hash) {
                Some(Bucket::One(j)) => Some(*j).filter(|&j| equal_at(j)),
                Some(Bucket::Many(idxs)) => idxs.iter().copied().filter(|&j| equal_at(j)).min(),
                _ => None,
            }
        };

        if found.is_some() {
            return found;
        }
    }

    items.iter().enumerate().find(|&(j, &y)| !used[j] && objects_equal_depth(heap, probe, y, depth + 1)).map(|(j, _)| j)
}

fn coll_equals_depth(heap: &Heap, a: u32, b: u32, depth: usize) -> Option<bool> {
    let coll1 = coll_state(heap, a)?;
    let coll2 = match coll_state(heap, b) {
        Some(coll) => coll,
        None => return Some(false),
    };

    if coll1.kind != coll2.kind || coll1.len() != coll2.len() {
        return Some(false);
    }

    let equal = match coll1.kind {
        CollKind::List => coll1.elems.iter().zip(coll2.elems.iter()).all(|(&x, &y)| objects_equal_depth(heap, x, y, depth + 1)),

        CollKind::Set => {
            let mut used = vec![false; coll2.elems.len()];
            coll1.elems.iter().all(|&x| {
                match coll_find_equal(heap, coll2, &coll2.elems, x, &used, depth) {
                    Some(j) => {
                        used[j] = true;
                        true
                    }
                    None => false,
                }
            })
        }

        CollKind::Map => {
            let mut used = vec![false; coll2.keys.len()];
            coll1.keys.iter().zip(coll1.vals.iter()).all(|(&k, &v)| {
                match coll_find_equal(heap, coll2, &coll2.keys, k, &used, depth) {
                    Some(j) => {
                        used[j] = true;
                        objects_equal_depth(heap, v, coll2.vals[j], depth + 1)
                    }
                    None => false,
                }
            })
        }
    };

    Some(equal)
}

fn list_hash(heap: &Heap, coll: &CollState, depth: usize) -> i32 {
    let mut cache = coll.cached_list_hash.borrow_mut();
    let hashes = match &mut *cache {
        Some(boxed) if boxed.0 == coll.prefix_version => &mut boxed.1,
        slot => {
            *slot = Some(Box::new((coll.prefix_version, Vec::new())));
            &mut slot.as_mut().unwrap().1
        }
    };

    let valid_len = coll.prefix_valid_len.get().min(coll.elems.len());
    if hashes.len() > valid_len {
        hashes.truncate(valid_len);
    }

    let mut hash = hashes.last().map(|&hash| hash as i32).unwrap_or(1);
    for &elem in &coll.elems[hashes.len()..] {
        hash = hash.wrapping_mul(31).wrapping_add(object_hash_depth(heap, elem, depth + 1) as i32);
        hashes.push(hash as u32);
    }

    coll.prefix_valid_len.set(coll.elems.len());
    hash
}

pub fn coll_hash(heap: &Heap, id: u32) -> Option<u32> {
    coll_hash_depth(heap, id, 0)
}

fn coll_hash_depth(heap: &Heap, id: u32, depth: usize) -> Option<u32> {
    crate::vm::diag_inc(crate::vm::DIAG_COLL_HASH_CALLS, 1);
    let coll = coll_state(heap, id)?;
    if coll.cached_hash_version.get() == coll.version {
        return Some(coll.cached_hash_value.get());
    }
    let hash = match coll.kind {
        CollKind::List => list_hash(heap, coll, depth),
        CollKind::Set => {
            if coll.hashes_synced(coll.elems.len()) {
                coll.entry_hashes.iter().fold(0i32, |h, &e| h.wrapping_add(e as i32))
            } else {
                coll.elems.iter().fold(0i32, |h, &e| h.wrapping_add(object_hash_depth(heap, e, depth + 1) as i32))
            }
        }
        CollKind::Map => {
            if coll.hashes_synced(coll.keys.len()) {
                coll.entry_hashes.iter().zip(coll.vals.iter()).fold(0i32, |h, (&k, &v)| h.wrapping_add((k ^ object_hash_depth(heap, v, depth + 1)) as i32))
            } else {
                coll.keys.iter().zip(coll.vals.iter()).fold(0i32, |h, (&k, &v)| {
                    h.wrapping_add((object_hash_depth(heap, k, depth + 1) ^ object_hash_depth(heap, v, depth + 1)) as i32)
                })
            }
        }
    };

    coll.cached_hash_version.set(coll.version);
    coll.cached_hash_value.set(hash as u32);
    Some(hash as u32)
}

fn objects_equal_depth(heap: &Heap, a: u32, b: u32, depth: usize) -> bool {
    crate::vm::diag_inc(crate::vm::DIAG_OBJECTS_EQUAL, 1);
    if a == b {
        return true;
    }

    if a == 0 || b == 0 || depth > 8 {
        return false;
    }

    if let (Some(s1), Some(s2)) = (heap.get_string(a), heap.get_string(b)) {
        return s1 == s2;
    }

    match (heap.get(a), heap.get(b)) {
        (Some(DalvikObject::Class(s1)), Some(DalvikObject::Class(s2))) => {
            clean_class_name(&s1).replace('.', "/") == clean_class_name(&s2).replace('.', "/")
        }

        (Some(DalvikObject::String(s1)), Some(DalvikObject::String(s2))) => s1 == s2,

        (Some(DalvikObject::String(s1)), Some(DalvikObject::Instance { fields: f2, .. })) => {
            if let Some(&n2) = f2.get(crate::vm::FIELD_NAME) {
                if let Some(s2) = heap.get_string(n2) {
                    return s1.eq_ignore_ascii_case(s2);
                }
            }

            false
        }

        (Some(DalvikObject::Instance { fields: f1, .. }), Some(DalvikObject::String(s2))) => {
            if let Some(&n1) = f1.get(crate::vm::FIELD_NAME) {
                if let Some(s1) = heap.get_string(n1) {
                    return s1.eq_ignore_ascii_case(s2);
                }
            }

            false
        }

        (
            Some(DalvikObject::Array { element_type: e1, data: d1 }),
            Some(DalvikObject::Array { element_type: e2, data: d2 }),
        ) => {
            let t1 = e1.trim_start_matches('[');
            let t2 = e2.trim_start_matches('[');
            if t1 != t2 || d1.len() != d2.len() {
                return false;
            }

            match (d1, d2) {
                (ArrayData::Byte(b1), ArrayData::Byte(b2)) => b1 == b2,
                (ArrayData::Char(c1), ArrayData::Char(c2)) => c1 == c2,
                (ArrayData::Short(s1), ArrayData::Short(s2)) => s1 == s2,
                (ArrayData::Int(i1), ArrayData::Int(i2)) => i1 == i2,
                (ArrayData::Long(l1), ArrayData::Long(l2)) => l1 == l2,
                (ArrayData::Float(f1), ArrayData::Float(f2)) => f1 == f2,
                (ArrayData::Double(d1), ArrayData::Double(d2)) => d1 == d2,
                (ArrayData::Boolean(b1), ArrayData::Boolean(b2)) => b1 == b2,
                (ArrayData::Object(o1), ArrayData::Object(o2)) => {
                    o1.iter().zip(o2.iter()).all(|(&x, &y)| objects_equal_depth(heap, x, y, depth + 1))
                }
                _ => false,
            }
        }

        (
            Some(DalvikObject::Instance { class_name: c1, fields: f1 }),
            Some(DalvikObject::Instance { class_name: c2, fields: f2 }),
        ) => {
            if let Some(equal) = coll_equals_depth(heap, a, b, depth) {
                return equal;
            }

            if c1 != c2 {
                let c1_clean = clean_class_name(&c1);
                let c2_clean = clean_class_name(&c2);
                let same_class = c1_clean.len() == c2_clean.len() && c1_clean.bytes().zip(c2_clean.bytes()).all(|(x, y)| x == y || (matches!(x, b'.' | b'/') && matches!(y, b'.' | b'/')));

                if !same_class {
                    return false;
                }
            }

            if let (Some(&v1), Some(&v2)) = (f1.get(crate::vm::FIELD_VALUE), f2.get(crate::vm::FIELD_VALUE)) {
                if v1 == v2 || objects_equal_depth(heap, v1, v2, depth + 1) {
                    return true;
                }
            }

            if let (Some(&n1), Some(&n2)) = (f1.get(crate::vm::FIELD_NAME), f2.get(crate::vm::FIELD_NAME)) {
                if let (Some(s1), Some(s2)) = (heap.get_string(n1), heap.get_string(n2)) {
                    if s1.eq_ignore_ascii_case(s2) {
                        return true;
                    }
                }
            }

            if let (Some(l1), Some(l2)) = (f1.sorted_layout(), f2.sorted_layout()) {
                if std::ptr::eq(l1, l2) {
                    return l1.sorted_slots.iter().all(|(name, slot, _)| {
                        let v1 = f1.declared.get(*slot as usize).copied().unwrap_or(0);
                        let v2 = f2.declared.get(*slot as usize).copied().unwrap_or(0);
                        v1 == v2
                            || (matches!(name.as_ref(), "a" | "hash" | "hashCode" | "cachedHashCode") && (v1 == 0 || v2 == 0 || v1 == u32::MAX || v2 == u32::MAX))
                            || objects_equal_depth(heap, v1, v2, depth + 1)
                    });
                }
            }

            let (mut e1, e1_sorted) = f1.named_entry_refs_sorted();
            let (mut e2, e2_sorted) = f2.named_entry_refs_sorted();

            if !e1_sorted {
                e1.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                e1.dedup_by(|a, b| a.0 == b.0);
            }

            if !e2_sorted {
                e2.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                e2.dedup_by(|a, b| a.0 == b.0);
            }

            let mut i1 = 0;
            let mut i2 = 0;

            loop {
                let (k, v1, v2) = match (e1.get(i1), e2.get(i2)) {
                    (Some((k1, v1)), Some((k2, v2))) => match k1.cmp(k2) {
                        std::cmp::Ordering::Less => { i1 += 1; (k1.as_ref(), *v1, 0) }
                        std::cmp::Ordering::Greater => { i2 += 1; (k2.as_ref(), 0, *v2) }
                        std::cmp::Ordering::Equal => { i1 += 1; i2 += 1; (k1.as_ref(), *v1, *v2) }
                    },
                    (Some((k1, v1)), None) => { i1 += 1; (k1.as_ref(), *v1, 0) }
                    (None, Some((k2, v2))) => { i2 += 1; (k2.as_ref(), 0, *v2) }
                    (None, None) => break true,
                };

                let equal = if v1 == v2 {
                    true
                } else if (k == "a" || k == "hash" || k == "hashCode" || k == "cachedHashCode") && (v1 == 0 || v2 == 0 || v1 == u32::MAX || v2 == u32::MAX) {
                    true
                } else {
                    objects_equal_depth(heap, v1, v2, depth + 1)
                };

                if !equal {
                    break false;
                }
            }
        }

        _ => false,
    }
}

pub fn string_arg(vm: &Vm, id: u32) -> String {
    match vm.heap.get(id) {
        Some(DalvikObject::String(s)) => s.clone(),

        Some(DalvikObject::Instance { fields, .. }) => {
            if let Some(&vid) = fields.get(crate::vm::FIELD_VALUE) {
                vm.heap.get_string(vid).unwrap_or("").to_string()
            } else if let Some(&nid) = fields.get(crate::vm::FIELD_NAME) {
                vm.heap.get_string(nid).unwrap_or("").to_string()
            } else {
                String::new()
            }
        }

        Some(DalvikObject::Array { data, .. }) => match data {
            ArrayData::Char(chars) => chars
                .iter()
                .map(|&c| char::from_u32(c as u32).unwrap_or('\u{FFFD}'))
                .collect(),
            ArrayData::Byte(bytes) => String::from_utf8_lossy(&to_u8_vec(bytes)).into_owned(),
            _ => String::new(),
        },

        _ => String::new(),
    }
}

fn java_posix_class(name: &str) -> Option<&'static str> {
    match name {
        "Lower" => Some("a-z"),
        "Upper" => Some("A-Z"),
        "Alpha" => Some("A-Za-z"),
        "Digit" => Some("0-9"),
        "Alnum" => Some("A-Za-z0-9"),
        "XDigit" => Some("A-Fa-f0-9"),
        "Space" => Some(" \t\n\u{b}\u{c}\r"),
        "Blank" => Some(" \t"),
        "Cntrl" => Some("\u{0}-\u{1f}\u{7f}"),
        "Graph" => Some("\u{21}-\u{7e}"),
        "Print" => Some("\u{20}-\u{7e}"),
        "Punct" => Some("!-/:-@\\[-`{-~"),
        "ASCII" => Some("\u{0}-\u{7f}"),
        _ => None,
    }
}

pub fn java_regex_translate(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            let n = chars[i + 1];
            if n == 'Q' {
                let mut lit = String::new();
                i += 2;

                while i < chars.len() {
                    if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] == 'E' {
                        i += 2;
                        break;
                    }

                    lit.push(chars[i]);
                    i += 1;
                }

                out.push_str(&regex::escape(&lit));

                continue;
            }

            if (n == 'p' || n == 'P') && i + 2 < chars.len() && chars[i + 2] == '{' {
                let mut j = i + 3;
                let mut name = String::new();
                while j < chars.len() && chars[j] != '}' {
                    name.push(chars[j]);
                    j += 1;
                }

                if j < chars.len() {
                    if let Some(body) = java_posix_class(&name) {
                        out.push('[');
                        if n == 'P' {
                            out.push('^');
                        }

                        out.push_str(body);
                        out.push(']');
                    } else {
                        out.push_str(&chars[i..=j].iter().collect::<String>());
                    }

                    i = j + 1;

                    continue;
                }
            }

            out.push(c);
            out.push(n);
            i += 2;

            continue;
        }

        out.push(c);
        i += 1;
    }

    out
}

pub fn expand_java_replacement(repl: &str, group_count: usize, group: impl Fn(usize) -> Option<String>, named: impl Fn(&str) -> Option<usize>) -> Result<String, String> {
    let chars: Vec<char> = repl.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;

        if c == '\\' {
            if i >= chars.len() {
                return Err("java.lang.IllegalArgumentException: character to be escaped is missing".to_string());
            }

            out.push(chars[i]);
            i += 1;
        } else if c == '$' {
            if i >= chars.len() {
                return Err("java.lang.IllegalArgumentException: Illegal group reference: group index is missing".to_string());
            }

            let n = chars[i];

            if n == '{' {
                i += 1;
                let start = i;
                while i < chars.len() && chars[i] != '}' {
                    i += 1;
                }

                if i >= chars.len() {
                    return Err("java.lang.IllegalArgumentException: missing closing brace in group name".to_string());
                }

                let name: String = chars[start..i].iter().collect();
                i += 1;

                match named(&name) {
                    Some(idx) => {
                        if let Some(v) = group(idx) {
                            out.push_str(&v);
                        }
                    }
                    None => return Err(format!("java.lang.IllegalArgumentException: No group with name <{}>", name)),
                }
            } else if n.is_ascii_digit() {
                let mut ref_num = n as usize - '0' as usize;
                i += 1;

                while i < chars.len() && chars[i].is_ascii_digit() {
                    let new_ref = ref_num * 10 + (chars[i] as usize - '0' as usize);
                    if new_ref > group_count {
                        break;
                    }

                    ref_num = new_ref;
                    i += 1;
                }

                if ref_num > group_count {
                    return Err(format!("java.lang.IndexOutOfBoundsException: No group {}", ref_num));
                }

                if let Some(v) = group(ref_num) {
                    out.push_str(&v);
                }
            } else {
                return Err("java.lang.IllegalArgumentException: Illegal group reference".to_string());
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

pub fn capture_index_of(re: &regex::Regex, name: &str) -> Option<usize> {
    re.capture_names().position(|n| n == Some(name))
}

pub fn regex_replace_java(re: &regex::Regex, text: &str, repl: &str, first_only: bool) -> Result<String, String> {
    let mut result = String::new();
    let mut last = 0;
    for caps in re.captures_iter(text) {
        let m = caps.get(0).unwrap();
        result.push_str(&text[last..m.start()]);
        let expanded = expand_java_replacement(repl, caps.len() - 1, |idx| caps.get(idx).map(|g| g.as_str().to_string()), |name| capture_index_of(re, name))?;
        result.push_str(&expanded);
        last = m.end();

        if first_only {
            break;
        }
    }

    result.push_str(&text[last..]);

    Ok(result)
}

pub fn java_pattern_quote(s: &str) -> String {
    if !s.contains("\\E") {
        return format!("\\Q{}\\E", s);
    }

    let mut out = String::from("\\Q");
    let mut rest = s;

    while let Some(idx) = rest.find("\\E") {
        out.push_str(&rest[..idx]);
        out.push_str("\\E\\\\E\\Q");
        rest = &rest[idx + 2..];
    }

    out.push_str(rest);
    out.push_str("\\E");

    out
}

pub fn java_quote_replacement(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c == '\\' || c == '$' {
            out.push('\\');
        }

        out.push(c);
    }

    out
}

pub fn object_hash(vm: &Vm, id: u32) -> u32 {
    object_hash_heap(&vm.heap, id)
}

pub fn object_hash_heap(heap: &Heap, id: u32) -> u32 {
    object_hash_depth(heap, id, 0)
}

fn wrapper_class_ids() -> &'static [u32; 7] {
    static IDS: std::sync::OnceLock<[u32; 7]> = std::sync::OnceLock::new();
    IDS.get_or_init(|| [
        crate::vm::intern_class_id("Ljava/lang/String;"),
        crate::vm::intern_class_id("Ljava/lang/Integer;"),
        crate::vm::intern_class_id("Ljava/lang/Character;"),
        crate::vm::intern_class_id("Ljava/lang/Short;"),
        crate::vm::intern_class_id("Ljava/lang/Byte;"),
        crate::vm::intern_class_id("Ljava/lang/Long;"),
        crate::vm::intern_class_id("Ljava/lang/Boolean;"),
    ])
}

fn object_hash_depth(heap: &Heap, id: u32, depth: usize) -> u32 {
    crate::vm::diag_inc(crate::vm::DIAG_OBJECT_HASH, 1);
    if depth == 0 {
        crate::vm::diag_inc(crate::vm::DIAG_OBJECT_HASH_TOP, 1);
    }
    if id == 0 || depth > 8 {
        return 0;
    }

    if let Some(hash) = heap.string_hash_cached(id) {
        return hash as u32;
    }

    if let Some(s) = heap.get_string(id) {
        return java_string_hash(s) as u32;
    }

    match heap.get(id) {
        Some(DalvikObject::Class(s)) => {
            let clean = clean_class_name(s).replace('.', "/");
            java_string_hash(&clean) as u32
        }

        Some(DalvikObject::String(s)) => {
            java_string_hash(s) as u32
        }

        Some(DalvikObject::Array { data, .. }) => match data {
            ArrayData::Byte(b) => b.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x as i32)) as u32,
            ArrayData::Char(c) => c.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x as i32)) as u32,
            ArrayData::Short(s) => s.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x as i32)) as u32,
            ArrayData::Int(i) => i.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x)) as u32,
            ArrayData::Long(l) => l.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add((x ^ (x >> 32)) as i32)) as u32,
            ArrayData::Float(f) => f.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x.to_bits() as i32)) as u32,
            ArrayData::Double(d) => d.iter().fold(0i32, |acc, &x| {
                let bits = x.to_bits();
                acc.wrapping_mul(31).wrapping_add((bits ^ (bits >> 32)) as i32)
            }) as u32,
            ArrayData::Boolean(b) => b.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(if x != 0 { 1231 } else { 1237 })) as u32,

            ArrayData::Object(o) => {
                if depth == 0 {
                    let mut h = 1i32;
                    for &elem in o.iter().take(64) {
                        let eh = if elem != 0 {
                            object_hash_depth(heap, elem, 1) as i32
                        } else {
                            0
                        };

                        h = h.wrapping_mul(31).wrapping_add(eh);
                    }

                    h = h.wrapping_mul(31).wrapping_add(o.len() as i32);

                    h as u32
                } else {
                    let type_fold = match heap.get(id) {
                        Some(DalvikObject::Array { element_type, .. }) => java_string_hash(element_type),
                        _ => 0,
                    };

                    type_fold.wrapping_mul(31).wrapping_add(o.len() as i32) as u32
                }
            }
        },

        Some(DalvikObject::Instance { class_name, fields }) => {
            if let Some(coll) = fields.coll.as_deref() {
                if coll.cached_hash_version.get() == coll.version {
                    crate::vm::diag_inc(crate::vm::DIAG_HASH_CACHE_HIT, 1);
                    return coll.cached_hash_value.get();
                }

                crate::vm::diag_inc(crate::vm::DIAG_HASH_CACHE_MISS, 1);
                crate::vm::diag_inc(match coll.kind { CollKind::List => crate::vm::DIAG_HASH_MISS_LIST, CollKind::Set => crate::vm::DIAG_HASH_MISS_SET, CollKind::Map => crate::vm::DIAG_HASH_MISS_MAP }, 1);
                crate::vm::diag_inc(crate::vm::DIAG_HASH_MISS_ELEMS, coll.len() as u64);

                let hash = match coll.kind {
                    CollKind::List => list_hash(heap, coll, depth),
                    CollKind::Set => {
                        if coll.hashes_synced(coll.elems.len()) {
                            coll.entry_hashes.iter().fold(0i32, |h, &e| h.wrapping_add(e as i32))
                        } else {
                            coll.elems.iter().fold(0i32, |h, &e| h.wrapping_add(object_hash_depth(heap, e, depth + 1) as i32))
                        }
                    }
                    CollKind::Map => {
                        if coll.hashes_synced(coll.keys.len()) {
                            coll.entry_hashes.iter().zip(coll.vals.iter()).fold(0i32, |h, (&k, &v)| h.wrapping_add((k ^ object_hash_depth(heap, v, depth + 1)) as i32))
                        } else {
                            coll.keys.iter().zip(coll.vals.iter()).fold(0i32, |h, (&k, &v)| h.wrapping_add((object_hash_depth(heap, k, depth + 1) ^ object_hash_depth(heap, v, depth + 1)) as i32))
                        }
                    }
                } as u32;

                coll.cached_hash_version.set(coll.version);
                coll.cached_hash_value.set(hash);
                return hash;
            }

            let layout = fields.layout;
            let value = fields.slot_value(layout.and_then(|l| l.value_slot), crate::vm::FIELD_VALUE);
            let cid = heap.class_id(id);
            let ids = wrapper_class_ids();

            if cid == ids[0] {
                if let Some(vid) = value {
                    return object_hash_depth(heap, vid, depth + 1);
                }
            } else if cid == ids[1] || cid == ids[2] || cid == ids[3] || cid == ids[4] {
                if let Some(v) = value {
                    return v;
                }
            } else if cid == ids[5] {
                if let Some(low) = value {
                    let high = fields.slot_value(layout.and_then(|l| l.value_high_slot), crate::vm::FIELD_VALUE_HIGH).unwrap_or(0);
                    return low ^ high;
                }
            } else if cid == ids[6] {
                if let Some(v) = value {
                    return if v != 0 { 1231 } else { 1237 };
                }
            }

            if let Some(vid) = value {
                if vid != 0 && vid != id {
                    return object_hash_depth(heap, vid, depth + 1);
                }
            }

            if let Some(nid) = fields.slot_value(layout.and_then(|l| l.name_slot), crate::vm::FIELD_NAME) {
                if let Some(s) = heap.get_string(nid) {
                    return s.encode_utf16().fold(0i32, |acc, unit| acc.wrapping_mul(31).wrapping_add(if unit < 128 { (unit as u8).to_ascii_lowercase() as i32 } else { unit as i32 })) as u32;
                }
            }

            let clean = clean_class_name(class_name);

            if let Some(layout) = fields.sorted_layout() {
                let mut h = if depth == 0 { 1i32 } else { java_string_hash(clean) };
                for (name, slot, name_hash) in &layout.sorted_slots {
                    let v = fields.declared.get(*slot as usize).copied().unwrap_or(0);
                    if v == 0 || matches!(name.as_ref(), "a" | "hash" | "hashCode" | "cachedHashCode") {
                        continue;
                    }

                    h = h.wrapping_mul(31).wrapping_add(*name_hash);
                    h = h.wrapping_mul(31).wrapping_add(field_value_hash(heap, v, depth) as i32);
                }

                return h as u32;
            }

            let (mut entries, entries_sorted) = fields.named_entry_refs_sorted();
            entries.retain(|(k, v)| !matches!(k.as_ref(), "a" | "hash" | "hashCode" | "cachedHashCode") && *v != 0);

            if !entries_sorted {
                entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            }

            let mut h = if depth == 0 {
                1i32
            } else {
                java_string_hash(clean)
            };

            for (k, v) in &entries {
                let key_hash = java_string_hash(k);
                h = h.wrapping_mul(31).wrapping_add(key_hash);
                h = h.wrapping_mul(31).wrapping_add(field_value_hash(heap, *v, depth) as i32);
            }

            h as u32
        }

        _ => id,
    }
}

fn field_value_hash(heap: &Heap, v: u32, depth: usize) -> u32 {
    if v == 0 {
        return 0;
    }

    if let Some(hash) = heap.string_hash_cached(v) {
        return hash as u32;
    }

    if let Some(s) = heap.get_string(v) {
        return java_string_hash(s) as u32;
    }

    match heap.get(v) {
        Some(DalvikObject::Array { data, .. }) => {
            if depth == 0 {
                if let ArrayData::Object(o) = data {
                    let mut h = 1i32;
                    for &elem in o.iter().take(64) {
                        let eh = if elem != 0 {
                            object_hash_depth(heap, elem, 1) as i32
                        } else {
                            0
                        };

                        h = h.wrapping_mul(31).wrapping_add(eh);
                    }

                    h = h.wrapping_mul(31).wrapping_add(o.len() as i32);

                    return h as u32;
                }
            }

            object_hash_depth(heap, v, depth + 1)
        }

        Some(DalvikObject::Instance { .. }) => {
            if depth == 0 {
                object_hash_depth(heap, v, 1)
            } else {
                0
            }
        }

        Some(DalvikObject::Class(s)) => {
            let clean = clean_class_name(s).replace('.', "/");
            java_string_hash(&clean) as u32
        }

        _ => v,
    }
}
