import java.util.List;
import java.util.stream.Collectors;
import java.util.stream.Stream;

public class KnownStreamFactories {
    public static void main(String[] args) {
        System.out.println("of count: " + Stream.of(1, 2, 3).count());
        System.out.println("joined: " + List.of("a", "b", "c").stream().collect(Collectors.joining(",")));
    }
}
