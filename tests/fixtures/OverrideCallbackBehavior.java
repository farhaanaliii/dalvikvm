import java.io.*;
import java.util.*;

public class OverrideCallbackBehavior {
    static class CountingWriter extends Writer {
        StringBuilder out = new StringBuilder();
        int calls;
        public void write(char[] cbuf, int off, int len) {
            calls++;
            out.append(cbuf, off, len);
        }
        public void flush() {}
        public void close() {}
    }

    static class CountingReader extends Reader {
        String data = "hello";
        int pos;
        int calls;
        public int read(char[] cbuf, int off, int len) {
            calls++;
            if (pos >= data.length()) {
                return -1;
            }
            int n = Math.min(len, data.length() - pos);
            data.getChars(pos, pos + n, cbuf, off);
            pos += n;
            return n;
        }
        public void close() {}
    }

    static class CountingInputStream extends InputStream {
        byte[] data = {10, 20, 30};
        int pos;
        int calls;
        public int read() {
            calls++;
            return pos < data.length ? data[pos++] : -1;
        }
    }

    static class CountingOutputStream extends OutputStream {
        List<Integer> out = new ArrayList<>();
        int calls;
        public void write(int b) {
            calls++;
            out.add(b);
        }
    }

    public static void main(String[] args) throws Exception {
        CountingWriter writer = new CountingWriter();
        writer.append("hi");
        System.out.println("writer append=" + writer.out + " calls=" + writer.calls);
        CountingWriter writer2 = new CountingWriter();
        writer2.write("hi");
        writer2.append('x');
        System.out.println("writer write=" + writer2.out + " calls=" + writer2.calls);

        CountingReader reader = new CountingReader();
        System.out.println("reader single=" + reader.read() + " calls=" + reader.calls);
        CountingReader reader2 = new CountingReader();
        StringWriter sink = new StringWriter();
        long transferred = reader2.transferTo(sink);
        System.out.println("reader transfer=" + transferred + ":" + sink + " calls=" + reader2.calls);

        CountingInputStream in = new CountingInputStream();
        byte[] buf = new byte[3];
        int n = in.read(buf);
        System.out.println("input read=" + n + ":" + Arrays.toString(buf) + " calls=" + in.calls);
        CountingInputStream in2 = new CountingInputStream();
        System.out.println("input all=" + Arrays.toString(in2.readAllBytes()) + " calls=" + in2.calls);

        CountingOutputStream out = new CountingOutputStream();
        out.write(new byte[] {1, 2, 3});
        System.out.println("output write=" + out.out + " calls=" + out.calls);
    }
}
