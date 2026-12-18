import java.util.ArrayDeque;
import java.util.Iterator;
import java.util.LinkedList;
import java.util.TreeSet;
import java.util.List;

public class DescendingIteratorBehavior {
    private static String drain(Iterator<String> iterator) {
        StringBuilder out = new StringBuilder();
        while (iterator.hasNext()) {
            if (!out.isEmpty()) {
                out.append(",");
            }
            out.append(iterator.next());
        }
        return out.toString();
    }

    public static void main(String[] args) {
        ArrayDeque<String> deque = new ArrayDeque<>(List.of("a", "b", "c"));
        System.out.println("deque=" + drain(deque.descendingIterator()));

        LinkedList<String> list = new LinkedList<>(List.of("a", "b", "c"));
        Iterator<String> iterator = list.descendingIterator();
        System.out.println("removeFirst=" + iterator.next());
        iterator.remove();
        System.out.println("afterRemove=" + list + " " + drain(iterator));

        TreeSet<String> set = new TreeSet<>(List.of("a", "c", "b"));
        System.out.println("set=" + drain(set.descendingIterator()));
    }
}
