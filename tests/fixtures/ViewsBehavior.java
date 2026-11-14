import java.util.*;

public class ViewsBehavior {
    static void t(String name, Runnable r) {
        try {
            r.run();
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName());
        }
    }

    public static void main(String[] args) {
        ArrayList<String> src = new ArrayList<>(Arrays.asList("a", "b", "c"));
        List<String> view = Collections.unmodifiableList(src);
        System.out.println("view: " + view);
        System.out.println("view size: " + view.size());
        System.out.println("view get1: " + view.get(1));
        System.out.println("view contains b: " + view.contains("b"));
        src.add("d");
        System.out.println("view after src add: " + view);
        System.out.println("view equals src: " + view.equals(src));
        t("view.add", () -> view.add("x"));
        t("view.remove", () -> view.remove(0));
        t("view.set", () -> view.set(0, "x"));
        t("view.clear", () -> view.clear());
        t("view.iterator.remove", () -> {
            Iterator<String> it = view.iterator();
            it.next();
            it.remove();
        });
        System.out.println("src intact: " + src);
        src.remove(0);
        System.out.println("src own mutation ok: " + src);

        LinkedHashMap<String, Integer> msrc = new LinkedHashMap<>();
        msrc.put("k", 1);
        Map<String, Integer> mview = Collections.unmodifiableMap(msrc);
        System.out.println("mview: " + mview);
        System.out.println("mview get: " + mview.get("k"));
        msrc.put("k2", 2);
        System.out.println("mview after src put: " + mview);
        t("mview.put", () -> mview.put("x", 9));
        t("mview.remove", () -> mview.remove("k"));
        t("mview.clear", () -> mview.clear());
        System.out.println("msrc intact: " + msrc.size());

        HashSet<String> ssrc = new HashSet<>(Arrays.asList("p", "q"));
        Set<String> sview = Collections.unmodifiableSet(ssrc);
        System.out.println("sview: " + sview);
        t("sview.add", () -> sview.add("z"));
        t("sview.remove", () -> sview.remove("p"));
        System.out.println("ssrc intact: " + ssrc.size());

        List<String> sync = Collections.synchronizedList(new ArrayList<>(Arrays.asList("1", "2")));
        sync.add("3");
        System.out.println("sync mutable: " + sync);

        Collection<String> cview = Collections.unmodifiableCollection(src);
        System.out.println("cview size: " + cview.size());
        t("cview.add", () -> cview.add("x"));

        List<String> sub = view.subList(0, 2);
        System.out.println("view sublist: " + sub);
        t("view sublist set", () -> sub.set(0, "x"));
    }
}
