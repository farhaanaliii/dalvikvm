#!/usr/bin/env python3
"""Seeded differential fuzz: generated Java programs run on JDK vs dalvikvm.

Authors only, like regenerate_fixtures.py: JDK_HOME, ANDROID_BUILD_TOOLS
and DALVIKVM_BIN come from the environment with no defaults. Programs are
generated deterministically from fixed seeds into a temp dir (never
committed), compiled once with javac, dexed once with D8, then each class
runs on the JDK and on dalvikvm; stdout and exit code are compared line by
line. Exception type and message are part of stdout: generated checks catch
Throwable and print class name plus message.

Modes:
  corpus   generated programs, JDK vs dalvikvm diff (default)
  hostile  mutated dex and XML inputs must error cleanly: no panic, no hang

Exit code is 0 when every case matches (corpus) or errors cleanly
(hostile), 1 otherwise. Mismatches print family, seed, class, and the
differing lines so a case reproduces from its seed alone.
"""

import os
import random
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SEEDS = list(range(1, 9))
TIMEOUT = 10

PRELUDE = """
    interface R { void run() throws Exception; }
    static void p(String label, Object value) {
        System.out.println(label + "=" + value);
    }
    static void t(String label, R body) {
        try { body.run(); }
        catch (Throwable e) {
            System.out.println(label + " EX " + e.getClass().getName() + ":" + e.getMessage());
        }
    }
"""


def ints(rng, n, lo=-1000, hi=1000):
    return [rng.randint(lo, hi) for _ in range(n)]


def gen_arithmetic(rng):
    a, b, c = ints(rng, 3)
    big = rng.choice([2147483647, -2147483648, 65536, -1, 0])
    lines = [
        f"int a={a}, b={b}, c={c};",
        'p("add", a+b+c); p("sub", a-b-c); p("mul", a*b);',
        't("div", () -> p("div", a/b)); t("mod", () -> p("mod", a%b));',
        f'long big={big}L; p("ovf", big*big); p("ovf2", (int)(big+1));',
        'p("shift", a<<3); p("ushr", a>>>2); p("shr", a>>2);',
        'p("mask", (a&0xff)|((b&0xff)<<8)); p("xor", a^b^c); p("not", ~a);',
        'double d=a/3.0; p("dbl", d); p("floor", Math.floor(d)); p("ceil", Math.ceil(d));',
        'p("round", Math.round(d)); p("abs", Math.abs(a)); p("max", Math.max(a,b));',
        'p("sqrt", Math.sqrt(Math.abs(a))); p("pow", Math.pow(2, 10));',
        'p("nan", Double.NaN==Double.NaN); p("nanCmp", Double.compare(Double.NaN, 1.0));',
        'p("inf", 1.0/0.0); p("ninf", -1.0/0.0); p("zeroDiv", 0.0/0.0);',
        'p("parse", Integer.parseInt("ff", 16)); p("radix", Integer.toString(a, 16));',
        't("parseBad", () -> p("parseBad", Integer.parseInt("12x")));',
        'p("bits", Integer.bitCount(a)); p("lz", Integer.numberOfLeadingZeros(a));',
        'p("rev", Integer.reverseBytes(a)); p("signum", Integer.signum(b));',
        'byte by=(byte)a; short sh=(short)b; char ch=(char)c;',
        'p("cast", by+" "+sh+" "+(int)ch); p("fcast", (int)(d*100));',
        'p("longDiv", 10000000000L/3L); p("longMod", -10000000000L%3L);',
        't("divZero", () -> p("divZero", a/0));',
        'p("minmax", Math.min(Math.max(a,b),c));',
        'p("hypot", Math.hypot(3,4)); p("log10", Math.log10(1000));',
    ]
    return "\n".join(lines)


def gen_strings(rng):
    words = ["alpha", "beta", "gamma", "delta", "hello world", "a,b,c", "  pad  ", "MiXeD"]
    w = rng.choice(words)
    lines = [
        f'String s="{w}"; String u="xyz";',
        'p("len", s.length()); p("upper", s.toUpperCase(java.util.Locale.ROOT));',
        'p("lower", s.toLowerCase(java.util.Locale.ROOT)); p("trim", "["+s.trim()+"]");',
        't("sub", () -> p("sub", s.substring(1, Math.min(4, s.length()))));',
        't("subBad", () -> p("subBad", s.substring(2, 1)));',
        'p("index", s.indexOf("a")); p("lastIndex", s.lastIndexOf("a"));',
        'p("contains", s.contains("ph")); p("starts", s.startsWith("al"));',
        'p("replace", s.replace("a", "A")); p("concat", s.concat(u));',
        'p("split", java.util.Arrays.toString("a,b,,c".split(",")));',
        'p("splitLim", java.util.Arrays.toString("a,b,c".split(",", 2)));',
        'p("cmp", s.compareTo(u)); p("eq", s.equals(u)); p("eqi", s.equalsIgnoreCase(s.toUpperCase(java.util.Locale.ROOT)));',
        'StringBuilder sb=new StringBuilder(); sb.append(s).append("-").append(42).append("-").append(1.5);',
        'p("sb", sb.toString()); p("sbLen", sb.length()); sb.insert(0, ">"); p("sbIns", sb.toString());',
        'sb.reverse(); p("sbRev", sb.toString());',
        't("charAt", () -> p("charAt", s.charAt(0)));',
        't("charBad", () -> p("charBad", s.charAt(999)));',
        'p("fmt", String.format(java.util.Locale.ROOT, "%d|%05d|%.2f|%s|%x", 7, 7, 1.2345, s, 255));',
        'p("valueOf", String.valueOf(123)+String.valueOf(true)+String.valueOf(2.5));',
        'p("join", String.join("-", "a", "b", "c"));',
        'p("hash", s.hashCode()); p("empty", "".isEmpty());',
        'p("codePoint", s.codePointAt(0)); p("chars", s.chars().sum());',
    ]
    return "\n".join(lines)


def gen_collections(rng):
    vals = ints(rng, 8, 0, 50)
    lit = ",".join(str(v) for v in vals)
    lines = [
        f"java.util.List<Integer> list=new java.util.ArrayList<>(java.util.Arrays.asList({lit}));",
        'p("list", list); p("size", list.size());',
        'java.util.Collections.sort(list); p("sorted", list);',
        'p("binSearch", java.util.Collections.binarySearch(list, list.get(2)));',
        'p("freq", java.util.Collections.frequency(list, list.get(0)));',
        'java.util.List<Integer> sub=list.subList(1, 4); p("sub", sub); sub.set(0, 999); p("afterSubSet", list);',
        'java.util.Iterator<Integer> it=list.iterator(); int sum=0; while(it.hasNext()){ sum+=it.next(); } p("iterSum", sum);',
        'java.util.Iterator<Integer> it2=list.iterator(); it2.next(); it2.remove(); p("afterIterRemove", list);',
        't("iterBad", () -> { java.util.Iterator<Integer> i3=list.iterator(); i3.remove(); });',
        'java.util.Map<String,Integer> map=new java.util.TreeMap<>();',
        'map.put("b", 2); map.put("a", 1); map.put("c", 3); p("treeMap", map);',
        'p("compute", map.compute("a", (k,v) -> v+10)); p("mapAfterCompute", map);',
        'p("computeNull", map.compute("b", (k,v) -> null)); p("mapAfterNull", map);',
        'p("merge", map.merge("d", 5, Integer::sum)); p("merge2", map.merge("d", 7, Integer::sum));',
        'p("computeIfAbsent", map.computeIfAbsent("e", k -> k.length()*100));',
        'p("keys", map.keySet()); p("values", map.values());',
        'java.util.Map<String,Integer> hm=new java.util.HashMap<>(map);',
        'java.util.List<String> hk=new java.util.ArrayList<>(hm.keySet()); java.util.Collections.sort(hk); p("hashKeys", hk);',
        'java.util.Set<Integer> set=new java.util.TreeSet<>(list); p("treeSet", set);',
        'java.util.Set<Integer> hs=new java.util.HashSet<>(list); java.util.List<Integer> hsl=new java.util.ArrayList<>(hs); java.util.Collections.sort(hsl); p("hashSetSorted", hsl);',
        'java.util.Map<String,Integer> lh=new java.util.LinkedHashMap<>(); lh.put("z",1); lh.put("y",2); lh.put("x",3); p("linkedOrder", lh.keySet());',
        't("unmod", () -> java.util.Collections.unmodifiableList(list).add(1));',
        'java.util.Deque<Integer> dq=new java.util.ArrayDeque<>(); dq.addFirst(1); dq.addLast(2); dq.addFirst(0); p("deque", dq); p("poll", dq.pollFirst()); p("dequeAfter", dq);',
        'java.util.Queue<Integer> pq=new java.util.PriorityQueue<>(java.util.Arrays.asList(5,1,4,2));',
        'StringBuilder pqOut=new StringBuilder(); while(!pq.isEmpty()) pqOut.append(pq.poll()).append(","); p("pq", pqOut.toString());',
        'p("containsAll", list.containsAll(java.util.Arrays.asList(list.get(0))));',
        'java.util.List<Integer> copy=new java.util.ArrayList<>(list); copy.removeIf(v -> v>900); p("removeIf", copy);',
    ]
    return "\n".join(lines)


def gen_arrays(rng):
    vals = ints(rng, 7, -20, 20)
    lit = ",".join(str(v) for v in vals)
    lines = [
        f"int[] a={{{lit}}};",
        'p("arr", java.util.Arrays.toString(a));',
        'int[] b=a.clone(); java.util.Arrays.sort(b); p("sorted", java.util.Arrays.toString(b));',
        'p("binSearch", java.util.Arrays.binarySearch(b, b[2]));',
        'p("binMiss", java.util.Arrays.binarySearch(b, 9999));',
        'int[] c=new int[5]; java.util.Arrays.fill(c, 7); p("fill", java.util.Arrays.toString(c));',
        'java.util.Arrays.fill(c, 1, 3, 9); p("fillRange", java.util.Arrays.toString(c));',
        't("fillBad", () -> java.util.Arrays.fill(c, 3, 2, 1));',
        'p("copyOf", java.util.Arrays.toString(java.util.Arrays.copyOf(a, 3)));',
        'p("copyRange", java.util.Arrays.toString(java.util.Arrays.copyOfRange(a, 2, 5)));',
        'p("equals", java.util.Arrays.equals(a, b)); p("hash", java.util.Arrays.hashCode(a));',
        'String[][] deep={{"a","b"},{"c"}}; p("deepToString", java.util.Arrays.deepToString(deep));',
        'p("deepHash", java.util.Arrays.deepHashCode(deep));',
        'p("deepEq", java.util.Arrays.deepEquals(deep, new String[][]{{"a","b"},{"c"}}));',
        'int[] dst=new int[7]; System.arraycopy(a, 1, dst, 2, 3); p("arraycopy", java.util.Arrays.toString(dst));',
        'int[] ov={1,2,3,4,5}; System.arraycopy(ov, 0, ov, 1, 4); p("overlap", java.util.Arrays.toString(ov));',
        't("oob", () -> p("oob", a[999]));',
        't("negSize", () -> p("negSize", new int[-1].length));',
        'Object[] objs=new String[2]; t("store", () -> { objs[0]=Integer.valueOf(1); });',
        'int[][] grid=new int[2][3]; grid[1][2]=42; p("grid", grid[1][2]+" "+grid.length+" "+grid[0].length);',
        'p("streamSum", java.util.Arrays.stream(a).sum());',
        'p("streamMax", java.util.Arrays.stream(a).max().orElse(-999));',
    ]
    return "\n".join(lines)


def gen_exceptions(rng):
    lines = [
        't("npe", () -> { String s=null; p("npe", s.length()); });',
        't("cce", () -> { Object o="x"; Integer i=(Integer)o; p("cce", i); });',
        't("iae", () -> { throw new IllegalArgumentException("bad arg"); });',
        't("ise", () -> { throw new IllegalStateException(); });',
        't("nfe", () -> p("nfe", Integer.parseInt("zz")));',
        't("aioobe", () -> { int[] one=new int[1]; p("aioobe", one[5]); });',
        'try { try { throw new RuntimeException("inner"); } catch (RuntimeException e) { throw new IllegalStateException("outer", e); } }',
        'catch (IllegalStateException e) { p("cause", e.getMessage()+"<-"+e.getCause().getMessage()); }',
        'StringBuilder fin=new StringBuilder();',
        'try { fin.append("try"); throw new RuntimeException("x"); } catch (RuntimeException e) { fin.append("-catch"); } finally { fin.append("-finally"); }',
        'p("finally", fin.toString());',
        'try { throw new java.io.IOException("io"); } catch (java.io.IOException | RuntimeException e) { p("multi", e.getClass().getSimpleName()+":"+e.getMessage()); }',
        'RuntimeException sup=new RuntimeException("main"); sup.addSuppressed(new RuntimeException("sup1"));',
        'p("suppressed", sup.getSuppressed().length+" "+sup.getSuppressed()[0].getMessage());',
        't("custom", () -> { throw new MyEx("mine", 7); });',
        'p("assertOff", "done");',
    ]
    extra = """
    static class MyEx extends Exception {
        final int code;
        MyEx(String msg, int code) { super(msg); this.code = code; }
        public String getMessage() { return super.getMessage() + "#" + code; }
    }
"""
    return "\n".join(lines), extra


def gen_enums(rng):
    lines = [
        'p("values", java.util.Arrays.toString(Color.values()));',
        'p("valueOf", Color.valueOf("GREEN"));',
        't("valueBad", () -> p("valueBad", Color.valueOf("PURPLE")));',
        'p("ordinal", Color.BLUE.ordinal()); p("name", Color.RED.name());',
        'p("weight", Color.GREEN.weight); p("describe", Color.RED.describe());',
        'String sw; switch (Color.BLUE) { case RED: sw="r"; break; case GREEN: sw="g"; break; default: sw="b"; } p("switch", sw);',
        'java.util.EnumSet<Color> set=java.util.EnumSet.of(Color.RED, Color.BLUE); p("enumSet", set);',
        'set.add(Color.GREEN); p("enumSetAll", set); p("enumSetContains", set.contains(Color.RED));',
        'java.util.EnumMap<Color,String> em=new java.util.EnumMap<>(Color.class); em.put(Color.BLUE, "b"); em.put(Color.RED, "r"); p("enumMap", em);',
        'p("compare", Color.RED.compareTo(Color.BLUE));',
        'p("declaring", Color.RED.getDeclaringClass().getSimpleName());',
    ]
    extra = """
    enum Color {
        RED(1), GREEN(2), BLUE(3);
        final int weight;
        Color(int weight) { this.weight = weight; }
        String describe() { return name() + ":" + weight; }
    }
"""
    return "\n".join(lines), extra


def gen_reflection(rng):
    lines = [
        'Class<?> cls=Class.forName("java.lang.String"); p("forName", cls.getName());',
        'p("simple", cls.getSimpleName()); p("isArray", cls.isArray());',
        'p("arrayClass", String[].class.getName()); p("prim", int.class.getName());',
        'p("assignable", Number.class.isAssignableFrom(Integer.class));',
        'p("instance", cls.isInstance("hi"));',
        'java.lang.reflect.Method m=String.class.getMethod("length"); p("invoke", m.invoke("hello"));',
        'java.lang.reflect.Method m2=String.class.getMethod("substring", int.class, int.class); p("invoke2", m2.invoke("hello", 1, 3));',
        't("noMethod", () -> p("noMethod", String.class.getMethod("noSuchMethodXyz")));',
        't("noClass", () -> p("noClass", Class.forName("no.such.ClassXyz")));',
        'Widget w=new Widget(); java.lang.reflect.Field f=Widget.class.getDeclaredField("count");',
        'p("fieldGet", f.get(w)); f.set(w, 99); p("fieldAfter", w.count);',
        'java.lang.reflect.Constructor<Widget> ctor=Widget.class.getDeclaredConstructor(String.class);',
        'p("ctor", ctor.newInstance("made").label);',
        'java.util.List<String> names=new java.util.ArrayList<>();',
        'for (java.lang.reflect.Method mm : Widget.class.getDeclaredMethods()) names.add(mm.getName());',
        'java.util.Collections.sort(names); p("methods", names);',
        'p("modifiers", java.lang.reflect.Modifier.isPublic(Widget.class.getModifiers()));',
        'p("superclass", Widget.class.getSuperclass().getSimpleName());',
        'p("component", int[].class.getComponentType().getName());',
    ]
    extra = """
    public static class Widget {
        public int count = 5;
        public String label = "default";
        public Widget() { }
        public Widget(String label) { this.label = label; }
        public String greet() { return "hi " + label; }
        int hidden() { return count * 2; }
    }
"""
    return "\n".join(lines), extra


def gen_zipio(rng):
    data = ",".join(f"(byte){rng.randint(0, 255)}" for _ in range(16))
    lines = [
        f"byte[] data=new byte[]{{{data}}};",
        'java.io.ByteArrayOutputStream bos=new java.io.ByteArrayOutputStream(); bos.write(data); bos.write(65);',
        'p("bosSize", bos.size()); p("bosBytes", java.util.Arrays.toString(bos.toByteArray()));',
        'java.io.ByteArrayInputStream bis=new java.io.ByteArrayInputStream(data); p("bisRead", bis.read()); p("bisAvail", bis.available());',
        'java.util.zip.CRC32 crc=new java.util.zip.CRC32(); crc.update(data); p("crc", crc.getValue());',
        'java.util.zip.Adler32 ad=new java.util.zip.Adler32(); ad.update(data); p("adler", ad.getValue());',
        'java.io.File f=new java.io.File("fuzz-io.bin");',
        'java.io.FileOutputStream fos=new java.io.FileOutputStream(f); fos.write(data); fos.close();',
        'p("fileLen", f.length()); p("fileExists", f.exists());',
        'java.io.FileInputStream fis=new java.io.FileInputStream(f); byte[] back=new byte[(int)f.length()]; int read=fis.read(back); fis.close();',
        'p("readBack", read+" "+java.util.Arrays.equals(data, back));',
        'java.io.BufferedWriter bw=new java.io.BufferedWriter(new java.io.FileWriter("fuzz-lines.txt"));',
        'bw.write("one"); bw.newLine(); bw.write("two"); bw.newLine(); bw.close();',
        'java.io.BufferedReader br=new java.io.BufferedReader(new java.io.FileReader("fuzz-lines.txt"));',
        'p("line1", br.readLine()); p("line2", br.readLine()); p("line3", br.readLine()); br.close();',
        'java.io.File zf=new java.io.File("fuzz.zip");',
        'java.util.zip.ZipOutputStream zos=new java.util.zip.ZipOutputStream(new java.io.FileOutputStream(zf));',
        'zos.putNextEntry(new java.util.zip.ZipEntry("a.txt")); zos.write("hello".getBytes("UTF-8")); zos.closeEntry();',
        'zos.putNextEntry(new java.util.zip.ZipEntry("dir/b.txt")); zos.write(data); zos.closeEntry(); zos.close();',
        'java.util.zip.ZipInputStream zis=new java.util.zip.ZipInputStream(new java.io.FileInputStream(zf));',
        'java.util.zip.ZipEntry e1=zis.getNextEntry(); byte[] zb=new byte[16]; int zn=zis.read(zb);',
        'p("zipEntry1", e1.getName()+" "+new String(zb, 0, zn, "UTF-8"));',
        'java.util.zip.ZipEntry e2=zis.getNextEntry(); p("zipEntry2", e2.getName()); zis.close();',
        'java.io.DataOutputStream dos=new java.io.DataOutputStream(new java.io.FileOutputStream("fuzz-data.bin"));',
        'dos.writeInt(123456); dos.writeLong(-99L); dos.writeUTF("text"); dos.close();',
        'java.io.DataInputStream dis=new java.io.DataInputStream(new java.io.FileInputStream("fuzz-data.bin"));',
        'p("data", dis.readInt()+" "+dis.readLong()+" "+dis.readUTF()); dis.close();',
        'java.io.RandomAccessFile raf=new java.io.RandomAccessFile(f, "r"); raf.seek(2); p("raf", raf.read()); raf.close();',
        't("missing", () -> p("missing", new java.io.FileInputStream("no-such-file-xyz.bin").read()));',
    ]
    return "\n".join(lines)


def gen_regex(rng):
    lines = [
        'java.util.regex.Matcher m=java.util.regex.Pattern.compile("(\\\\d+)-(\\\\w+)").matcher("id 123-abc and 45-de");',
        'while (m.find()) p("find", m.group()+"|"+m.group(1)+"|"+m.group(2)+"|"+m.start()+"|"+m.end());',
        'p("matches", "abc123".matches("[a-z]+\\\\d+"));',
        'p("replaceAll", "a1b2c3".replaceAll("\\\\d", "#"));',
        'p("replaceGroup", "2026-12-22".replaceAll("(\\\\d+)-(\\\\d+)-(\\\\d+)", "$3/$2/$1"));',
        'p("split", java.util.Arrays.toString("one::two:::three".split(":+")));',
        'java.util.regex.Matcher ci=java.util.regex.Pattern.compile("hello", java.util.regex.Pattern.CASE_INSENSITIVE).matcher("say HELLO there");',
        'p("ciFind", ci.find()+" "+ci.group());',
        'java.util.regex.Matcher named=java.util.regex.Pattern.compile("(?<word>[a-z]+)(?<num>\\\\d+)").matcher("abc42");',
        't("named", () -> p("named", named.matches()+" "+named.group("word")+" "+named.group("num")));',
        't("badPattern", () -> p("badPattern", java.util.regex.Pattern.compile("[unclosed")));',
        'java.util.regex.Matcher none=java.util.regex.Pattern.compile("zzz").matcher("abc"); p("noFind", none.find());',
        'p("quote", java.util.regex.Pattern.quote("a.b"));',
        'java.util.regex.Matcher lazy=java.util.regex.Pattern.compile("<(.*?)>").matcher("<a><b>");',
        'while (lazy.find()) p("lazy", lazy.group(1));',
        'p("groupCount", java.util.regex.Pattern.compile("(a)(b)?").matcher("a").groupCount());',
    ]
    return "\n".join(lines)


def gen_xml(rng):
    lines = [
        'String xml="<root a=\\"1\\"><item id=\\"x\\">hello</item><item id=\\"y\\">world</item><empty/></root>";',
        'javax.xml.parsers.DocumentBuilderFactory dbf=javax.xml.parsers.DocumentBuilderFactory.newInstance();',
        'org.w3c.dom.Document doc=dbf.newDocumentBuilder().parse(new java.io.ByteArrayInputStream(xml.getBytes("UTF-8")));',
        'p("root", doc.getDocumentElement().getTagName());',
        'p("rootAttr", doc.getDocumentElement().getAttribute("a"));',
        'org.w3c.dom.NodeList items=doc.getElementsByTagName("item"); p("items", items.getLength());',
        'for (int i=0;i<items.getLength();i++) { org.w3c.dom.Element el=(org.w3c.dom.Element)items.item(i); p("item"+i, el.getAttribute("id")+"="+el.getTextContent()); }',
        'p("childCount", doc.getDocumentElement().getChildNodes().getLength());',
        't("malformed", () -> { try { dbf.newDocumentBuilder().parse(new java.io.ByteArrayInputStream("<root><unclosed>".getBytes("UTF-8"))); p("malformed", "parsed"); } catch (Exception e) { p("malformed", e.getClass().getName()); } });',
        'StringBuilder sax=new StringBuilder();',
        'javax.xml.parsers.SAXParserFactory spf=javax.xml.parsers.SAXParserFactory.newInstance();',
        'spf.newSAXParser().parse(new java.io.ByteArrayInputStream(xml.getBytes("UTF-8")), new org.xml.sax.helpers.DefaultHandler() {',
        '  public void startElement(String uri, String local, String q, org.xml.sax.Attributes at) { sax.append("<").append(q).append(">"); }',
        '  public void characters(char[] ch, int s, int l) { sax.append(new String(ch, s, l)); }',
        '});',
        'p("sax", sax.toString());',
        't("xpath", () -> { javax.xml.xpath.XPath xp=javax.xml.xpath.XPathFactory.newInstance().newXPath(); p("xpath", xp.evaluate("/root/item[1]", doc)); });',
    ]
    return "\n".join(lines)


FAMILIES = {
    "arithmetic": gen_arithmetic,
    "strings": gen_strings,
    "collections": gen_collections,
    "arrays": gen_arrays,
    "exceptions": gen_exceptions,
    "enums": gen_enums,
    "reflection": gen_reflection,
    "zipio": gen_zipio,
    "regex": gen_regex,
    "xml": gen_xml,
}


def generate(work):
    cases = []
    src_dir = work / "src"
    src_dir.mkdir(parents=True)
    for family, gen in FAMILIES.items():
        for seed in SEEDS:
            rng = random.Random(f"{family}:{seed}")
            result = gen(rng)
            body, extra = result if isinstance(result, tuple) else (result, "")
            name = f"Fuzz_{family}_{seed}"
            source = (
                f"public class {name} {{\n{PRELUDE}{extra}\n"
                f"    public static void main(String[] args) throws Exception {{\n{body}\n    }}\n}}\n"
            )
            (src_dir / f"{name}.java").write_text(source)
            cases.append((family, seed, name))
    return cases


def require_env(name):
    value = os.environ.get(name, "").strip()
    if not value:
        sys.exit(f"differential_fuzz: {name} is not set, no default is assumed")
    return Path(value)


def run(cmd, cwd, timeout=TIMEOUT):
    start = time.monotonic()
    try:
        done = subprocess.run(cmd, capture_output=True, cwd=cwd, timeout=timeout)
        return done.returncode, done.stdout.decode(errors="replace"), done.stderr.decode(errors="replace"), time.monotonic() - start
    except subprocess.TimeoutExpired:
        return None, "", "TIMEOUT", time.monotonic() - start


def build_corpus(work):
    jdk = require_env("JDK_HOME")
    build_tools = require_env("ANDROID_BUILD_TOOLS")
    javac, java, d8 = jdk / "bin" / "javac", jdk / "bin" / "java", build_tools / "d8"
    for tool in (javac, java, d8):
        if not tool.is_file() or not os.access(tool, os.X_OK):
            sys.exit(f"differential_fuzz: tool {tool} is not an executable file")
    cases = generate(work)
    classes = work / "classes"
    dex_dir = work / "dex"
    classes.mkdir()
    dex_dir.mkdir()
    sources = sorted(str(p) for p in (work / "src").glob("*.java"))
    rc, _, err, _ = run([str(javac), "-d", str(classes), *sources], work, timeout=120)
    if rc != 0:
        sys.exit(f"differential_fuzz: javac failed:\n{err}")
    class_files = sorted(str(p) for p in classes.rglob("*.class"))
    rc, _, err, _ = run([str(d8), "--min-api", "21", "--output", str(dex_dir), *class_files], work, timeout=120)
    if rc != 0:
        sys.exit(f"differential_fuzz: d8 failed:\n{err}")
    return java, classes, dex_dir / "classes.dex", cases


def corpus():
    dalvikvm = require_env("DALVIKVM_BIN")
    with tempfile.TemporaryDirectory(prefix="dalvikvm-fuzz-") as tmp:
        work = Path(tmp)
        java, classes, dex, cases = build_corpus(work)
        keep = os.environ.get("FUZZ_KEEP_DIR", "").strip()
        if keep:
            import shutil
            shutil.copytree(work, keep, dirs_exist_ok=True)
            print(f"corpus kept at {keep}")
        mismatches = []
        started = time.monotonic()
        for family, seed, name in cases:
            jdk_dir = work / f"run-jdk-{name}"
            vm_dir = work / f"run-vm-{name}"
            jdk_dir.mkdir()
            vm_dir.mkdir()
            j_rc, j_out, j_err, _ = run([str(java), "-cp", str(classes), name], jdk_dir)
            v_rc, v_out, v_err, _ = run(
                [str(dalvikvm), "--max-steps=50000000", "-cp", str(dex), name], vm_dir)
            if (j_rc, j_out) != (v_rc, v_out):
                mismatches.append((family, seed, name, j_rc, j_out, j_err, v_rc, v_out, v_err))
        elapsed = time.monotonic() - started
        print(f"cases={len(cases)} families={len(FAMILIES)} seeds={len(SEEDS)} "
              f"mismatches={len(mismatches)} runtime={elapsed:.1f}s")
        for family, seed, name, j_rc, j_out, j_err, v_rc, v_out, v_err in mismatches:
            print(f"\nMISMATCH family={family} seed={seed} class={name} jdk_exit={j_rc} vm_exit={v_rc}")
            j_lines, v_lines = j_out.splitlines(), v_out.splitlines()
            for i in range(max(len(j_lines), len(v_lines))):
                jl = j_lines[i] if i < len(j_lines) else "<missing>"
                vl = v_lines[i] if i < len(v_lines) else "<missing>"
                if jl != vl:
                    print(f"  jdk: {jl}")
                    print(f"  vm : {vl}")
            if v_err.strip():
                print(f"  vm stderr: {v_err.strip()[:400]}")
        return 1 if mismatches else 0


XML_SEED = b'<root a="1"><item id="x">hello</item><item id="y">world</item></root>'


def hostile():
    dalvikvm = require_env("DALVIKVM_BIN")
    rng = random.Random("hostile:1")
    panics = hangs = clean = 0
    with tempfile.TemporaryDirectory(prefix="dalvikvm-hostile-") as tmp:
        work = Path(tmp)
        java, classes, dex, cases = build_corpus(work)
        dex_bytes = dex.read_bytes()
        main_class = cases[0][2]
        total = 0
        for i in range(200):
            mutated = bytearray(dex_bytes)
            mode = i % 4
            if mode == 0:
                mutated = mutated[: rng.randrange(len(mutated))]
            elif mode == 1:
                for _ in range(rng.randrange(1, 17)):
                    mutated[rng.randrange(len(mutated))] ^= 1 << rng.randrange(8)
            elif mode == 2:
                at = rng.randrange(max(1, len(mutated) - 4))
                mutated[at:at + 4] = rng.getrandbits(32).to_bytes(4, "little")
            else:
                mutated = bytearray(rng.getrandbits(8) for _ in range(rng.randrange(0, 512)))
            path = work / "mutated.dex"
            path.write_bytes(bytes(mutated))
            rc, out, err, _ = run(
                [str(dalvikvm), "--max-steps=2000000", "-cp", str(path), main_class], work, timeout=5)
            total += 1
            if rc is None:
                hangs += 1
                print(f"dex mutation {i}: HANG")
            elif "panic" in err.lower() or "backtrace" in err.lower():
                panics += 1
                print(f"dex mutation {i}: PANIC rc={rc} err={err.strip()[:200]}")
            else:
                clean += 1
        # XML mutations through one parser program reading a mutated file.
        jdk = require_env("JDK_HOME")
        build_tools = require_env("ANDROID_BUILD_TOOLS")
        src = work / "HostileXml.java"
        src.write_text(
            "public class HostileXml {\n"
            "  public static void main(String[] args) {\n"
            "    try {\n"
            "      org.w3c.dom.Document d = javax.xml.parsers.DocumentBuilderFactory.newInstance()"
            ".newDocumentBuilder().parse(new java.io.FileInputStream(args[0]));\n"
            "      System.out.println(\"parsed \" + d.getDocumentElement().getTagName());\n"
            "    } catch (Throwable e) {\n"
            "      System.out.println(\"EX \" + e.getClass().getName());\n"
            "    }\n  }\n}\n")
        h_classes = work / "hclasses"
        h_dex = work / "hdex"
        h_classes.mkdir(exist_ok=True)
        h_dex.mkdir(exist_ok=True)
        rc, _, err, _ = run([str(jdk / "bin" / "javac"), "-d", str(h_classes), str(src)], work)
        if rc != 0:
            sys.exit(f"differential_fuzz: hostile xml javac failed:\n{err}")
        rc, _, err, _ = run(
            [str(build_tools / "d8"), "--min-api", "21", "--output", str(h_dex),
             str(h_classes / "HostileXml.class")], work)
        if rc != 0:
            sys.exit(f"differential_fuzz: hostile xml d8 failed:\n{err}")
        xml_path = work / "mutated.xml"
        for i in range(100):
            mutated = bytearray(XML_SEED)
            mode = i % 3
            if mode == 0:
                mutated = mutated[: rng.randrange(len(mutated))]
            elif mode == 1:
                for _ in range(rng.randrange(1, 9)):
                    mutated[rng.randrange(len(mutated))] = rng.randrange(32, 127)
            else:
                at = rng.randrange(len(mutated))
                mutated[at:at] = b"<" * rng.randrange(1, 50)
            xml_path.write_bytes(bytes(mutated))
            rc, out, err, _ = run(
                [str(dalvikvm), "--max-steps=2000000", "-cp", str(h_dex / "classes.dex"),
                 "HostileXml", str(xml_path)], work, timeout=5)
            total += 1
            if rc is None:
                hangs += 1
                print(f"xml mutation {i}: HANG")
            elif "panic" in err.lower() or "backtrace" in err.lower():
                panics += 1
                print(f"xml mutation {i}: PANIC rc={rc} err={err.strip()[:200]}")
            elif rc != 0:
                panics += 1
                print(f"xml mutation {i}: UNCLEAN rc={rc} out={out.strip()[:200]} err={err.strip()[:200]}")
            else:
                clean += 1
        print(f"hostile total={total} clean={clean} panics={panics} hangs={hangs}")
        return 1 if panics or hangs else 0


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "corpus"
    if mode == "corpus":
        return corpus()
    if mode == "hostile":
        return hostile()
    sys.exit(f"differential_fuzz: unknown mode {mode!r}, use corpus or hostile")


if __name__ == "__main__":
    sys.exit(main())
