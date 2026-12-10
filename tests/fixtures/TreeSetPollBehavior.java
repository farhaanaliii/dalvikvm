import java.util.TreeSet;
public class TreeSetPollBehavior {
    public static void main(String[] args) {
        TreeSet<Integer> set = new TreeSet<>();
        for (int i = 0; i < 20; i++) set.add(i * 7 % 20);
        System.out.println("size=" + set.size() + " first=" + set.first() + " last=" + set.last());
        StringBuilder sb = new StringBuilder();
        while (!set.isEmpty()) {
            sb.append(set.pollLast()).append(',');
        }
        System.out.println("polled=" + sb);
        System.out.println("after size=" + set.size() + " empty=" + set.isEmpty() + " contains3=" + set.contains(3) + " pollLast=" + set.pollLast() + " pollFirst=" + set.pollFirst());
        set.add(5); set.add(1); set.add(9);
        System.out.println("refill=" + set + " pollFirst=" + set.pollFirst() + " size=" + set.size() + " rest=" + set);
        try {
            new TreeSet<Integer>().last();
            System.out.println("no-throw");
        } catch (java.util.NoSuchElementException e) {
            System.out.println("throws-empty");
        }
    }
}
