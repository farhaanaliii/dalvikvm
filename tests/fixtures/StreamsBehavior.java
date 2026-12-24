import java.util.*;
import java.util.stream.*;

public class StreamsBehavior {
    public static void main(String[] args) {
        List<String> words = Arrays.asList("banana", "apple", "cherry", "avocado", "berry");
        System.out.println("filter-map-list: " + words.stream().filter(w -> w.startsWith("b")).map(String::toUpperCase).collect(Collectors.toList()));
        System.out.println("lens: " + words.stream().map(String::length).collect(Collectors.toList()));
        System.out.println("count-gt5: " + words.stream().filter(w -> w.length() > 5).count());
        System.out.println("sorted-list: " + words.stream().sorted().collect(Collectors.toList()));
        System.out.println("map-sorted-list: " + words.stream().map(String::toUpperCase).sorted().collect(Collectors.toList()));
        System.out.println("anymatch: " + words.stream().anyMatch(w -> w.equals("apple")));
        System.out.println("allmatch: " + words.stream().allMatch(w -> w.length() >= 5));
        System.out.println("nonematch: " + words.stream().noneMatch(w -> w.equals("fig")));
        Set<String> set = words.stream().collect(Collectors.toSet());
        System.out.println("set-size: " + set.size() + " has-apple=" + set.contains("apple"));
        StringBuilder fb = new StringBuilder();
        Arrays.asList("x", "y", "z").stream().forEach(s -> fb.append(s));
        System.out.println("foreach: " + fb);
        System.out.println("joining-plain: " + words.stream().collect(Collectors.joining(",")));
        System.out.println("sorted-joining: " + words.stream().sorted().collect(Collectors.joining(",")));
        System.out.println("joining-affix: " + words.stream().limit(2).collect(Collectors.joining(",", "[", "]")));
        System.out.println("concat: " + Stream.concat(Stream.of("a", "b"), Stream.of("c")).collect(Collectors.toList()));
        System.out.println("of-count: " + Stream.of("a", "b", "c").count());
        System.out.println("of-single: " + Stream.of("solo").count());
        System.out.println("reduce-opt: " + Stream.of("a", "b", "c").reduce((a, b) -> a + b).orElse("none"));
        System.out.println("reduce-id: " + words.stream().reduce("", (a, b) -> a + b));
        System.out.println("reduce-empty: " + Stream.<String>of().reduce((a, b) -> a + b).orElse("none"));
        System.out.println("findfirst: " + words.stream().filter(w -> w.startsWith("c")).findFirst().orElse("none"));
        System.out.println("findany: " + Stream.of("x", "y").findAny().orElse("none"));
        System.out.println("distinct: " + Stream.of("a", "b", "a", "c", "b").distinct().collect(Collectors.toList()));
        System.out.println("limit-only: " + Stream.of(1, 2, 3, 4).limit(2).collect(Collectors.toList()));
        System.out.println("skip-only: " + Stream.of(1, 2, 3, 4).skip(3).collect(Collectors.toList()));
        System.out.println("min-word: " + words.stream().min(Comparator.naturalOrder()).orElse("none"));
        System.out.println("max-word: " + words.stream().max(Comparator.naturalOrder()).orElse("none"));
        System.out.println("toarray: " + Arrays.toString(words.stream().toArray()));
        System.out.println("toarray-typed: " + Arrays.toString(words.stream().toArray(String[]::new)));

        System.out.println("range-sum: " + IntStream.range(1, 6).sum());
        System.out.println("range-closed: " + IntStream.rangeClosed(1, 5).sum());
        System.out.println("int-boxed: " + IntStream.range(1, 4).boxed().collect(Collectors.toList()));
        System.out.println("int-squares: " + IntStream.range(1, 5).map(x -> x * x).boxed().collect(Collectors.toList()));
        System.out.println("int-filter-sum: " + IntStream.range(1, 10).filter(x -> x % 2 == 0).sum());
        System.out.println("skip-limit: " + IntStream.range(0, 10).skip(2).limit(3).boxed().collect(Collectors.toList()));
        System.out.println("int-maxmin: max=" + IntStream.of(3, 9, 4).max().getAsInt() + " min=" + IntStream.of(3, 9, 4).min().getAsInt());
        System.out.println("int-avg: " + IntStream.of(2, 4, 6).average().getAsDouble());
        System.out.println("int-count: " + IntStream.range(0, 7).count());
        System.out.println("int-sum-direct: " + IntStream.of(1, 2, 3).sum());
        System.out.println("int-reduce: " + IntStream.of(1, 2, 3, 4).reduce(0, (a, b) -> a + b));

        System.out.println("long-sum: " + LongStream.of(10L, 20L, 30L).sum());
        System.out.println("long-range: " + LongStream.range(1, 5).sum());
        System.out.println("double-sum: " + DoubleStream.of(0.5, 1.25).sum());
        int[] arr = {5, 3, 8, 1};
        System.out.println("array-stream-sorted: " + Arrays.stream(arr).sorted().boxed().collect(Collectors.toList()));

        List<Person> people = Arrays.asList(new Person("amy", 30), new Person("bob", 25), new Person("cy", 35));
        System.out.println("total-age: " + people.stream().mapToInt(p -> p.age).sum());
        System.out.println("sorted-by-age: " + people.stream().sorted(Comparator.comparingInt(p -> p.age)).map(p -> p.name).collect(Collectors.joining("-")));
        Map<String, List<Person>> grouped = people.stream().collect(Collectors.groupingBy(p -> p.age >= 30 ? "senior" : "junior"));
        System.out.println("group-sizes: " + grouped.get("senior").size() + "/" + grouped.get("junior").size());

        Optional<String> o1 = Optional.of("hello");
        System.out.println("opt-of: present=" + o1.isPresent() + " get=" + o1.get());
        System.out.println("opt-map: " + o1.map(String::toUpperCase).orElse("x"));
        System.out.println("opt-filter: " + o1.filter(s -> s.length() > 10).orElse("short"));
        System.out.println("opt-orelseget: " + Optional.<String>empty().orElseGet(() -> "supplied"));
        System.out.println("opt-empty: " + Optional.empty().orElse("fallback"));
        System.out.println("opt-nullable: " + Optional.ofNullable("v").isPresent());
        System.out.println("flatmap: " + Stream.of("a b", "c", "").flatMap(s -> s.isEmpty() ? null : Stream.of(s.split(" "))).collect(Collectors.toList()));
        System.out.println("mapping: " + people.stream().collect(Collectors.groupingBy(p -> p.age >= 30 ? "senior" : "junior", Collectors.mapping(p -> p.name, Collectors.toList()))).get("senior"));
        System.out.println("mapping-set: " + Stream.of("aa", "b", "cc").collect(Collectors.mapping(String::length, Collectors.toSet())).size());
        System.out.println("takewhile: " + Stream.of(1, 2, 3, 1).takeWhile(x -> x < 3).collect(Collectors.toList()));
        System.out.println("dropwhile: " + Stream.of(1, 2, 3, 1).dropWhile(x -> x < 3).collect(Collectors.toList()));
        System.out.println("group-count: " + Stream.of(5, 3, 8, 3, 9, 1, 8).collect(Collectors.groupingBy(x -> x % 2, TreeMap::new, Collectors.counting())));
        System.out.println("partition: " + Stream.of(5, 3, 8, 1).collect(Collectors.partitioningBy(x -> x > 4)));
        System.out.println("tomap: " + Stream.of("a=1", "b=2").collect(Collectors.toMap(v -> v.split("=")[0], v -> v.split("=")[1], (x, y) -> x, TreeMap::new)));
        try {
            Stream.of("a=1", "a=2").collect(Collectors.toMap(v -> v.split("=")[0], v -> v));
            System.out.println("tomap-dup: none");
        } catch (IllegalStateException e) {
            System.out.println("tomap-dup: " + e.getClass().getSimpleName());
        }
        System.out.println("summarizing: " + Stream.of(5, 3, 8).collect(Collectors.summarizingInt(Integer::intValue)).getSum());
        System.out.println("teeing: " + Stream.of(5, 3, 8).collect(Collectors.teeing(Collectors.counting(), Collectors.summingInt(Integer::intValue), (c, sum) -> c + "/" + sum)));
        System.out.println("filtering: " + Stream.of(5, 3, 8).collect(Collectors.filtering(x -> x > 3, Collectors.counting())));
        System.out.println("minby: " + Stream.of(5, 3, 8).collect(Collectors.minBy(Integer::compareTo)).orElse(-1));
        System.out.println("iterate: " + Stream.iterate(1, x -> x * 2).limit(5).collect(Collectors.toList()));
        System.out.println("iterate-pred: " + Stream.iterate(1, x -> x < 20, x -> x * 2).collect(Collectors.toList()));
        int[] counter = {0};
        System.out.println("generate: " + Stream.generate(() -> ++counter[0]).limit(3).collect(Collectors.toList()));
        System.out.println("ofnullable: " + Stream.ofNullable(null).count() + "/" + Stream.ofNullable("x").count());
        counter[0] = 0;
        boolean matched = Stream.of(1, 2, 3, 4).peek(x -> counter[0]++).anyMatch(x -> x == 2);
        System.out.println("short-circuit: " + matched + "/" + counter[0]);
        counter[0] = 0;
        Stream<String> lazy = words.stream().peek(x -> counter[0]++);
        System.out.println("lazy-before: " + counter[0]);
        lazy.count();
        System.out.println("lazy-after-count: " + counter[0]);
        try {
            Stream<Integer> reused = Stream.of(1);
            reused.count();
            reused.count();
            System.out.println("reuse: none");
        } catch (IllegalStateException e) {
            System.out.println("reuse: " + e.getClass().getSimpleName());
        }
        System.out.println("opt-or: " + Optional.<Integer>empty().or(() -> Optional.of(7)).orElse(-1));
        System.out.println("opt-stream: " + Optional.of(3).stream().count() + "/" + Optional.empty().stream().count());
        int[] box = {0};
        Optional.<Integer>empty().ifPresentOrElse(v -> box[0] = 1, () -> box[0] = 2);
        System.out.println("opt-ifpresentorelse: " + box[0]);
        try {
            Optional.empty().get();
            System.out.println("opt-get-empty: none");
        } catch (java.util.NoSuchElementException e) {
            System.out.println("opt-get-empty: " + e.getClass().getSimpleName());
        }
        System.out.println("comparing: " + Stream.of("b2", "a10", "a2").sorted(Comparator.comparing((String v) -> v.charAt(0)).thenComparingInt(v -> Integer.parseInt(v.substring(1)))).collect(Collectors.toList()));
        System.out.println("unmodifiable: " + Stream.of(1, 2).collect(Collectors.toUnmodifiableList()).size());
        System.out.println("parallel-order: " + Arrays.asList(5, 3, 8).parallelStream().collect(Collectors.toList()));
        System.out.println("int-stats: " + IntStream.of(1, 2, 3).summaryStatistics().getAverage());
        System.out.println("maptoobj: " + IntStream.range(0, 3).mapToObj(i -> "v" + i).collect(Collectors.toList()));
        System.out.println("chars: " + "abc".chars().sum());
        System.out.println("builder: " + Stream.<Integer>builder().add(1).add(2).build().collect(Collectors.toList()));
        try {
            Stream.Builder<Integer> builder = Stream.builder();
            builder.add(1);
            builder.build();
            builder.add(2);
            System.out.println("builder-after-build: none");
        } catch (IllegalStateException e) {
            System.out.println("builder-after-build: " + e.getClass().getSimpleName());
        }
        System.out.println("done");
    }

    static class Person {
        final String name;
        final int age;
        Person(String n, int a) { name = n; age = a; }
    }
}
