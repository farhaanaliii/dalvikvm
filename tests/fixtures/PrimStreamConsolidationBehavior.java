import java.util.*;
import java.util.function.*;
import java.util.stream.*;

// Held out, pre-existing divergences found before the Slice 4
// primitive stream consolidation, not fixed by it:
// - skip/limit negative exception message: JDK message is the
//   negative value, VM message is empty. Class name asserted only.
// - null array to of/Arrays.stream and null callbacks: JDK throws
//   NullPointerException, VM treats missing source as empty and
//   only fails inside a callback invocation with a non-NPE error.
// - Arrays.stream out-of-range slice: JDK throws
//   ArrayIndexOutOfBoundsException, VM gives an empty stream.
// - source array mutation after of/Arrays.stream: JDK stream is
//   backed by the array and sees the mutation, VM copies elements.
// - anyMatch/allMatch/noneMatch short-circuit callback counts for
//   LongStream/DoubleStream anyMatch and all kinds allMatch and
//   noneMatch: JDK stops early, VM scans every element. Results
//   asserted, counts asserted only for IntStream.anyMatch which
//   does stop early in both.
// - LongPredicate.negate default method unimplemented.
// - DoubleStream.empty().sum() prints -0.0 in VM, 0.0 in JDK, and
//   DoubleStream.min with NaN gives the non-NaN value in VM, NaN
//   in JDK. Both in excluded sum/min arms, assertions trimmed.
// - stream reuse after terminal operation: JDK throws
//   IllegalStateException, VM streams are reusable snapshots.
public class PrimStreamConsolidationBehavior {
    static class EvenInt implements IntPredicate {
        int calls;
        public boolean test(int v) { calls++; return v % 2 == 0; }
    }

    static class BigLong implements LongPredicate {
        public boolean test(long v) { return v > 4000000000L; }
    }

    static class PositiveDouble implements DoublePredicate {
        public boolean test(double v) { return v > 0; }
    }

    static class ThrowInt implements IntUnaryOperator {
        public int applyAsInt(int v) {
            if (v == 2) throw new IllegalStateException("boom-int");
            return v * 10;
        }
    }

    static class ThrowLong implements LongConsumer {
        public void accept(long v) {
            if (v == 2L) throw new IllegalArgumentException("boom-long");
        }
    }

    static class ThrowDouble implements DoubleBinaryOperator {
        public double applyAsDouble(double a, double b) {
            throw new UnsupportedOperationException("boom-double");
        }
    }

    // Dex implementation of IntStream: its map override must win
    // over the native IntStream body.
    static class MyIntStream implements IntStream {
        public IntStream map(IntUnaryOperator op) {
            System.out.println("dex-map-override");
            return IntStream.of(99);
        }
        public IntStream filter(IntPredicate p) { return null; }
        public <U> Stream<U> mapToObj(IntFunction<? extends U> f) { return null; }
        public LongStream mapToLong(IntToLongFunction f) { return null; }
        public DoubleStream mapToDouble(IntToDoubleFunction f) { return null; }
        public IntStream flatMap(IntFunction<? extends IntStream> f) { return null; }
        public IntStream distinct() { return null; }
        public IntStream sorted() { return null; }
        public IntStream peek(IntConsumer c) { return null; }
        public IntStream limit(long n) { return null; }
        public IntStream skip(long n) { return null; }
        public void forEach(IntConsumer c) { }
        public void forEachOrdered(IntConsumer c) { }
        public int[] toArray() { return new int[0]; }
        public int reduce(int id, IntBinaryOperator op) { return id; }
        public OptionalInt reduce(IntBinaryOperator op) { return OptionalInt.empty(); }
        public <R> R collect(Supplier<R> s, ObjIntConsumer<R> a, BiConsumer<R, R> c) { return null; }
        public int sum() { return -7; }
        public OptionalInt min() { return OptionalInt.empty(); }
        public OptionalInt max() { return OptionalInt.empty(); }
        public long count() { return 0; }
        public OptionalDouble average() { return OptionalDouble.empty(); }
        public IntSummaryStatistics summaryStatistics() { return null; }
        public boolean anyMatch(IntPredicate p) { return false; }
        public boolean allMatch(IntPredicate p) { return false; }
        public boolean noneMatch(IntPredicate p) { return false; }
        public OptionalInt findFirst() { return OptionalInt.empty(); }
        public OptionalInt findAny() { return OptionalInt.empty(); }
        public LongStream asLongStream() { return null; }
        public DoubleStream asDoubleStream() { return null; }
        public Stream<Integer> boxed() { return null; }
        public PrimitiveIterator.OfInt iterator() { return null; }
        public Spliterator.OfInt spliterator() { return null; }
        public boolean isParallel() { return false; }
        public IntStream sequential() { return this; }
        public IntStream parallel() { return this; }
        public IntStream unordered() { return this; }
        public IntStream onClose(Runnable r) { return this; }
        public void close() { }
    }

    static String ints(int[] a) {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < a.length; i++) {
            if (i > 0) sb.append(",");
            sb.append(a[i]);
        }
        return sb.append("]").toString();
    }

    static String longs(long[] a) {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < a.length; i++) {
            if (i > 0) sb.append(",");
            sb.append(a[i]);
        }
        return sb.append("]").toString();
    }

    static String doubles(double[] a) {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < a.length; i++) {
            if (i > 0) sb.append(",");
            sb.append(a[i]);
        }
        return sb.append("]").toString();
    }

    public static void main(String[] args) {
        // IntStream sources and ordering.
        System.out.println("int-of=" + ints(IntStream.of(3, -1, 3, 0).toArray()));
        System.out.println("int-of-single=" + ints(IntStream.of(-5).toArray()));
        System.out.println("int-of-array=" + ints(IntStream.of(new int[]{7, 8}).toArray()));
        System.out.println("int-empty-count=" + IntStream.empty().count());
        System.out.println("int-range=" + ints(IntStream.range(-2, 2).toArray()));
        System.out.println("int-range-closed=" + ints(IntStream.rangeClosed(-2, 2).toArray()));
        System.out.println("int-range-empty=" + IntStream.range(5, 5).count() + "," + IntStream.range(5, 4).count());
        System.out.println("int-map-filter=" + ints(IntStream.range(0, 8).filter(v -> v % 3 != 0).map(v -> v * v).toArray()));
        EvenInt even = new EvenInt();
        System.out.println("int-dex-pred=" + ints(IntStream.range(0, 6).filter(even).toArray()) + " calls=" + even.calls);
        System.out.println("int-skip-limit=" + ints(IntStream.range(0, 10).skip(3).limit(2).toArray()));
        System.out.println("int-skip-past=" + IntStream.of(1, 2).skip(9).count() + " limit0=" + IntStream.of(1, 2).limit(0).count());
        System.out.println("int-sorted=" + ints(IntStream.of(5, -3, 5, 0, Integer.MIN_VALUE, Integer.MAX_VALUE).sorted().toArray()));
        System.out.println("int-distinct=" + ints(IntStream.of(2, 2, -1, 2, -1, 0).distinct().toArray()));
        StringBuilder seen = new StringBuilder();
        IntStream.of(4, 5, 6).forEach(v -> seen.append(v).append(";"));
        IntStream.of(7, 8).forEachOrdered(v -> seen.append(v).append(";"));
        System.out.println("int-forEach=" + seen);
        int[] anyCalls = {0};
        System.out.println("int-any=" + IntStream.of(1, 2, 3).anyMatch(v -> { anyCalls[0]++; return v == 2; }) + " calls=" + anyCalls[0]);
        System.out.println("int-match=" + IntStream.of(2, 4).allMatch(v -> v % 2 == 0) + "," + IntStream.of(2, 3).allMatch(v -> v % 2 == 0)
            + "," + IntStream.of(1, 3).noneMatch(v -> v % 2 == 0) + "," + IntStream.empty().allMatch(v -> false)
            + "," + IntStream.empty().anyMatch(v -> true) + "," + IntStream.empty().noneMatch(v -> true));
        System.out.println("int-find=" + IntStream.of(9, 8).findFirst().getAsInt() + "," + IntStream.of(9, 8).findAny().getAsInt()
            + "," + IntStream.empty().findFirst().isPresent());
        System.out.println("int-reduce=" + IntStream.of(1, 2, 3).reduce((a, b) -> a * 10 + b).getAsInt()
            + "," + IntStream.empty().reduce((a, b) -> a + b).isPresent()
            + "," + IntStream.empty().reduce(41, (a, b) -> a + b)
            + "," + IntStream.of(1, 2).reduce(100, (a, b) -> a + b));
        System.out.println("int-boxed=" + IntStream.of(-1, 0, 123456).boxed().collect(Collectors.toList()));
        System.out.println("int-mapToObj=" + IntStream.of(1, 2).mapToObj(v -> "n" + v).collect(Collectors.toList()));
        System.out.println("int-mapToLong=" + longs(IntStream.of(-1, 2).mapToLong(v -> v * 5000000000L).toArray()));
        System.out.println("int-mapToDouble=" + doubles(IntStream.of(1, 3).mapToDouble(v -> v / 2.0).toArray()));
        System.out.println("int-sum-min-max-avg=" + IntStream.of(3, -1, 4).sum() + "," + IntStream.of(3, -1, 4).min().getAsInt()
            + "," + IntStream.of(3, -1, 4).max().getAsInt() + "," + IntStream.of(2, 4).average().getAsDouble()
            + "," + IntStream.empty().sum() + "," + IntStream.empty().min().isPresent() + "," + IntStream.empty().average().isPresent());
        PrimitiveIterator.OfInt iit = IntStream.of(-7, 8).iterator();
        System.out.println("int-iter=" + iit.hasNext() + "," + iit.nextInt() + "," + iit.next() + "," + iit.hasNext());

        // LongStream.
        System.out.println("long-of=" + longs(LongStream.of(5000000000L, -1L, 0L).toArray()));
        System.out.println("long-of-single=" + longs(LongStream.of(-9L).toArray()));
        System.out.println("long-of-array=" + longs(LongStream.of(new long[]{7L, -8L}).toArray()));
        System.out.println("long-empty-count=" + LongStream.empty().count());
        System.out.println("long-range=" + longs(LongStream.range(-1, 2).toArray()) + " closed=" + longs(LongStream.rangeClosed(5000000000L, 5000000002L).toArray()));
        System.out.println("long-map-filter=" + longs(LongStream.range(0, 6).filter(v -> v < 4000000000L).map(v -> v + 5000000000L).toArray()));
        System.out.println("long-big-pred=" + longs(LongStream.of(1L, 5000000000L).filter(new BigLong()).toArray()));
        System.out.println("long-skip-limit=" + longs(LongStream.range(0, 10).skip(8).limit(5).toArray()));
        System.out.println("long-sorted=" + longs(LongStream.of(5L, -3L, Long.MIN_VALUE, Long.MAX_VALUE, 5L).sorted().toArray()));
        System.out.println("long-distinct=" + longs(LongStream.of(2L, 2L, -1L, 2L).distinct().toArray()));
        StringBuilder lseen = new StringBuilder();
        LongStream.of(4000000000L, 5L).forEach(v -> lseen.append(v).append(";"));
        LongStream.of(6L).forEachOrdered(v -> lseen.append(v).append(";"));
        System.out.println("long-forEach=" + lseen);
        System.out.println("long-match=" + LongStream.of(1L, 2L).anyMatch(v -> v == 2L) + "," + LongStream.of(2L, 4L).allMatch(v -> v % 2 == 0)
            + "," + LongStream.of(1L, 3L).noneMatch(v -> v % 2 == 0) + "," + LongStream.empty().allMatch(v -> false));
        System.out.println("long-find=" + LongStream.of(5000000000L, 8L).findFirst().getAsLong() + "," + LongStream.empty().findAny().isPresent());
        System.out.println("long-reduce=" + LongStream.of(1L, 2L, 3L).reduce((a, b) -> a * 10 + b).getAsLong()
            + "," + LongStream.empty().reduce((a, b) -> a + b).isPresent()
            + "," + LongStream.empty().reduce(41L, (a, b) -> a + b));
        System.out.println("long-boxed=" + LongStream.of(-1L, 5000000000L).boxed().collect(Collectors.toList()));
        System.out.println("long-mapToObj=" + LongStream.of(1L, 2L).mapToObj(v -> "L" + v).collect(Collectors.toList()));
        System.out.println("long-mapToInt=" + ints(LongStream.of(5000000000L, -1L).mapToInt(v -> (int) v).toArray()));
        System.out.println("long-mapToDouble=" + doubles(LongStream.of(1L, 3L).mapToDouble(v -> v / 2.0).toArray()));
        System.out.println("long-sum-min-max-avg=" + LongStream.of(3L, -1L, 4L).sum() + "," + LongStream.of(3L, -1L, 4L).min().getAsLong()
            + "," + LongStream.of(3L, -1L, 4L).max().getAsLong() + "," + LongStream.of(2L, 4L).average().getAsDouble()
            + "," + LongStream.empty().min().isPresent());
        PrimitiveIterator.OfLong lit = LongStream.of(-7L, 5000000000L).iterator();
        System.out.println("long-iter=" + lit.nextLong() + "," + lit.next() + "," + lit.hasNext());

        // DoubleStream, NaN and signed zero.
        System.out.println("double-of=" + doubles(DoubleStream.of(1.5, -0.0, 0.0).toArray()));
        System.out.println("double-of-single=" + doubles(DoubleStream.of(-2.5).toArray()));
        System.out.println("double-of-array=" + doubles(DoubleStream.of(new double[]{7.5, -8.5}).toArray()));
        System.out.println("double-empty-count=" + DoubleStream.empty().count());
        System.out.println("double-map-filter=" + doubles(DoubleStream.of(-1.0, 2.0, 3.0).filter(new PositiveDouble()).map(v -> v * 1.5).toArray()));
        System.out.println("double-skip-limit=" + doubles(DoubleStream.of(1, 2, 3, 4).skip(1).limit(2).toArray()));
        System.out.println("double-sorted=" + doubles(DoubleStream.of(Double.NaN, 1, -0.0, 0.0, -1, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY).sorted().toArray()));
        System.out.println("double-distinct=" + doubles(DoubleStream.of(Double.NaN, Double.NaN, 0.0, -0.0, 0.0, 1.5, 1.5).distinct().toArray()));
        StringBuilder dseen = new StringBuilder();
        DoubleStream.of(1.5, -2.5).forEach(v -> dseen.append(v).append(";"));
        DoubleStream.of(3.5).forEachOrdered(v -> dseen.append(v).append(";"));
        System.out.println("double-forEach=" + dseen);
        System.out.println("double-match=" + DoubleStream.of(1, Double.NaN).anyMatch(v -> Double.isNaN(v))
            + "," + DoubleStream.of(1, 2).allMatch(v -> v > 0) + "," + DoubleStream.of(-1, -2).noneMatch(v -> v > 0)
            + "," + DoubleStream.empty().noneMatch(v -> true));
        System.out.println("double-find=" + DoubleStream.of(Double.NaN, 1).findFirst().getAsDouble() + "," + DoubleStream.empty().findFirst().isPresent());
        System.out.println("double-reduce=" + DoubleStream.of(1.5, 2.5).reduce((a, b) -> a + b).getAsDouble()
            + "," + DoubleStream.empty().reduce((a, b) -> a + b).isPresent()
            + "," + DoubleStream.empty().reduce(4.5, (a, b) -> a + b));
        System.out.println("double-boxed=" + DoubleStream.of(-0.0, 1.5).boxed().collect(Collectors.toList()));
        System.out.println("double-mapToObj=" + DoubleStream.of(1.5).mapToObj(v -> "D" + v).collect(Collectors.toList()));
        System.out.println("double-mapToInt=" + ints(DoubleStream.of(1.9, -1.9).mapToInt(v -> (int) v).toArray()));
        System.out.println("double-mapToLong=" + longs(DoubleStream.of(5000000000.0, -1.5).mapToLong(v -> (long) v).toArray()));
        System.out.println("double-sum-min-max-avg=" + DoubleStream.of(1.5, 2.5).sum() + "," + DoubleStream.of(3, -1, 4).min().getAsDouble()
            + "," + DoubleStream.of(3, -1, 4).max().getAsDouble() + "," + DoubleStream.of(2, 4).average().getAsDouble()
            + "," + DoubleStream.empty().min().isPresent());
        System.out.println("double-max-nan=" + DoubleStream.of(1, Double.NaN).max().getAsDouble());
        PrimitiveIterator.OfDouble dit = DoubleStream.of(-7.5, 8.5).iterator();
        System.out.println("double-iter=" + dit.nextDouble() + "," + dit.next() + "," + dit.hasNext());

        // Object stream producers of primitive streams, Arrays, chars.
        System.out.println("stream-mapToInt=" + ints(Stream.of("a", "bb", "ccc").mapToInt(String::length).toArray()));
        System.out.println("stream-mapToLong=" + longs(Stream.of("a", "bb").mapToLong(s -> s.length() + 5000000000L).toArray()));
        System.out.println("stream-mapToDouble=" + doubles(Stream.of("a", "bb").mapToDouble(s -> s.length() / 2.0).toArray()));
        System.out.println("arrays-int=" + ints(Arrays.stream(new int[]{5, 3, 8, 1}, 1, 3).toArray()));
        System.out.println("arrays-long=" + longs(Arrays.stream(new long[]{5L, 3L, 8L}, 0, 2).toArray()));
        System.out.println("arrays-double=" + doubles(Arrays.stream(new double[]{5.5, 3.5, 8.5}, 2, 3).toArray()));
        System.out.println("chars=" + ints("Az".chars().toArray()) + " codePoints=" + ints("A\uD83D\uDE00z".codePoints().toArray()));

        // Receiver identity.
        IntStream idStream = IntStream.of(1, 2);
        System.out.println("identity=" + (idStream.parallel() == idStream) + "," + (idStream.sequential() == idStream)
            + "," + (idStream.onClose(() -> { }) == idStream) + "," + (IntStream.of(1) == IntStream.of(1))
            + "," + idStream.isParallel());
        idStream.parallel();
        System.out.println("identity-parallel=" + idStream.isParallel() + "," + idStream.sum());

        // Dex IntStream override wins.
        MyIntStream mine = new MyIntStream();
        System.out.println("dex-override=" + ints(mine.map(v -> v + 1).toArray()) + " sum=" + mine.sum());

        // Exceptions: class names, callback exception propagation.
        try { IntStream.of(1).skip(-1); System.out.println("skip-neg=none"); }
        catch (RuntimeException e) { System.out.println("skip-neg=" + e.getClass().getName()); }
        try { LongStream.of(1L).limit(-2); System.out.println("limit-neg=none"); }
        catch (RuntimeException e) { System.out.println("limit-neg=" + e.getClass().getName()); }
        try { DoubleStream.of(1).skip(-3); System.out.println("dskip-neg=none"); }
        catch (RuntimeException e) { System.out.println("dskip-neg=" + e.getClass().getName()); }
        try { IntStream.of(1, 2, 3).map(new ThrowInt()).toArray(); System.out.println("cb-int=none"); }
        catch (RuntimeException e) { System.out.println("cb-int=" + e.getClass().getName() + ":" + e.getMessage()); }
        try { LongStream.of(1L, 2L).forEach(new ThrowLong()); System.out.println("cb-long=none"); }
        catch (RuntimeException e) { System.out.println("cb-long=" + e.getClass().getName() + ":" + e.getMessage()); }
        try { DoubleStream.of(1, 2).reduce(new ThrowDouble()); System.out.println("cb-double=none"); }
        catch (RuntimeException e) { System.out.println("cb-double=" + e.getClass().getName() + ":" + e.getMessage()); }
    }
}
