import java.io.*;
import java.util.*;
import java.util.zip.*;

// Held out as pre-existing divergence, probed JDK versus VM before
// this slice, not fixed here: ZipEntry dir isDirectory false in VM;
// setCrc and STORED-missing messages say CRC/crc in VM, crc-32 in
// JDK (type asserted); setCompressedSize negative throws in VM only;
// null messages differ (type asserted); checksum update(null) does
// not throw in VM; range errors are IndexOutOfBoundsException in VM,
// ArrayIndexOutOfBoundsException in JDK (family asserted);
// compressed length and needsInput after finished differ (flate2
// versus zlib, relationships asserted); totals after end do not
// throw in VM; Deflater level validation missing in VM; DOS times
// before 1980 and after 2107 clamp in VM, JDK preserves them via
// extra fields; ZipInputStream available and getSize/getCrc before
// reading differ; write with no entry exception type differs;
// putNextEntry after finish throws in VM only; inflate garbage does
// not throw in VM; ZipFile getEntry compressed size, method and crc
// are -1 in VM.
public class ZipConsolidationBehavior {
    interface Body { void run() throws Exception; }

    static void ex(String label, Body r) {
        try {
            r.run();
            System.out.println(label + " no-throw");
        } catch (Throwable t) {
            System.out.println(label + " " + t.getClass().getName());
        }
    }

    static void exMsg(String label, Body r) {
        try {
            r.run();
            System.out.println(label + " no-throw");
        } catch (Throwable t) {
            System.out.println(label + " " + t.getClass().getName() + ": " + t.getMessage());
        }
    }

    static void exRange(String label, Body r) {
        try {
            r.run();
            System.out.println(label + " no-throw");
        } catch (IndexOutOfBoundsException t) {
            System.out.println(label + " IndexOutOfBounds family");
        } catch (Throwable t) {
            System.out.println(label + " " + t.getClass().getName());
        }
    }

    static class MyEntry extends ZipEntry {
        MyEntry(String n) { super(n); }
        public String getName() { return "sub:" + super.getName(); }
    }

    static class MyDeflater extends Deflater {
        MyDeflater() { super(9, true); }
    }

    public static void main(String[] args) throws Exception {
        ZipEntry e = new ZipEntry("dir/file.txt");
        System.out.println("defaults size=" + e.getSize() + " time=" + e.getTime() + " crc=" + e.getCrc()
            + " csize=" + e.getCompressedSize() + " method=" + e.getMethod() + " comment=" + e.getComment()
            + " extra=" + Arrays.toString(e.getExtra()) + " dir=" + e.isDirectory()
            + " name=" + e.getName() + " str=" + e);
        e.setSize(0);
        e.setCompressedSize(123456789012L);
        e.setCrc(0xffffffffL);
        e.setTime(1700000000000L);
        e.setMethod(ZipEntry.STORED);
        e.setComment("hi");
        e.setExtra(new byte[] {1, 2, 3});
        System.out.println("set size=" + e.getSize() + " csize=" + e.getCompressedSize() + " crc=" + e.getCrc()
            + " time=" + e.getTime() + " method=" + e.getMethod() + " comment=" + e.getComment()
            + " extra=" + Arrays.toString(e.getExtra()));
        ZipEntry copy = new ZipEntry(e);
        System.out.println("copy name=" + copy.getName() + " size=" + copy.getSize() + " crc=" + copy.getCrc()
            + " comment=" + copy.getComment() + " sameNameObj=" + (copy.getName() == e.getName()));
        ex("setCrcNeg", () -> e.setCrc(-1));
        ex("setCrcBig", () -> e.setCrc(0x100000000L));
        exMsg("setSizeNeg", () -> e.setSize(-1));
        exMsg("setMethodBad", () -> e.setMethod(7));
        ex("entryNull", () -> new ZipEntry((String) null));
        e.setComment(null);
        e.setExtra(null);
        System.out.println("commentNull=" + e.getComment() + " extraNull=" + Arrays.toString(e.getExtra()));
        MyEntry me = new MyEntry("x.txt");
        me.setSize(5);
        ZipEntry asBase = me;
        System.out.println("subentry name=" + me.getName() + " size=" + me.getSize() + " base=" + asBase.getName());

        CRC32 crc = new CRC32();
        System.out.println("crc init=" + crc.getValue());
        crc.update(0x1ff);
        crc.update("hello".getBytes("UTF-8"));
        byte[] hb = "xxhello yy".getBytes("UTF-8");
        crc.update(hb, 2, 5);
        System.out.println("crc val=" + crc.getValue());
        crc.reset();
        crc.update(new byte[0]);
        System.out.println("crc resetEmpty=" + crc.getValue());
        Adler32 ad = new Adler32();
        System.out.println("adler init=" + ad.getValue());
        ad.update(65);
        ad.update("hello".getBytes("UTF-8"));
        ad.update(hb, 2, 5);
        System.out.println("adler val=" + ad.getValue());
        ad.reset();
        ad.update("hello".getBytes("UTF-8"));
        System.out.println("adler resetHello=" + ad.getValue());
        CRC32 c1 = new CRC32();
        CRC32 c2 = new CRC32();
        c1.update(1);
        c2.update(2);
        c1.update(3);
        c2.update(4);
        System.out.println("crc interleave " + c1.getValue() + " " + c2.getValue());
        exRange("crcUpdateRange", () -> crc.update(hb, 8, 5));
        exRange("crcUpdateNegOff", () -> crc.update(hb, -1, 2));

        byte[] input = new byte[1000];
        for (int i = 0; i < input.length; i++) {
            input[i] = (byte) (i % 7);
        }
        for (boolean nowrap : new boolean[] {false, true}) {
            Deflater def = new Deflater(6, nowrap);
            def.setInput(input);
            System.out.println("def nowrap=" + nowrap + " needs=" + def.needsInput() + " fin=" + def.finished()
                + " read=" + def.getBytesRead() + " written=" + def.getBytesWritten()
                + " tin=" + def.getTotalIn() + " tout=" + def.getTotalOut());
            byte[] small = new byte[16];
            int n1 = def.deflate(small);
            System.out.println("def partial n=" + n1 + " read=" + def.getBytesRead() + " written=" + def.getBytesWritten()
                + " tin=" + def.getTotalIn() + " tout=" + def.getTotalOut()
                + " needs=" + def.needsInput() + " fin=" + def.finished());
            def.finish();
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            bos.write(small, 0, n1);
            byte[] buf = new byte[64];
            while (!def.finished()) {
                int n = def.deflate(buf);
                bos.write(buf, 0, n);
            }
            byte[] comp = bos.toByteArray();
            System.out.println("def done writtenEqComp=" + (def.getBytesWritten() == comp.length)
                + " read=" + def.getBytesRead() + " tin=" + def.getTotalIn()
                + " toutEqWritten=" + (def.getTotalOut() == def.getBytesWritten()) + " fin=" + def.finished());
            Inflater inf = new Inflater(nowrap);
            inf.setInput(comp);
            byte[] out = new byte[100];
            int m1 = inf.inflate(out);
            System.out.println("inf partial m=" + m1 + " read=" + inf.getBytesRead() + " written=" + inf.getBytesWritten()
                + " tin=" + inf.getTotalIn() + " tout=" + inf.getTotalOut()
                + " needs=" + inf.needsInput() + " fin=" + inf.finished());
            ByteArrayOutputStream back = new ByteArrayOutputStream();
            back.write(out, 0, m1);
            while (!inf.finished()) {
                int m = inf.inflate(out);
                if (m == 0) {
                    break;
                }
                back.write(out, 0, m);
            }
            System.out.println("inf done eq=" + Arrays.equals(back.toByteArray(), input)
                + " readEqComp=" + (inf.getBytesRead() == comp.length) + " written=" + inf.getBytesWritten()
                + " tinEqRead=" + (inf.getTotalIn() == inf.getBytesRead()) + " tout=" + inf.getTotalOut()
                + " fin=" + inf.finished());
            def.end();
            inf.end();
        }

        Deflater def = new Deflater(9, true);
        def.setInput("hello hello hello".getBytes("UTF-8"));
        def.finish();
        byte[] buf = new byte[100];
        int n = def.deflate(buf);
        System.out.println("resetBefore n>0=" + (n > 0) + " read=" + def.getBytesRead() + " fin=" + def.finished());
        def.reset();
        System.out.println("resetAfter read=" + def.getBytesRead() + " written=" + def.getBytesWritten()
            + " tin=" + def.getTotalIn() + " tout=" + def.getTotalOut()
            + " fin=" + def.finished() + " needs=" + def.needsInput());
        def.setInput("world".getBytes("UTF-8"));
        def.finish();
        n = def.deflate(buf);
        Inflater inf = new Inflater(true);
        inf.setInput(buf, 0, n);
        byte[] out = new byte[100];
        int m = inf.inflate(out);
        System.out.println("resetReuse nowrap=" + new String(out, 0, m, "UTF-8") + " fin=" + inf.finished());
        inf.reset();
        System.out.println("infReset read=" + inf.getBytesRead() + " written=" + inf.getBytesWritten()
            + " fin=" + inf.finished() + " needs=" + inf.needsInput());
        inf.setInput(buf, 0, n);
        m = inf.inflate(out);
        System.out.println("infResetReuse=" + new String(out, 0, m, "UTF-8"));
        byte[] mut = "xxhelloxx".getBytes("UTF-8");
        Deflater d2 = new Deflater(6, true);
        d2.setInput(mut, 2, 5);
        mut[2] = 'H';
        d2.finish();
        n = d2.deflate(buf);
        Inflater i2 = new Inflater(true);
        i2.setInput(buf, 0, n);
        m = i2.inflate(out);
        System.out.println("mutateAfterSetInput=" + new String(out, 0, m, "UTF-8"));
        MyDeflater md = new MyDeflater();
        md.setInput("sub".getBytes("UTF-8"));
        md.finish();
        n = md.deflate(buf);
        System.out.println("subdeflater n>0=" + (n > 0) + " read=" + md.getBytesRead());
        Deflater df = new Deflater(6, true);
        df.setInput("hello hello".getBytes("UTF-8"));
        byte[] fb = new byte[100];
        int fn = df.deflate(fb, 0, fb.length, Deflater.SYNC_FLUSH);
        System.out.println("syncFlush n>0=" + (fn > 0) + " read=" + df.getBytesRead()
            + " written=" + df.getBytesWritten() + " fin=" + df.finished());
        df.finish();
        fn += df.deflate(fb, fn, fb.length - fn);
        Inflater inf2 = new Inflater(true);
        inf2.setInput(fb, 0, fn);
        byte[] fo = new byte[100];
        int fm = inf2.inflate(fo);
        System.out.println("syncFlushRound=" + new String(fo, 0, fm, "UTF-8") + " fin=" + inf2.finished());
        ex("defSetInputNull", () -> d2.setInput((byte[]) null));
        exRange("defSetInputRange", () -> d2.setInput(mut, 8, 5));
        exRange("defSetInputNeg", () -> d2.setInput(mut, -1, 2));
        ex("infSetInputNull", () -> i2.setInput((byte[]) null));
        ex("deflateNullOut", () -> d2.deflate((byte[]) null));
        exRange("deflateBadRange", () -> d2.deflate(buf, 90, 20));
        ex("inflateNullOut", () -> i2.inflate((byte[]) null));
        exRange("inflateBadRange", () -> i2.inflate(out, -1, 5));

        long[] times = {315532800000L, 1709166896000L, 1700000001000L, 4102444800000L,
            951782400000L, 1735689600000L, 1735689599000L};
        for (long t : times) {
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            ZipOutputStream zos = new ZipOutputStream(bos);
            ZipEntry ze = new ZipEntry("t.txt");
            ze.setTime(t);
            zos.putNextEntry(ze);
            zos.write(65);
            zos.closeEntry();
            zos.close();
            ZipInputStream zis = new ZipInputStream(new ByteArrayInputStream(bos.toByteArray()));
            ZipEntry re = zis.getNextEntry();
            System.out.println("dos in=" + t + " out=" + re.getTime() + " method=" + re.getMethod());
            zis.close();
        }

        ex("zosNull", () -> new ZipOutputStream(null));
        ex("zisNull", () -> new ZipInputStream(null));
        ZipOutputStream zos = new ZipOutputStream(new ByteArrayOutputStream());
        ex("putNull", () -> zos.putNextEntry(null));
        exMsg("zosSetMethodBad", () -> zos.setMethod(3));
        exMsg("zosSetLevelBad", () -> zos.setLevel(10));
        exMsg("zosSetLevelNeg", () -> zos.setLevel(-2));
        zos.setLevel(0);
        zos.setMethod(ZipEntry.DEFLATED);
        zos.setComment("archive");
        ZipEntry stored = new ZipEntry("s.bin");
        stored.setMethod(ZipEntry.STORED);
        ex("storedMissing", () -> zos.putNextEntry(stored));
        zos.close();

        ByteArrayOutputStream bos2 = new ByteArrayOutputStream();
        ZipOutputStream zo2 = new ZipOutputStream(bos2);
        zo2.putNextEntry(new ZipEntry("a.txt"));
        zo2.write("hello".getBytes("UTF-8"), 1, 3);
        zo2.closeEntry();
        zo2.finish();
        zo2.finish();
        zo2.close();
        zo2.close();
        ZipInputStream zi2 = new ZipInputStream(new ByteArrayInputStream(bos2.toByteArray()));
        ZipEntry ze2 = zi2.getNextEntry();
        System.out.println("zi entry=" + ze2.getName() + " read1=" + zi2.read());
        byte[] rb = new byte[10];
        int rn = zi2.read(rb, 0, 10);
        System.out.println("zi readRest=" + rn + " " + new String(rb, 0, rn, "UTF-8") + " readEof=" + zi2.read());
        System.out.println("zi next=" + zi2.getNextEntry());
        zi2.close();
        exMsg("ziNextAfterClose", () -> zi2.getNextEntry());

        File tmp = new File("zip-consolidation.zip");
        try (ZipOutputStream zo = new ZipOutputStream(new FileOutputStream(tmp))) {
            ZipEntry a1 = new ZipEntry("a.txt");
            a1.setTime(1700000000000L);
            zo.putNextEntry(a1);
            zo.write("AAA".getBytes("UTF-8"));
            zo.closeEntry();
            ZipEntry b1 = new ZipEntry("dir/b.txt");
            b1.setTime(1709166896000L);
            zo.putNextEntry(b1);
            zo.write("BBBB".getBytes("UTF-8"));
            zo.closeEntry();
        }
        ZipFile zf = new ZipFile(tmp);
        System.out.println("zipfile size=" + zf.size() + " nameEnds=" + zf.getName().endsWith("zip-consolidation.zip"));
        Enumeration<? extends ZipEntry> en = zf.entries();
        while (en.hasMoreElements()) {
            ZipEntry ze = en.nextElement();
            System.out.println("enum " + ze.getName() + " size=" + ze.getSize()
                + " time=" + ze.getTime() + " dir=" + ze.isDirectory());
        }
        String nm = new String("a.txt");
        ZipEntry ge = zf.getEntry(nm);
        System.out.println("getEntry name=" + ge.getName() + " sameObj=" + (ge.getName() == nm)
            + " size=" + ge.getSize() + " time=" + ge.getTime());
        System.out.println("getEntryMissing=" + zf.getEntry("nope"));
        InputStream is = zf.getInputStream(ge);
        System.out.println("zfStream=" + new String(is.readAllBytes(), "UTF-8"));
        zf.close();
        exMsg("zfClosedGetEntry", () -> zf.getEntry("a.txt"));
        exMsg("zfClosedSize", () -> zf.size());
        exMsg("zfClosedEntries", () -> zf.entries());
        System.out.println("zfClosedNameEnds=" + zf.getName().endsWith("zip-consolidation.zip"));
        tmp.delete();
    }
}
