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
        Set<String> set = words.stream().collect(Collectors.toSet());
        System.out.println("set-size: " + set.size() + " has-apple=" + set.contains("apple"));
        StringBuilder fb = new StringBuilder();
        Arrays.asList("x", "y", "z").stream().forEach(s -> fb.append(s));
        System.out.println("foreach: " + fb);

        System.out.println("range-sum: " + IntStream.range(1, 6).sum());
        System.out.println("range-closed: " + IntStream.rangeClosed(1, 5).sum());
        System.out.println("int-boxed: " + IntStream.range(1, 4).boxed().collect(Collectors.toList()));

        List<Person> people = Arrays.asList(new Person("amy", 30), new Person("bob", 25), new Person("cy", 35));
        System.out.println("total-age: " + people.stream().mapToInt(p -> p.age).sum());

        Optional<String> o1 = Optional.of("hello");
        System.out.println("opt-of: present=" + o1.isPresent() + " get=" + o1.get());
        System.out.println("opt-empty: " + Optional.empty().orElse("fallback"));
        System.out.println("opt-nullable: " + Optional.ofNullable("v").isPresent());
        System.out.println("done");
    }

    static class Person {
        final String name;
        final int age;
        Person(String n, int a) { name = n; age = a; }
    }
}
