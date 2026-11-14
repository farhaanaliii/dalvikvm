import java.util.*;
public class CollectionsBehavior {
    interface R { void run() throws Exception; }
    static void t(String label, R r) {
        try { r.run(); } catch (Exception e) { System.out.println(label + " threw " + e.getClass().getSimpleName()); }
    }
    public static void main(String[] args) {
        ArrayList<String> list = new ArrayList<>(Arrays.asList("a", "b", "c"));
        System.out.println("list-toString: " + list);
        System.out.println("empty-toString: " + new ArrayList<>());
        System.out.println("linked-toString: " + new LinkedList<>(Arrays.asList("x", "y")));
        HashMap<String, Integer> one = new HashMap<>();
        one.put("k", 7);
        System.out.println("map1-toString: " + one);
        TreeMap<String, Integer> tm = new TreeMap<>();
        tm.put("b", 2); tm.put("a", 1);
        System.out.println("treemap-toString: " + tm);
        System.out.println("intArr-toString: " + Arrays.toString(new int[] {1, 2, 3}));
        System.out.println("strArr-toString: " + Arrays.toString(new String[] {"x", "y"}));
        System.out.println("boolArr-toString: " + Arrays.toString(new boolean[] {true, false}));
        System.out.println("charArr-toString: " + Arrays.toString(new char[] {'a', 'b'}));
        System.out.println("longArr-toString: " + Arrays.toString(new long[] {5L}));
        System.out.println("doubleArr-toString: " + Arrays.toString(new double[] {1.5}));
        System.out.println("nullArr-toString: " + Arrays.toString((int[]) null));
        System.out.println("deepToString: " + Arrays.deepToString(new Object[] {new int[] {1, 2}, "z"}));
        System.out.println("objectsToString-null: " + Objects.toString(null));
        System.out.println("objectsToString-def: " + Objects.toString(null, "def"));
        System.out.println("objectsToString-val: " + Objects.toString("v"));
        System.out.println("objectsEquals: " + Objects.equals("a", "a") + "," + Objects.equals(null, null) + "," + Objects.equals("a", null));
        System.out.println("objectsHashCode-null: " + Objects.hashCode(null));
        t("requireNonNull", () -> System.out.println("requireNonNull: " + Objects.requireNonNull(null)));
        System.out.println("copyOf-pad: " + Arrays.toString(Arrays.copyOf(new int[] {1, 2}, 4)));
        System.out.println("copyOfRange: " + Arrays.toString(Arrays.copyOfRange(new int[] {1, 2, 3, 4}, 1, 3)));
        ArrayList<String> work = new ArrayList<>(Arrays.asList("pear", "apple", "kiwi"));
        Collections.sort(work);
        System.out.println("sorted: " + work);
        Collections.reverse(work);
        System.out.println("reversed: " + work);
        System.out.println("collMax: " + Collections.max(work));
        System.out.println("collMin: " + Collections.min(work));
        System.out.println("frequency: " + Collections.frequency(Arrays.asList("a", "b", "a"), "a"));
        System.out.println("binarySearch-hit: " + Collections.binarySearch(Arrays.asList("a", "b", "c"), "b"));
        System.out.println("binarySearch-miss: " + Collections.binarySearch(Arrays.asList("a", "b", "c"), "bb"));
        t("list-get-oob", () -> System.out.println("list-get-oob: " + list.get(9)));
        t("list-remove-oob", () -> System.out.println("list-remove-oob: " + list.remove(9)));
        System.out.println("list-indexOf-miss: " + list.indexOf("zz"));
        HashMap<String, Integer> map = new HashMap<>();
        map.put("a", 1);
        System.out.println("map-put-return: " + map.put("a", 2));
        System.out.println("map-get-miss: " + map.get("zz"));
        System.out.println("map-remove-return: " + map.remove("a"));
        System.out.println("map-size-after: " + map.size());
        t("emptyList-add", () -> { Collections.emptyList().add("x"); System.out.println("emptyList-add: ok"); });
        t("asList-add", () -> { Arrays.asList(1, 2).add(3); System.out.println("asList-add: ok"); });
        t("arrSort", () -> { int[] a = {5, 2, 9, 1}; Arrays.sort(a); System.out.println("arrSort: " + Arrays.toString(a)); });
        t("arrSortStr", () -> { String[] a = {"pear", "apple"}; Arrays.sort(a); System.out.println("arrSortStr: " + Arrays.toString(a)); });
        t("arrFill", () -> { int[] a = new int[3]; Arrays.fill(a, 7); System.out.println("arrFill: " + Arrays.toString(a)); });
        System.out.println("arrEquals: " + Arrays.equals(new int[] {1, 2}, new int[] {1, 2}) + "," + Arrays.equals(new int[] {1}, new int[] {2}));
        t("list-subList", () -> System.out.println("list-subList: " + list.subList(1, 3)));
        t("set-add-dup", () -> { HashSet<String> hs = new HashSet<>(); System.out.println("set-add-dup: " + hs.add("a") + "," + hs.add("a") + "," + hs.size()); });
    }
}
