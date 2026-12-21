import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentLinkedQueue;
public class ConcurrentKeySetBehavior {
    public static void main(String[] args) {
        ConcurrentHashMap.KeySetView<String, Boolean> set = ConcurrentHashMap.newKeySet();
        System.out.println(set.isEmpty());
        System.out.println(set.add("a"));
        System.out.println(set.add("a"));
        System.out.println(set.add("b"));
        System.out.println(set.size());
        System.out.println(set.contains("a"));
        System.out.println(set.getMap().size());
        System.out.println(set.getMap().get("a"));
        set.getMap().put("c", Boolean.TRUE);
        System.out.println(set.contains("c"));
        System.out.println(set.remove("a"));
        System.out.println(set.getMap().containsKey("a"));
        int seen = 0; for (String s : set) { if (s.equals("b") || s.equals("c")) seen++; } System.out.println("seen:" + seen);
        set.clear();
        System.out.println(set.isEmpty() + " " + set.getMap().isEmpty());
        try { ConcurrentHashMap.newKeySet(-1); System.out.println("no-throw"); }
        catch (IllegalArgumentException e) { System.out.println("iae"); }
        Set<Integer> big = ConcurrentHashMap.newKeySet(100);
        big.add(7);
        System.out.println(big.contains(7));
        ConcurrentLinkedQueue<String> queue = new ConcurrentLinkedQueue<String>();
        System.out.println("queue offer=" + queue.offer("a") + " add=" + queue.add("b")
            + " poll=" + queue.poll() + " size=" + queue.size());
        try { queue.offer(null); System.out.println("queue offer null accepted"); }
        catch (NullPointerException e) { System.out.println("queue offer null npe"); }
    }
}
