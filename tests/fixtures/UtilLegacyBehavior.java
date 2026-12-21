import java.util.*;

public class UtilLegacyBehavior {
    public static void main(String[] args) {
        Stack<String> stack = new Stack<>();
        System.out.println("empty=" + stack.empty());
        stack.push("a");
        stack.push("b");
        System.out.println("peek=" + stack.peek() + " search a=" + stack.search("a") + " search z=" + stack.search("z"));
        System.out.println("pop=" + stack.pop() + " size=" + stack.size());
        try {
            new Stack<>().pop();
            System.out.println("empty pop accepted");
        } catch (EmptyStackException e) {
            System.out.println("empty pop rejected");
        }

        Vector<String> vector = new Vector<>();
        vector.addElement("x");
        vector.addElement("z");
        vector.insertElementAt("y", 1);
        System.out.println("vector=" + vector + " elementAt=" + vector.elementAt(1)
            + " first=" + vector.firstElement() + " last=" + vector.lastElement());
        vector.setElementAt("Y", 1);
        vector.removeElementAt(0);
        System.out.println("vector2=" + vector + " removeElement=" + vector.removeElement("z") + " left=" + vector);

        Date date = new Date(1000L);
        Object copy = date.clone();
        System.out.println("date=" + date + " clone=" + copy + " equal=" + date.equals(copy));
    }
}
