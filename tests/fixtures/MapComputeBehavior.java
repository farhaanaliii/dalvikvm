import java.util.*;
import java.util.concurrent.*;
import java.util.function.*;

public class MapComputeBehavior {
    static void t(String label, Runnable r) {
        try { r.run(); } catch (Throwable e) { System.out.println(label + " threw " + e.getClass().getSimpleName()); }
    }
    public static void main(String[] args) {
        // compute basics per receiver
        List<Map<String,Integer>> maps = Arrays.asList(
            new HashMap<String,Integer>(), new LinkedHashMap<String,Integer>(), new WeakHashMap<String,Integer>(), new TreeMap<String,Integer>(),
            new IdentityHashMap<String,Integer>(), new ConcurrentHashMap<String,Integer>(), new ConcurrentSkipListMap<String,Integer>(),
            new Hashtable<String,Integer>());
        for (Map<String,Integer> m : maps) {
            String n = m.getClass().getSimpleName();
            System.out.println(n + " compute absent=" + m.compute("a", (k,v) -> v == null ? 1 : v + 1)
                + " present=" + m.compute("a", (k,v) -> v + 1)
                + " remove=" + m.compute("a", (k,v) -> null) + " size=" + m.size());
        }
        // null value existing
        Map<String,Integer> hm = new HashMap<>(); hm.put("x", null);
        System.out.println("hashmap computeIfAbsent nullVal=" + hm.computeIfAbsent("x", k -> 7) + " get=" + hm.get("x"));
        hm.put("x", null);
        System.out.println("hashmap computeIfPresent nullVal=" + hm.computeIfPresent("x", (k,v) -> 9) + " get=" + hm.get("x"));
        System.out.println("hashmap computeIfPresent absent=" + hm.computeIfPresent("absent", (k,v) -> 9));
        hm.put("x", null);
        System.out.println("hashmap compute nullVal=" + hm.compute("x", (k,v) -> v == null ? 3 : 4));
        hm.put("x", null);
        System.out.println("hashmap merge nullVal=" + hm.merge("x", 5, (a,b) -> a + b));
        // null args
        t("hashmap compute nullFunc", () -> new HashMap<>().compute("a", null));
        t("hashmap computeIfAbsent nullFunc absent", () -> new HashMap<>().computeIfAbsent("a", null));
        Map<String,Integer> hm2 = new HashMap<>(); hm2.put("a", 1);
        t("hashmap computeIfAbsent nullFunc present", () -> hm2.computeIfAbsent("a", null));
        t("hashmap computeIfPresent nullFunc absent", () -> new HashMap<>().computeIfPresent("a", null));
        t("hashmap merge nullVal", () -> new HashMap<String,Integer>().merge("a", null, (a,b) -> a));
        t("hashmap merge nullFunc", () -> new HashMap<String,Integer>().merge("a", 1, null));
        System.out.println("hashmap nullKey compute=" + new HashMap<String,Integer>().compute(null, (k,v) -> 1));
        // CHM nulls
        ConcurrentHashMap<String,Integer> chm = new ConcurrentHashMap<>();
        t("chm compute nullKey", () -> chm.compute(null, (k,v) -> 1));
        t("chm compute nullFunc", () -> chm.compute("a", null));
        t("chm computeIfAbsent nullKey", () -> chm.computeIfAbsent(null, k -> 1));
        t("chm computeIfAbsent nullFunc", () -> chm.computeIfAbsent("a", null));
        t("chm computeIfPresent nullKey", () -> chm.computeIfPresent(null, (k,v) -> 1));
        t("chm merge nullKey", () -> chm.merge(null, 1, (a,b) -> a));
        t("chm merge nullVal", () -> chm.merge("a", null, (a,b) -> a));
        t("chm merge nullFunc", () -> chm.merge("a", 1, null));
        System.out.println("chm computeIfAbsent nullResult=" + chm.computeIfAbsent("z", k -> null) + " contains=" + chm.containsKey("z"));
        // recursive
        t("chm recursive compute", () -> chm.compute("r", (k,v) -> { chm.put("r", 2); return 1; }));
        System.out.println("chm after recursive put get=" + chm.get("r"));
        ConcurrentHashMap<String,Integer> chm2 = new ConcurrentHashMap<>();
        t("chm recursive computeIfAbsent", () -> chm2.computeIfAbsent("r", k -> chm2.computeIfAbsent("r", k2 -> 2)));
        HashMap<String,Integer> hm3 = new HashMap<>();
        t("hashmap recursive computeIfAbsent modify", () -> hm3.computeIfAbsent("r", k -> { hm3.put("other", 2); return 1; }));
        System.out.println("hashmap after recursive modify other=" + hm3.get("other") + " r=" + hm3.get("r"));
        HashMap<String,Integer> hm4 = new HashMap<>(); hm4.put("a", 1);
        t("hashmap compute modify other", () -> hm4.compute("a", (k,v) -> { hm4.put("b", 2); return 3; }));
        System.out.println("hashmap after compute modify a=" + hm4.get("a") + " b=" + hm4.get("b"));
        // exception propagation, no change
        HashMap<String,Integer> hm5 = new HashMap<>(); hm5.put("a", 1);
        t("hashmap compute throws", () -> hm5.compute("a", (k,v) -> { throw new IllegalStateException("boom"); }));
        System.out.println("hashmap after throw a=" + hm5.get("a"));
        // TreeMap / EnumMap / Hashtable null key
        t("treemap compute nullKey", () -> new TreeMap<String,Integer>().compute(null, (k,v) -> 1));
        t("hashtable compute nullKey", () -> new Hashtable<String,Integer>().compute(null, (k,v) -> 1));
        t("hashtable compute nullResult existing", () -> { Hashtable<String,Integer> h = new Hashtable<>(); h.put("a",1); System.out.println("hashtable compute nullResult=" + h.compute("a", (k,v) -> null) + " size=" + h.size()); });
        // unmodifiable / synchronized / empty / immutable
        t("unmodifiable compute", () -> Collections.unmodifiableMap(new HashMap<>()).compute("a", (k,v) -> 1));
        Map<String,Integer> sync = Collections.synchronizedMap(new HashMap<>());
        System.out.println("synchronized compute=" + sync.compute("a", (k,v) -> 1) + " get=" + sync.get("a"));
        t("emptyMap compute", () -> Collections.emptyMap().compute("a", (k,v) -> 1));
        t("singletonMap compute", () -> Collections.singletonMap("a", 1).compute("a", (k,v) -> 2));
        // identity semantics
        IdentityHashMap<String,Integer> ihm = new IdentityHashMap<>();
        String k1 = new String("key"); String k2 = new String("key");
        ihm.put(k1, 1);
        System.out.println("identity compute k2=" + ihm.compute(k2, (k,v) -> v == null ? 2 : 9) + " size=" + ihm.size() + " k1=" + ihm.get(k1) + " k2=" + ihm.get(k2));
        // descending view
        TreeMap<String,Integer> tm = new TreeMap<>(); tm.put("a", 1); tm.put("b", 2);
        NavigableMap<String,Integer> desc = tm.descendingMap();
        System.out.println("descending compute=" + desc.compute("a", (k,v) -> 10) + " backing=" + tm.get("a"));
        System.out.println("descending computeIfPresent=" + desc.computeIfPresent("b", (k,v) -> 20) + " backing=" + tm.get("b"));
        System.out.println("descending merge=" + desc.merge("c", 30, (a,b) -> a + b) + " backing=" + tm.get("c"));
        // guest map default method
        Map<String,Integer> guest = new AbstractMap<String,Integer>() {
            final HashMap<String,Integer> inner = new HashMap<>();
            public Set<Entry<String,Integer>> entrySet() { return inner.entrySet(); }
            public Integer put(String k, Integer v) { return inner.put(k, v); }
            public Integer get(Object k) { return inner.get(k); }
            public Integer remove(Object k) { return inner.remove(k); }
        };
        System.out.println("guest compute=" + guest.compute("a", (k,v) -> 1) + " get=" + guest.get("a")
            + " remove=" + guest.compute("a", (k,v) -> null) + " size=" + guest.size());
        // EnumMap, Properties, Attributes receivers
        EnumMap<Thread.State,Integer> em = new EnumMap<>(Thread.State.class);
        System.out.println("enummap compute=" + em.compute(Thread.State.NEW, (k,v) -> 1) + " get=" + em.get(Thread.State.NEW));
        t("enummap compute nullKey", () -> em.compute(null, (k,v) -> 1));
        Properties props = new Properties();
        System.out.println("properties compute=" + props.compute("k", (k,v) -> "v") + " get=" + props.get("k"));
        java.util.jar.Attributes attrs = new java.util.jar.Attributes();
        java.util.jar.Attributes.Name name = new java.util.jar.Attributes.Name("X-Test");
        System.out.println("attributes compute=" + attrs.compute(name, (k,v) -> "1") + " get=" + attrs.getValue(name));
        // method ref / lambda capture
        HashMap<String,Integer> hm6 = new HashMap<>();
        System.out.println("methodref computeIfAbsent=" + hm6.computeIfAbsent("hello", String::length));
    }
}
