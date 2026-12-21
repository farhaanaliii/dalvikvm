import java.io.*;
import java.nio.*;
import java.util.*;

public class IoBufferBehavior {
    public static void main(String[] args) throws Exception {
        BufferedReader br = new BufferedReader(new StringReader("abcdef\nghij"));
        char[] buf = new char[4];
        int n = br.read(buf, 1, 2);
        System.out.println("br read=" + n + ":" + new String(buf, 1, 2));
        System.out.println("br single=" + (char) br.read());
        System.out.println("br line=" + br.readLine());
        System.out.println("br line2=" + br.readLine());
        System.out.println("br eof=" + br.read());

        IntBuffer ib = IntBuffer.allocate(3);
        ib.put(10).put(20).put(30);
        ib.flip();
        System.out.println("ib cap=" + ib.capacity() + " rem=" + ib.remaining() + " get=" + ib.get() + "," + ib.get(2));
        int[] iarr = new int[2];
        ib.get(iarr);
        System.out.println("ib arr=" + Arrays.toString(iarr) + " pos=" + ib.position());

        LongBuffer lb = LongBuffer.wrap(new long[] {5L, -6L, 7000000000L});
        System.out.println("lb rem=" + lb.remaining() + " get=" + lb.get() + "," + lb.get(2));
        lb.put(1, 42L);
        System.out.println("lb arr=" + Arrays.toString(lb.array()));

        FloatBuffer fb = FloatBuffer.allocate(2);
        fb.put(1.5f).put(-0.25f);
        fb.flip();
        System.out.println("fb get=" + fb.get() + "," + fb.get());

        DoubleBuffer db = DoubleBuffer.allocate(2);
        db.put(3.25).put(1, -2.5);
        System.out.println("db cap=" + db.capacity() + " get0=" + db.get(0) + " get1=" + db.get(1));
        db.clear();
        System.out.println("db cleared rem=" + db.remaining() + " has=" + db.hasRemaining());

        try {
            IntBuffer.allocate(-1);
            System.out.println("negative accepted");
        } catch (IllegalArgumentException e) {
            System.out.println("negative rejected");
        }
        try {
            IntBuffer.allocate(0).get();
            System.out.println("underflow accepted");
        } catch (BufferUnderflowException e) {
            System.out.println("underflow rejected");
        }
    }
}
