import java.io.*;

public class WriterAppendBehavior {
    interface Body {
        void run() throws Exception;
    }

    static void tt(String label, Body body) {
        try {
            body.run();
            System.out.println(label + ": ok");
        } catch (Throwable t) {
            System.out.println(label + ": " + t.getClass().getName());
        }
    }

    public static void main(String[] args) throws Exception {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        OutputStreamWriter osw = new OutputStreamWriter(bytes, "UTF-8");
        System.out.println("osw same: " + (osw.append("hello") == osw));
        osw.append(" world", 0, 6);
        osw.append('!');
        osw.append((CharSequence) null);
        osw.append((CharSequence) null, 0, 2);
        osw.flush();
        System.out.println("osw: [" + new String(bytes.toByteArray(), "UTF-8") + "]");
        tt("osw bounds end", () -> osw.append("abc", 0, 4));
        tt("osw bounds order", () -> osw.append("abc", 2, 1));
        tt("osw bounds negative", () -> osw.append("abc", -1, 2));
        tt("osw bounds null", () -> osw.append((CharSequence) null, 0, 5));
        osw.close();
        tt("osw closed append", () -> osw.append("x"));
        tt("osw closed append char", () -> osw.append('x'));

        File f = new File("probe_writer_append.txt");
        if (f.exists()) f.delete();
        FileWriter fw = new FileWriter(f);
        System.out.println("fw same: " + (fw.append("file") == fw));
        fw.append("-text", 0, 5);
        fw.append('!');
        fw.append((CharSequence) null);
        fw.close();
        FileInputStream fis = new FileInputStream(f);
        byte[] fb = new byte[64];
        int fn = fis.read(fb);
        fis.close();
        System.out.println("fw: [" + new String(fb, 0, fn, "UTF-8") + "] delete=" + f.delete());

        StringWriter bufferedTarget = new StringWriter();
        BufferedWriter bw = new BufferedWriter(bufferedTarget);
        System.out.println("bw same: " + (bw.append("buffered") == bw));
        bw.append(" text", 0, 5);
        bw.append('!');
        bw.append((CharSequence) null);
        bw.flush();
        System.out.println("bw: [" + bufferedTarget + "]");
        bw.close();
        tt("bw closed append", () -> bw.append("x"));

        StringWriter sw = new StringWriter();
        System.out.println("sw same: " + (sw.append("string") == sw));
        sw.append(" writer", 0, 7);
        sw.append('!');
        sw.append((CharSequence) null);
        sw.append((CharSequence) null, 2, 4);
        System.out.println("sw: [" + sw + "]");
        tt("sw bounds", () -> sw.append("abc", 1, 9));
        sw.close();
        sw.append("after-close");
        System.out.println("sw after close: [" + sw + "]");

        StringWriter printTarget = new StringWriter();
        PrintWriter pw = new PrintWriter(printTarget);
        System.out.println("pw same: " + (pw.append("print") == pw));
        pw.append(" writer", 0, 7);
        pw.append('!');
        pw.append((CharSequence) null);
        pw.flush();
        System.out.println("pw: [" + printTarget + "] error=" + pw.checkError());
        tt("pw bounds", () -> pw.append("abc", 0, 4));
        pw.close();
        pw.append("after-close");
        System.out.println("pw after close: [" + printTarget + "] error=" + pw.checkError());

        Writer writer = new OutputStreamWriter(new ByteArrayOutputStream(), "UTF-8");
        System.out.println("writer same: " + (writer.append("base") == writer));
        writer.close();
        tt("writer closed append", () -> writer.append("x"));
    }
}
