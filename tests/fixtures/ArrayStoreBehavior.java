interface Greeter { }
class Base { }
class Impl extends Base implements Greeter { }
public class ArrayStoreBehavior {
    static void t(String label, Runnable r) {
        try { r.run(); System.out.println(label + ": ok"); } catch (Exception e) { System.out.println(label + " threw " + e.getClass().getSimpleName()); }
    }
    public static void main(String[] args) {
        t("str-to-obj", () -> System.arraycopy(new String[] {"a"}, 0, new Object[1], 0, 1));
        t("str-to-charseq", () -> System.arraycopy(new String[] {"a"}, 0, new CharSequence[1], 0, 1));
        t("int-to-number", () -> System.arraycopy(new Integer[] {1}, 0, new Number[1], 0, 1));
        t("int-to-obj", () -> System.arraycopy(new Integer[] {1}, 0, new Object[1], 0, 1));
        t("str-to-str", () -> System.arraycopy(new String[] {"a"}, 0, new String[1], 0, 1));
        t("impl-to-greeter", () -> System.arraycopy(new Impl[] {new Impl()}, 0, new Greeter[1], 0, 1));
        t("impl-to-base", () -> System.arraycopy(new Impl[] {new Impl()}, 0, new Base[1], 0, 1));
        t("obj-to-str", () -> System.arraycopy(new Object[] {"a"}, 0, new String[1], 0, 1));
    }
}
