import java.util.AbstractMap;
import java.util.AbstractSet;
import java.util.Collections;
import java.util.EnumMap;
import java.util.HashMap;
import java.util.Hashtable;
import java.util.IdentityHashMap;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;
import java.util.StringJoiner;
import java.util.TreeMap;
import java.util.WeakHashMap;
import java.util.concurrent.ConcurrentHashMap;

public class MapCopyBehavior {
    enum Key { BACKEND, MODE }

    static class ImmutableMap extends AbstractMap<String, Object> {
        private final Object[] pairs;

        ImmutableMap(Object... pairs) {
            this.pairs = pairs;
        }

        public Set<Map.Entry<String, Object>> entrySet() {
            return new AbstractSet<Map.Entry<String, Object>>() {
                public Iterator<Map.Entry<String, Object>> iterator() {
                    return new Iterator<Map.Entry<String, Object>>() {
                        int index = 0;

                        public boolean hasNext() {
                            return index < pairs.length;
                        }

                        public Map.Entry<String, Object> next() {
                            Map.Entry<String, Object> entry =
                                    new SimpleEntry<>((String) pairs[index], pairs[index + 1]);
                            index += 2;
                            return entry;
                        }
                    };
                }

                public int size() {
                    return pairs.length / 2;
                }
            };
        }

        public int size() {
            return pairs.length / 2;
        }
    }

    public static void main(String[] args) {
        Map<String, Integer> source = new TreeMap<>();
        source.put("backend", 1);
        source.put("mode", 2);
        source.put("version", 3);
        System.out.println("hashCopy=" + new HashMap<>(source).size() + ":" + new HashMap<>(source).get("mode"));
        System.out.println("linkedCopy=" + new LinkedHashMap<>(source));
        System.out.println("treeCopy=" + new TreeMap<>(source).size());
        System.out.println("weakCopy=" + new WeakHashMap<>(source).size());
        System.out.println("identityCopy=" + new IdentityHashMap<>(source).size());
        System.out.println("concurrentCopy=" + new ConcurrentHashMap<>(source).size());
        System.out.println("hashtableCopy=" + new Hashtable<>(source).size());
        EnumMap<Key, Integer> enumMap = new EnumMap<>(Key.class);
        enumMap.put(Key.BACKEND, 1);
        enumMap.put(Key.MODE, 2);
        System.out.println("enumCopy=" + new EnumMap<>(enumMap));
        System.out.println("singleton=" + Collections.singletonMap("backend", "dex"));

        ImmutableMap immutable = new ImmutableMap("backend", "dex", "min-api", 21, "version", "1");
        System.out.println("immutable size=" + immutable.size() + " empty=" + immutable.isEmpty());
        System.out.println("immutable entries=" + immutable.entrySet());
        System.out.println("immutable keys=" + immutable.keySet());
        System.out.println("immutable values=" + immutable.values());
        System.out.println("immutable stream=" + immutable.entrySet().stream().count());
        Map<String, Object> putAll = new TreeMap<>();
        putAll.putAll(immutable);
        System.out.println("putAll=" + putAll);
        System.out.println("copyFromView=" + new TreeMap<>(Collections.unmodifiableMap(immutable)));

        StringJoiner joiner = new StringJoiner(",", "[", "]");
        joiner.add("a").add("b");
        System.out.println("joiner=" + joiner + " length=" + joiner.length());
        StringJoiner empty = new StringJoiner(",", "[", "]");
        empty.setEmptyValue("none");
        System.out.println("joinerEmpty=" + empty);
        StringJoiner merged = new StringJoiner("-");
        merged.add("x").merge(joiner);
        System.out.println("joinerMerged=" + merged);
    }
}
