use super::*;
#[derive(Debug, Clone)]
pub struct UnimplementedNativeInfo {
    pub class_name: String,
    pub method_name: String,
    pub signature: String,
    pub count: usize,
}
#[derive(Clone)]
pub enum ResolvedMethodTarget {
    Dex {
        dex: Arc<DexFile>,
        code: Arc<CodeItem>,
        proto: Arc<ProtoId>,
    },
    Native(&'static str),
    NotFound,
}
impl std::fmt::Debug for ResolvedMethodTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolvedMethodTarget::Dex { .. } => write!(f, "Dex"),
            ResolvedMethodTarget::Native(s) => write!(f, "Native({})", s),
            ResolvedMethodTarget::NotFound => write!(f, "NotFound"),
        }
    }
}
#[derive(Clone, Copy)]
pub struct BakedPre(pub(crate) *const crate::opcode::PredecodedCode);

// SAFETY: BakedPre points into PredecodedCode owned by an Arc<CodeItem> held
// alongside it in every target that carries one. The pointee is immutable
// except for atomic cache cells, and execution is serialized by the GIL.
unsafe impl Send for BakedPre {}
// SAFETY: same invariant as Send above; shared access only reads immutable data and atomic cache cells.
unsafe impl Sync for BakedPre {}

#[derive(Clone, Copy)]
pub struct CalleeLayout {
    pub(crate) reg_count: u32,
    pub(crate) ins_count: u32,
    pub(crate) start_reg: u32,
    pub(crate) alloc_count: u32,
}

impl CalleeLayout {
    pub fn compute(code: &CodeItem, pre: &crate::opcode::PredecodedCode) -> Self {
        let reg_count = code.registers_size as u32;
        let ins_count = code.ins_size as u32;
        Self {
            reg_count,
            ins_count,
            start_reg: reg_count.saturating_sub(ins_count),
            alloc_count: reg_count.max(pre.max_reg + 2),
        }
    }
}

pub struct DexTarget {
    pub(crate) dex: Arc<DexFile>,
    pub(crate) code: Arc<CodeItem>,
    pub(crate) proto: Arc<ProtoId>,
    pub(crate) pre: BakedPre,
    pub(crate) tiny: crate::opcode::TinyPlan,
    pub(crate) layout: CalleeLayout,
}

#[derive(Clone, Copy)]
pub enum InlineTarget {
    Dex(&'static DexTarget),
    Native(&'static NativeTarget),
}

const _: () = assert!(std::mem::size_of::<InlineTarget>() == 16);

pub const TARGET_DEX: u8 = 0;

pub const TARGET_NATIVE: u8 = 1;

impl InlineTarget {
    #[inline(always)]
    pub fn kind_payload(self) -> (u8, usize) {
        match self {
            InlineTarget::Dex(t) => (TARGET_DEX, t as *const DexTarget as usize),
            // NativeTarget is 8-aligned, so the low payload bits
            // carry the hit proof: exact body, receiver exact and
            // unproven. A hit reads them without loading proof.
            InlineTarget::Native(b) => (TARGET_NATIVE, b as *const NativeTarget as usize
                | if b.exact_body() { 1 } else { 0 }
                | if b.receiver_exact() { 2 } else { 0 }
                | if b.expected_args() == u32::MAX { 4 } else { 0 }),
        }
    }
}

// One resolved native target: canonical declaring identity, the
// one registered body for that identity, and the validation proof
// established at resolution. Invocation performs no registry
// lookup and no route discovery; it checks the proof, builds a
// NativeCall, and runs body.
pub struct NativeTarget {
    pub(crate) body: crate::native::NativeBodyFn,
    pub(crate) identity: &'static crate::native::NativeIdentity<'static>,
    // Resolution-time dispatch proof packed in one word so a hit
    // loads it once: expected arg count in the low half (0xffff
    // when the reference did not prevalidate, and such calls always
    // take full validation with its exact errors), then exact-body,
    // receiver-exact and allow-short-args bits. The identity
    // generation is the resolving Vm cache_tag (unique per Vm,
    // advanced by add_dex), so a proof is never reused under a
    // different dex set.
    pub(crate) proof: u32,
    // Polymorphic sites pin the receiver class id proven at
    // resolution; the callsite guard already matches that id. Zero
    // means unpinned (static or invokespecial), where receiver_ok
    // caches the last class id that passed the receiver check.
    pub(crate) receiver_class_id: u32,
    pub(crate) receiver_ok: std::sync::atomic::AtomicU64,
}

pub const PROOF_UNPROVEN: u32 = 0xffff;
pub const PROOF_EXACT_BODY: u32 = 1 << 16;
pub const PROOF_RECEIVER_EXACT: u32 = 1 << 17;
pub const PROOF_ALLOW_SHORT_ARGS: u32 = 1 << 18;

impl NativeTarget {
    #[inline(always)]
    pub fn expected_args(&self) -> u32 {
        let expected = self.proof & 0xffff;
        if expected == PROOF_UNPROVEN { u32::MAX } else { expected }
    }

    #[inline(always)]
    pub fn exact_body(&self) -> bool {
        self.proof & PROOF_EXACT_BODY != 0
    }

    #[inline(always)]
    pub fn receiver_exact(&self) -> bool {
        self.proof & PROOF_RECEIVER_EXACT != 0
    }

    #[inline(always)]
    pub fn allow_short_args(&self) -> bool {
        self.proof & PROOF_ALLOW_SHORT_ARGS != 0
    }
}

impl std::ops::Deref for NativeTarget {
    type Target = crate::native::NativeIdentity<'static>;

    #[inline(always)]
    fn deref(&self) -> &crate::native::NativeIdentity<'static> {
        self.identity
    }
}

impl std::fmt::Debug for InlineTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InlineTarget::Dex(_)  => write!(f, "Dex"),
            InlineTarget::Native(target) => write!(f, "Native({})", target.class),
        }
    }
}

#[derive(Clone)]
pub struct CallbackDexTarget {
    pub dex: Arc<DexFile>,
    pub code: Arc<CodeItem>,
    pub proto: Arc<ProtoId>,
    pub param_slots: u16,
    pub class_name: &'static str,
    pub pre: BakedPre,
    pub tiny: crate::opcode::TinyPlan,
    pub layout: CalleeLayout,
}

#[derive(Clone)]
pub enum CallbackTarget {
    Native(&'static NativeTarget),
    Dex(&'static CallbackDexTarget),
}

#[derive(Clone)]
pub struct CallbackEntry {
    pub(crate) class_id: u32,
    pub(crate) method: &'static str,
    pub(crate) signature: Option<&'static str>,
    pub(crate) target: &'static CallbackTarget,
}

// Real overloads for native methods whose handlers read fixed arg
// slots and trust receiver fields (file and socket handles, thread
// and process state, reflection targets). A forged method reference
// can otherwise call an instance native through invoke-static with
// the receiver smuggled in as a fake first parameter, or a static
// native through invoke-virtual with the receiver shifting every
// argument, and the handler cannot tell. The sensitive-method list
// in native dispatch covers env, exit, socket and URL entry points;
// this table covers the remaining resource and reflection surface.
// Entries are exact declaring class plus method, with the real
// static-ness and every real overload signature, so a legit guest
// reference always matches and only a forged one is rejected.
// Methods absent from the table keep the previous behaviour.
pub fn native_method_overloads(clean_class: &str, method_name: &str) -> Option<(bool, &'static [&'static str])> {
    let entry = match (clean_class, method_name) {
        ("java/lang/Object", "getClass") => (false, &["()Ljava/lang/Class;"][..]),
        ("java/lang/Object", METHOD_EQUALS) => (false, &["(Ljava/lang/Object;)Z"][..]),
        ("java/lang/Object", METHOD_HASH_CODE) => (false, &["()I"][..]),
        ("java/lang/Object", METHOD_TO_STRING) => (false, &["()Ljava/lang/String;"][..]),
        ("java/lang/Object", "wait") => (false, &["()V", "(J)V", "(JI)V"][..]),
        ("java/lang/Object", "notify") | ("java/lang/Object", "notifyAll") => (false, &["()V"][..]),

        ("java/lang/String", "length") => (false, &["()I"][..]),
        ("java/lang/String", "charAt") => (false, &["(I)C"][..]),
        ("java/lang/String", "substring") => (false, &["(I)Ljava/lang/String;", "(II)Ljava/lang/String;"][..]),
        ("java/lang/String", METHOD_IS_EMPTY) => (false, &["()Z"][..]),
        ("java/lang/String", METHOD_EQUALS) => (false, &["(Ljava/lang/Object;)Z"][..]),
        ("java/lang/String", METHOD_VALUE_OF) => (true, &["(Z)Ljava/lang/String;", "(C)Ljava/lang/String;", "(I)Ljava/lang/String;", "(J)Ljava/lang/String;", "(F)Ljava/lang/String;", "(D)Ljava/lang/String;", "([C)Ljava/lang/String;", "([CII)Ljava/lang/String;", "(Ljava/lang/Object;)Ljava/lang/String;"][..]),

        ("java/lang/Integer", "parseInt") => (true, &["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"][..]),
        ("java/lang/Integer", METHOD_VALUE_OF) => (true, &["(I)Ljava/lang/Integer;", "(Ljava/lang/String;)Ljava/lang/Integer;", "(Ljava/lang/String;I)Ljava/lang/Integer;"][..]),
        ("java/lang/Long", "parseLong") => (true, &["(Ljava/lang/String;)J", "(Ljava/lang/String;I)J"][..]),
        ("java/lang/Long", METHOD_VALUE_OF) => (true, &["(J)Ljava/lang/Long;", "(Ljava/lang/String;)Ljava/lang/Long;", "(Ljava/lang/String;I)Ljava/lang/Long;"][..]),

        ("java/lang/Math", "max") | ("java/lang/Math", "min") => (true, &["(II)I", "(JJ)J", "(FF)F", "(DD)D"][..]),
        ("java/lang/Math", "abs") => (true, &["(I)I", "(J)J", "(F)F", "(D)D"][..]),

        ("java/lang/System", "arraycopy") => (true, &["(Ljava/lang/Object;ILjava/lang/Object;II)V"][..]),

        ("java/lang/Throwable", "addSuppressed") => (false, &["(Ljava/lang/Throwable;)V"][..]),
        ("java/lang/Throwable", "getSuppressed") => (false, &["()[Ljava/lang/Throwable;"][..]),
        ("java/lang/Throwable", "getMessage") | ("java/lang/Throwable", "getLocalizedMessage") => (false, &["()Ljava/lang/String;"][..]),
        ("java/lang/Throwable", "getCause") => (false, &["()Ljava/lang/Throwable;"][..]),
        ("java/lang/Throwable", "initCause") => (false, &["(Ljava/lang/Throwable;)Ljava/lang/Throwable;"][..]),

        ("java/lang/System", "console") => (true, &["()Ljava/io/Console;"][..]),
        ("java/io/Console", "encoding") => (true, &["()Ljava/lang/String;"][..]),
        ("java/io/Console", "charset") => (false, &["()Ljava/nio/charset/Charset;"][..]),
        ("java/io/Console", "isTerminal") => (false, &["()Z"][..]),
        ("java/io/Console", "writer") => (false, &["()Ljava/io/PrintWriter;"][..]),
        ("java/io/Console", "reader") => (false, &["()Ljava/io/Reader;"][..]),
        ("java/io/Console", "format") | ("java/io/Console", "printf") => (false, &["(Ljava/lang/String;[Ljava/lang/Object;)Ljava/io/Console;"][..]),
        ("java/io/Console", "readLine") => (false, &["()Ljava/lang/String;", "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;"][..]),
        ("java/io/Console", "readPassword") => (false, &["()[C", "(Ljava/lang/String;[Ljava/lang/Object;)[C"][..]),
        ("java/io/Console", "flush") => (false, &["()V"][..]),

        ("java/util/Arrays", METHOD_EQUALS) => (true, &["([Z[Z)Z", "([B[B)Z", "([C[C)Z", "([S[S)Z", "([I[I)Z", "([J[J)Z", "([F[F)Z", "([D[D)Z", "([Ljava/lang/Object;[Ljava/lang/Object;)Z"][..]),

        ("java/io/File", "delete") | ("java/io/File", "exists") | ("java/io/File", "mkdir") | ("java/io/File", "mkdirs") | ("java/io/File", "createNewFile") => (false, &["()Z"][..]),
        ("java/io/File", "renameTo") => (false, &["(Ljava/io/File;)Z"][..]),
        ("java/io/File", "length") | ("java/io/File", "lastModified") => (false, &["()J"][..]),
        ("java/io/File", "listFiles") => (false, &["()[Ljava/io/File;", "(Ljava/io/FilenameFilter;)[Ljava/io/File;", "(Ljava/io/FileFilter;)[Ljava/io/File;"][..]),

        ("java/io/FileInputStream", "read") => (false, &["()I", "([B)I", "([BII)I"][..]),
        ("java/io/FileInputStream", METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/io/FileInputStream", "available") => (false, &["()I"][..]),
        ("java/io/FileInputStream", "skip") => (false, &["(J)J"][..]),

        ("java/io/FileOutputStream", "write") => (false, &["(I)V", "([B)V", "([BII)V"][..]),
        ("java/io/FileOutputStream", METHOD_CLOSE) | ("java/io/FileOutputStream", "flush") => (false, &["()V"][..]),

        ("java/io/RandomAccessFile", "read") => (false, &["()I", "([B)I", "([BII)I"][..]),
        ("java/io/RandomAccessFile", "write") => (false, &["(I)V", "([B)V", "([BII)V"][..]),
        ("java/io/RandomAccessFile", METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/io/RandomAccessFile", "seek") => (false, &["(J)V"][..]),
        ("java/io/RandomAccessFile", "length") | ("java/io/RandomAccessFile", "getFilePointer") => (false, &["()J"][..]),

        ("java/io/ObjectInputStream", "readObject") => (false, &["()Ljava/lang/Object;"][..]),
        ("java/io/ObjectInputStream", METHOD_CLOSE) => (false, &["()V"][..]),

        ("java/util/zip/ZipFile", METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/util/zip/ZipFile", "entries") => (false, &["()Ljava/util/Enumeration;"][..]),
        ("java/util/zip/ZipFile", "getEntry") => (false, &["(Ljava/lang/String;)Ljava/util/zip/ZipEntry;"][..]),
        ("java/util/zip/ZipFile", "getInputStream") => (false, &["(Ljava/util/zip/ZipEntry;)Ljava/io/InputStream;"][..]),

        ("java/nio/file/Files", "readAllBytes") => (true, &["(Ljava/nio/file/Path;)[B"][..]),
        ("java/nio/file/Files", "write") => (true, &["(Ljava/nio/file/Path;[B[Ljava/nio/file/OpenOption;)Ljava/nio/file/Path;", "(Ljava/nio/file/Path;Ljava/lang/Iterable;[Ljava/nio/file/OpenOption;)Ljava/nio/file/Path;", "(Ljava/nio/file/Path;Ljava/lang/Iterable;Ljava/nio/charset/Charset;[Ljava/nio/file/OpenOption;)Ljava/nio/file/Path;"][..]),
        ("java/nio/file/Files", "delete") => (true, &["(Ljava/nio/file/Path;)V"][..]),
        ("java/nio/file/Files", "exists") => (true, &["(Ljava/nio/file/Path;[Ljava/nio/file/LinkOption;)Z"][..]),

        ("java/lang/Thread", "start") | ("java/lang/Thread", "interrupt") => (false, &["()V"][..]),
        ("java/lang/Thread", "join") => (false, &["()V", "(J)V", "(JI)V"][..]),
        ("java/lang/Thread", "isAlive") => (false, &["()Z"][..]),

        ("java/lang/Process", "destroy") => (false, &["()V"][..]),
        ("java/lang/Process", "waitFor") | ("java/lang/Process", "exitValue") => (false, &["()I"][..]),
        ("java/lang/Process", "getInputStream") | ("java/lang/Process", "getErrorStream") => (false, &["()Ljava/io/InputStream;"][..]),
        ("java/lang/Process", "getOutputStream") => (false, &["()Ljava/io/OutputStream;"][..]),

        ("java/lang/Runtime", "getRuntime") => (true, &["()Ljava/lang/Runtime;"][..]),
        ("java/lang/Runtime", "exec") => (false, &["(Ljava/lang/String;)Ljava/lang/Process;", "([Ljava/lang/String;)Ljava/lang/Process;", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/lang/Process;", "(Ljava/lang/String;[Ljava/lang/String;Ljava/io/File;)Ljava/lang/Process;", "([Ljava/lang/String;[Ljava/lang/String;)Ljava/lang/Process;", "([Ljava/lang/String;[Ljava/lang/String;Ljava/io/File;)Ljava/lang/Process;"][..]),
        ("java/lang/Runtime", "load") | ("java/lang/Runtime", "loadLibrary") => (false, &["(Ljava/lang/String;)V"][..]),

        ("java/lang/ProcessBuilder", "start") => (false, &["()Ljava/lang/Process;"][..]),

        ("java/lang/ClassLoader", "loadClass") => (false, &["(Ljava/lang/String;)Ljava/lang/Class;", "(Ljava/lang/String;Z)Ljava/lang/Class;"][..]),

        ("java/lang/Class", "isRecord") | ("java/lang/Class", "isEnum") | ("java/lang/Class", "isInterface") | ("java/lang/Class", "isAnnotation") | ("java/lang/Class", "isSynthetic") | ("java/lang/Class", "isAnonymousClass") | ("java/lang/Class", "isLocalClass") | ("java/lang/Class", "isMemberClass") | ("java/lang/Class", "isHidden") | ("java/lang/Class", "isSealed") => (false, &["()Z"][..]),
        ("java/lang/Class", "getRecordComponents") => (false, &["()[Ljava/lang/reflect/RecordComponent;"][..]),
        ("java/lang/ThreadLocal", "get") | ("java/lang/InheritableThreadLocal", "get") => (false, &["()Ljava/lang/Object;"][..]),
        ("java/lang/ThreadLocal", "set") | ("java/lang/InheritableThreadLocal", "set") => (false, &["(Ljava/lang/Object;)V"][..]),
        ("java/lang/ThreadLocal", "remove") | ("java/lang/InheritableThreadLocal", "remove") => (false, &["()V"][..]),
        ("java/lang/ThreadLocal", "withInitial") => (true, &["(Ljava/util/function/Supplier;)Ljava/lang/ThreadLocal;"][..]),
        ("java/lang/reflect/RecordComponent", "getName") => (false, &["()Ljava/lang/String;"][..]),
        ("java/lang/reflect/RecordComponent", "getType") => (false, &["()Ljava/lang/Class;"][..]),
        ("java/lang/reflect/RecordComponent", "getGenericType") => (false, &["()Ljava/lang/reflect/Type;"][..]),
        ("java/lang/reflect/RecordComponent", "getAccessor") => (false, &["()Ljava/lang/reflect/Method;"][..]),
        ("java/lang/reflect/RecordComponent", "getDeclaringRecord") => (false, &["()Ljava/lang/Class;"][..]),
        ("sun/misc/Unsafe", "allocateInstance") => (false, &["(Ljava/lang/Class;)Ljava/lang/Object;"][..]),
        ("sun/misc/Unsafe", "getUnsafe") => (true, &["()Lsun/misc/Unsafe;"][..]),
        ("sun/misc/Unsafe", "objectFieldOffset") => (false, &["(Ljava/lang/reflect/Field;)J"][..]),
        ("sun/misc/Unsafe", "staticFieldOffset") => (false, &["(Ljava/lang/reflect/Field;)J"][..]),
        ("sun/misc/Unsafe", "staticFieldBase") => (false, &["(Ljava/lang/reflect/Field;)Ljava/lang/Object;"][..]),
        ("sun/misc/Unsafe", "arrayBaseOffset") | ("sun/misc/Unsafe", "arrayIndexScale") => (false, &["(Ljava/lang/Class;)I"][..]),
        ("sun/misc/Unsafe", "addressSize") | ("sun/misc/Unsafe", "pageSize") => (false, &["()I"][..]),
        ("sun/misc/Unsafe", "loadFence") | ("sun/misc/Unsafe", "storeFence") | ("sun/misc/Unsafe", "fullFence") => (false, &["()V"][..]),
        ("sun/misc/Unsafe", "getObject") => (false, &["(Ljava/lang/Object;J)Ljava/lang/Object;"][..]),
        ("sun/misc/Unsafe", "putObject") => (false, &["(Ljava/lang/Object;JLjava/lang/Object;)V"][..]),
        ("sun/misc/Unsafe", "getObjectVolatile") => (false, &["(Ljava/lang/Object;J)Ljava/lang/Object;"][..]),
        ("sun/misc/Unsafe", "putObjectVolatile") => (false, &["(Ljava/lang/Object;JLjava/lang/Object;)V"][..]),
        ("sun/misc/Unsafe", "putOrderedObject") => (false, &["(Ljava/lang/Object;JLjava/lang/Object;)V"][..]),
        ("sun/misc/Unsafe", "getInt") => (false, &["(Ljava/lang/Object;J)I"][..]),
        ("sun/misc/Unsafe", "putInt") => (false, &["(Ljava/lang/Object;JI)V"][..]),
        ("sun/misc/Unsafe", "getIntVolatile") => (false, &["(Ljava/lang/Object;J)I"][..]),
        ("sun/misc/Unsafe", "putIntVolatile") => (false, &["(Ljava/lang/Object;JI)V"][..]),
        ("sun/misc/Unsafe", "putOrderedInt") => (false, &["(Ljava/lang/Object;JI)V"][..]),
        ("sun/misc/Unsafe", "getLong") => (false, &["(Ljava/lang/Object;J)J"][..]),
        ("sun/misc/Unsafe", "putLong") => (false, &["(Ljava/lang/Object;JJ)V"][..]),
        ("sun/misc/Unsafe", "getLongVolatile") => (false, &["(Ljava/lang/Object;J)J"][..]),
        ("sun/misc/Unsafe", "putLongVolatile") => (false, &["(Ljava/lang/Object;JJ)V"][..]),
        ("sun/misc/Unsafe", "putOrderedLong") => (false, &["(Ljava/lang/Object;JJ)V"][..]),
        ("sun/misc/Unsafe", "getBoolean") => (false, &["(Ljava/lang/Object;J)Z"][..]),
        ("sun/misc/Unsafe", "putBoolean") => (false, &["(Ljava/lang/Object;JZ)V"][..]),
        ("sun/misc/Unsafe", "getBooleanVolatile") => (false, &["(Ljava/lang/Object;J)Z"][..]),
        ("sun/misc/Unsafe", "putBooleanVolatile") => (false, &["(Ljava/lang/Object;JZ)V"][..]),
        ("sun/misc/Unsafe", "putOrderedBoolean") => (false, &["(Ljava/lang/Object;JZ)V"][..]),
        ("sun/misc/Unsafe", "getByte") => (false, &["(Ljava/lang/Object;J)B"][..]),
        ("sun/misc/Unsafe", "putByte") => (false, &["(Ljava/lang/Object;JB)V"][..]),
        ("sun/misc/Unsafe", "getByteVolatile") => (false, &["(Ljava/lang/Object;J)B"][..]),
        ("sun/misc/Unsafe", "putByteVolatile") => (false, &["(Ljava/lang/Object;JB)V"][..]),
        ("sun/misc/Unsafe", "putOrderedByte") => (false, &["(Ljava/lang/Object;JB)V"][..]),
        ("sun/misc/Unsafe", "getShort") => (false, &["(Ljava/lang/Object;J)S"][..]),
        ("sun/misc/Unsafe", "putShort") => (false, &["(Ljava/lang/Object;JS)V"][..]),
        ("sun/misc/Unsafe", "getShortVolatile") => (false, &["(Ljava/lang/Object;J)S"][..]),
        ("sun/misc/Unsafe", "putShortVolatile") => (false, &["(Ljava/lang/Object;JS)V"][..]),
        ("sun/misc/Unsafe", "putOrderedShort") => (false, &["(Ljava/lang/Object;JS)V"][..]),
        ("sun/misc/Unsafe", "getChar") => (false, &["(Ljava/lang/Object;J)C"][..]),
        ("sun/misc/Unsafe", "putChar") => (false, &["(Ljava/lang/Object;JC)V"][..]),
        ("sun/misc/Unsafe", "getCharVolatile") => (false, &["(Ljava/lang/Object;J)C"][..]),
        ("sun/misc/Unsafe", "putCharVolatile") => (false, &["(Ljava/lang/Object;JC)V"][..]),
        ("sun/misc/Unsafe", "putOrderedChar") => (false, &["(Ljava/lang/Object;JC)V"][..]),
        ("sun/misc/Unsafe", "getFloat") => (false, &["(Ljava/lang/Object;J)F"][..]),
        ("sun/misc/Unsafe", "putFloat") => (false, &["(Ljava/lang/Object;JF)V"][..]),
        ("sun/misc/Unsafe", "getFloatVolatile") => (false, &["(Ljava/lang/Object;J)F"][..]),
        ("sun/misc/Unsafe", "putFloatVolatile") => (false, &["(Ljava/lang/Object;JF)V"][..]),
        ("sun/misc/Unsafe", "putOrderedFloat") => (false, &["(Ljava/lang/Object;JF)V"][..]),
        ("sun/misc/Unsafe", "getDouble") => (false, &["(Ljava/lang/Object;J)D"][..]),
        ("sun/misc/Unsafe", "putDouble") => (false, &["(Ljava/lang/Object;JD)V"][..]),
        ("sun/misc/Unsafe", "getDoubleVolatile") => (false, &["(Ljava/lang/Object;J)D"][..]),
        ("sun/misc/Unsafe", "putDoubleVolatile") => (false, &["(Ljava/lang/Object;JD)V"][..]),
        ("sun/misc/Unsafe", "putOrderedDouble") => (false, &["(Ljava/lang/Object;JD)V"][..]),
        ("sun/misc/Unsafe", "compareAndSwapObject") => (false, &["(Ljava/lang/Object;JLjava/lang/Object;Ljava/lang/Object;)Z"][..]),
        ("sun/misc/Unsafe", "compareAndExchangeObject") => (false, &["(Ljava/lang/Object;JLjava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"][..]),
        ("sun/misc/Unsafe", "getAndSetObject") => (false, &["(Ljava/lang/Object;JLjava/lang/Object;)Ljava/lang/Object;"][..]),
        ("sun/misc/Unsafe", "compareAndSwapInt") => (false, &["(Ljava/lang/Object;JII)Z"][..]),
        ("sun/misc/Unsafe", "compareAndExchangeInt") => (false, &["(Ljava/lang/Object;JII)I"][..]),
        ("sun/misc/Unsafe", "getAndSetInt") => (false, &["(Ljava/lang/Object;JI)I"][..]),
        ("sun/misc/Unsafe", "compareAndSwapLong") => (false, &["(Ljava/lang/Object;JJJ)Z"][..]),
        ("sun/misc/Unsafe", "compareAndExchangeLong") => (false, &["(Ljava/lang/Object;JJJ)J"][..]),
        ("sun/misc/Unsafe", "getAndSetLong") => (false, &["(Ljava/lang/Object;JJ)J"][..]),
        ("sun/misc/Unsafe", "getAndAddInt") => (false, &["(Ljava/lang/Object;JI)I"][..]),
        ("sun/misc/Unsafe", "getAndAddLong") => (false, &["(Ljava/lang/Object;JJ)J"][..]),
        ("java/lang/Class", "getGenericSuperclass") => (false, &["()Ljava/lang/reflect/Type;"][..]),
        ("java/lang/Class", "getGenericInterfaces") => (false, &["()[Ljava/lang/reflect/Type;"][..]),
        ("java/lang/Class", "getTypeParameters") => (false, &["()[Ljava/lang/reflect/TypeVariable;"][..]),
        ("java/lang/Class", "getDeclaringClass") | ("java/lang/Class", "getEnclosingClass") | ("java/lang/Class", "getNestHost") => (false, &["()Ljava/lang/Class;"][..]),
        ("java/lang/reflect/ParameterizedType", "getOwnerType") | ("java/lang/reflect/ParameterizedType", "getRawType") => (false, &["()Ljava/lang/reflect/Type;"][..]),
        ("java/lang/reflect/ParameterizedType", "getActualTypeArguments") => (false, &["()[Ljava/lang/reflect/Type;"][..]),
        ("java/lang/reflect/Method", "invoke") => (false, &["(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;"][..]),
        ("java/lang/reflect/Field", METHOD_GET) => (false, &["(Ljava/lang/Object;)Ljava/lang/Object;"][..]),
        ("java/lang/reflect/Field", "set") => (false, &["(Ljava/lang/Object;Ljava/lang/Object;)V"][..]),
        ("java/lang/reflect/Constructor", "newInstance") => (false, &["([Ljava/lang/Object;)Ljava/lang/Object;"][..]),

        ("java/net/DatagramSocket", METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/net/DatagramSocket", "send") | ("java/net/DatagramSocket", "receive") => (false, &["(Ljava/net/DatagramPacket;)V"][..]),
        ("java/net/DatagramSocket", "connect") => (false, &["(Ljava/net/InetAddress;I)V", "(Ljava/net/SocketAddress;)V"][..]),

        ("java/net/HttpURLConnection", "disconnect") => (false, &["()V"][..]),

        ("java/security/MessageDigest", "digest") => (false, &["()[B", "([B)[B", "([BII)I"][..]),
        ("java/security/MessageDigest", "update") => (false, &["(B)V", "([B)V", "([BII)V", "(Ljava/nio/ByteBuffer;)V"][..]),

        ("java/util/concurrent/locks/ReentrantLock", "<init>") => (false, &["()V", "(Z)V"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "lock") | ("java/util/concurrent/locks/ReentrantLock", "unlock") | ("java/util/concurrent/locks/ReentrantLock", "lockInterruptibly") => (false, &["()V"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "tryLock") => (false, &["()Z", "(JLjava/util/concurrent/TimeUnit;)Z"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "newCondition") => (false, &["()Ljava/util/concurrent/locks/Condition;"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getHoldCount") | ("java/util/concurrent/locks/ReentrantLock", "getQueueLength") => (false, &["()I"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getWaitQueueLength") => (false, &["(Ljava/util/concurrent/locks/Condition;)I"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "isHeldByCurrentThread") | ("java/util/concurrent/locks/ReentrantLock", "isLocked") | ("java/util/concurrent/locks/ReentrantLock", "isFair") | ("java/util/concurrent/locks/ReentrantLock", "hasQueuedThreads") => (false, &["()Z"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "hasQueuedThread") => (false, &["(Ljava/lang/Thread;)Z"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "hasWaiters") => (false, &["(Ljava/util/concurrent/locks/Condition;)Z"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getOwner") => (false, &["()Ljava/lang/Thread;"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getQueuedThreads") => (false, &["()Ljava/util/Collection;"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getWaitingThreads") => (false, &["(Ljava/util/concurrent/locks/Condition;)Ljava/util/Collection;"][..]),
        ("java/util/concurrent/locks/ReentrantLock", METHOD_TO_STRING) => (false, &["()Ljava/lang/String;"][..]),

        ("java/util/concurrent/locks/Lock", "lock") | ("java/util/concurrent/locks/Lock", "unlock") | ("java/util/concurrent/locks/Lock", "lockInterruptibly") => (false, &["()V"][..]),
        ("java/util/concurrent/locks/Lock", "tryLock") => (false, &["()Z", "(JLjava/util/concurrent/TimeUnit;)Z"][..]),
        ("java/util/concurrent/locks/Lock", "newCondition") => (false, &["()Ljava/util/concurrent/locks/Condition;"][..]),

        ("java/util/concurrent/locks/Condition", "await") => (false, &["()V", "(JLjava/util/concurrent/TimeUnit;)Z"][..]),
        ("java/util/concurrent/locks/Condition", "awaitUninterruptibly") | ("java/util/concurrent/locks/Condition", "signal") | ("java/util/concurrent/locks/Condition", "signalAll") => (false, &["()V"][..]),
        ("java/util/concurrent/locks/Condition", "awaitNanos") => (false, &["(J)J"][..]),
        ("java/util/concurrent/locks/Condition", "awaitUntil") => (false, &["(Ljava/util/Date;)Z"][..]),
        ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "await") => (false, &["()V", "(JLjava/util/concurrent/TimeUnit;)Z"][..]),
        ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitUninterruptibly") | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "signal") | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "signalAll") => (false, &["()V"][..]),
        ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitNanos") => (false, &["(J)J"][..]),
        ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitUntil") => (false, &["(Ljava/util/Date;)Z"][..]),

        _ => return None,
    };

    Some(entry)
}

// Guest-originated dispatch validation for the table above: the
// signature must be a real overload and the invoke static-ness must
// match the real method. A missing signature marks an internal
// native-to-native call, which keeps its existing contract and is
// not checked here, mirroring native dispatch validation.
pub fn validate_native_dispatch(clean_class: &str, method_name: &str, signature: Option<&str>, is_static: bool) -> Result<(), String> {
    let Some(signature) = signature else {
        return Ok(());
    };

    if let Some((want_static, overloads)) = native_method_overloads(clean_class, method_name)
        && (is_static != want_static || !overloads.contains(&signature)) {
        return Err(format!("java.lang.NoSuchMethodError: {}.{}{}", clean_class.replace('/', "."), method_name, signature));
    }

    Ok(())
}

// Boolean environment toggles: unset is off, a bare or empty value is
// on for compatibility with presence-style use, and explicit false
// spellings (0, false, no, off) are off. Anything else is on.
pub(crate) fn env_flag(name: &str) -> bool {
    match std::env::var(name) {
        Err(_) => false,
        Ok(value) => !matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off"),
    }
}
