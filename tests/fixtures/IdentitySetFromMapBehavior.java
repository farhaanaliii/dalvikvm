import java.util.BitSet;
import java.util.Collections;
import java.util.IdentityHashMap;
import java.util.Set;

public class IdentitySetFromMapBehavior {
    static final class Key {
        private final String value;

        Key(String value) {
            this.value = value;
        }

        @Override
        public boolean equals(Object other) {
            return other instanceof Key key && value.equals(key.value);
        }

        @Override
        public int hashCode() {
            return value.hashCode();
        }
    }

    public static void main(String[] args) {
        IdentityHashMap<Key, Boolean> backing = new IdentityHashMap<>();
        Set<Key> set = Collections.newSetFromMap(backing);
        Key first = new Key("same");
        Key second = new Key("same");
        set.add(first);
        set.add(second);
        System.out.println("identitySize=" + set.size() + " backing=" + backing.size());
        System.out.println("identityContains=" + set.contains(first) + " " + set.contains(second));
        set.remove(first);
        System.out.println("afterRemove=" + set.size() + " backing=" + backing.size());
        backing.put(first, Boolean.TRUE);
        System.out.println("afterBackingPut=" + set.size() + " " + set.contains(first));

        BitSet bits = new BitSet();
        bits.set(0);
        bits.set(2);
        bits.set(5);
        System.out.println("bits=" + bits);
    }
}
