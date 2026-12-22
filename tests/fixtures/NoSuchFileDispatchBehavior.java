import java.nio.file.FileSystemException;
import java.nio.file.NoSuchFileException;

public class NoSuchFileDispatchBehavior {
    static class MyNoSuchFile extends NoSuchFileException {
        MyNoSuchFile(String file) {
            super(file);
        }
    }

    public static void main(String[] args) {
        NoSuchFileException e = new NoSuchFileException("missing.txt");
        System.out.println("file=" + e.getFile() + " other=" + e.getOtherFile()
            + " reason=" + e.getReason() + " message=" + e.getMessage());
        NoSuchFileException full = new NoSuchFileException("a.txt", "b.txt", "gone");
        System.out.println("full file=" + full.getFile() + " other=" + full.getOtherFile()
            + " reason=" + full.getReason() + " message=" + full.getMessage());
        FileSystemException asBase = e;
        System.out.println("asBase file=" + asBase.getFile());
        MyNoSuchFile sub = new MyNoSuchFile("sub.txt");
        System.out.println("sub file=" + sub.getFile() + " message=" + sub.getMessage());
        try {
            throw new NoSuchFileException("thrown.txt");
        } catch (NoSuchFileException caught) {
            System.out.println("caught file=" + caught.getFile());
        }
        System.out.println("done");
    }
}
