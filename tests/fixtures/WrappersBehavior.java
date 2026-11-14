public class WrappersBehavior {
    public static void main(String[] args) {
        System.out.println("int: " + Integer.valueOf(42));
        System.out.println("long: " + Long.valueOf(42L));
        System.out.println("bool: " + Boolean.valueOf(true));
        System.out.println("char: " + Character.valueOf((char) 122));
        System.out.println("double: " + Double.valueOf(2.5));
        System.out.println("float: " + Float.valueOf(0.5f));
        System.out.println("byte: " + Byte.valueOf((byte) 7));
        Object o = Integer.valueOf(9);
        System.out.println("obj-int: " + o);
        StringBuilder sb = new StringBuilder();
        sb.append(Integer.valueOf(5));
        System.out.println("append-int: " + sb);
    }
}
