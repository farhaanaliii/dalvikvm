import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.FileReader;
import java.io.RandomAccessFile;

public class FileNotFoundBehavior {
    public static void main(String[] args) {
        try {
            new FileInputStream("no-such-file-xyz.bin");
            System.out.println("fis=no-throw");
        } catch (Exception e) {
            System.out.println("fis=" + e.getMessage());
        }
        try {
            new FileReader("no-such-file-xyz.txt");
            System.out.println("fr=no-throw");
        } catch (Exception e) {
            System.out.println("fr=" + e.getMessage());
        }
        try {
            new RandomAccessFile("no-such-file-xyz.bin", "r");
            System.out.println("raf=no-throw");
        } catch (Exception e) {
            System.out.println("raf=" + e.getMessage());
        }
        try {
            new FileOutputStream("no-such-dir-xyz/out.bin");
            System.out.println("fos=no-throw");
        } catch (Exception e) {
            System.out.println("fos=" + e.getMessage());
        }
    }
}
