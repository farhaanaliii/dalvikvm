import java.io.ByteArrayInputStream;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.CharBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

public class BufferAndStreamBehavior {
    public static void main(String[] args) throws Exception {
        ByteBuffer buffer = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN);
        buffer.asShortBuffer().put((short) 0x1234).put((short) 0x5678);
        System.out.println("shortOrder=" + Arrays.toString(buffer.array()));
        System.out.println("byteOrder=" + ByteOrder.LITTLE_ENDIAN + " " + ByteOrder.BIG_ENDIAN);

        InputStream input = new ByteArrayInputStream(new byte[] {1, 2, 3, 4, 5});
        byte[] dst = new byte[3];
        System.out.println("readN=" + input.readNBytes(dst, 0, 3) + " " + Arrays.toString(dst));
        System.out.println("readNInt=" + Arrays.toString(input.readNBytes(10)));
        try {
            new ByteArrayInputStream(new byte[0]).readNBytes(-1);
            System.out.println("readNNegative=none");
        } catch (IllegalArgumentException e) {
            System.out.println("readNNegative=IllegalArgumentException");
        }

        CharBuffer decoded = StandardCharsets.UTF_8.decode(ByteBuffer.wrap("hello".getBytes(StandardCharsets.UTF_8)));
        System.out.println("charsetDecode=" + decoded + " " + decoded.length() + " " + decoded.charAt(1));
        System.out.println("charsetEncode=" + Arrays.toString(StandardCharsets.UTF_8.encode("hi").array()));
        System.out.println("decoder=" + StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(new byte[] {104, 105})));
    }
}
