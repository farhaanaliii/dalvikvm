import java.util.AbstractMap;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.SortedMap;
import java.util.TreeMap;
import java.util.Arrays;
import java.util.Collection;
import java.util.HashMap;
import java.util.Iterator;

public class CustomMapBehavior {
    static class CustomMap extends AbstractMap<String, Integer> {
        private final TreeMap<String, Integer> backing = new TreeMap<>();

        public Set<Map.Entry<String, Integer>> entrySet() {
            return backing.entrySet();
        }

        public Integer put(String key, Integer value) {
            return backing.put(key, value);
        }
    }

    public static void main(String[] args) {
        CustomMap map = new CustomMap();
        for (int i = 0; i < 31; i++) {
            map.put("F" + i, i);
        }
        int[] count = {0};
        map.forEach((key, value) -> count[0]++);
        System.out.println("custom size=" + map.size() + " forEach=" + count[0]
                + " get=" + map.get("F30") + " contains=" + map.containsKey("F30")
                + " missing=" + map.containsKey("nope") + " orDefault=" + map.getOrDefault("nope", -1));

        SortedMap<String, Integer> sorted = new TreeMap<>();
        for (int i = 0; i < 31; i++) {
            sorted.put("F" + i, i);
        }
        int[] sortedCount = {0};
        sorted.forEach((key, value) -> sortedCount[0]++);
        System.out.println("sorted size=" + sorted.size() + " forEach=" + sortedCount[0]);

        System.out.println("objectsHash=" + Objects.hash("[Ljava/lang/String;", "x")
                + " equals=" + Objects.equals("a", "a") + " isNull=" + Objects.isNull(null));
        System.out.println("parallel=" + Arrays.asList("b", "a").parallelStream().sorted().count()
                + " streamParallel=" + Arrays.asList("b", "a").stream().parallel().count());

        CustomMap registry = new CustomMap();
        System.out.println("putIfAbsent=" + registry.putIfAbsent("a", 0)
                + " " + registry.putIfAbsent("b", 1)
                + " again=" + registry.putIfAbsent("a", 99)
                + " size=" + registry.size() + " getA=" + registry.get("a"));
        String[] byIndex = new String[registry.size()];
        registry.forEach((key, value) -> byIndex[value] = key);
        System.out.println("byIndex=" + byIndex.length + " " + byIndex[0] + " " + byIndex[1]);
        System.out.println("compute=" + registry.computeIfAbsent("c", key -> 2)
                + " " + registry.computeIfAbsent("c", key -> 99)
                + " present=" + registry.computeIfPresent("c", (key, value) -> value + 10)
                + " merge=" + registry.merge("c", 1, Integer::sum)
                + " size=" + registry.size() + " getC=" + registry.get("c"));
        System.out.println("remove=" + registry.remove("c")
                + " size=" + registry.size() + " getC=" + registry.get("c")
                + " removeMissing=" + registry.remove("nope"));
        Iterator<Integer> values = registry.values().iterator();
        while (values.hasNext()) {
            if (values.next() == 0) {
                values.remove();
            }
        }
        System.out.println("valuesRemove size=" + registry.size() + " getA=" + registry.get("a")
                + " getB=" + registry.get("b"));
        HashMap<String, Integer> live = new HashMap<>();
        live.put("x", 1);
        live.put("y", 2);
        Collection<Integer> liveValues = live.values();
        java.util.Set<String> liveKeys = live.keySet();
        java.util.Set<Map.Entry<String, Integer>> liveEntries = live.entrySet();
        System.out.println("liveView before values=" + liveValues.size() + " keys=" + liveKeys.size()
                + " entries=" + liveEntries.size() + " empty=" + liveValues.isEmpty());
        live.remove("x");
        live.put("z", 3);
        System.out.println("liveView after values=" + liveValues.size() + " keys=" + liveKeys.size()
                + " entries=" + liveEntries.size() + " hasZ=" + liveKeys.contains("z")
                + " hasX=" + liveKeys.contains("x"));
        live.clear();
        System.out.println("liveView cleared values=" + liveValues.size() + " empty=" + liveValues.isEmpty()
                + " keysEmpty=" + liveKeys.isEmpty() + " entriesEmpty=" + liveEntries.isEmpty());
    }
}
