import java.util.AbstractList;
import java.util.AbstractSet;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.EnumMap;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Hashtable;
import java.util.IdentityHashMap;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.LinkedList;
import java.util.List;
import java.util.Map;
import java.util.PriorityQueue;
import java.util.Properties;
import java.util.Stack;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.Vector;
import java.util.WeakHashMap;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentSkipListMap;
import java.util.concurrent.ConcurrentSkipListSet;

public class CollectionMapToStringBehavior {
    enum Day { MON, TUE }

    static class MyList extends ArrayList<String> {
    }

    static class MyMap extends HashMap<String, Integer> {
    }

    static class CustomList extends AbstractList<String> {
        private final String[] items = { "a", "b" };
        public String get(int index) { return items[index]; }
        public int size() { return items.length; }
    }

    static class CustomSet extends AbstractSet<String> {
        private final List<String> items = Arrays.asList("a", "b");
        public Iterator<String> iterator() { return items.iterator(); }
        public int size() { return items.size(); }
    }

    public static void main(String[] args) {
        MyList arrayList = new MyList();
        arrayList.addAll(Arrays.asList("a", "b"));
        System.out.println("arrayList=" + arrayList);
        System.out.println("linkedList=" + new LinkedList<String>(Arrays.asList("a", "b")));
        System.out.println("vector=" + new Vector<String>(Arrays.asList("a", "b")));
        Stack<String> stack = new Stack<String>();
        stack.push("a");
        stack.push("b");
        System.out.println("stack=" + stack);
        System.out.println("arrayDeque=" + new ArrayDeque<String>(Arrays.asList("a", "b")));
        System.out.println("hashSet=" + new HashSet<String>(Arrays.asList("a")));
        System.out.println("linkedHashSet=" + new LinkedHashSet<String>(Arrays.asList("b", "a")));
        System.out.println("treeSet=" + new TreeSet<String>(Arrays.asList("b", "a")));
        System.out.println("skipSet=" + new ConcurrentSkipListSet<String>(Arrays.asList("b", "a")));
        PriorityQueue<String> queue = new PriorityQueue<String>();
        queue.add("a");
        queue.add("b");
        System.out.println("priorityQueue=" + queue);
        System.out.println("customList=" + new CustomList());
        System.out.println("customSet=" + new CustomSet());
        System.out.println("emptyList=" + new ArrayList<String>() + " emptySet=" + new TreeSet<String>());

        MyMap hashMap = new MyMap();
        hashMap.put("a", 1);
        System.out.println("hashMap=" + hashMap + " keySet=" + hashMap.keySet()
            + " values=" + hashMap.values() + " entrySet=" + hashMap.entrySet());
        LinkedHashMap<String, Integer> linked = new LinkedHashMap<String, Integer>();
        linked.put("b", 2);
        linked.put("a", 1);
        System.out.println("linkedHashMap=" + linked);
        TreeMap<String, Integer> tree = new TreeMap<String, Integer>();
        tree.put("b", 2);
        tree.put("a", 1);
        System.out.println("treeMap=" + tree + " keySet=" + tree.keySet()
            + " descendingMap=" + tree.descendingMap()
            + " descendingKeySet=" + tree.descendingMap().keySet());
        ConcurrentSkipListMap<String, Integer> skip = new ConcurrentSkipListMap<String, Integer>();
        skip.put("b", 2);
        skip.put("a", 1);
        System.out.println("skipMap=" + skip);
        Hashtable<String, Integer> hashtable = new Hashtable<String, Integer>();
        hashtable.put("a", 1);
        System.out.println("hashtable=" + hashtable);
        Properties properties = new Properties();
        properties.setProperty("a", "1");
        System.out.println("properties=" + properties);
        EnumMap<Day, Integer> enumMap = new EnumMap<Day, Integer>(Day.class);
        enumMap.put(Day.TUE, 2);
        enumMap.put(Day.MON, 1);
        System.out.println("enumMap=" + enumMap);
        IdentityHashMap<String, Integer> identity = new IdentityHashMap<String, Integer>();
        identity.put("a", 1);
        System.out.println("identityHashMap=" + identity);
        WeakHashMap<String, Integer> weak = new WeakHashMap<String, Integer>();
        weak.put("a", 1);
        System.out.println("weakHashMap=" + weak);
        ConcurrentHashMap<String, Integer> concurrent = new ConcurrentHashMap<String, Integer>();
        concurrent.put("a", 1);
        System.out.println("concurrentHashMap=" + concurrent);
        System.out.println("emptyMap=" + new HashMap<String, Integer>());

        List<Object> selfList = new ArrayList<Object>();
        selfList.add("a");
        selfList.add(selfList);
        System.out.println("selfList=" + selfList);
        Map<String, Object> selfMap = new HashMap<String, Object>();
        selfMap.put("self", selfMap);
        System.out.println("selfMap=" + selfMap);
        System.out.println("done");
    }
}
