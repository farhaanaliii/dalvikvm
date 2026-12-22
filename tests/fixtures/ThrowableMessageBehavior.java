import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;
import java.util.List;
import java.util.regex.Pattern;

public class ThrowableMessageBehavior {
    public static void main(String[] args) {
        System.out.println("noArg=" + new IllegalStateException().getMessage());
        System.out.println("emptyArg=[" + new IllegalStateException("").getMessage() + "]");
        System.out.println("withArg=" + new IllegalStateException("boom").getMessage());
        List<Integer> list = new ArrayList<>();
        list.add(1);
        Iterator<Integer> it = list.iterator();
        try {
            it.remove();
            System.out.println("iterRemove=no-throw");
        } catch (IllegalStateException e) {
            System.out.println("iterRemove=" + e.getMessage());
        }
        try {
            Collections.unmodifiableList(list).add(2);
            System.out.println("unmod=no-throw");
        } catch (UnsupportedOperationException e) {
            System.out.println("unmod=" + e.getMessage());
        }
        try {
            Pattern.compile("[unclosed");
            System.out.println("pattern=no-throw");
        } catch (java.util.regex.PatternSyntaxException e) {
            System.out.println("pattern=" + e.getClass().getName());
            System.out.println("patternMsgNull=" + (e.getMessage() == null));
            System.out.println("patternToStringHasClass=" + e.toString().startsWith("java.util.regex.PatternSyntaxException"));
        }
    }
}
