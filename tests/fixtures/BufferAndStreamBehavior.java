import java.io.ByteArrayInputStream;
import java.io.InputStream;
import java.io.StringReader;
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

        CharBuffer allocated = CharBuffer.allocate(8);
        allocated.put("hi").put('!').put(new char[] {'x', 'y'}, 0, 1);
        System.out.println("charAlloc pos=" + allocated.position() + " cap=" + allocated.capacity() + " rem=" + allocated.remaining());
        allocated.flip();
        System.out.println("charFlip=" + allocated + " get=" + allocated.get() + " rest=" + allocated);
        allocated.rewind();
        char[] chars = new char[2];
        allocated.get(chars);
        System.out.println("charGetArray=" + new String(chars) + " pos=" + allocated.position() + " abs=" + allocated.get(3));
        System.out.println("charWrap=" + CharBuffer.wrap("abcdef", 1, 4) + " " + CharBuffer.wrap(new char[] {'p', 'q'}, 1, 1));
        CharBuffer readTarget = CharBuffer.allocate(4);
        StringReader reader = new StringReader("hello world");
        int first = reader.read(readTarget);
        readTarget.flip();
        System.out.println("readerCharBuffer=" + first + " " + readTarget);
        readTarget.clear();
        int second = reader.read(readTarget);
        readTarget.flip();
        System.out.println("readerCharBuffer2=" + second + " " + readTarget);
        System.out.println("readerReadable=" + (reader instanceof Readable) + " " + (readTarget instanceof Readable));
    }
}
