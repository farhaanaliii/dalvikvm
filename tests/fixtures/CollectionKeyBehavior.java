import java.nio.charset.StandardCharsets;
import java.util.AbstractList;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.BitSet;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.PriorityQueue;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.concurrent.ConcurrentHashMap;

public class CollectionKeyBehavior {
    static abstract class Item {
        volatile int b = -1;

        abstract int compute();

        public final int hashCode() {
            int h = b;
            if (h == -1) {
                h = compute();
                if (h == -1) {
                    h = 0;
                }
                b = h;
            }
            return h;
        }

        public final boolean equals(Object o) {
            return this == o || eq(o);
        }

        abstract boolean eq(Object o);
    }

    static class Type extends Item {
        final String f;

        Type(String f) {
            this.f = f;
        }

        int compute() {
            return f.hashCode();
        }

        boolean eq(Object o) {
            return o instanceof Type && f.equals(((Type) o).f);
        }
    }

    static class TypeList {
        final Type[] b;

        TypeList(Type... v) {
            b = v;
        }

        public int hashCode() {
            return Arrays.hashCode(b);
        }

        public boolean equals(Object o) {
            return o instanceof TypeList && Arrays.equals(b, ((TypeList) o).b);
        }
    }

    static class IList extends AbstractList<Type> {
        final Object[] elems;

        IList(Object[] e) {
            elems = e;
        }

        public Type get(int i) {
            return (Type) elems[i];
        }

        public int size() {
            return elems.length;
        }
    }

    public static void main(String[] args) {
        Map<Object, Integer> map = new HashMap<>();
        map.putIfAbsent(List.of("I", "I", "I"), 1);
        map.putIfAbsent(List.of("I", "I", "I"), 2);
        map.putIfAbsent(Set.of("a", "b"), 3);
        map.putIfAbsent(Set.of("b", "a"), 4);
        map.putIfAbsent(new ArrayList<>(List.of("x")), 5);
        map.putIfAbsent(new ArrayList<>(List.of("x")), 6);
        System.out.println("nativeKeys=" + map.size());

        Map<IList, Integer> ilistMap = new HashMap<>();
        for (int i = 0; i < 10; i++) {
            ilistMap.putIfAbsent(new IList(new Object[] {new Type("I"), new Type("I")}), i);
        }
        System.out.println("abstractListKey=" + ilistMap.size());

        Type hashed = new Type("I");
        hashed.hashCode();
        Type unhashed = new Type("I");
        System.out.println("arraysEq=" + Arrays.equals(new Type[] {hashed}, new Type[] {unhashed}));
        System.out.println("arraysHash=" + (Arrays.hashCode(new Type[] {hashed}) == Arrays.hashCode(new Type[] {unhashed})));
        System.out.println("objectsEq=" + Objects.equals(hashed, unhashed));
        System.out.println("objectsHash=" + (Objects.hashCode(hashed) == Objects.hashCode(unhashed)));
        System.out.println("deepEq=" + Arrays.deepEquals(new Object[] {new Type[] {hashed}}, new Object[] {new Type[] {unhashed}}));
        System.out.println("listEq=" + List.of(hashed).equals(List.of(unhashed)));
        System.out.println("listHash=" + (List.of(hashed).hashCode() == List.of(unhashed).hashCode()));
        System.out.println("setEq=" + Set.of(hashed).equals(Set.of(unhashed)));

        Map<TypeList, TypeList> intern = new ConcurrentHashMap<>();
        for (int i = 0; i < 100; i++) {
            Type t = new Type("I");
            if (i % 2 == 0) {
                t.hashCode();
            }
            TypeList tl = new TypeList(t, new Type("I"), new Type("I"));
            intern.putIfAbsent(tl, tl);
        }
        System.out.println("intern=" + intern.size());

        // removeAll/retainAll with a guest collection argument: the
        // argument is not backed by native collection state, and its
        // elements must still be read through its iterator.
        List<Type> live = new ArrayList<>(List.of(new Type("a"), new Type("b"), new Type("c")));
        for (Type t : live) {
            t.hashCode();
        }
        boolean removed = live.removeAll(new IList(new Object[] {new Type("a"), new Type("c")}));
        System.out.println("removeAllGuest=" + removed + ":" + live.size() + ":" + live.get(0).f);
        List<Type> kept = new ArrayList<>(List.of(new Type("a"), new Type("b"), new Type("c")));
        boolean retained = kept.retainAll(new IList(new Object[] {new Type("b")}));
        System.out.println("retainAllGuest=" + retained + ":" + kept.size() + ":" + kept.get(0).f);
        System.out.println("frequency=" + Collections.frequency(List.of(hashed, unhashed, new Type("x")), new Type("I")));

        // PriorityQueue comparator from the constructor signature,
        // whatever the comparator class is named.
        PriorityQueue<Integer> pq = new PriorityQueue<>(new ByValue());
        pq.addAll(List.of(5, 1, 3));
        System.out.println("pqComparator=" + pq.poll() + "," + pq.poll() + "," + pq.poll());

        TreeSet<Integer> tree = new TreeSet<>(List.of(1, 3, 2));
        System.out.println("descendingSet=" + tree.descendingSet());
        TreeMap<Integer, String> treeMap = new TreeMap<>();
        treeMap.put(1, "a");
        treeMap.put(3, "c");
        treeMap.put(2, "b");
        System.out.println("descendingKeySet=" + treeMap.descendingKeySet());
        System.out.println("navigableKeySet=" + treeMap.navigableKeySet());

        BitSet bits = new BitSet();
        bits.set(0);
        bits.set(2);
        bits.set(65);
        BitSet other = new BitSet();
        other.set(2);
        other.set(66);
        System.out.println("bitSetIntersects=" + bits.intersects(other));
        System.out.println("bitSetPrevious=" + bits.previousSetBit(64) + "," + bits.previousClearBit(65));
        bits.and(other);
        System.out.println("bitSetAnd=" + bits);
        bits.flip(1, 4);
        System.out.println("bitSetFlip=" + bits);

        System.out.println("canEncode=" + StandardCharsets.ISO_8859_1.newEncoder().canEncode('a')
                + "," + StandardCharsets.ISO_8859_1.newEncoder().canEncode('\u20ac')
                + "," + StandardCharsets.UTF_8.newEncoder().canEncode("\u20ac"));
    }

    static class ByValue implements Comparator<Integer> {
        public int compare(Integer a, Integer b) {
            return Integer.compare(a, b);
        }
    }
}
