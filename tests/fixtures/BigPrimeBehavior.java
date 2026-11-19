import java.math.BigInteger;
import java.util.Random;

public class BigPrimeBehavior {
    static void ipp(String v) {
        BigInteger n = new BigInteger(v);
        System.out.println("ipp(" + v + ") c1=" + n.isProbablePrime(1) + " c5=" + n.isProbablePrime(5) + " c100=" + n.isProbablePrime(100) + " c0=" + n.isProbablePrime(0) + " cNeg=" + n.isProbablePrime(-3));
    }

    static void ippHi(String v) {
        BigInteger n = new BigInteger(v);
        System.out.println("ipp(" + v + ") c5=" + n.isProbablePrime(5) + " c100=" + n.isProbablePrime(100));
    }

    static void ipp100(String v) {
        BigInteger n = new BigInteger(v);
        System.out.println("ipp(" + v + ") c100=" + n.isProbablePrime(100));
    }

    public static void main(String[] args) {
        String[] vals = {"0", "1", "2", "3", "4", "5", "6", "7", "9", "25", "97", "561", "1105", "100", "1000000007", "1000000009", "999999999989", "2305843009213693951", "170141183460469231731687303715884105727", "18446744073709551615", "18446744073709551557", "-7", "-561", "100000000000000000000000000000000000000001"};
        for (String v : vals) ipp(v);
        ippHi("2047");
        ippHi("3277");
        ippHi("4033");
        ipp100("3215031751");
        ipp100("341550071728321");
        ipp100("3825123056546413051");
        int[] bits = {2, 3, 16, 32, 64, 128, 256};
        for (int b : bits) {
            BigInteger p = BigInteger.probablePrime(b, new Random(42));
            System.out.println("probablePrime(" + b + ",seed42)=" + p);
        }
        int[] bits2 = {16, 32, 64};
        for (int b : bits2) {
            BigInteger p = new BigInteger(b, 5, new Random(7));
            System.out.println("ctor(" + b + ",5,seed7)=" + p);
        }
        System.out.println("probablePrime(64,seed123)=" + BigInteger.probablePrime(64, new Random(123)));
        System.out.println("ctor(512,100,seed99)=" + new BigInteger(512, 100, new Random(99)));
        System.out.println("ctor(1024,100,seed99)=" + new BigInteger(1024, 100, new Random(99)));
        try {
            BigInteger.probablePrime(1, new Random(1));
            System.out.println("probablePrime(1): no throw");
        } catch (ArithmeticException e) {
            System.out.println("probablePrime(1): ArithmeticException");
        }
        try {
            new BigInteger(1, 5, new Random(1));
            System.out.println("ctor(1,5): no throw");
        } catch (ArithmeticException e) {
            System.out.println("ctor(1,5): ArithmeticException");
        }
    }
}
