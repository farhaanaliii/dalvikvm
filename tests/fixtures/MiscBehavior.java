import java.util.*;
public class MiscBehavior {
    interface R { void run() throws Exception; }
    static void t(String label, R r) {
        try { r.run(); } catch (Exception e) { System.out.println(label + " threw " + e.getClass().getSimpleName()); }
    }
    public static void main(String[] args) {
        int[] src = {1, 2, 3};
        int[] dst = new int[3];
        System.arraycopy(src, 0, dst, 0, 3);
        System.out.println("arraycopy-ok: " + Arrays.toString(dst));
        t("arraycopy-null", () -> System.arraycopy(null, 0, dst, 0, 1));
        t("arraycopy-oob", () -> System.arraycopy(src, 0, dst, 0, 9));
        t("arraycopy-neglen", () -> System.arraycopy(src, 0, dst, 0, -1));
        t("arraycopy-store", () -> { Object[] o = new Integer[2]; System.arraycopy(new String[] {"x"}, 0, o, 0, 1); System.out.println("arraycopy-store: ok"); });
        t("arraycopy-prim-mismatch", () -> System.arraycopy(new int[] {1}, 0, new long[1], 0, 1));
        System.out.println("identityHash-stable: " + (System.identityHashCode("x") == System.identityHashCode("x")));
        t("class-forName", () -> System.out.println("class-forName: " + Class.forName("java.lang.String").getSimpleName()));
        t("class-forName-bad", () -> System.out.println("class-forName-bad: " + Class.forName("no.such.Clazz")));
        System.out.println("string-class-name: " + "x".getClass().getName());
        System.out.println("int-class-name: " + Integer.class.getName());
        t("instanceof-str", () -> System.out.println("instanceof: " + ("x" instanceof String) + "," + ("x" instanceof Object)));
        Thread t0 = Thread.currentThread();
        System.out.println("thread-name-nonempty: " + (t0.getName() != null && !t0.getName().isEmpty()));
        t("sleep0", () -> { Thread.sleep(1); System.out.println("sleep0: ok"); });
        StringTokenizer st = new StringTokenizer("a,b,c", ",");
        System.out.println("tokenizer: " + st.countTokens() + "," + st.nextToken() + "," + st.nextToken());
        t("uuid-format", () -> { String u = UUID.randomUUID().toString(); System.out.println("uuid-format: " + (u.length() == 36 && u.charAt(8) == '-')); });
        BitSet bs = new BitSet();
        bs.set(3); bs.set(65);
        System.out.println("bitset: " + bs.get(3) + "," + bs.get(4) + "," + bs.cardinality() + "," + bs.length());
        t("base64", () -> System.out.println("base64: " + Base64.getEncoder().encodeToString("hello".getBytes("UTF-8"))));
        t("base64-dec", () -> System.out.println("base64-dec: " + new String(Base64.getDecoder().decode("aGVsbG8="), "UTF-8")));
    }
}
