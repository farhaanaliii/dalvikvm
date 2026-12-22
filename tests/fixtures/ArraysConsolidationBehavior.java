import java.util.Arrays;
import java.util.Comparator;

// Held out, pre-existing VM divergence from the JDK, probed
// 2026-12-22 and not fixed in the code-size slice: fill and sort on
// a null array (JDK NullPointerException, VM no-op), fill and sort
// with negative fromIndex, toIndex past length, or fromIndex past
// toIndex (JDK ArrayIndexOutOfBoundsException or
// IllegalArgumentException, VM clamps or no-ops), fill of a String[]
// through an Object[] alias with an Integer value (JDK
// ArrayStoreException, VM stores it), sort of Object[] with a null
// element under natural ordering (JDK NullPointerException, VM
// sorts null first), and a comparator that throws (JDK propagates,
// VM swallows and leaves the array unsorted).
public class ArraysConsolidationBehavior {
    static class Item implements Comparable<Item> {
        final int key;
        final String label;

        Item(int key, String label) {
            this.key = key;
            this.label = label;
        }

        public int compareTo(Item other) {
            return Integer.compare(key, other.key);
        }

        public String toString() {
            return key + ":" + label;
        }
    }

    static class Reverse implements Comparator<String> {
        public int compare(String a, String b) {
            return b.compareTo(a);
        }
    }

    static class ByLength implements Comparator<String> {
        public int compare(String a, String b) {
            int byLength = Integer.compare(a.length(), b.length());
            return byLength != 0 ? byLength : a.compareTo(b);
        }
    }

    public static void main(String[] args) {
        System.out.println("hashBool=" + Arrays.hashCode(new boolean[] {true, false, true}));
        System.out.println("hashByte=" + Arrays.hashCode(new byte[] {-1, 0, 127, -128}));
        System.out.println("hashChar=" + Arrays.hashCode(new char[] {'a', 'Z', 0, 0xffff}));
        System.out.println("hashShort=" + Arrays.hashCode(new short[] {-1, 0, 32767, -32768}));
        System.out.println("hashInt=" + Arrays.hashCode(new int[] {1, -2, Integer.MAX_VALUE, Integer.MIN_VALUE}));
        System.out.println("hashLong=" + Arrays.hashCode(new long[] {1L, -2L, 0x123456789abcdefL, Long.MIN_VALUE}));
        System.out.println("hashFloat=" + Arrays.hashCode(new float[] {1.5f, -0.0f, 0.0f, Float.NaN, Float.POSITIVE_INFINITY}));
        System.out.println("hashDouble=" + Arrays.hashCode(new double[] {1.5, -0.0, 0.0, Double.NaN, Double.NEGATIVE_INFINITY}));
        System.out.println("hashObj=" + Arrays.hashCode(new Object[] {"a", null, Integer.valueOf(7), Boolean.TRUE}));
        System.out.println("hashEmpty=" + Arrays.hashCode(new int[0]) + "," + Arrays.hashCode(new Object[0]) + "," + Arrays.hashCode(new boolean[0]));
        System.out.println("hashNull=" + Arrays.hashCode((boolean[]) null) + "," + Arrays.hashCode((byte[]) null) + "," + Arrays.hashCode((char[]) null)
                + "," + Arrays.hashCode((short[]) null) + "," + Arrays.hashCode((int[]) null) + "," + Arrays.hashCode((long[]) null)
                + "," + Arrays.hashCode((float[]) null) + "," + Arrays.hashCode((double[]) null) + "," + Arrays.hashCode((Object[]) null));

        System.out.println("deepNull=" + Arrays.deepHashCode(null));
        System.out.println("deepEmpty=" + Arrays.deepHashCode(new Object[0]));
        System.out.println("deepNested=" + Arrays.deepHashCode(new Object[] {new int[] {1, 2}, new String[] {"a", null}, null, "x"}));
        System.out.println("deepTypes=" + Arrays.deepHashCode(new Object[] {new boolean[] {true}, new byte[] {-1}, new char[] {'a'},
                new short[] {-2}, new long[] {3L}, new float[] {1.5f}, new double[] {-0.0}}));
        System.out.println("deepTwoLevel=" + Arrays.deepHashCode(new Object[] {new Object[] {new int[] {5}, new Object[] {"deep"}}, new long[] {9L}}));
        System.out.println("deepWrappers=" + Arrays.deepHashCode(new Object[] {Integer.valueOf(-3), Long.valueOf(4L), Double.valueOf(2.5), Character.valueOf('q')}));

        boolean[] bools = new boolean[4];
        Arrays.fill(bools, 1, 3, true);
        System.out.println("fillBool=" + Arrays.toString(bools));
        byte[] bytes = new byte[4];
        Arrays.fill(bytes, (byte) -5);
        Arrays.fill(bytes, 3, 4, (byte) 120);
        System.out.println("fillByte=" + Arrays.toString(bytes));
        char[] chars = new char[4];
        Arrays.fill(chars, 0, 2, 'x');
        Arrays.fill(chars, 2, 2, 'y');
        System.out.println("fillChar=" + Arrays.toString(chars));
        short[] shorts = new short[3];
        Arrays.fill(shorts, 1, 3, (short) -30000);
        System.out.println("fillShort=" + Arrays.toString(shorts));
        int[] ints = new int[5];
        int[] intsAlias = ints;
        Arrays.fill(ints, 1, 4, 42);
        System.out.println("fillInt=" + Arrays.toString(intsAlias) + " same=" + (ints == intsAlias));
        long[] longs = new long[3];
        Arrays.fill(longs, 0x123456789abcdefL);
        System.out.println("fillLong=" + Arrays.toString(longs));
        float[] floats = new float[3];
        Arrays.fill(floats, 1, 3, Float.NaN);
        System.out.println("fillFloat=" + Arrays.toString(floats));
        double[] doubles = new double[3];
        Arrays.fill(doubles, -0.0);
        Arrays.fill(doubles, 2, 3, 1.25);
        System.out.println("fillDouble=" + Arrays.toString(doubles));
        String[] strings = {"a", "b", "c", "d"};
        Arrays.fill(strings, 1, 3, "z");
        Arrays.fill(strings, 0, 1, null);
        System.out.println("fillObj=" + Arrays.toString(strings));
        int[] emptyFill = new int[0];
        Arrays.fill(emptyFill, 7);
        Arrays.fill(emptyFill, 0, 0, 7);
        int[] edgeFill = {1, 2};
        Arrays.fill(edgeFill, 2, 2, 9);
        Arrays.fill(edgeFill, 0, 0, 9);
        System.out.println("fillEmpty=" + Arrays.toString(emptyFill) + Arrays.toString(edgeFill));

        byte[] sortBytes = {5, -1, 5, 0, -128, 127};
        Arrays.sort(sortBytes);
        System.out.println("sortByte=" + Arrays.toString(sortBytes));
        char[] sortChars = {'z', 'a', 'Z', '0', 'a'};
        Arrays.sort(sortChars, 1, 4);
        System.out.println("sortCharRange=" + Arrays.toString(sortChars));
        short[] sortShorts = {300, -300, 0, 300};
        Arrays.sort(sortShorts);
        System.out.println("sortShort=" + Arrays.toString(sortShorts));
        int[] sortInts = {9, 3, 7, 3, -5, 0};
        int[] sortIntsAlias = sortInts;
        Arrays.sort(sortInts, 1, 5);
        System.out.println("sortIntRange=" + Arrays.toString(sortIntsAlias) + " same=" + (sortInts == sortIntsAlias));
        Arrays.sort(sortInts);
        System.out.println("sortInt=" + Arrays.toString(sortInts));
        long[] sortLongs = {0x123456789abcdefL, -1L, 0L, Long.MIN_VALUE, Long.MAX_VALUE};
        Arrays.sort(sortLongs);
        System.out.println("sortLong=" + Arrays.toString(sortLongs));
        float[] sortFloats = {2.5f, Float.NaN, -0.0f, 0.0f, -1.5f, Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY};
        Arrays.sort(sortFloats);
        System.out.println("sortFloat=" + Arrays.toString(sortFloats));
        double[] sortDoubles = {2.5, Double.NaN, -0.0, 0.0, -1.5, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY};
        Arrays.sort(sortDoubles, 0, 5);
        System.out.println("sortDoubleRange=" + Arrays.toString(sortDoubles));
        Arrays.sort(sortDoubles);
        System.out.println("sortDouble=" + Arrays.toString(sortDoubles));
        int[] sortEmpty = new int[0];
        Arrays.sort(sortEmpty);
        int[] sortOne = {4};
        Arrays.sort(sortOne, 0, 1);
        Arrays.sort(sortOne, 1, 1);
        int[] sortSorted = {1, 2, 3};
        Arrays.sort(sortSorted);
        int[] sortReverse = {3, 2, 1};
        Arrays.sort(sortReverse);
        System.out.println("sortSmall=" + Arrays.toString(sortEmpty) + Arrays.toString(sortOne)
                + Arrays.toString(sortSorted) + Arrays.toString(sortReverse));

        String[] words = {"pear", "apple", "kiwi", "apple"};
        Arrays.sort(words);
        System.out.println("sortObj=" + Arrays.toString(words));
        String[] wordsRange = {"z", "pear", "apple", "a"};
        Arrays.sort(wordsRange, 1, 3);
        System.out.println("sortObjRange=" + Arrays.toString(wordsRange));
        String[] wordsReverse = {"apple", "kiwi", "pear"};
        Arrays.sort(wordsReverse, new Reverse());
        System.out.println("sortObjReverse=" + Arrays.toString(wordsReverse));
        String[] wordsLength = {"ccc", "a", "bb", "ab", "b"};
        Arrays.sort(wordsLength, 1, 5, new ByLength());
        System.out.println("sortObjRangeComp=" + Arrays.toString(wordsLength));
        String[] wordsNullComp = {"b", "a", "c"};
        Arrays.sort(wordsNullComp, (Comparator<String>) null);
        System.out.println("sortObjNullComp=" + Arrays.toString(wordsNullComp));
        Item[] items = {new Item(2, "first"), new Item(1, "x"), new Item(2, "second"), new Item(1, "y"), new Item(2, "third")};
        Arrays.sort(items);
        System.out.println("sortStable=" + Arrays.toString(items));

        int[] sequence = new int[6];
        Arrays.fill(sequence, 3);
        sequence[0] = 9;
        sequence[5] = -1;
        Arrays.sort(sequence);
        Arrays.fill(sequence, 0, 2, 100);
        System.out.println("sequence=" + Arrays.toString(sequence) + " hash=" + Arrays.hashCode(sequence));
    }
}
