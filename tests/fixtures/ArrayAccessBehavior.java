public class ArrayAccessBehavior {
    static int getInt(int[] a, int i) {
        return a[i];
    }

    static String getObj(String[] a, int i) {
        return a[i];
    }

    static long getLong(long[] a, int i) {
        return a[i];
    }

    static byte getByte(byte[] a, int i) {
        return a[i];
    }

    static boolean getBool(boolean[] a, int i) {
        return a[i];
    }

    static char getChar(char[] a, int i) {
        return a[i];
    }

    static short getShort(short[] a, int i) {
        return a[i];
    }

    static float getFloat(float[] a, int i) {
        return a[i];
    }

    static double getDouble(double[] a, int i) {
        return a[i];
    }

    static void putInt(int[] a, int i, int v) {
        a[i] = v;
    }

    static void putObj(String[] a, int i, String v) {
        a[i] = v;
    }

    static void putLong(long[] a, int i, long v) {
        a[i] = v;
    }

    static void putByte(byte[] a, int i, byte v) {
        a[i] = v;
    }

    static boolean isStr(Object o) {
        return o instanceof String;
    }

    static boolean isNum(Object o) {
        return o instanceof Number;
    }

    static boolean isIntArr(Object o) {
        return o instanceof int[];
    }

    public static void main(String[] args) {
        int[] ints = {10, 20, 30};
        String[] strs = {"a", "b"};
        long[] longs = {10000000000L, -5L};
        byte[] bytes = {-3, 7};
        boolean[] bools = {true, false};
        char[] chars = {'x', 'y'};
        short[] shorts = {-300, 400};
        float[] floats = {1.5f, -2.25f};
        double[] doubles = {3.5, -4.75};
        System.out.println(getInt(ints, 1));
        System.out.println(getObj(strs, 0));
        System.out.println(getLong(longs, 0));
        System.out.println(getByte(bytes, 0));
        System.out.println(getBool(bools, 1));
        System.out.println(getChar(chars, 1));
        System.out.println(getShort(shorts, 0));
        System.out.println(getFloat(floats, 1));
        System.out.println(getDouble(doubles, 0));
        putInt(ints, 2, 99);
        putObj(strs, 1, "z");
        putLong(longs, 1, 123456789012L);
        putByte(bytes, 1, (byte) -9);
        System.out.println(ints[2]);
        System.out.println(strs[1]);
        System.out.println(longs[1]);
        System.out.println(bytes[1]);
        System.out.println(isStr("hi"));
        System.out.println(isStr(Integer.valueOf(3)));
        System.out.println(isNum(Integer.valueOf(3)));
        System.out.println(isNum("hi"));
        System.out.println(isIntArr(ints));
        System.out.println(isIntArr(strs));
        System.out.println(isStr(null));
        try {
            System.out.println(getInt(ints, 5));
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println("oob: " + e.getMessage());
        }
        try {
            System.out.println(getLong(longs, -1));
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println("neg: " + e.getMessage());
        }
    }
}
