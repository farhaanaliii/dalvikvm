import java.math.MathContext;
import java.math.RoundingMode;

public class MathFieldGetterBehavior {
    public static void main(String[] args) {
        System.out.println("upName=" + RoundingMode.UP.name());
        System.out.println("upOrdinal=" + RoundingMode.UP.ordinal());
        System.out.println("upToString=" + RoundingMode.UP.toString());
        System.out.println("halfUpName=" + RoundingMode.HALF_UP.name());
        System.out.println("halfUpOrdinal=" + RoundingMode.HALF_UP.ordinal());
        MathContext ctx = new MathContext(10, RoundingMode.HALF_EVEN);
        System.out.println("ctxMode=" + ctx.getRoundingMode());
        System.out.println("ctxModeName=" + ctx.getRoundingMode().name());
        MathContext decimal32 = MathContext.DECIMAL32;
        System.out.println("decimal32Mode=" + decimal32.getRoundingMode());
    }
}
