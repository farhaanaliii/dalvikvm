import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.stream.*;

public class FilesNioBehavior {
    public static void main(String[] args) throws Exception {
        Path dir = Paths.get("probe_nio_dir");
        Path file = dir.resolve("data.txt");
        Path file2 = dir.resolve("notes.txt");
        Files.createDirectories(dir);
        System.out.println("dir-exists: " + Files.exists(dir) + " isDir=" + Files.isDirectory(dir));

        Files.write(file, "alpha\nbeta\ngamma".getBytes("UTF-8"));
        System.out.println("exists: " + Files.exists(file) + " size=" + Files.size(file));
        System.out.println("read: " + new String(Files.readAllBytes(file), "UTF-8").replace("\n", "|"));

        Files.write(file2, "x\nyy\nzzz".getBytes("UTF-8"));
        System.out.println("file2-read: " + new String(Files.readAllBytes(file2), "UTF-8").replace("\n", "|"));

        Files.write(file2, Arrays.asList("one", "two", "three"));
        System.out.println("lines-size: " + Files.size(file2));
        System.out.println("lines: " + Files.readAllLines(file2));
        Files.write(file2, Arrays.asList("x", "yy", "zzz"), java.nio.charset.Charset.forName("UTF-8"));
        System.out.println("lines-charset: " + Files.readAllLines(file2, java.nio.charset.Charset.forName("UTF-8")));

        List<String> names = new ArrayList<>();
        try (Stream<Path> s = Files.list(dir)) {
            s.forEach(p -> names.add(p.getFileName().toString()));
        }
        Collections.sort(names);
        System.out.println("list: " + names);
        try (Stream<Path> s = Files.list(dir)) {
            System.out.println("list-count: " + s.count());
        }
        System.out.println("not-exists: " + Files.exists(dir.resolve("nope.txt")));

        Path copy = dir.resolve("copy.txt");
        Files.copy(file, copy);
        System.out.println("copy: " + Files.size(copy) + " eq=" + Arrays.equals(Files.readAllBytes(file), Files.readAllBytes(copy)));
        Files.delete(copy);
        System.out.println("copy-gone: " + Files.exists(copy));

        Path p = Paths.get("a", "b", "c.txt");
        System.out.println("path: " + p + " name=" + p.getFileName() + " parent=" + p.getParent());
        System.out.println("path-count: " + p.getNameCount() + " n0=" + p.getName(0) + " n1=" + p.getName(1) + " n2=" + p.getName(2));
        System.out.println("path-starts: " + p.startsWith("a") + " " + p.startsWith("a/b") + " " + p.startsWith("b") + " " + p.startsWith(Paths.get("a", "b")));
        System.out.println("path-ends: " + p.endsWith("c.txt") + " " + p.endsWith("b/c.txt") + " " + p.endsWith("a") + " " + p.endsWith(Paths.get("b", "c.txt")));
        System.out.println("resolve: " + Paths.get("base").resolve("child.txt"));

        File f = file.toFile();
        System.out.println("file: len=" + f.length() + " isFile=" + f.isFile() + " name=" + f.getName());
        String[] listing = dir.toFile().list();
        Arrays.sort(listing);
        System.out.println("file-list: " + Arrays.toString(listing));

        File nf = new File("probe_nio_dir/single.txt");
        System.out.println("single-before: " + nf.exists());
        Files.write(nf.toPath(), "one".getBytes("UTF-8"));
        System.out.println("single: " + nf.exists() + " len=" + nf.length());

        Files.delete(file);
        Files.delete(file2);
        Files.delete(nf.toPath());
        Files.delete(dir);
        System.out.println("cleaned: " + Files.exists(dir));
        try {
            java.nio.charset.Charset.forName(null);
            System.out.println("charset null: ok");
        } catch (IllegalArgumentException e) {
            System.out.println("charset null: IllegalArgumentException");
        }
        try {
            java.nio.charset.Charset.forName("no-such-charset-xyz");
            System.out.println("charset unknown: ok");
        } catch (IllegalArgumentException e) {
            System.out.println("charset unknown: IllegalArgumentException");
        }
        System.out.println("done");
    }
}
