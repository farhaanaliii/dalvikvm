import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;

public class ComparatorDispatchBehavior {
    static int sign(Comparator<String> comparator, String a, String b) {
        return Integer.signum(comparator.compare(a, b));
    }

    public static void main(String[] args) {
        Comparator<String> comparing = Comparator.comparing(s -> s.length());
        System.out.println("comparing=" + sign(comparing, "a", "bb")
            + " reversed=" + sign(comparing.reversed(), "a", "bb")
            + " then=" + sign(comparing.thenComparing(Comparator.<String>naturalOrder()), "bb", "aa")
            + " thenFirst=" + sign(comparing.thenComparing(Comparator.<String>naturalOrder()), "a", "bb"));

        Comparator<String> natural = Comparator.naturalOrder();
        System.out.println("natural=" + sign(natural, "a", "b")
            + " reversed=" + sign(natural.reversed(), "a", "b")
            + " then=" + sign(natural.thenComparing(Comparator.<String>reverseOrder()), "a", "b"));

        Comparator<String> reverse = Comparator.reverseOrder();
        System.out.println("reverse=" + sign(reverse, "a", "b")
            + " reversed=" + sign(reverse.reversed(), "a", "b")
            + " then=" + sign(reverse.thenComparing(Comparator.<String>naturalOrder()), "a", "b"));

        Comparator<String> then = comparing.thenComparing(Comparator.<String>naturalOrder());
        System.out.println("thenComparing=" + sign(then, "bb", "aa")
            + " reversed=" + sign(then.reversed(), "bb", "aa")
            + " thenAgain=" + sign(then.thenComparing(Comparator.<String>reverseOrder()), "bb", "aa")
            + " thenAgainFirst=" + sign(then.thenComparing(Comparator.<String>reverseOrder()), "a", "bb"));

        Comparator<String> nullsFirst = Comparator.nullsFirst(Comparator.<String>naturalOrder());
        System.out.println("nullsFirst=" + sign(nullsFirst, null, "a") + "," + sign(nullsFirst, "a", null)
            + "," + sign(nullsFirst, "a", "b")
            + " reversed=" + sign(nullsFirst.reversed(), null, "a") + "," + sign(nullsFirst.reversed(), "a", "b")
            + " then=" + sign(nullsFirst.thenComparing(Comparator.<String>reverseOrder()), null, "a")
            + "," + sign(nullsFirst.thenComparing(Comparator.<String>reverseOrder()), "a", "b"));

        Comparator<String> nullsLast = Comparator.nullsLast(Comparator.<String>naturalOrder());
        System.out.println("nullsLast=" + sign(nullsLast, null, "a") + "," + sign(nullsLast, "a", null)
            + " reversed=" + sign(nullsLast.reversed(), null, "a") + "," + sign(nullsLast.reversed(), "a", "b")
            + " then=" + sign(nullsLast.thenComparing(Comparator.<String>reverseOrder()), "a", null)
            + "," + sign(nullsLast.thenComparing(Comparator.<String>reverseOrder()), "a", "b"));

        List<String> words = new ArrayList<String>(Arrays.asList("bb", "a", "aa", "b"));
        words.sort(comparing.thenComparing(Comparator.<String>naturalOrder()));
        System.out.println("sorted=" + words);
        words.sort(comparing.reversed());
        System.out.println("sortedReversedLengths=" + words);
        System.out.println("done");
    }
}
