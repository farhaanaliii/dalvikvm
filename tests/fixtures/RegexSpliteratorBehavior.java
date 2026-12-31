import java.util.*;
import java.util.regex.*;
import java.util.stream.*;

public class RegexSpliteratorBehavior {
    public static void main(String[] args) {
        Pattern p = Pattern.compile("^/(?>(?>\\.\\.?/)+)");
        Matcher m = p.matcher("/.././a/b");
        System.out.println("atomic=" + m.find() + "," + m.group());
        System.out.println("atomicClass=" + Pattern.compile("[(?>]").matcher(">").find());
        System.out.println("atomicEscaped=" + Pattern.compile("\\(\\?>").matcher("(?>").find());

        ArrayList<String> list = new ArrayList<>();
        list.ensureCapacity(100);
        list.add("a");
        list.trimToSize();
        Vector<String> vector = new Vector<>();
        vector.ensureCapacity(10);
        vector.add("b");
        vector.trimToSize();
        System.out.println("capacity=" + list + "," + vector);

        Iterator<Integer> it = Arrays.asList(1, 2, 3, 4).iterator();
        Spliterator<Integer> sp = Spliterators.spliteratorUnknownSize(it, Spliterator.ORDERED);
        System.out.println("spChars=" + sp.characteristics() + " est=" + sp.estimateSize()
            + " exact=" + sp.getExactSizeIfKnown());
        Spliterator<Integer> split = sp.trySplit();
        System.out.println("split=" + (split != null) + " chars=" + split.characteristics()
            + " est=" + split.estimateSize());
        List<Integer> seen = new ArrayList<>();
        split.forEachRemaining(seen::add);
        System.out.println("splitSeen=" + seen);
        System.out.println("spAdvance=" + sp.tryAdvance(seen::add) + "," + seen);
        sp.forEachRemaining(seen::add);
        System.out.println("spRest=" + seen);
        Spliterator<Integer> lazy = Spliterators.spliteratorUnknownSize(
            Arrays.asList(7, 8, 9).iterator(), Spliterator.ORDERED);
        List<Integer> lazySeen = new ArrayList<>();
        System.out.println("lazyAdvance=" + lazy.tryAdvance(lazySeen::add) + "," + lazySeen);
        lazy.forEachRemaining(lazySeen::add);
        System.out.println("lazyRest=" + lazySeen + " end=" + lazy.tryAdvance(lazySeen::add));

        Spliterator<String> sized = Spliterators.spliterator(Arrays.asList("x", "y"), 0);
        System.out.println("sized=" + sized.estimateSize() + "," + sized.getExactSizeIfKnown());
        Spliterator<String> arr = Spliterators.spliterator(new String[] {"p", "q"}, Spliterator.ORDERED);
        System.out.println("arrSp=" + StreamSupport.stream(arr, false).collect(Collectors.toList()));
        Iterator<String> back = Spliterators.iterator(Spliterators.spliteratorUnknownSize(
            Arrays.asList("m", "n").iterator(), 0));
        System.out.println("back=" + back.next() + "," + back.next() + "," + back.hasNext());

        String cp = new String(new int[] {169, 65, 0x1F600}, 0, 3);
        System.out.println("codepoints=" + cp + " len=" + cp.length()
            + " sub=" + new String(new int[] {65, 66, 67}, 1, 2));
    }
}
