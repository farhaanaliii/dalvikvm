public class StringsBehavior {
    interface R { void run() throws Exception; }
    static void t(String label, R r) {
        try { r.run(); } catch (Exception e) { System.out.println(label + " threw " + e.getClass().getSimpleName()); }
    }
    public static void main(String[] args) {
        String s = "Hello World";
        t("substring-oob", () -> System.out.println("substring-oob: " + s.substring(2, 99)));
        t("substring-neg", () -> System.out.println("substring-neg: " + s.substring(-1)));
        t("charAt-neg", () -> System.out.println("charAt-neg: " + (int) s.charAt(-1)));
        t("charAt-oob", () -> System.out.println("charAt-oob: " + (int) s.charAt(50)));
        System.out.println("charAt-ok: " + (int) s.charAt(1));
        System.out.println("indexOf-miss: " + s.indexOf("z"));
        System.out.println("lastIndexOf: " + s.lastIndexOf("l"));
        System.out.println("replace: " + s.replace('l', 'L'));
        System.out.println("replaceStr: " + s.replace("World", "There"));
        System.out.println("split-len: " + "a,b,c".split(",").length);
        System.out.println("split-trail: " + "a,b,".split(",").length);
        System.out.println("upper: " + s.toUpperCase());
        System.out.println("lower: " + s.toLowerCase());
        System.out.println("trim: [" + "  hi  ".trim() + "]");
        t("repeat", () -> System.out.println("repeat: " + "ab".repeat(3)));
        t("isBlank", () -> System.out.println("isBlank: " + "   ".isBlank()));
        System.out.println("compareTo: " + Integer.signum("abc".compareTo("abd")) + "," + Integer.signum("abd".compareTo("abc")) + "," + "abc".compareTo("abc"));
        System.out.println("equalsIgnoreCase: " + "HeLLo".equalsIgnoreCase("hello"));
        t("concat-null", () -> System.out.println("concat-null: " + s.concat(null)));
        System.out.println("valueOf-obj-null: " + String.valueOf((Object) null));
        System.out.println("valueOf-int: " + String.valueOf(42));
        System.out.println("valueOf-charr: " + String.valueOf(new char[] {'x', 'y'}));
        System.out.println("join: " + String.join("-", "a", "b", "c"));
        t("join-null-elem", () -> System.out.println("join-null-elem: " + String.join("-", "a", null)));
        t("format1", () -> System.out.println("format1: " + String.format("%d-%s", 42, "x")));
        t("format2", () -> System.out.println("format2: " + String.format("%05d", 42)));
        t("format3", () -> System.out.println("format3: " + String.format("%.2f", 3.14159)));
        t("format4", () -> System.out.println("format4: " + String.format("%x", 255)));
        t("format5", () -> System.out.println("format5: " + String.format("%-6s|", "ab")));
        t("format-bad", () -> System.out.println("format-bad: " + String.format("%q", 1)));
        t("getChars-oob", () -> { char[] dst = new char[4]; "hello".getChars(0, 5, dst, 0); System.out.println("getChars-oob: ok"); });
        StringBuilder sb = new StringBuilder("abcdef");
        t("sb-delete-mid", () -> { StringBuilder b = new StringBuilder("abcdef"); b.delete(1, 3); System.out.println("sb-delete-mid: " + b); });
        t("sb-delete-clamp", () -> { StringBuilder b = new StringBuilder("abcdef"); b.delete(2, 99); System.out.println("sb-delete-clamp: " + b); });
        t("sb-delete-rev", () -> { StringBuilder b = new StringBuilder("abcdef"); b.delete(4, 2); System.out.println("sb-delete-rev: " + b); });
        t("sb-setCharAt-oob", () -> { StringBuilder b = new StringBuilder("abc"); b.setCharAt(9, 'x'); System.out.println("sb-setCharAt-oob: " + b); });
        t("sb-setLength-neg", () -> { StringBuilder b = new StringBuilder("abc"); b.setLength(-1); System.out.println("sb-setLength-neg: " + b); });
        t("sb-reverse", () -> System.out.println("sb-reverse: " + new StringBuilder("abc").reverse()));
        System.out.println("sb-append-null: " + new StringBuilder().append((String) null));
        System.out.println("sb-capacity: " + (new StringBuilder("abc").capacity() >= 16));
        System.out.println("sb-toString: " + sb);
        System.out.println("subSequence: " + "android:allowBackup,android:label".subSequence(8, 19));
        System.out.println("subSequence-empty: [" + "abc".subSequence(2, 2) + "]");
        t("subSequence-oob", () -> System.out.println("subSequence-oob: " + "abc".subSequence(2, 9)));
        t("subSequence-rev", () -> System.out.println("subSequence-rev: " + "abc".subSequence(2, 1)));
    }
}
