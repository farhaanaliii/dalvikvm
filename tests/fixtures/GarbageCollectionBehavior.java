import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

public class GarbageCollectionBehavior {
    static class Node {
        Node next;
        int value;
        Node(int value) {
            this.value = value;
        }
    }

    public static void main(String[] args) {
        List<String> keep = new ArrayList<>();
        Map<String, Integer> map = new HashMap<>();
        Node head = null;
        long sum = 0;
        for (int i = 0; i < 200000; i++) {
            List<String> temp = new ArrayList<>();
            temp.add("item-" + i);
            temp.add("x" + (i % 97));
            sum += temp.get(0).length() + temp.size();
            Node node = new Node(i);
            node.next = head;
            if (i % 50000 == 0) {
                head = node;
                keep.add("keep-" + i);
                map.put("k" + i, i);
            }
        }
        System.out.println("sum=" + sum);
        System.out.println("keep=" + keep);
        System.out.println("map=" + map.size() + " " + map.get("k100000"));
        System.out.println("head=" + head.value);
    }
}
