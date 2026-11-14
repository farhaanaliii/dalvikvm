import java.util.*;

public class BufferMathBehavior {
    static void t(String name, Runnable r) {
        try {
            r.run();
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName());
        }
    }

    public static void main(String[] args) {
        StringBuffer buf = new StringBuffer("hello");
        buf.append(" world").append(42).append(3.5).append(true).append('!');
        System.out.println("buffer: " + buf);
        buf.insert(5, "---");
        System.out.println("buffer insert: " + buf);
        buf.delete(5, 8);
        System.out.println("buffer delete: " + buf);
        buf.replace(0, 5, "HELLO");
        System.out.println("buffer replace: " + buf);
        buf.reverse();
        System.out.println("buffer reverse: " + buf);
        buf.reverse();
        System.out.println("buffer capacity: " + (buf.capacity() >= 16));
        System.out.println("buffer len: " + buf.length() + " charAt: " + buf.charAt(1) + " indexOf: " + buf.indexOf("world") + " substring: " + buf.substring(6, 11));
        buf.setLength(5);
        System.out.println("buffer setLength: " + buf + " len=" + buf.length());
        buf.setLength(8);
        System.out.println("buffer pad: len=" + buf.length() + " c5=" + (int) buf.charAt(5));
        buf.ensureCapacity(100);
        System.out.println("buffer cap100: " + (buf.capacity() >= 100));
        buf.trimToSize();
        System.out.println("buffer trimmed: " + (buf.capacity() >= buf.length()));
        buf.deleteCharAt(0);
        System.out.println("buffer delChar: " + buf);
        buf.setCharAt(0, 'X');
        System.out.println("buffer setChar: " + buf);
        System.out.println("buffer codePoint: " + buf.codePointAt(0));
        StringBuffer empty = new StringBuffer();
        System.out.println("buffer empty cap: " + empty.capacity());
        StringBuffer sized = new StringBuffer(50);
        System.out.println("buffer sized cap: " + sized.capacity());
        t("buffer oob", () -> buf.charAt(999));
        StringBuffer uni = new StringBuffer("a\uD83D\uDE00b");
        System.out.println("buffer uni len: " + uni.length() + " cpCount: " + uni.codePointCount(0, uni.length()));
        uni.reverse();
        System.out.println("buffer uni reversed len: " + uni.length());

        StringBuilder b2 = new StringBuilder();
        b2.appendCodePoint(0x1F600);
        System.out.println("builder cp: len=" + b2.length() + " cp=" + b2.codePointAt(0));
        System.out.println("builder offset: " + b2.offsetByCodePoints(0, 1));
        char[] dst = new char[4];
        new StringBuilder("abcd").getChars(1, 3, dst, 1);
        System.out.println("builder getChars: " + Arrays.toString(dst));
        System.out.println("builder lastIndexOf: " + new StringBuilder("abcabc").lastIndexOf("bc"));
        System.out.println("builder compareTo: " + Integer.signum(new StringBuilder("abc").compareTo(new StringBuilder("abd"))));

        StringBuilder sb1 = new StringBuilder("X");
        sb1.append("hello", 1, 4);
        System.out.println("builder appSub: " + sb1);
        StringBuilder sb2 = new StringBuilder("X");
        sb2.append((CharSequence) null, 0, 4);
        System.out.println("builder appNull: " + sb2);
        StringBuilder sb3 = new StringBuilder("X");
        sb3.append((CharSequence) null, 1, 3);
        System.out.println("builder appNullSub: " + sb3);
        StringBuilder sb4 = new StringBuilder("XY");
        sb4.insert(1, "hello", 1, 4);
        System.out.println("builder insSub: " + sb4);
        StringBuilder sb5 = new StringBuilder("XY");
        sb5.insert(0, (CharSequence) null, 0, 2);
        System.out.println("builder insNullSub: " + sb5);
        StringBuilder sb6 = new StringBuilder("X");
        sb6.append(new StringBuilder("qwerty"), 2, 5);
        System.out.println("builder appSeq: " + sb6);
        StringBuffer sf1 = new StringBuffer("X");
        sf1.append("hello", 1, 4);
        System.out.println("buffer appSub: " + sf1);
        StringBuffer sf2 = new StringBuffer("XY");
        sf2.insert(1, "hello", 1, 4);
        System.out.println("buffer insSub: " + sf2);
        t("builder appEndBig", () -> new StringBuilder("X").append("hi", 0, 5));
        t("builder appStartNeg", () -> new StringBuilder("X").append("hi", -1, 2));
        t("builder insEndBig", () -> new StringBuilder("XY").insert(0, "hi", 0, 5));
        t("builder insOffBig", () -> new StringBuilder("XY").insert(9, "hi", 0, 2));

        System.out.println("floor: " + Math.floor(2.5) + " " + Math.floor(-2.5) + " " + Math.floor(-2.0));
        System.out.println("ceil: " + Math.ceil(2.5) + " " + Math.ceil(-2.5) + " " + Math.ceil(0.0));
        System.out.println("rint: " + Math.rint(2.5) + " " + Math.rint(3.5) + " " + Math.rint(-2.5) + " " + Math.rint(2.4));
        System.out.println("round: " + Math.round(2.5) + " " + Math.round(-2.5) + " " + Math.round(-2.6) + " " + Math.round(Float.NaN) + " " + Math.round(Double.POSITIVE_INFINITY) + " " + Math.round(-1e30));
        System.out.println("floorDiv: " + Math.floorDiv(-7, 2) + " " + Math.floorDiv(7, -2) + " " + Math.floorMod(-7, 2) + " " + Math.floorMod(7, -2));
        System.out.println("floorDiv long: " + Math.floorDiv(-7L, 2L) + " " + Math.floorMod(-7L, 2L));
        t("addExact overflow", () -> Math.addExact(Integer.MAX_VALUE, 1));
        t("mulExact overflow", () -> Math.multiplyExact(100000, 100000));
        t("negExact min", () -> Math.negateExact(Integer.MIN_VALUE));
        t("incExact max", () -> Math.incrementExact(Long.MAX_VALUE));
        t("toIntExact big", () -> Math.toIntExact(3000000000L));
        System.out.println("addExact ok: " + Math.addExact(3, 4) + " subExact: " + Math.subtractExact(3, 4));
        System.out.println("abs min: " + Math.abs(Integer.MIN_VALUE) + " " + Math.abs(Long.MIN_VALUE) + " " + Math.abs(-5));
        System.out.println("max nan: " + Math.max(Double.NaN, 1.0) + " min nan: " + Math.min(1.0, Double.NaN));
        System.out.println("max -0 0: " + Math.max(-0.0, 0.0) + " min: " + Math.min(-0.0, 0.0));
        System.out.println("signum: " + Math.signum(-3.5) + " " + Math.signum(0.0) + " " + Math.signum(Double.NaN));
        System.out.println("ulp: " + Math.ulp(1.0) + " " + Math.ulp(0.0));
        System.out.println("nextUp: " + Math.nextUp(1.0) + " nextDown: " + Math.nextDown(1.0) + " nextAfter: " + Math.nextAfter(1.0, 2.0));
        System.out.println("copySign: " + Math.copySign(3.0, -1.0) + " " + Math.copySign(3.0, 1.0));
        System.out.println("hypot: " + Math.hypot(3, 4));
        System.out.println("ieee: " + Math.IEEEremainder(7, 3) + " " + Math.IEEEremainder(6, 3));
        System.out.println("scalb: " + Math.scalb(1.5, 4));
        System.out.println("getExponent: " + Math.getExponent(8.0) + " " + Math.getExponent(0.5));
        System.out.println("expm1/log1p: " + Math.expm1(0.0) + " " + Math.log1p(0.0));
        System.out.println("pow sqrt: " + Math.pow(2, 10) + " " + Math.sqrt(2) + " " + Math.cbrt(27));
        System.out.println("exp/log: " + Math.exp(1) + " " + Math.log(Math.E) + " " + Math.log10(1000));
        System.out.println("trig: " + Math.sin(0) + " " + Math.cos(0) + " " + Math.tan(0) + " " + Math.asin(1) + " " + Math.atan2(1, 1));
        System.out.println("hyperbolic: " + Math.sinh(0) + " " + Math.cosh(0) + " " + Math.tanh(0));
        System.out.println("toDegrees/Radians: " + Math.toDegrees(Math.PI) + " " + Math.toRadians(180));
        t("floorDiv zero", () -> Math.floorDiv(1, 0));

        System.out.println("parseDouble inf: " + Double.parseDouble("1e310"));
        System.out.println("parseDouble nan: " + Double.parseDouble("NaN"));
        System.out.println("parseDouble hex: " + Double.parseDouble("0x1.8p1"));
        t("parseDouble bad", () -> Double.parseDouble("12x"));
        System.out.println("parseFloat: " + Float.parseFloat("1.5"));
        System.out.println("doubleToLongBits nan: " + (Double.doubleToLongBits(Double.NaN) == 0x7ff8000000000000L));
        System.out.println("longBitsToDouble: " + Double.longBitsToDouble(0x3ff0000000000000L));
        System.out.println("float bits: " + Float.floatToIntBits(1.5f) + " " + Float.intBitsToFloat(0x3fc00000));
        System.out.println("double hex: " + Double.toHexString(10.5));
        System.out.println("double compare: " + Double.compare(0.0, -0.0) + " " + Double.compare(Double.NaN, Double.NaN) + " " + Double.compare(Double.NaN, Double.POSITIVE_INFINITY));
        System.out.println("double sum: " + Double.sum(0.1, 0.2));
        System.out.println("isFinite etc: " + Double.isFinite(1.0) + " " + Double.isInfinite(Double.POSITIVE_INFINITY) + " " + Float.isNaN(Float.NaN));

        System.out.println("char digit: " + Character.digit('a', 16) + " " + Character.digit('9', 10) + " " + Character.digit('x', 16));
        System.out.println("char forDigit: " + Character.forDigit(15, 16) + " " + Character.forDigit(9, 10));
        System.out.println("char case: " + Character.toUpperCase('a') + " " + Character.toLowerCase('Z') + " " + Character.isUpperCase('A') + " " + Character.isLowerCase('a'));
        System.out.println("char types: " + Character.isDigit('5') + " " + Character.isLetter('x') + " " + Character.isWhitespace(' ') + " " + Character.isLetterOrDigit('7') + " " + Character.isSpaceChar('\u00A0'));
        System.out.println("char numeric: " + Character.getNumericValue('5') + " " + Character.getNumericValue('a') + " " + Character.getNumericValue('\u00BD'));
        System.out.println("char type: " + Character.getType('a') + " " + Character.getType('5') + " " + Character.getType(' '));
        System.out.println("char cp: " + Character.charCount(0x1F600) + " " + Character.toCodePoint('\uD83D', '\uDE00'));
        System.out.println("char reverseBytes: " + (int) Character.reverseBytes('a'));
        System.out.println("string cpBefore: " + "a\uD83D\uDE00b".codePointBefore(3));
        System.out.println("string offset: " + "a\uD83D\uDE00b".offsetByCodePoints(0, 2));
    }
}
