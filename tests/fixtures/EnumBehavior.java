import java.math.RoundingMode;
import java.util.Arrays;
import java.util.concurrent.TimeUnit;

public class EnumBehavior {
    public static void main(String[] args) {
        System.out.println("state=" + Thread.State.RUNNABLE + " ordinal=" + Thread.State.RUNNABLE.ordinal());
        System.out.println("states=" + Arrays.toString(Thread.State.values()));
        System.out.println("stateValueOf=" + Thread.State.valueOf("WAITING"));
        System.out.println("timeUnit=" + TimeUnit.valueOf("SECONDS") + " ordinal=" + TimeUnit.SECONDS.ordinal());
        System.out.println("rounding=" + RoundingMode.valueOf("HALF_UP"));
        System.out.println("enumValueOf=" + Enum.valueOf(TimeUnit.class, "MINUTES"));
        try {
            TimeUnit.valueOf("FORTNIGHTS");
            System.out.println("bad accepted");
        } catch (IllegalArgumentException e) {
            System.out.println("bad rejected: " + e.getMessage());
        }
        try {
            RoundingMode.valueOf(null);
            System.out.println("null accepted");
        } catch (NullPointerException e) {
            System.out.println("null rejected");
        }
    }
}
