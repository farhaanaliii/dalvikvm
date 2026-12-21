import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.concurrent.ConcurrentSkipListMap;
import java.util.concurrent.ConcurrentSkipListSet;

public class NavigableCollectionsBehavior {
    public static void main(String[] args) {
        TreeSet<String> reverse = new TreeSet<>(Comparator.reverseOrder());
        reverse.addAll(List.of("a", "c", "b"));
        System.out.println("reverse=" + reverse + " " + reverse.size() + " " + reverse.contains("b"));

        ConcurrentSkipListSet<String> skipReverse = new ConcurrentSkipListSet<>(Comparator.reverseOrder());
        skipReverse.addAll(List.of("a", "c", "b"));
        System.out.println("skipReverse=" + skipReverse);

        TreeSet<Integer> set = new TreeSet<>(List.of(1, 3, 5, 7));
        System.out.println("navigable=" + set.lower(5) + " " + set.floor(5) + " " + set.ceiling(4) + " " + set.higher(5));
        System.out.println("ranges=" + set.headSet(5) + " " + set.tailSet(5) + " " + set.subSet(3, 7));

        TreeMap<Integer, String> map = new TreeMap<>();
        map.put(1, "a");
        map.put(3, "c");
        map.put(5, "e");
        System.out.println("mapNav=" + map.lowerKey(5) + " " + map.floorKey(4) + " " + map.ceilingKey(4) + " " + map.higherKey(3));
        System.out.println("mapRanges=" + map.headMap(5) + " " + map.tailMap(3) + " " + map.subMap(1, 5));

        System.out.println("descending=" + map.descendingMap() + " first=" + map.descendingMap().firstKey()
            + " last=" + map.descendingMap().lastKey() + " get=" + map.descendingMap().get(3)
            + " comparatorNull=" + (map.comparator() == null)
            + " descendingComparatorNull=" + (map.descendingMap().comparator() == null));
        java.util.NavigableMap<Integer, String> descending = map.descendingMap();
        descending.put(4, "d");
        descending.put(0, "z");
        System.out.println("descendingPut=" + descending + " remove=" + descending.remove(4) + " " + descending);
        System.out.println("liveOriginal=" + map);
        map.put(6, "f");
        System.out.println("liveDescending=" + descending + " first=" + descending.firstKey());
        descending.remove(6);
        System.out.println("liveAfterRemove=" + map);
        System.out.println("descendingDescending=" + descending.descendingMap()
            + " comparatorNull=" + (descending.descendingMap().comparator() == null));
        TreeMap<String, Integer> byLength = new TreeMap<>(Comparator.comparingInt(String::length));
        byLength.put("a", 1);
        byLength.put("ccc", 3);
        byLength.put("bb", 2);
        System.out.println("customDescending=" + byLength.descendingMap()
            + " back=" + byLength.descendingMap().descendingMap());
        List<Integer> numbers = new ArrayList<>(List.of(1, 3, 2));
        numbers.sort(Comparator.<Integer>naturalOrder().reversed());
        System.out.println("reversedComparator=" + numbers);
        numbers.sort(Collections.reverseOrder());
        System.out.println("collectionsReverseOrder=" + numbers);

        ConcurrentSkipListMap<Integer, String> skipMap = new ConcurrentSkipListMap<>(map);
        skipMap.put(2, "b");
        System.out.println("skipMap=" + skipMap + " " + skipMap.firstKey() + " " + skipMap.lastKey());

        List<String> list = new ArrayList<>(List.of("a", "b", "c", "d"));
        Collections.rotate(list, 1);
        System.out.println("rotate=" + list);
        System.out.println("disjoint=" + Collections.disjoint(List.of("a"), List.of("b")));
        System.out.println("subListIndex=" + Collections.indexOfSubList(List.of("a", "b", "c"), List.of("b", "c")));
        System.out.println("binarySearch=" + Arrays.binarySearch(new String[] {"a", "c", "e"}, "c") + " " + Arrays.binarySearch(new int[] {1, 3, 5}, 4));

        Comparator<String> nullsFirst = Comparator.nullsFirst(Comparator.naturalOrder());
        Comparator<String> nullsLast = Comparator.nullsLast(Comparator.reverseOrder());
        System.out.println("nullsFirst=" + nullsFirst.compare(null, "a") + " " + nullsFirst.compare("a", null) + " " + nullsFirst.compare(null, null) + " " + nullsFirst.compare("b", "a"));
        System.out.println("nullsLast=" + nullsLast.compare(null, "a") + " " + nullsLast.compare("a", null) + " " + nullsLast.compare("b", "a"));
        System.out.println("nullsReversed=" + nullsFirst.reversed().compare(null, "a") + " " + nullsFirst.reversed().compare("b", "a"));
        List<String> withNull = new ArrayList<>(Arrays.asList("b", null, "a"));
        withNull.sort(nullsFirst);
        System.out.println("nullsSorted=" + withNull);
    }
}
