import java.util.AbstractList;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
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
    }
}
