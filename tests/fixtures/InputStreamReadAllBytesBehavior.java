import java.io.BufferedInputStream;
import java.io.ByteArrayInputStream;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

public class InputStreamReadAllBytesBehavior {
    public static void main(String[] args) throws Exception {
        InputStream plain = new ByteArrayInputStream("hello".getBytes(StandardCharsets.UTF_8));
        System.out.println(new String(plain.readAllBytes(), StandardCharsets.UTF_8));
        System.out.println(plain.readAllBytes().length);

        BufferedInputStream buffered = new BufferedInputStream(new ByteArrayInputStream(new byte[] { 1, 2, 3, -1, 0, 127 }));
        System.out.println(Arrays.toString(buffered.readAllBytes()));

        InputStream partial = new ByteArrayInputStream("abcdef".getBytes(StandardCharsets.UTF_8));
        System.out.println((char) partial.read());
        System.out.println(new String(partial.readAllBytes(), StandardCharsets.UTF_8));
    }
}
