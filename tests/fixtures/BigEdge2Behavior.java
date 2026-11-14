import java.math.*;
public class BigEdge2Behavior {
    public static void main(String[] args) {
        System.out.println("zero scale7: [" + new BigDecimal("0.0000000") + "]");
        System.out.println("zero scale-3: [" + new BigDecimal(BigInteger.ZERO, -3) + "]");
        System.out.println("zero scale7 strip: [" + new BigDecimal("0.0000000").stripTrailingZeros() + "]");
        System.out.println("plus bigint: " + new BigInteger("+42"));
        System.out.println("plus bd: " + new BigDecimal("+1.5"));
        System.out.println("integral 10.00/3: [" + new BigDecimal("10.00").divideToIntegralValue(new BigDecimal("3")) + "] scale=" + new BigDecimal("10.00").divideToIntegralValue(new BigDecimal("3")).scale());
        System.out.println("remainder 10.00/3: [" + new BigDecimal("10.00").remainder(new BigDecimal("3")) + "]");
        System.out.println("round mc 9.99 p2: " + new BigDecimal("9.99").round(new MathContext(2)));
        System.out.println("round mc 999 p2: " + new BigDecimal("999").round(new MathContext(2)));
        System.out.println("mc div 22/7 d128 digits: " + new BigDecimal("22").divide(new BigDecimal("7"), MathContext.DECIMAL128));
        System.out.println("bd longValue frac: " + new BigDecimal("123.99").longValue());
        System.out.println("bd neg longValue: " + new BigDecimal("-123.99").longValue());
        try { System.out.println("pow neg scale: " + new BigDecimal("0.5").pow(-1)); } catch (Throwable e) { System.out.println("pow neg scale threw " + e.getClass().getSimpleName()); }
        System.out.println("pow scale: " + new BigDecimal("1.20").pow(2));
        System.out.println("neg div mode floor: " + new BigDecimal("-1").divide(new BigDecimal("3"), 2, RoundingMode.FLOOR));
        System.out.println("neg div mode ceil: " + new BigDecimal("-1").divide(new BigDecimal("3"), 2, RoundingMode.CEILING));
        System.out.println("neg div mode up: " + new BigDecimal("-1").divide(new BigDecimal("3"), 2, RoundingMode.UP));
        System.out.println("neg div mode down: " + new BigDecimal("-1").divide(new BigDecimal("3"), 2, RoundingMode.DOWN));
        System.out.println("half even 2.5: " + new BigDecimal("2.5").setScale(0, RoundingMode.HALF_EVEN));
        System.out.println("half even 3.5: " + new BigDecimal("3.5").setScale(0, RoundingMode.HALF_EVEN));
        System.out.println("half even -2.5: " + new BigDecimal("-2.5").setScale(0, RoundingMode.HALF_EVEN));
    }
}
