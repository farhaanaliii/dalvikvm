import java.util.Arrays;
import java.util.concurrent.ConcurrentSkipListSet;

public class ConcurrentSkipListSetBehavior {
    public static void main(String[] args) {
        ConcurrentSkipListSet<Integer> set = new ConcurrentSkipListSet<>();
        System.out.println(set.add(3));
        System.out.println(set.add(1));
        System.out.println(set.add(3));
        System.out.println(set);
        System.out.println(set.size());
        System.out.println(set.contains(1));
        System.out.println(set.first());
        System.out.println(set.last());
        ConcurrentSkipListSet<String> words = new ConcurrentSkipListSet<>(Arrays.asList("b", "a"));
        System.out.println(words);
        try {
            set.add(null);
            System.out.println("no-throw");
        } catch (NullPointerException e) {
            System.out.println("npe");
        }
    }
}
