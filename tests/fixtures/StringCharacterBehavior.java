import java.util.Arrays;

public class StringCharacterBehavior {
    public static void main(String[] args) {
        System.out.println("radix=" + Integer.toString(255, 16) + " " + Long.toString(255L, 2) + " " + Integer.toString(10, 99));
        System.out.println("compare=" + "a".compareTo("c") + " " + "A".compareToIgnoreCase("c") + " " + "hello".compareToIgnoreCase("HELLO"));
        System.out.println("chars=" + "abc".chars().sum() + " " + "a😀b".codePoints().count());
        String text = "a😀b";
        System.out.println("codePoint=" + Character.codePointAt(text, 1) + " " + Character.codePointCount(text, 0, text.length()));
        System.out.println("offset=" + Character.offsetByCodePoints(text, 0, 2));
        char[] pair = Character.toChars(0x1F600);
        System.out.println("toChars=" + pair.length + " " + (int) pair[0] + " " + (int) pair[1]);
        System.out.println("surrogate=" + Character.isHighSurrogate('\uD83D') + " " + Character.isLowSurrogate('\uDE00') + " " + Character.isSupplementaryCodePoint(0x1F600));
        System.out.println("arraysCompare=" + Arrays.compare(new int[] {1, 2}, new int[] {1, 3}) + " " + Arrays.mismatch(new String[] {"a", "b"}, new String[] {"a", "c"}));
    }
}
