public class IntegerMinMaxBehavior {
    public static void main(String[] args) {
        System.out.println(Integer.min(3, -2));
        System.out.println(Integer.min(-5, -5));
        System.out.println(Integer.max(3, -2));
        System.out.println(Integer.max(Integer.MIN_VALUE, Integer.MAX_VALUE));
        System.out.println(Integer.min(Integer.MIN_VALUE, Integer.MAX_VALUE));
    }
}
