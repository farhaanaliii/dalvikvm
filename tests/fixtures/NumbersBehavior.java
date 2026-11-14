import java.util.*;
public class NumbersBehavior {
    interface R { void run() throws Exception; }
    static void t(String label, R r) {
        try { r.run(); } catch (Exception e) { System.out.println(label + " threw " + e.getClass().getSimpleName()); }
    }
    public static void main(String[] args) {
        t("parseInt-abc", () -> System.out.println("parseInt-abc: " + Integer.parseInt("abc")));
        t("parseInt-empty", () -> System.out.println("parseInt-empty: " + Integer.parseInt("")));
        t("parseInt-overflow", () -> System.out.println("parseInt-overflow: " + Integer.parseInt("2147483648")));
        t("parseInt-space", () -> System.out.println("parseInt-space: " + Integer.parseInt(" 12")));
        t("parseInt-hex16", () -> System.out.println("parseInt-hex16: " + Integer.parseInt("ff", 16)));
        t("parseInt-neg", () -> System.out.println("parseInt-neg: " + Integer.parseInt("-42")));
        t("parseLong-xyz", () -> System.out.println("parseLong-xyz: " + Long.parseLong("xyz")));
        t("parseLong-ok", () -> System.out.println("parseLong-ok: " + Long.parseLong("123456789012")));
        t("parseDouble-abc", () -> System.out.println("parseDouble-abc: " + Double.parseDouble("abc")));
        t("parseDouble-exp", () -> System.out.println("parseDouble-exp: " + Double.parseDouble("1e3")));
        t("parseDouble-NaN", () -> System.out.println("parseDouble-NaN: " + Double.parseDouble("NaN")));
        t("parseFloat-empty", () -> System.out.println("parseFloat-empty: " + Float.parseFloat("")));
        t("parseByte-128", () -> System.out.println("parseByte-128: " + Byte.parseByte("128")));
        t("parseShort-32768", () -> System.out.println("parseShort-32768: " + Short.parseShort("32768")));
        t("valueOfInt-abc", () -> System.out.println("valueOfInt-abc: " + Integer.valueOf("abc")));
        t("valueOfDouble-ok", () -> System.out.println("valueOfDouble-ok: " + Double.valueOf("2.5")));
        System.out.println("parseBoolean-yes: " + Boolean.parseBoolean("yes"));
        System.out.println("parseBoolean-true: " + Boolean.parseBoolean("true"));
        System.out.println("intToString: " + Integer.toString(-5));
        System.out.println("hexString: " + Integer.toHexString(255));
        System.out.println("absMin: " + Math.abs(Integer.MIN_VALUE));
        System.out.println("round25: " + Math.round(2.5));
        System.out.println("roundNeg25: " + Math.round(-2.5));
        System.out.println("floorDiv: " + Math.floorDiv(-7, 2));
        System.out.println("floorMod: " + Math.floorMod(-7, 2));
        System.out.println("sqrtNeg: " + Math.sqrt(-1));
        System.out.println("pow: " + Math.pow(2, 10));
        System.out.println("intCompare: " + Integer.compare(3, 5) + "," + Integer.compare(5, 3) + "," + Integer.compare(3, 3));
        System.out.println("signum: " + Integer.signum(-9) + "," + Integer.signum(0) + "," + Integer.signum(4));
        System.out.println("doubleToString: " + Double.toString(0.1));
        System.out.println("floatToString: " + Float.toString(0.5f));
        Random rnd = new Random(42);
        System.out.println("random1: " + rnd.nextInt());
        System.out.println("random2: " + rnd.nextInt(100));
        System.out.println("random3: " + rnd.nextLong());
        System.out.println("random4: " + (rnd.nextDouble() == 0.7275636800328681d));
    }
}
