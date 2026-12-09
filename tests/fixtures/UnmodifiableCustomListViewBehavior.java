import java.util.AbstractList;
import java.util.Collections;
import java.util.Iterator;
import java.util.List;

public class UnmodifiableCustomListViewBehavior {
    static class FixedList extends AbstractList<String> {
        private final String[] items = {"a", "b", "c"};

        public String get(int i) {
            return items[i];
        }

        public int size() {
            return items.length;
        }

        public Iterator<String> iterator() {
            return new Iterator<String>() {
                private int i;

                public boolean hasNext() {
                    return i < items.length;
                }

                public String next() {
                    return items[i++];
                }
            };
        }
    }

    public static void main(String[] args) {
        FixedList backing = new FixedList();
        List<String> view = Collections.unmodifiableList(backing);
        System.out.println("backing size=" + backing.size() + " get1=" + backing.get(1));
        System.out.println("view size=" + view.size() + " isEmpty=" + view.isEmpty() + " get1=" + view.get(1) + " containsB=" + view.contains("b") + " indexOfB=" + view.indexOf("b"));
        StringBuilder sb = new StringBuilder();
        for (String s : view) {
            sb.append(s);
        }
        System.out.println("view iter=" + sb);
        System.out.println("view toString=" + view);
        try {
            view.add("d");
            System.out.println("add allowed");
        } catch (UnsupportedOperationException e) {
            System.out.println("add blocked");
        }
        Iterator<String> it = view.iterator();
        it.next();
        try {
            it.remove();
            System.out.println("iterator remove allowed");
        } catch (UnsupportedOperationException e) {
            System.out.println("iterator remove blocked");
        }
    }
}
