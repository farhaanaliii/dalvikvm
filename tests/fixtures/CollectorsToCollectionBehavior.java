import java.util.Arrays;
import java.util.TreeSet;
import java.util.concurrent.ConcurrentSkipListSet;
import java.util.stream.Collectors;

public class CollectorsToCollectionBehavior {
    public static void main(String[] args) {
        System.out.println(Arrays.asList("b", "a", "b").stream()
                .collect(Collectors.toCollection(() -> new TreeSet<String>())));
        System.out.println(Arrays.asList(3, 1, 2, 2).stream()
                .collect(Collectors.toCollection(() -> new ConcurrentSkipListSet<Integer>())));
        try {
            System.out.println(Arrays.asList("a").stream().collect(Collectors.toCollection(null)));
        } catch (NullPointerException e) {
            System.out.println("npe");
        }
    }
}
