import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.LinkedList;

public class CollectionAndFieldBehavior {
    static class Base {
        int a = 0;
        Object b = null;

        int baseA() {
            return a;
        }

        Object baseB() {
            return b;
        }
    }

    static class Sub extends Base {
        int a = 2;
        Object b = "sub";
    }

    static class Item {
        int a = 7;
        String name = "same";
    }

    static String hex(byte[] bytes) {
        StringBuilder out = new StringBuilder();
        for (byte value : bytes) {
            out.append(String.format("%02x", value));
        }
        return out.toString();
    }

    public static void main(String[] args) throws Exception {
        ArrayList<String> array = new ArrayList<>();
        array.add("a");
        array.add("c");
        array.add(1, "b");
        array.add(0, "z");
        System.out.println(array);

        LinkedList<String> linked = new LinkedList<>();
        linked.add("a");
        linked.add("c");
        linked.add(1, "b");
        linked.add(0, "z");
        System.out.println(linked);

        try {
            array.add(9, "x");
            System.out.println("no exception");
        } catch (IndexOutOfBoundsException e) {
            System.out.println(e.getClass().getName());
        }

        Item first = new Item();
        Item second = new Item();
        LinkedList<Item> items = new LinkedList<>();
        items.add(first);
        items.add(second);
        System.out.println(items.remove(second));
        System.out.println(items.get(0) == first);
        System.out.println(items.size());

        Sub sub = new Sub();
        System.out.println(sub.a + " " + sub.baseA() + " " + sub.b + " " + sub.baseB());
        sub.a = 20;
        ((Base) sub).a = 10;
        System.out.println(sub.a + " " + sub.baseA());

        MessageDigest digest = MessageDigest.getInstance("SHA-256");
        digest.update("ab".getBytes("UTF-8"));
        MessageDigest clone = (MessageDigest) digest.clone();
        digest.update("c".getBytes("UTF-8"));
        clone.update("d".getBytes("UTF-8"));
        System.out.println(hex(digest.digest()));
        System.out.println(hex(clone.digest()));
        System.out.println(clone.getAlgorithm());

        System.out.println(new RuntimeException("boom"));
        System.out.println(new RuntimeException());
        System.out.println(new NullPointerException("missing"));
    }
}
