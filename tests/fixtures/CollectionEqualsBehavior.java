import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

public class CollectionEqualsBehavior {
    public static void main(String[] args) {
        List<String> asList = Arrays.asList("a", "b");
        List<String> ofList = List.of("a", "b");
        List<String> arrayList = new ArrayList<>(List.of("a", "b"));
        System.out.println("listEq=" + asList.equals(ofList) + " " + ofList.equals(asList) + " " + arrayList.equals(ofList));
        System.out.println("listHash=" + (asList.hashCode() == ofList.hashCode()) + " " + (arrayList.hashCode() == ofList.hashCode()));
        System.out.println("unmodifiableEq=" + Collections.unmodifiableList(arrayList).equals(ofList));
        System.out.println("setEq=" + Set.of("a", "b").equals(new HashSet<>(List.of("b", "a"))));
        System.out.println("mapEq=" + Map.of("k", "v").equals(new HashMap<>(Map.of("k", "v"))));
        System.out.println("deepHash=" + Arrays.deepHashCode(new Object[] {new String[] {"a"}}));
        System.out.println("deepEq=" + Arrays.deepEquals(new Object[] {new int[] {1, 2}}, new Object[] {new int[] {1, 2}}));
        System.out.println("objectsDeepEq=" + Objects.deepEquals(new String[] {"a"}, new String[] {"a"}));
    }
}
