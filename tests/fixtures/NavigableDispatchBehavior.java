import java.util.Arrays;
import java.util.Comparator;
import java.util.NavigableMap;
import java.util.NavigableSet;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.concurrent.ConcurrentSkipListMap;
import java.util.concurrent.ConcurrentSkipListSet;

public class NavigableDispatchBehavior {
    static class MyTreeSet extends TreeSet<Integer> {
    }

    static class MyTreeMap extends TreeMap<Integer, String> {
    }

    static void exerciseSet(String label, NavigableSet<Integer> set) {
        System.out.println(label + " lower=" + set.lower(5) + " floor=" + set.floor(5)
            + " ceiling=" + set.ceiling(4) + " higher=" + set.higher(5)
            + " lowerNone=" + set.lower(1) + " higherNone=" + set.higher(7));
        System.out.println(label + " head=" + set.headSet(5) + " headIncl=" + set.headSet(5, true)
            + " tail=" + set.tailSet(5) + " tailExcl=" + set.tailSet(5, false)
            + " sub=" + set.subSet(3, 7) + " subIncl=" + set.subSet(3, false, 7, true));
        System.out.println(label + " descendingSize=" + set.descendingSet().size()
            + " descendingContains=" + set.descendingSet().contains(5)
            + " descendingDescendingSize=" + set.descendingSet().descendingSet().size());
        String nullError;
        try {
            set.lower(null);
            nullError = "accepted";
        } catch (NullPointerException e) {
            nullError = e.getClass().getSimpleName();
        }
        System.out.println(label + " lower null=" + nullError);
    }

    static void exerciseMap(String label, NavigableMap<Integer, String> map) {
        System.out.println(label + " lowerKey=" + map.lowerKey(5) + " floorKey=" + map.floorKey(4)
            + " ceilingKey=" + map.ceilingKey(4) + " higherKey=" + map.higherKey(3)
            + " lowerNone=" + map.lowerKey(1) + " higherNone=" + map.higherKey(5));
        System.out.println(label + " head=" + map.headMap(5) + " headIncl=" + map.headMap(5, true)
            + " tail=" + map.tailMap(3) + " tailExcl=" + map.tailMap(3, false)
            + " sub=" + map.subMap(1, 5) + " subIncl=" + map.subMap(1, false, 5, true));
        System.out.println(label + " descending=" + map.descendingMap()
            + " descendingDescending=" + map.descendingMap().descendingMap()
            + " comparatorNull=" + (map.comparator() == null)
            + " descendingComparatorNull=" + (map.descendingMap().comparator() == null));
        String nullError;
        try {
            map.lowerKey(null);
            nullError = "accepted";
        } catch (NullPointerException e) {
            nullError = e.getClass().getSimpleName();
        }
        System.out.println(label + " lowerKey null=" + nullError);
    }

    public static void main(String[] args) {
        MyTreeSet treeSet = new MyTreeSet();
        treeSet.addAll(Arrays.asList(1, 3, 5, 7));
        exerciseSet("treeSet", treeSet);
        exerciseSet("skipSet", new ConcurrentSkipListSet<Integer>(Arrays.asList(1, 3, 5, 7)));

        MyTreeMap treeMap = new MyTreeMap();
        treeMap.put(1, "a");
        treeMap.put(3, "c");
        treeMap.put(5, "e");
        exerciseMap("treeMap", treeMap);
        ConcurrentSkipListMap<Integer, String> skipMap = new ConcurrentSkipListMap<Integer, String>();
        skipMap.put(1, "a");
        skipMap.put(3, "c");
        skipMap.put(5, "e");
        exerciseMap("skipMap", skipMap);

        TreeSet<Integer> reversedSet = new TreeSet<Integer>(Comparator.<Integer>reverseOrder());
        reversedSet.addAll(Arrays.asList(1, 3, 5));
        System.out.println("reversedSet=" + reversedSet
            + " lower=" + reversedSet.lower(3) + " higher=" + reversedSet.higher(3));
        TreeMap<Integer, String> reversedMap =
            new TreeMap<Integer, String>(Comparator.<Integer>reverseOrder());
        reversedMap.put(1, "a");
        reversedMap.put(3, "c");
        System.out.println("reversedMap=" + reversedMap
            + " comparatorSign=" + Integer.signum(reversedMap.comparator().compare(1, 2))
            + " descending=" + reversedMap.descendingMap());
        ConcurrentSkipListMap<Integer, String> reversedSkip =
            new ConcurrentSkipListMap<Integer, String>(Comparator.<Integer>reverseOrder());
        reversedSkip.put(1, "a");
        reversedSkip.put(3, "c");
        System.out.println("reversedSkip=" + reversedSkip
            + " comparatorSign=" + Integer.signum(reversedSkip.comparator().compare(1, 2)));
        System.out.println("done");
    }
}
