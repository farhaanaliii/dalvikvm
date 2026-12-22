import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

public class SubListViewBehavior {
    public static void main(String[] args) {
        List<Integer> list = new ArrayList<>(Arrays.asList(1, 2, 3, 4, 5));
        List<Integer> sub = list.subList(1, 4);
        System.out.println("sub=" + sub);
        sub.set(0, 99);
        System.out.println("afterSet list=" + list + " sub=" + sub);
        sub.add(7);
        System.out.println("afterAdd list=" + list + " sub=" + sub);
        sub.remove(0);
        System.out.println("afterRemove list=" + list + " sub=" + sub);
        list.set(0, 42);
        System.out.println("afterParentSet list=" + list + " sub=" + sub);
        List<Integer> nested = sub.subList(1, 3);
        nested.set(0, 77);
        System.out.println("nested list=" + list + " sub=" + sub + " nested=" + nested);
        sub.clear();
        System.out.println("afterClear list=" + list + " sub=" + sub);
        try {
            list.subList(2, 1);
            System.out.println("badRange=no-throw");
        } catch (IllegalArgumentException e) {
            System.out.println("badRange=" + e.getClass().getSimpleName());
        }
        try {
            list.subList(0, 99);
            System.out.println("oob=no-throw");
        } catch (IndexOutOfBoundsException e) {
            System.out.println("oob=" + e.getClass().getSimpleName());
        }
        try {
            list.subList(-1, 1);
            System.out.println("neg=no-throw");
        } catch (IndexOutOfBoundsException e) {
            System.out.println("neg=" + e.getClass().getSimpleName());
        }
    }
}
