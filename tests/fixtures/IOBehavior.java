import java.io.*;
import java.util.*;

public class IOBehavior {
    static void t(String name, Runnable r) {
        try {
            r.run();
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName());
        }
    }

    interface RT {
        void run() throws Exception;
    }

    static void tt(String name, RT r) {
        try {
            r.run();
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName());
        }
    }

    public static void main(String[] args) throws Exception {
        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        baos.write("hello".getBytes("UTF-8"));
        baos.write(' ');
        baos.write(new byte[]{119, 111, 114, 108, 100}, 0, 5);
        System.out.println("baos: " + baos.toString("UTF-8") + " size=" + baos.size());
        byte[] data = baos.toByteArray();
        ByteArrayInputStream bais = new ByteArrayInputStream(data);
        System.out.println("avail: " + bais.available());
        System.out.println("read: " + bais.read());
        byte[] buf = new byte[4];
        int n = bais.read(buf, 1, 3);
        System.out.println("bulk: n=" + n + " " + Arrays.toString(buf));
        System.out.println("skip: " + bais.skip(2) + " avail=" + bais.available());
        bais.mark(100);
        System.out.println("marked read: " + bais.read());
        bais.reset();
        System.out.println("after reset: " + bais.read());
        System.out.println("markSupported: " + bais.markSupported());
        tt("read closed-ish eof", () -> {
            ByteArrayInputStream e = new ByteArrayInputStream(new byte[0]);
            System.out.println("eof: " + e.read());
        });

        StringWriter sw = new StringWriter();
        sw.write("abc");
        sw.write("defgh", 2, 2);
        sw.append('x').append("yz");
        System.out.println("stringwriter: " + sw);
        StringReader sr = new StringReader("line1\nline2\r\nline3");
        BufferedReader br = new BufferedReader(sr);
        System.out.println("line1: " + br.readLine());
        System.out.println("line2: " + br.readLine());
        System.out.println("line3: " + br.readLine());
        System.out.println("line4: " + br.readLine());
        StringReader sr2 = new StringReader("abcdef");
        System.out.println("reader skip: " + sr2.skip(2));
        char[] cbuf = new char[3];
        System.out.println("reader read: " + sr2.read(cbuf) + " " + new String(cbuf));
        System.out.println("reader ready: " + sr2.ready());

        ByteArrayOutputStream db = new ByteArrayOutputStream();
        DataOutputStream dos = new DataOutputStream(db);
        dos.writeInt(0x01020304);
        dos.writeLong(-1L);
        dos.writeDouble(3.25);
        dos.writeFloat(1.5f);
        dos.writeBoolean(true);
        dos.writeByte(0x7f);
        dos.writeShort(0x1234);
        dos.writeChar('Z');
        dos.writeUTF("héllo");
        dos.flush();
        DataInputStream dis = new DataInputStream(new ByteArrayInputStream(db.toByteArray()));
        System.out.println("data: " + dis.readInt() + " " + dis.readLong() + " " + dis.readDouble() + " " + dis.readFloat() + " " + dis.readBoolean() + " " + dis.readByte() + " " + dis.readShort() + " " + dis.readChar() + " " + dis.readUTF());
        System.out.println("data size: " + dos.size());
        tt("readUTF eof", () -> new DataInputStream(new ByteArrayInputStream(new byte[]{0, 5, 65})).readUTF());

        InputStreamReader isr = new InputStreamReader(new ByteArrayInputStream("aé€".getBytes("UTF-8")), "UTF-8");
        StringBuilder sb = new StringBuilder();
        int c;
        while ((c = isr.read()) != -1) sb.append((char) c);
        System.out.println("isr: " + sb + " enc=" + isr.getEncoding());
        ByteArrayOutputStream ob = new ByteArrayOutputStream();
        OutputStreamWriter osw = new OutputStreamWriter(ob, "UTF-8");
        osw.write("aé€");
        osw.flush();
        System.out.println("osw bytes: " + Arrays.toString(ob.toByteArray()));

        BufferedInputStream bis = new BufferedInputStream(new ByteArrayInputStream("0123456789".getBytes("UTF-8")));
        bis.mark(4);
        System.out.println("bis: " + bis.read() + " " + bis.read());
        bis.reset();
        System.out.println("bis after reset: " + bis.read());
        PushbackInputStream pis = new PushbackInputStream(new ByteArrayInputStream("ab".getBytes("UTF-8")));
        int p1 = pis.read();
        pis.unread(p1);
        System.out.println("pushback: " + pis.read() + " " + pis.read());

        PrintWriter pw = new PrintWriter(new StringWriter());
        StringWriter psw = new StringWriter();
        PrintWriter pw2 = new PrintWriter(psw);
        pw2.print(42);
        pw2.print(' ');
        pw2.print(3.5);
        pw2.print(' ');
        pw2.print(true);
        pw2.print(' ');
        pw2.print("str");
        pw2.println();
        pw2.println("next");
        pw2.flush();
        System.out.println("printwriter: [" + psw + "]");
        System.out.println("pw checkError: " + pw2.checkError());

        File f = new File("probe_io_test.txt");
        if (f.exists()) f.delete();
        FileOutputStream fos = new FileOutputStream(f);
        fos.write("file-content-123".getBytes("UTF-8"));
        fos.close();
        System.out.println("file exists: " + f.exists() + " len=" + f.length() + " isFile=" + f.isFile() + " isDir=" + f.isDirectory());
        FileInputStream fis = new FileInputStream(f);
        byte[] fb = new byte[64];
        int fn = fis.read(fb);
        fis.close();
        System.out.println("file read: " + new String(fb, 0, fn, "UTF-8"));
        FileWriter fw = new FileWriter(f, true);
        fw.write("+appended");
        fw.close();
        System.out.println("file len after append: " + f.length());
        System.out.println("file name: " + f.getName() + " abs: " + f.getAbsolutePath().endsWith("probe_io_test.txt"));
        System.out.println("file delete: " + f.delete() + " exists=" + f.exists());
        tt("missing file", () -> new FileInputStream("definitely_missing_12345.txt"));

        SequenceInputStream seq = new SequenceInputStream(new ByteArrayInputStream("AB".getBytes("UTF-8")), new ByteArrayInputStream("CD".getBytes("UTF-8")));
        StringBuilder sq = new StringBuilder();
        int sc;
        while ((sc = seq.read()) != -1) sq.append((char) sc);
        System.out.println("sequence: " + sq);

        BufferedWriter bw = new BufferedWriter(new StringWriter());
        StringWriter bsw = new StringWriter();
        BufferedWriter bw2 = new BufferedWriter(bsw);
        bw2.write("one");
        bw2.newLine();
        bw2.write("two");
        bw2.flush();
        System.out.println("bufferedwriter sep ok: " + bsw.toString().contains("one") + " " + bsw.toString().contains("two"));
    }
}
