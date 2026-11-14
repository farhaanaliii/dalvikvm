import java.math.*;
public class BigEdgeBehavior {
    public static void main(String[] args) {
        System.out.println("pad: " + new BigDecimal("1.00").divide(new BigDecimal("2")));
        System.out.println("negpref: " + new BigDecimal("1E+2").divide(new BigDecimal("2")));
        System.out.println("mode negpref: " + new BigDecimal("1E+10").divide(new BigDecimal("3"), RoundingMode.HALF_UP));
        System.out.println("mode pref: " + new BigDecimal("1.00").divide(new BigDecimal("3"), RoundingMode.HALF_UP));
        System.out.println("mc exact pad: " + new BigDecimal("1.00").divide(new BigDecimal("2"), MathContext.DECIMAL32));
        System.out.println("mc 2/3: " + new BigDecimal("2").divide(new BigDecimal("3"), new MathContext(5, RoundingMode.HALF_EVEN)));
        System.out.println("mc mul: " + new BigDecimal("1.23456789").multiply(new BigDecimal("9.87654321"), MathContext.DECIMAL32));
        System.out.println("mc add: " + new BigDecimal("123456789").add(new BigDecimal("1"), MathContext.DECIMAL32));
        System.out.println("setScale -20: " + new BigDecimal("123456789").setScale(-2, RoundingMode.DOWN));
        System.out.println("div scale neg: " + new BigDecimal("12345").divide(new BigDecimal("10"), -1, RoundingMode.HALF_UP));
        System.out.println("pow mc: " + new BigDecimal("1.23456789").pow(3, MathContext.DECIMAL32));
        System.out.println("prec zero scale5: " + new BigDecimal(BigInteger.ZERO, 5).precision() + " " + new BigDecimal(BigInteger.ZERO, 5));
        System.out.println("toString 1E+21: " + new BigDecimal("1E+21"));
        System.out.println("eng 123456: " + new BigDecimal("123456").toEngineeringString());
        System.out.println("eng 0.000123: " + new BigDecimal("0.000123").toEngineeringString());
        System.out.println("strip 1200.00: " + new BigDecimal("1200.00").stripTrailingZeros());
        System.out.println("remainder neg: " + new BigDecimal("-10").remainder(new BigDecimal("3")));
        System.out.println("integral neg: " + new BigDecimal("-10").divideToIntegralValue(new BigDecimal("3")));
        try { new BigDecimal("1").divide(new BigDecimal("0")); } catch (Throwable e) { System.out.println("div by zero: " + e.getClass().getSimpleName()); }
        try { BigInteger.ONE.divide(BigInteger.ZERO); } catch (Throwable e) { System.out.println("bigint div0: " + e.getClass().getSimpleName()); }
        try { BigInteger.ONE.mod(BigInteger.ZERO); } catch (Throwable e) { System.out.println("bigint mod0: " + e.getClass().getSimpleName()); }
        System.out.println("bigint mod neg both: " + new BigInteger("-7").mod(new BigInteger("3")));
        System.out.println("double ctor 1e100: " + new BigDecimal(1e100).precision());
        System.out.println("valueOf long scale: " + BigDecimal.valueOf(12345, 3));
        try { BigDecimal.valueOf(1, -3); System.out.println("valueOf negscale ok: " + BigDecimal.valueOf(1, -3)); } catch (Throwable e) { System.out.println("valueOf negscale: " + e.getClass().getSimpleName()); }
    }
}
