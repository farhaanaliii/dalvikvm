import java.util.*;
import java.util.stream.*;

public class StreamPrimitiveBehavior {
    public static void main(String[] args) {
        PrimitiveIterator.OfInt it = IntStream.of(7, 8, 9).iterator();
        System.out.println("int it=" + it.nextInt() + "," + it.nextInt() + " hasNext=" + it.hasNext() + " next=" + it.next());
        PrimitiveIterator.OfLong lt = LongStream.of(5000000000L, 6L).iterator();
        System.out.println("long it=" + lt.nextLong() + "," + lt.next());
        PrimitiveIterator.OfDouble dt = DoubleStream.of(1.5, 2.5).iterator();
        System.out.println("double it=" + dt.nextDouble() + "," + dt.next());

        DoubleStream ds = DoubleStream.of(1.0, 2.0);
        System.out.println("parallel before=" + ds.isParallel());
        ds.parallel();
        System.out.println("parallel after=" + ds.isParallel());
        ds.sequential();
        System.out.println("sequential after=" + ds.isParallel() + " sum=" + ds.sum());

        IntStream is = IntStream.range(0, 3).parallel();
        System.out.println("int parallel=" + is.isParallel() + " sum=" + is.sum());
        Stream<String> ss = Stream.of("a", "b").parallel();
        System.out.println("stream parallel=" + ss.isParallel());
    }
}
