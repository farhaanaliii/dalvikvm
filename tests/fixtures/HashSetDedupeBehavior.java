import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;

public class HashSetDedupeBehavior {
    public static void main(String[] args) {
        List<Integer> list = new ArrayList<>();
        list.add(Integer.valueOf(1000));
        list.add(Integer.valueOf(46));
        list.add(Integer.valueOf(1000));
        list.add(Integer.valueOf(46));
        HashSet<Integer> set = new HashSet<>(list);
        List<Integer> sorted = new ArrayList<>(set);
        Collections.sort(sorted);
        System.out.println("set=" + sorted);
        System.out.println("addDup=" + set.add(Integer.valueOf(1000)));
        System.out.println("addNew=" + set.add(Integer.valueOf(7)));
        System.out.println("size=" + set.size());
        HashSet<String> words = new HashSet<>();
        words.add(new String("alpha"));
        System.out.println("wordDup=" + words.add(new String("alpha")));
        System.out.println("contains=" + set.contains(Integer.valueOf(46)));
    }
}
