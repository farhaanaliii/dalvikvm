import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;

public class IoFieldGetterBehavior {
    static class MyStream extends ByteArrayOutputStream {
    }

    public static void main(String[] args) throws Exception {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        System.out.println("bytesSize0=" + bytes.size());
        bytes.write(1);
        bytes.write(new byte[] {2, 3, 4});
        System.out.println("bytesSize4=" + bytes.size());
        MyStream mine = new MyStream();
        mine.write(9);
        mine.write(9);
        System.out.println("mineSize=" + mine.size());
        DataOutputStream data = new DataOutputStream(new ByteArrayOutputStream());
        System.out.println("dataSize0=" + data.size());
        data.writeInt(42);
        data.writeByte(7);
        data.flush();
        System.out.println("dataSize5=" + data.size());
    }
}
