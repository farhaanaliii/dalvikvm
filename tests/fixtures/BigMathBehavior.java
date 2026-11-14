import java.math.*;
import java.util.*;

public class BigMathBehavior {
    static void t(String name, Runnable r) {
        try {
            r.run();
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName());
        }
    }

    public static void main(String[] args) {
        BigInteger a = new BigInteger("123456789012345678901234567890");
        BigInteger b = new BigInteger("98765432109876543210");
        System.out.println("a+b: " + a.add(b));
        System.out.println("a-b: " + a.subtract(b));
        System.out.println("a*b: " + a.multiply(b));
        System.out.println("a/b: " + a.divide(b));
        System.out.println("a%b: " + a.remainder(b));
        BigInteger[] dr = a.divideAndRemainder(b);
        System.out.println("divmod: " + dr[0] + " , " + dr[1]);
        System.out.println("neg a/b: " + a.negate().divide(b));
        System.out.println("neg a%b: " + a.negate().remainder(b));
        System.out.println("pow: " + b.pow(7));
        System.out.println("pow0: " + b.pow(0));
        System.out.println("gcd: " + a.gcd(b));
        System.out.println("mod: " + a.mod(b));
        t("mod neg modulus", () -> a.mod(b.negate()));
        System.out.println("modPow: " + BigInteger.valueOf(65).modPow(BigInteger.valueOf(17), BigInteger.valueOf(3233)));
        System.out.println("modInverse: " + BigInteger.valueOf(17).modInverse(BigInteger.valueOf(3120)));
        t("modInverse none", () -> BigInteger.valueOf(6).modInverse(BigInteger.valueOf(10)));
        System.out.println("signum neg: " + a.negate().signum());
        System.out.println("signum zero: " + BigInteger.ZERO.signum());
        System.out.println("abs: " + a.negate().abs());
        System.out.println("min: " + a.min(b));
        System.out.println("max: " + a.max(b));
        System.out.println("cmp: " + a.compareTo(b) + " " + b.compareTo(a) + " " + a.compareTo(a));
        System.out.println("shiftL: " + b.shiftLeft(13));
        System.out.println("shiftR: " + a.shiftRight(17));
        System.out.println("shiftR neg: " + a.negate().shiftRight(17));
        System.out.println("shiftL negdist: " + b.shiftLeft(-3));
        BigInteger x = new BigInteger("123456789ABCDEF", 16);
        System.out.println("hex parse: " + x);
        System.out.println("toString16: " + x.toString(16));
        System.out.println("toString36: " + x.toString(36));
        System.out.println("toString2 neg: " + BigInteger.valueOf(-23).toString(2));
        t("parse garbage", () -> new BigInteger("12a3"));
        t("parse empty", () -> new BigInteger(""));
        t("parse radix 37", () -> new BigInteger("10", 37));
        t("parse radix ok", () -> System.out.println("radix36: " + new BigInteger("zz", 36)));
        t("ctor empty bytes", () -> new BigInteger(new byte[0]));
        t("ctor signum mismatch", () -> new BigInteger(0, new byte[]{5}));
        t("ctor signum mag", () -> System.out.println("signum ctor: " + new BigInteger(-1, new byte[]{0, 5})));
        System.out.println("byte ctor: " + new BigInteger(new byte[]{-1, 0, 1}));
        System.out.println("toByteArray: " + Arrays.toString(a.toByteArray()));
        System.out.println("toByteArray -1: " + Arrays.toString(BigInteger.valueOf(-1).toByteArray()));
        System.out.println("toByteArray 0: " + Arrays.toString(BigInteger.ZERO.toByteArray()));
        System.out.println("and: " + a.and(b));
        System.out.println("or: " + a.or(b));
        System.out.println("xor: " + a.xor(b));
        System.out.println("not: " + BigInteger.valueOf(5).not());
        System.out.println("andNot: " + a.andNot(b));
        System.out.println("and neg: " + BigInteger.valueOf(-100).and(BigInteger.valueOf(60)));
        System.out.println("testBit: " + a.testBit(0) + " " + a.testBit(1) + " " + BigInteger.valueOf(-8).testBit(3));
        System.out.println("setBit: " + BigInteger.ZERO.setBit(10));
        System.out.println("clearBit: " + a.clearBit(1));
        System.out.println("flipBit neg: " + BigInteger.valueOf(-8).flipBit(1));
        for (int v = -16; v <= 16; v++) {
            BigInteger bv = BigInteger.valueOf(v);
            System.out.println("bits " + v + ": len=" + bv.bitLength() + " count=" + bv.bitCount() + " lowest=" + bv.getLowestSetBit());
        }
        System.out.println("lowest zero: " + BigInteger.ZERO.getLowestSetBit());
        System.out.println("hash 1: " + BigInteger.ONE.hashCode());
        System.out.println("hash 256: " + BigInteger.valueOf(256).hashCode());
        System.out.println("hash -1: " + BigInteger.valueOf(-1).hashCode());
        System.out.println("hash 2^32+2: " + new BigInteger("4294967298").hashCode());
        System.out.println("hash big: " + a.hashCode());
        System.out.println("hash big neg: " + a.negate().hashCode());
        System.out.println("intValue big: " + a.intValue());
        System.out.println("longValue big: " + a.longValue());
        System.out.println("intValue 2^31: " + new BigInteger("2147483648").intValue());
        t("intValueExact big", () -> a.intValueExact());
        t("intValueExact ok", () -> System.out.println("exact ok: " + BigInteger.valueOf(-42).intValueExact()));
        t("longValueExact big", () -> a.longValueExact());
        System.out.println("byteValue: " + new BigInteger("511").byteValue());
        System.out.println("shortValue: " + new BigInteger("131071").shortValue());
        System.out.println("doubleValue: " + a.doubleValue());
        System.out.println("floatValue: " + a.floatValue());
        System.out.println("doubleValue huge: " + new BigInteger("1" + "0".repeat(400)).doubleValue());
        System.out.println("equals non-bigint: " + a.equals("x"));
        System.out.println("ZERO ONE TEN: " + BigInteger.ZERO + " " + BigInteger.ONE + " " + BigInteger.TEN);

        Random rnd = new Random(42);
        for (int i = 0; i < 40; i++) {
            BigInteger p = new BigInteger(80, rnd);
            BigInteger q = new BigInteger(40, rnd).add(BigInteger.ONE);
            if (rnd.nextBoolean()) p = p.negate();
            System.out.println("rnd" + i + ": sum=" + p.add(q) + " prod=" + p.multiply(q) + " div=" + p.divide(q) + " rem=" + p.remainder(q) + " gcd=" + p.gcd(q) + " cmp=" + p.compareTo(q) + " hash=" + p.hashCode());
        }

        BigDecimal d1 = new BigDecimal("123456789.987654321");
        BigDecimal d2 = new BigDecimal("0.0000012345");
        System.out.println("d add: " + d1.add(d2));
        System.out.println("d sub: " + d1.subtract(d2));
        System.out.println("d mul: " + d1.multiply(d2));
        System.out.println("d mul str: " + d1.multiply(d2).toPlainString());
        System.out.println("d div exact: " + new BigDecimal("1").divide(new BigDecimal("8")));
        System.out.println("d div 10/4: " + new BigDecimal("10").divide(new BigDecimal("4")));
        t("d div nonterm", () -> new BigDecimal("1").divide(new BigDecimal("3")));
        System.out.println("d div mode: " + new BigDecimal("1").divide(new BigDecimal("3"), RoundingMode.HALF_UP));
        System.out.println("d div mode scale: " + new BigDecimal("1").divide(new BigDecimal("3"), 10, RoundingMode.HALF_EVEN));
        System.out.println("d div mc: " + new BigDecimal("1").divide(new BigDecimal("3"), MathContext.DECIMAL32));
        System.out.println("d div mc custom: " + new BigDecimal("2").divide(new BigDecimal("3"), new MathContext(5, RoundingMode.HALF_EVEN)));
        System.out.println("d div mc unlimited nonterm: " + new BigDecimal("1").divide(new BigDecimal("8"), MathContext.UNLIMITED));
        t("d div mc unlimited throw", () -> new BigDecimal("1").divide(new BigDecimal("3"), MathContext.UNLIMITED));
        t("d parse bad", () -> new BigDecimal("1.2.3"));
        t("d parse empty", () -> new BigDecimal(""));
        t("d parse e only", () -> new BigDecimal("1E"));
        System.out.println("d parse .5: " + new BigDecimal(".5"));
        System.out.println("d parse 1E+3: " + new BigDecimal("1E+3"));
        System.out.println("d double ctor: " + new BigDecimal(0.1));
        System.out.println("d valueOf double: " + BigDecimal.valueOf(0.1));
        System.out.println("d long ctor: " + new BigDecimal(-9876543210L));
        System.out.println("d bigint ctor: " + new BigDecimal(a, 4));
        String[] strs = {"0", "0.00", "-0.00", "1", "1.0", "1.00", "1000", "1E+3", "1E+7", "123E-2", "0.001", "0.000001", "0.0000001", "1234567E-10", "-987.65", "6.022E+23", "0.5", "5E-1"};
        for (String s : strs) {
            BigDecimal bd = new BigDecimal(s);
            System.out.println("str " + s + ": toString=" + bd + " plain=" + bd.toPlainString() + " eng=" + bd.toEngineeringString() + " scale=" + bd.scale() + " prec=" + bd.precision() + " unscaled=" + bd.unscaledValue() + " hash=" + bd.hashCode());
        }
        System.out.println("d strip: " + new BigDecimal("1.2300").stripTrailingZeros() + " | " + new BigDecimal("1000").stripTrailingZeros() + " | " + new BigDecimal("0.000").stripTrailingZeros() + " | " + new BigDecimal("6.00E+3").stripTrailingZeros());
        System.out.println("d setScale down: " + d1.setScale(2, RoundingMode.HALF_UP));
        System.out.println("d setScale up: " + d1.setScale(15));
        t("d setScale unnecessary", () -> d1.setScale(2, RoundingMode.UNNECESSARY));
        System.out.println("d setScale neg: " + new BigDecimal("12345").setScale(-2, RoundingMode.HALF_UP));
        System.out.println("d movePoint: " + d1.movePointLeft(3) + " | " + d1.movePointRight(2));
        System.out.println("d pow: " + new BigDecimal("1.5").pow(3));
        t("d pow neg", () -> System.out.println("d pow neg: " + new BigDecimal("2").pow(-2)));
        t("d pow neg nonterm", () -> new BigDecimal("3").pow(-1));
        System.out.println("d cmp vs eq: " + new BigDecimal("1.0").compareTo(new BigDecimal("1.00")) + " " + new BigDecimal("1.0").equals(new BigDecimal("1.00")));
        System.out.println("d signum: " + new BigDecimal("-0.001").signum() + " " + new BigDecimal("0.00").signum());
        System.out.println("d ulp: " + d1.ulp());
        System.out.println("d intValue: " + d1.intValue());
        t("d intValueExact frac", () -> d1.intValueExact());
        System.out.println("d intValueExact: " + new BigDecimal("42.0").intValueExact());
        System.out.println("d doubleValue: " + d1.doubleValue());
        System.out.println("d toBigInt: " + d1.toBigInteger());
        t("d toBigIntExact frac", () -> d1.toBigIntegerExact());
        System.out.println("d integral div: " + new BigDecimal("10").divideToIntegralValue(new BigDecimal("3")));
        System.out.println("d remainder: " + new BigDecimal("10").remainder(new BigDecimal("3")));
        System.out.println("d ZERO ONE TEN: " + BigDecimal.ZERO + " " + BigDecimal.ONE + " " + BigDecimal.TEN);
        System.out.println("mc props: " + MathContext.DECIMAL64.getPrecision() + " " + MathContext.DECIMAL64.getRoundingMode());
        System.out.println("mc str: " + new MathContext("precision=7 roundingMode=HALF_DOWN"));
        Random r2 = new Random(7);
        for (int i = 0; i < 30; i++) {
            BigDecimal p = new BigDecimal(new BigInteger(50, r2), r2.nextInt(12));
            BigDecimal q = new BigDecimal(new BigInteger(30, r2).add(BigInteger.ONE), r2.nextInt(8));
            System.out.println("drnd" + i + ": sum=" + p.add(q) + " prod=" + p.multiply(q) + " cmp=" + p.compareTo(q) + " div10=" + p.divide(q, 10, RoundingMode.HALF_EVEN) + " hash=" + p.hashCode());
        }
    }
}
