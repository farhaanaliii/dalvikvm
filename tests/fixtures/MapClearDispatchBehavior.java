import java.security.Provider;
import java.util.Collections;
import java.util.EnumMap;
import java.util.HashMap;
import java.util.Hashtable;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Properties;
import java.util.TreeMap;
import java.util.WeakHashMap;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentSkipListMap;
import java.util.jar.Attributes;

public class MapClearDispatchBehavior {
    enum Day { MON, TUE }

    static class MyProvider extends Provider {
        MyProvider() {
            super("TestProvider", 1.0, "test info");
        }
    }

    static class MyMap extends HashMap<String, Integer> {
    }

    static void exercise(String label, Map<String, Integer> map) {
        map.put("a", 1);
        System.out.println(label + " emptyBefore=" + map.isEmpty() + " size=" + map.size());
        map.clear();
        System.out.println(label + " emptyAfter=" + map.isEmpty() + " size=" + map.size());
    }

    public static void main(String[] args) {
        exercise("hashMap", new MyMap());
        exercise("linkedHashMap", new LinkedHashMap<String, Integer>());
        exercise("treeMap", new TreeMap<String, Integer>());
        exercise("skipMap", new ConcurrentSkipListMap<String, Integer>());
        exercise("hashtable", new Hashtable<String, Integer>());
        exercise("identityHashMap", new IdentityHashMap<String, Integer>());
        exercise("weakHashMap", new WeakHashMap<String, Integer>());
        exercise("concurrentHashMap", new ConcurrentHashMap<String, Integer>());

        EnumMap<Day, Integer> enumMap = new EnumMap<Day, Integer>(Day.class);
        enumMap.put(Day.MON, 1);
        System.out.println("enumMap emptyBefore=" + enumMap.isEmpty() + " size=" + enumMap.size());
        enumMap.clear();
        System.out.println("enumMap emptyAfter=" + enumMap.isEmpty() + " size=" + enumMap.size());

        Properties properties = new Properties();
        properties.setProperty("a", "1");
        System.out.println("properties emptyBefore=" + properties.isEmpty() + " size=" + properties.size());
        properties.clear();
        System.out.println("properties emptyAfter=" + properties.isEmpty() + " size=" + properties.size());

        Attributes attributes = new Attributes();
        attributes.put(Attributes.Name.MANIFEST_VERSION, "1.0");
        System.out.println("attributes emptyBefore=" + attributes.isEmpty() + " size=" + attributes.size());
        attributes.clear();
        System.out.println("attributes emptyAfter=" + attributes.isEmpty() + " size=" + attributes.size());

        MyProvider provider = new MyProvider();
        provider.put("a", "1");
        System.out.println("provider emptyBefore=" + provider.isEmpty() + " value=" + provider.get("a"));
        provider.clear();
        System.out.println("provider valueAfterClear=" + provider.get("a"));

        TreeMap<String, Integer> tree = new TreeMap<String, Integer>();
        tree.put("a", 1);
        tree.put("b", 2);
        Map<String, Integer> descending = tree.descendingMap();
        System.out.println("descending emptyBefore=" + descending.isEmpty() + " size=" + descending.size());
        descending.clear();
        System.out.println("descending emptyAfter=" + descending.isEmpty()
            + " originalEmpty=" + tree.isEmpty() + " originalSize=" + tree.size());

        TreeMap<String, Integer> ranged = new TreeMap<String, Integer>();
        ranged.put("a", 1);
        ranged.put("b", 2);
        Map<String, Integer> head = ranged.headMap("b");
        System.out.println("headMap emptyBefore=" + head.isEmpty() + " size=" + head.size());
        head.clear();
        System.out.println("headMap emptyAfter=" + head.isEmpty());

        Map<String, Integer> backing = new HashMap<String, Integer>();
        backing.put("a", 1);
        Map<String, Integer> unmodifiable = Collections.unmodifiableMap(backing);
        String unmodifiableError;
        try {
            unmodifiable.clear();
            unmodifiableError = "accepted";
        } catch (UnsupportedOperationException e) {
            unmodifiableError = e.getClass().getSimpleName();
        }
        System.out.println("unmodifiable clear=" + unmodifiableError
            + " empty=" + unmodifiable.isEmpty() + " backingSize=" + backing.size());

        Map<String, Integer> empty = Collections.emptyMap();
        String emptyError;
        try {
            empty.clear();
            emptyError = "accepted";
        } catch (UnsupportedOperationException e) {
            emptyError = e.getClass().getSimpleName();
        }
        System.out.println("emptyMap clear=" + emptyError + " empty=" + empty.isEmpty());
        System.out.println("done");
    }
}
