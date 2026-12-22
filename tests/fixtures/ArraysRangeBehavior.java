import java.util.Arrays;

public class ArraysRangeBehavior {
    public static void main(String[] args) {
        int[] a = {1, 2, 3, 4};
        try {
            Arrays.fill(a, 3, 2, 9);
            System.out.println("fillBad=no-throw");
        } catch (IllegalArgumentException e) {
            System.out.println("fillBad=" + e.getMessage());
        }
        try {
            Arrays.fill(a, -1, 2, 9);
            System.out.println("fillNeg=no-throw");
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println("fillNeg=" + e.getClass().getSimpleName());
        }
        try {
            Arrays.fill(a, 0, 99, 9);
            System.out.println("fillOob=no-throw");
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println("fillOob=" + e.getClass().getSimpleName());
        }
        Arrays.fill(a, 1, 3, 9);
        System.out.println("fillOk=" + Arrays.toString(a));
        int[] b = {4, 3, 2, 1};
        try {
            Arrays.sort(b, 3, 2);
            System.out.println("sortBad=no-throw");
        } catch (IllegalArgumentException e) {
            System.out.println("sortBad=" + e.getMessage());
        }
        try {
            Arrays.sort(b, 0, 99);
            System.out.println("sortOob=no-throw");
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println("sortOob=" + e.getClass().getSimpleName());
        }
        Object[] objs = new String[1];
        try {
            objs[0] = Integer.valueOf(3);
            System.out.println("store=no-throw");
        } catch (ArrayStoreException e) {
            System.out.println("store=" + e.getMessage());
        }
    }
}
