import java.util.Arrays;

public class StringJoinBehavior {
    public static void main(String[] args) {
        System.out.println(String.join("-", "a", "b", "c"));
        System.out.println(String.join("-", "a", null, "b"));
        System.out.println("[" + String.join("-") + "]");
        System.out.println(String.join(", ", Arrays.asList("x", "y")));
        System.out.println(String.join("/", Arrays.asList(new StringBuilder("p"), "q")));
        try {
            System.out.println(String.join(null, "a"));
        } catch (NullPointerException e) {
            System.out.println("npe-delimiter");
        }
        try {
            System.out.println(String.join("-", (CharSequence[]) null));
        } catch (NullPointerException e) {
            System.out.println("npe-elements");
        }
        try {
            System.out.println(String.join("-", (Iterable<CharSequence>) null));
        } catch (NullPointerException e) {
            System.out.println("npe-iterable");
        }
    }
}
