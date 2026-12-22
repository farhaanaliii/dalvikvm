import java.util.AbstractMap;
import java.util.ArrayDeque;
import java.util.Arrays;
import java.util.Iterator;
import java.util.LinkedList;
import java.util.Map;
import java.util.TreeSet;
import java.util.concurrent.ConcurrentSkipListSet;
import java.util.function.Function;
import java.util.function.UnaryOperator;
import java.util.stream.IntStream;
import java.util.stream.Stream;

public class EntryStreamDispatchBehavior {
    static class MyDeque extends ArrayDeque<String> {
    }

    static class MyTreeSet extends TreeSet<String> {
    }

    static String drain(Iterator<String> iterator) {
        StringBuilder out = new StringBuilder();
        while (iterator.hasNext()) {
            if (out.length() > 0) {
                out.append(",");
            }
            out.append(iterator.next());
        }
        return out.toString();
    }

    public static void main(String[] args) {
        AbstractMap.SimpleEntry<String, Integer> entry =
            new AbstractMap.SimpleEntry<String, Integer>("a", 1);
        System.out.println("entry toString=" + entry + " hash=" + entry.hashCode()
            + " expectedHash=" + ("a".hashCode() ^ Integer.valueOf(1).hashCode()));
        System.out.println("entry setValue old=" + entry.setValue(2)
            + " now=" + entry + " hash=" + entry.hashCode());
        AbstractMap.SimpleImmutableEntry<String, Integer> immutable =
            new AbstractMap.SimpleImmutableEntry<String, Integer>("b", 3);
        System.out.println("immutable toString=" + immutable + " hash=" + immutable.hashCode()
            + " key=" + immutable.getKey() + " value=" + immutable.getValue());
        Map.Entry<String, Integer> nullEntry =
            new AbstractMap.SimpleEntry<String, Integer>(null, null);
        System.out.println("null entry toString=" + nullEntry + " hash=" + nullEntry.hashCode());

        MyDeque deque = new MyDeque();
        deque.add("a");
        deque.add("b");
        deque.add("c");
        System.out.println("deque descending=" + drain(deque.descendingIterator()));
        LinkedList<String> list = new LinkedList<String>(Arrays.asList("a", "b", "c"));
        System.out.println("linked descending=" + drain(list.descendingIterator()));
        MyTreeSet tree = new MyTreeSet();
        tree.addAll(Arrays.asList("c", "a", "b"));
        System.out.println("tree descending=" + drain(tree.descendingIterator()));
        ConcurrentSkipListSet<String> skip =
            new ConcurrentSkipListSet<String>(Arrays.asList("c", "a", "b"));
        System.out.println("skip descending=" + drain(skip.descendingIterator()));

        Stream<Integer> stream = Arrays.asList(1, 2, 3).stream();
        System.out.println("stream parallel before=" + stream.isParallel());
        System.out.println("stream parallel=" + stream.parallel().isParallel()
            + " sequential=" + stream.sequential().isParallel());
        System.out.println("streamOf parallel=" + Stream.of(1, 2).parallel().isParallel()
            + " sequential=" + Stream.of(1, 2).parallel().sequential().isParallel());
        IntStream ints = IntStream.range(0, 3);
        System.out.println("intStream parallel=" + ints.parallel().isParallel()
            + " sequential=" + ints.sequential().isParallel());

        UnaryOperator<String> identity = UnaryOperator.identity();
        System.out.println("unary identity=" + identity.apply("x"));
        Function<String, String> functionIdentity = Function.identity();
        System.out.println("function identity=" + functionIdentity.apply("y"));
        System.out.println("done");
    }
}
