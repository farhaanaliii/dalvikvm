import java.io.*;
import java.util.zip.*;

public class ZipStreamBehavior {
    public static void main(String[] args) throws Exception {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        ZipOutputStream zos = new ZipOutputStream(bos);
        ZipEntry hello = new ZipEntry("hello.txt");
        hello.setTime(1700000000000L);
        zos.putNextEntry(hello);
        zos.write("hello zip".getBytes("UTF-8"));
        zos.closeEntry();
        System.out.println("entry size=" + hello.getSize() + " crc=" + hello.getCrc());

        byte[] storedData = "stored!".getBytes("UTF-8");
        ZipEntry stored = new ZipEntry("dir/stored.bin");
        stored.setMethod(ZipEntry.STORED);
        stored.setSize(storedData.length);
        CRC32 crc = new CRC32();
        crc.update(storedData);
        stored.setCrc(crc.getValue());
        stored.setTime(1700000000000L);
        zos.putNextEntry(stored);
        for (byte b : storedData) {
            zos.write(b);
        }
        zos.closeEntry();
        zos.close();
        byte[] zipBytes = bos.toByteArray();
        System.out.println("zip magic=" + (zipBytes[0] == 'P' && zipBytes[1] == 'K'));

        ZipInputStream zis = new ZipInputStream(new ByteArrayInputStream(zipBytes));
        ZipEntry e;
        while ((e = zis.getNextEntry()) != null) {
            ByteArrayOutputStream content = new ByteArrayOutputStream();
            byte[] buf = new byte[4];
            int n;
            while ((n = zis.read(buf, 0, buf.length)) != -1) {
                content.write(buf, 0, n);
            }
            System.out.println(e.getName() + " method=" + e.getMethod() + " size=" + e.getSize()
                + " content=" + new String(content.toByteArray(), "UTF-8"));
            zis.closeEntry();
        }
        zis.close();

        File tmp = new File("zip-stream-behavior.zip");
        try (ZipOutputStream out = new ZipOutputStream(new FileOutputStream(tmp))) {
            out.putNextEntry(new ZipEntry("a.txt"));
            out.write("A".getBytes("UTF-8"));
            out.closeEntry();
        }
        try (ZipFile zf = new ZipFile(tmp)) {
            System.out.println("zipfile size=" + zf.size() + " a=" + (zf.getEntry("a.txt") != null));
        }
        tmp.delete();

        ZipOutputStream dup = new ZipOutputStream(new ByteArrayOutputStream());
        dup.putNextEntry(new ZipEntry("x"));
        dup.closeEntry();
        try {
            dup.putNextEntry(new ZipEntry("x"));
            System.out.println("duplicate accepted");
        } catch (ZipException ex) {
            System.out.println("duplicate rejected: " + ex.getMessage());
        }
        dup.close();
    }
}
