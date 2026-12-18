import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.Map;
import java.util.TreeMap;

public class MapReplaceAllBehavior {
    public static void main(String[] args) {
        Map<String, String> map = new HashMap<>();
        map.put("a", "1");
        map.put("b", "2");
        map.replaceAll((k, v) -> v + k);
        System.out.println(new TreeMap<>(map));

        IdentityHashMap<Object, String> identity = new IdentityHashMap<>();
        Object key = new String("k");
        identity.put(key, "a");
        identity.put(new String("k"), "b");
        identity.replaceAll((k, v) -> v + "!");
        System.out.println(identity.size());
        System.out.println(identity.get(key));

        try {
            map.replaceAll(null);
            System.out.println("no-throw");
        } catch (NullPointerException e) {
            System.out.println("npe");
        }
    }
}
