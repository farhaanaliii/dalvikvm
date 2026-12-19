import java.util.AbstractList;
import java.util.AbstractMap;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.Spliterator;
import java.util.function.Consumer;
import java.util.stream.Collectors;
import java.util.stream.StreamSupport;

final class PrimitiveOverloadMap extends AbstractMap<Integer, String> {
    private final Map<Integer, String> backing = new HashMap<>();

    public String get(int key) {
        return "int-get";
    }

    public String remove(int key) {
        return "int-remove";
    }

    @Override
    public String get(Object key) {
        return backing.get(key);
    }

    @Override
    public String put(Integer key, String value) {
        return backing.put(key, value);
    }

    @Override
    public String remove(Object key) {
        return backing.remove(key);
    }

    @Override
    public Set<Map.Entry<Integer, String>> entrySet() {
        return backing.entrySet();
    }
}

final class IntList extends AbstractList<Integer> {
    private final int[] values;

    IntList(int... values) {
        this.values = values;
    }

    @Override
    public Integer get(int index) {
        return values[index];
    }

    @Override
    public Integer set(int index, Integer value) {
        int old = values[index];
        values[index] = value;
        return old;
    }

    @Override
    public int size() {
        return values.length;
    }
}

final class MappingSpliterator implements Spliterator<String> {
    private final Iterator<String> iterator;
    private final int size;

    MappingSpliterator(List<String> values) {
        this.iterator = values.iterator();
        this.size = values.size();
    }

    @Override
    public boolean tryAdvance(Consumer<? super String> action) {
        if (!iterator.hasNext()) {
            return false;
        }
        action.accept(iterator.next().toUpperCase());
        return true;
    }

    @Override
    public Spliterator<String> trySplit() {
        return null;
    }

    @Override
    public long estimateSize() {
        return size;
    }

    @Override
    public int characteristics() {
        return Spliterator.ORDERED;
    }
}

public class DexCollectionDelegationBehavior {
    public static void main(String[] args) {
        PrimitiveOverloadMap map = new PrimitiveOverloadMap();
        System.out.println("compute=" + map.computeIfAbsent(1, key -> "one"));
        System.out.println("computeAgain=" + map.computeIfAbsent(1, key -> "other"));
        System.out.println("putIfAbsent=" + map.putIfAbsent(1, "other"));
        System.out.println("putIfAbsentNew=" + map.putIfAbsent(2, "two"));
        map.replaceAll((key, value) -> value + "!");
        System.out.println("mapGet1=" + map.get(1));
        System.out.println("mapGetObject=" + map.get(Integer.valueOf(2)));
        System.out.println("mapSize=" + map.size());

        Map<Integer, Map<Integer, String>> outer = new LinkedHashMap<>();
        for (int i = 0; i < 3; i++) {
            Map<Integer, String> inner = new LinkedHashMap<>();
            inner.put(0, "a");
            inner.put(1, "b");
            outer.put(i, inner);
        }
        Iterator<Map.Entry<Integer, Map<Integer, String>>> outerIt = outer.entrySet().iterator();
        int outerSeen = 0;
        while (outerIt.hasNext()) {
            Map.Entry<Integer, Map<Integer, String>> entry = outerIt.next();
            outerSeen++;
            Iterator<Map.Entry<Integer, String>> innerIt = entry.getValue().entrySet().iterator();
            while (innerIt.hasNext()) {
                innerIt.next();
                innerIt.remove();
            }
            outerIt.remove();
        }
        System.out.println("nestedOuterSeen=" + outerSeen);
        System.out.println("nestedOuterEmpty=" + outer.isEmpty());

        IntList ints = new IntList(5, 1, 4, 2, 3);
        ints.sort(Comparator.naturalOrder());
        System.out.println("intListSorted=" + ints);
        Collections.sort(ints, Comparator.reverseOrder());
        System.out.println("intListReversed=" + ints);

        Map<String, Integer> viewMap = new HashMap<>();
        viewMap.put("a", 1);
        viewMap.put("b", 2);
        viewMap.put("c", 3);
        boolean entryRemoved = viewMap.entrySet().removeIf(entry -> entry.getValue() == 2);
        System.out.println("entryRemoveIf=" + entryRemoved + " size=" + viewMap.size() + " hasB=" + viewMap.containsKey("b"));
        boolean keyRemoved = viewMap.keySet().removeIf(key -> key.equals("a"));
        System.out.println("keyRemoveIf=" + keyRemoved + " size=" + viewMap.size() + " hasA=" + viewMap.containsKey("a"));
        boolean valueRemoved = viewMap.values().removeIf(value -> value == 3);
        System.out.println("valueRemoveIf=" + valueRemoved + " empty=" + viewMap.isEmpty());

        List<String> words = Arrays.asList("a", "b", "c");
        Spliterator<String> spliterator = words.spliterator();
        System.out.println("spliteratorSize=" + spliterator.estimateSize());
        System.out.println("spliteratorSized=" + spliterator.hasCharacteristics(Spliterator.SIZED));
        StringBuilder advanced = new StringBuilder();
        boolean first = spliterator.tryAdvance(advanced::append);
        System.out.println("spliteratorFirst=" + first + " value=" + advanced + " remaining=" + spliterator.estimateSize());
        System.out.println("spliteratorStream=" + StreamSupport.stream(spliterator, false).collect(Collectors.toList()));
        System.out.println("streamSpliterator=" + words.stream().spliterator().estimateSize());
        System.out.println("dexSpliterator=" + StreamSupport.stream(new MappingSpliterator(words), false).collect(Collectors.toList()));
        List<String> collected = new ArrayList<>();
        SpliteratorsIterator(words, collected);
        System.out.println("spliteratorsIterator=" + collected);
    }

    private static void SpliteratorsIterator(List<String> words, List<String> collected) {
        Iterator<String> iterator = java.util.Spliterators.iterator(new MappingSpliterator(words));
        while (iterator.hasNext()) {
            collected.add(iterator.next());
        }
    }
}
