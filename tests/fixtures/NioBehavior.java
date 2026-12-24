import java.io.*;
import java.nio.*;
import java.nio.channels.*;
import java.nio.file.*;
import java.util.*;

public class NioBehavior {
    interface R { void run() throws Exception; }
    static void p(String label, Object value) { System.out.println(label + "=" + value); }
    static void t(String label, R body) {
        try { body.run(); p(label, "ok"); }
        catch (Throwable e) { p(label, e.getClass().getSimpleName()); }
    }

    public static void main(String[] args) throws Exception {
        ByteBuffer b = ByteBuffer.allocate(16);
        b.putInt(0x01020304); b.put((byte) 0x7f); b.flip();
        p("getInt", Integer.toHexString(b.getInt()));
        b.position(2); b.mark(); b.position(5); b.reset();
        p("markReset", b.position());
        ByteBuffer dup = b.duplicate(); dup.reset();
        p("dupMark", dup.position() + "/" + b.position());
        b.position(1);
        t("markDiscardedByPosition", () -> b.reset());
        b.position(4); b.mark(); b.limit(3);
        t("markDiscardedByLimit", () -> b.reset());
        b.clear(); t("resetNoMark", () -> b.reset());
        ByteBuffer sliceSrc = ByteBuffer.wrap(new byte[] {10, 11, 12, 13, 14});
        sliceSrc.position(1); sliceSrc.mark(); sliceSrc.limit(4);
        ByteBuffer slice = sliceSrc.slice();
        p("slice", slice.capacity() + "/" + slice.get(0) + "/" + slice.get(2));
        t("sliceNoMark", () -> slice.reset());
        slice.put(0, (byte) 99);
        p("sliceShared", sliceSrc.get(1));

        ByteBuffer types = ByteBuffer.allocate(16);
        types.putChar('A'); types.putFloat(1.5f); types.putDouble(-2.25); types.flip();
        p("types", types.getChar() + "/" + types.getFloat() + "/" + types.getDouble());
        p("typesAbs", types.getChar(0) + "/" + types.getFloat(2) + "/" + types.getDouble(6));
        ByteBuffer le = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN);
        le.putChar((char) 0x0102); le.putFloat(1.5f); le.flip();
        p("leTypes", Integer.toHexString(le.getChar()) + "/" + le.getFloat());

        ByteBuffer backing = ByteBuffer.allocate(16);
        IntBuffer ints = backing.asIntBuffer();
        ints.put(111); ints.put(222);
        p("intView", ints.capacity() + "/" + ints.hasArray() + "/" + ints.isDirect() + "/" + backing.getInt(0) + "/" + backing.getInt(4));
        backing.putInt(8, 333);
        p("intViewShared", ints.get(2));
        LongBuffer longs = ByteBuffer.allocateDirect(16).asLongBuffer();
        longs.put(0x0102030405060708L); longs.flip();
        p("longView", Long.toHexString(longs.get()) + "/" + longs.isDirect() + "/" + longs.capacity());
        FloatBuffer floats = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer();
        floats.put(2.5f); floats.flip();
        p("floatView", floats.get() + "/" + floats.order());
        DoubleBuffer doubles = ByteBuffer.allocate(16).asDoubleBuffer();
        doubles.put(3.5); doubles.flip();
        p("doubleView", doubles.get() + "/" + doubles.capacity());
        IntBuffer intsDup = ints.duplicate();
        p("intDup", intsDup.position() + "/" + intsDup.capacity());
        t("intViewArray", () -> ints.array());

        p("byteCompare", ByteBuffer.wrap(new byte[] {-1}).compareTo(ByteBuffer.wrap(new byte[] {1})));
        p("byteCompareLen", ByteBuffer.wrap(new byte[] {1, 2}).compareTo(ByteBuffer.wrap(new byte[] {1, 2, 3})));
        ByteBuffer eqSrc = ByteBuffer.wrap(new byte[] {9, 1, 2}); eqSrc.position(1);
        p("byteEqualsHash", eqSrc.equals(ByteBuffer.wrap(new byte[] {1, 2})) + "/" + eqSrc.hashCode());
        p("byteEqualsOther", eqSrc.equals("x") + "/" + eqSrc.equals(null));
        p("intEqualsHash", IntBuffer.wrap(new int[] {1, 2}).equals(IntBuffer.wrap(new int[] {1, 2}))
            + "/" + IntBuffer.wrap(new int[] {1, 2}).hashCode()
            + "/" + IntBuffer.wrap(new int[] {5}).compareTo(IntBuffer.wrap(new int[] {1})));
        p("floatEquals", FloatBuffer.wrap(new float[] {Float.NaN}).equals(FloatBuffer.wrap(new float[] {Float.NaN}))
            + "/" + FloatBuffer.wrap(new float[] {-0.0f}).equals(FloatBuffer.wrap(new float[] {0.0f})));
        p("charEqualsHash", CharBuffer.wrap("ab").equals(CharBuffer.wrap("ab"))
            + "/" + CharBuffer.wrap("ab").hashCode() + "/" + CharBuffer.wrap("c").compareTo(CharBuffer.wrap("a")));

        CharBuffer chars = CharBuffer.wrap("hello");
        p("charWrap", chars.isReadOnly() + "/" + chars.hasArray() + "/" + chars.length() + "/" + chars.charAt(1));
        t("charWrapPut", () -> chars.put(0, 'H'));
        chars.position(1); chars.mark(); chars.position(4); chars.reset();
        p("charMark", chars.position());
        CharBuffer charRo = CharBuffer.allocate(4).asReadOnlyBuffer();
        p("charRo", charRo.isReadOnly() + "/" + charRo.hasArray());
        t("charRoPut", () -> charRo.put(0, 'x'));

        Path dir = Files.createTempDirectory("nio-behavior");
        p("tempDir", Files.isDirectory(dir) + "/" + dir.getFileName().toString().startsWith("nio-behavior"));
        Path tempFile = Files.createTempFile(dir, "pre", ".txt");
        p("tempFile", Files.isRegularFile(tempFile) + "/" + tempFile.getFileName().toString().startsWith("pre")
            + "/" + tempFile.getFileName().toString().endsWith(".txt"));
        Files.delete(tempFile);

        Path f = dir.resolve("data.bin");
        Files.write(f, new byte[] {9, 8, 7, 6, 5, 4, 3, 2, 1, 0});
        try (FileChannel ch = FileChannel.open(f, StandardOpenOption.READ)) {
            ByteBuffer buf = ByteBuffer.allocate(4);
            int r = ch.read(buf); buf.flip();
            p("chRead", r + "/" + buf.get() + "/" + buf.get() + "/" + ch.position() + "/" + ch.isOpen());
            ByteBuffer buf2 = ByteBuffer.allocate(4);
            int r2 = ch.read(buf2, 8); buf2.flip();
            p("chReadPos", r2 + "/" + buf2.get() + "/" + buf2.get() + "/" + ch.position());
            p("chReadEof", ch.read(ByteBuffer.allocate(4), 100));
            t("chWriteReadOnly", () -> ch.write(ByteBuffer.wrap(new byte[] {1})));
            MappedByteBuffer mapped = ch.map(FileChannel.MapMode.READ_ONLY, 2, 4);
            p("mapped", mapped.capacity() + "/" + mapped.get() + "/" + mapped.get() + "/" + mapped.isDirect() + "/" + mapped.isReadOnly());
            t("mapBeyondEof", () -> ch.map(FileChannel.MapMode.READ_ONLY, 0, 100000));
        }
        Path out = dir.resolve("out.bin");
        try (FileChannel ch = FileChannel.open(out, StandardOpenOption.CREATE, StandardOpenOption.WRITE)) {
            p("chWrite", ch.write(ByteBuffer.wrap(new byte[] {1, 2, 3, 4, 5, 6})) + "/" + ch.position());
            p("chWritePos", ch.write(ByteBuffer.wrap(new byte[] {99}), 2));
            ch.truncate(4);
            p("chTrunc", ch.size() + "/" + ch.position());
            t("chReadWriteOnly", () -> ch.read(ByteBuffer.allocate(1)));
            t("chTruncNeg", () -> ch.truncate(-1));
        }
        p("outBytes", Arrays.toString(Files.readAllBytes(out)));
        try (FileChannel ch = FileChannel.open(out, StandardOpenOption.APPEND)) {
            ch.write(ByteBuffer.wrap(new byte[] {7}));
            p("chAppend", ch.position() + "/" + ch.size());
        }
        p("appendBytes", Arrays.toString(Files.readAllBytes(out)));
        try (FileChannel ch = FileChannel.open(out, StandardOpenOption.READ, StandardOpenOption.WRITE)) {
            MappedByteBuffer mapped = ch.map(FileChannel.MapMode.READ_WRITE, 0, 8);
            p("mapExtend", ch.size() + "/" + mapped.capacity() + "/" + mapped.isReadOnly());
            mapped.put(6, (byte) 77);
            mapped.force();
        }
        p("mapBytes", Arrays.toString(Files.readAllBytes(out)));
        t("openMissing", () -> FileChannel.open(dir.resolve("nope.bin"), StandardOpenOption.READ).close());
        t("openCreateNewExists", () -> FileChannel.open(out, StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE).close());

        Files.writeString(dir.resolve("t.txt"), "hello\nworld\n");
        p("readString", Files.readString(dir.resolve("t.txt")).replace("\n", "|"));
        Path copy = dir.resolve("copy.bin");
        Files.copy(f, copy);
        t("copyExists", () -> Files.copy(f, copy));
        Files.move(copy, dir.resolve("moved.bin"));
        p("moved", Files.exists(dir.resolve("moved.bin")) + "/" + Files.exists(copy));
        p("delete", Files.deleteIfExists(dir.resolve("moved.bin")) + "/" + Files.deleteIfExists(dir.resolve("moved.bin")));
        try (DirectoryStream<Path> ds = Files.newDirectoryStream(dir)) {
            List<String> names = new ArrayList<>();
            for (Path q : ds) names.add(q.getFileName().toString());
            Collections.sort(names);
            p("dirList", names);
        }
        try (DirectoryStream<Path> ds = Files.newDirectoryStream(dir, "*.bin")) {
            List<String> names = new ArrayList<>();
            for (Path q : ds) names.add(q.getFileName().toString());
            Collections.sort(names);
            p("dirGlob", names);
            t("dirSecondIterator", () -> ds.iterator());
        }
        t("dirMissing", () -> Files.newDirectoryStream(dir.resolve("nope")));
        RandomAccessFile raf = new RandomAccessFile(f.toFile(), "r");
        raf.seek(3);
        p("raf", raf.read() + "/" + raf.getFilePointer() + "/" + raf.length());
        try (FileChannel ch = raf.getChannel()) {
            t("rafChannelWrite", () -> ch.write(ByteBuffer.wrap(new byte[] {1})));
        }
        raf.close();
        Files.delete(dir.resolve("t.txt"));
        Files.delete(out);
        Files.delete(f);
        Files.delete(dir);
        p("cleaned", Files.exists(dir));
    }
}
