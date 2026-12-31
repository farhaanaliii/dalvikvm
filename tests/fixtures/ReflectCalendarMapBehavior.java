import java.lang.reflect.Method;
import java.lang.reflect.Type;
import java.util.AbstractMap;
import java.util.Arrays;
import java.util.Calendar;
import java.util.Comparator;
import java.util.GregorianCalendar;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TimeZone;
import java.util.TreeMap;

public class ReflectCalendarMapBehavior {
    enum Color { RED, GREEN, BLUE }

    public List<String> names(Map<String, Integer> scores) {
        return null;
    }

    public <T extends Number> T pick(T value) {
        return value;
    }

    static class GuestTreeMap extends AbstractMap<String, Integer> {
        private final Map<String, Integer> backing = new TreeMap<>();

        GuestTreeMap() {
            backing.put("y", 20);
            backing.put("x", 10);
        }

        public Set<Entry<String, Integer>> entrySet() {
            return backing.entrySet();
        }
    }

    public static void main(String[] args) throws Exception {
        Method names = ReflectCalendarMapBehavior.class.getMethod("names", Map.class);
        System.out.println("genericReturn=" + names.getGenericReturnType());
        System.out.println("genericParams=" + Arrays.toString(names.getGenericParameterTypes()));
        Method pick = ReflectCalendarMapBehavior.class.getMethod("pick", Number.class);
        System.out.println("typeParams=" + Arrays.toString(pick.getTypeParameters()));
        System.out.println("genericPickReturn=" + pick.getGenericReturnType());
        System.out.println("exceptionTypes=" + names.getGenericExceptionTypes().length);
        System.out.println("enumConstants=" + Arrays.toString(Color.class.getEnumConstants()));
        System.out.println("nonEnumConstants=" + (String.class.getEnumConstants() == null));

        Calendar calendar = new GregorianCalendar(TimeZone.getTimeZone("UTC"));
        calendar.setTimeInMillis(1798675200000L);
        calendar.set(Calendar.YEAR, 2023);
        calendar.set(Calendar.MONTH, Calendar.NOVEMBER);
        calendar.set(Calendar.DAY_OF_MONTH, 14);
        calendar.set(Calendar.HOUR_OF_DAY, 22);
        calendar.set(Calendar.MINUTE, 13);
        calendar.set(Calendar.SECOND, 20);
        calendar.set(Calendar.MILLISECOND, 0);
        System.out.println("pendingCalendar=" + calendar.getTimeInMillis());

        Calendar resolved = new GregorianCalendar(TimeZone.getTimeZone("UTC"));
        resolved.setTimeInMillis(1798675200000L);
        resolved.set(Calendar.YEAR, 2023);
        resolved.set(Calendar.MONTH, Calendar.NOVEMBER);
        System.out.println("resolvedMonth=" + resolved.get(Calendar.MONTH) + " day=" + resolved.get(Calendar.DAY_OF_MONTH));
        resolved.set(Calendar.DAY_OF_MONTH, 14);
        System.out.println("resolvedThenSet=" + resolved.get(Calendar.YEAR) + "-" + (resolved.get(Calendar.MONTH) + 1) + "-" + resolved.get(Calendar.DAY_OF_MONTH));

        System.out.println("treeCopyGuest=" + new TreeMap<>(new GuestTreeMap()));
        TreeMap<String, Integer> sorted = new TreeMap<>(new GuestTreeMap());
        System.out.println("treeCopyFirst=" + sorted.firstKey());
        TreeMap<String, Integer> reversed = new TreeMap<>(Comparator.reverseOrder());
        reversed.put("a", 1);
        reversed.put("b", 2);
        System.out.println("treeComparator=" + reversed);
        System.out.println("treeCopySorted=" + new TreeMap<>(reversed));
    }
}
