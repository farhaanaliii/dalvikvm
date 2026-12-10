import java.util.AbstractMap;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.SortedMap;
import java.util.TreeMap;
import java.util.Arrays;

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
    }
}
