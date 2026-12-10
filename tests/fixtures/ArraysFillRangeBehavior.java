import java.util.Arrays;

public class ArraysFillRangeBehavior {
    public static void main(String[] args) {
        byte[] b = new byte[5];
        Arrays.fill(b, 0, 1, (byte) '[');
        System.out.println("byte=" + Arrays.toString(b));

        byte[] b2 = new byte[3];
        Arrays.fill(b2, (byte) 7);
        System.out.println("byteAll=" + Arrays.toString(b2));

        int[] i = new int[5];
        Arrays.fill(i, 1, 3, 9);
        System.out.println("int=" + Arrays.toString(i));

        char[] c = new char[4];
        Arrays.fill(c, 2, 4, 'x');
        System.out.println("char=" + Arrays.toString(c));

        long[] l = new long[4];
        Arrays.fill(l, 1, 3, 1234567890123L);
        System.out.println("long=" + Arrays.toString(l));

        double[] d = new double[3];
        Arrays.fill(d, 0, 2, 1.5);
        System.out.println("double=" + Arrays.toString(d));

        boolean[] bo = new boolean[3];
        Arrays.fill(bo, 1, 2, true);
        System.out.println("bool=" + Arrays.toString(bo));

        String[] s = new String[4];
        Arrays.fill(s, 1, 3, "y");
        System.out.println("obj=" + Arrays.toString(s));

        short[] sh = new short[3];
        Arrays.fill(sh, (short) 4);
        System.out.println("short=" + Arrays.toString(sh));

        float[] f = new float[3];
        Arrays.fill(f, 1, 3, 2.5f);
        System.out.println("float=" + Arrays.toString(f));
    }
}
