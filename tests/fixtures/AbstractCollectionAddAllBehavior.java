import java.util.AbstractCollection;
import java.util.Collections;
import java.util.Iterator;

public class AbstractCollectionAddAllBehavior {
    static class IntSet extends AbstractCollection {
        int[] values = new int[4];
        int count;

        public boolean add(Object value) {
            int v = ((Integer) value).intValue();
            for (int i = 0; i < count; i++) {
                if (values[i] == v) {
                    return false;
                }
            }
            values[count++] = v;
            return true;
        }

        public Iterator iterator() {
            return new IntIterator(this);
        }

        public int size() {
            return count;
        }
    }

    static class IntIterator implements Iterator {
        IntSet set;
        int index;

        IntIterator(IntSet set) {
            this.set = set;
        }

        public boolean hasNext() {
            return index < set.count;
        }

        public Object next() {
            return Integer.valueOf(set.values[index++]);
        }
    }

    public static void main(String[] args) {
        IntSet set = new IntSet();
        System.out.println(set.addAll(Collections.singleton(Integer.valueOf(14))));
        System.out.println(set.size() + " " + set);
        System.out.println(set.add(Integer.valueOf(10)));
        System.out.println(set.size() + " " + set);
        System.out.println(set.contains(Integer.valueOf(14)) + " " + set.contains(Integer.valueOf(10)));
    }
}
