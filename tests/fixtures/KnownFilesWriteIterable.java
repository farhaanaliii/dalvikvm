import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.List;

public class KnownFilesWriteIterable {
    public static void main(String[] args) throws Exception {
        Path p = Paths.get("known_write_test.txt");
        Files.write(p, List.of("a", "b"));
        System.out.println("size: " + Files.size(p));
        String content = new String(Files.readAllBytes(p), "UTF-8");
        System.out.println("content: " + content.replace("\n", "|"));
        Files.delete(p);
    }
}
