public class KnownAgetBounds {
    public static void main(String[] args) {
        int[] a = { 10, 20 };
        try {
            int v = a[5];
            System.out.println("no exception, value: " + v);
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println("caught: " + e.getClass().getSimpleName());
        }
    }
}
