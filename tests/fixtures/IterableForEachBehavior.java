import java.util.Collections;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Set;

final class Cursor implements Iterator<Cursor>, Iterable<Cursor> {
    private final int[] values = {178, 18, 182, 177};
    private int index = -1;
    int current;

    @Override
    public Iterator<Cursor> iterator() {
        return this;
    }

    @Override
    public boolean hasNext() {
        return index + 1 < values.length;
    }

    @Override
    public Cursor next() {
        current = values[++index];
        return this;
    }
}

public class IterableForEachBehavior {
    private static String outcome(Runnable action) {
        try {
            action.run();
            return "ok";
        } catch (RuntimeException e) {
            return e.getClass().getSimpleName();
        }
    }

    public static void main(String[] args) {
        StringBuilder seen = new StringBuilder();
        new Cursor().forEach(cursor -> seen.append(cursor.current).append(','));
        System.out.println("cursor=" + seen);

        Set<String> emptySet = Collections.emptySet();
        Map<String, String> emptyMap = Collections.emptyMap();
        List<String> emptyList = Collections.emptyList();
        System.out.println("setClear=" + outcome(emptySet::clear));
        System.out.println("setRemove=" + emptySet.remove("x"));
        System.out.println("setRemoveAll=" + emptySet.removeAll(Collections.singletonList("x")));
        System.out.println("setRetainAll=" + emptySet.retainAll(Collections.singletonList("x")));
        System.out.println("setAdd=" + outcome(() -> emptySet.add("x")));
        System.out.println("mapClear=" + outcome(emptyMap::clear));
        System.out.println("mapRemove=" + emptyMap.remove("x"));
        System.out.println("mapPut=" + outcome(() -> emptyMap.put("x", "y")));
        System.out.println("listClear=" + outcome(emptyList::clear));
        System.out.println("listRemove=" + emptyList.remove("x"));
        System.out.println("listRemoveIndex=" + outcome(() -> emptyList.remove(0)));
        System.out.println("listAdd=" + outcome(() -> emptyList.add("x")));
        System.out.println("unmodifiableClear=" + outcome(() -> Collections.unmodifiableSet(Collections.<String>emptySet()).clear()));
    }
}
