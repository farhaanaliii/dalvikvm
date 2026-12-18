import java.io.BufferedReader;
import java.io.BufferedWriter;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.stream.Collectors;

public class FilesPathBehavior {
    public static void main(String[] args) throws Exception {
        Path path = Path.of("files-path-behavior.txt");
        Files.writeString(path, "alpha\nbeta\n", StandardCharsets.UTF_8);
        System.out.println("readString=" + Files.readString(path, StandardCharsets.UTF_8).replace("\n", "|"));
        System.out.println("lines=" + Files.lines(path, StandardCharsets.UTF_8).collect(Collectors.joining(",")));

        try (BufferedWriter writer = Files.newBufferedWriter(path, StandardCharsets.UTF_8)) {
            writer.write("gamma");
            writer.newLine();
            writer.write("delta");
        }

        try (BufferedReader reader = Files.newBufferedReader(path, StandardCharsets.UTF_8)) {
            System.out.println("buffered=" + reader.readLine() + "," + reader.readLine() + "," + reader.readLine());
        }

        Files.deleteIfExists(path);
    }
}
