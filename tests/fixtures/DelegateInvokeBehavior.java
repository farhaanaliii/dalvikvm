public class DelegateInvokeBehavior {
    interface Source {
        int value();
    }

    static class Box {
        final int value;

        Box(int value) {
            this.value = value;
        }
    }

    static class Helper implements Source {
        int touches;

        public int value() {
            return 41;
        }

        long longValue(long x) {
            return x + 1;
        }

        boolean isReady() {
            return true;
        }

        void touch() {
            touches++;
        }

        Box make() {
            return new Box(42);
        }

        void churn() {
            long total = 0;
            for (int i = 0; i < 200000; i++) {
                total += new Box(i).value;
            }
            if (total == -1) {
                System.out.println("unreachable");
            }
        }

        int fail() {
            throw new IllegalStateException("boom");
        }

        int divInt(int a, int b) {
            return a / b;
        }

        int remInt(int a, int b) {
            return a % b;
        }

        long divLong(long a, long b) {
            return a / b;
        }

        long remLong(long a, long b) {
            return a % b;
        }

        int divAssign(int a, int b) {
            a /= b;
            return a;
        }

        long remAssign(long a, long b) {
            a %= b;
            return a;
        }

        int divLit(int a) {
            return a / 7;
        }

        int remLit(int a) {
            return a % 1000;
        }

        int countedDiv(int a, int b) {
            touches++;
            return a / b;
        }
    }

    static class Delegate {
        final Helper helper = new Helper();
        final Source source = helper;
        int base = 1;

        int value() {
            return helper.value();
        }

        int sourceValue() {
            return source.value();
        }

        int sum() {
            return base + helper.value();
        }

        long wide(long x) {
            return helper.longValue(x);
        }

        boolean ready() {
            return helper.isReady();
        }

        int pick() {
            if (helper.isReady()) {
                return 1;
            }
            return 2;
        }

        void touch() {
            helper.touch();
        }

        Box keep() {
            Box box = helper.make();
            helper.churn();
            return box;
        }

        int fail() {
            return helper.fail();
        }

        int nullValue(Helper h) {
            return h.value();
        }

        int guarded() {
            try {
                return helper.fail();
            } catch (IllegalStateException e) {
                return 7;
            }
        }

        int guardedNull(Helper h) {
            try {
                return h.value();
            } catch (NullPointerException e) {
                return 8;
            }
        }

        int guardedThrow(RuntimeException e) {
            try {
                throw e;
            } catch (IllegalArgumentException ex) {
                return 9;
            }
        }

        int guardedMessage() {
            try {
                return helper.fail();
            } catch (IllegalStateException e) {
                return e.getMessage().length();
            }
        }
    }

    static int depth(int n) {
        return n == 0 ? 0 : depthStep(n);
    }

    static int depthStep(int n) {
        return 1 + depth(n - 1);
    }

    public static void main(String[] args) {
        Delegate d = new Delegate();
        System.out.println(d.value());
        System.out.println(d.sourceValue());
        System.out.println(d.sum());
        System.out.println(d.wide(41L));
        System.out.println(d.ready());
        System.out.println(d.pick());
        d.touch();
        d.touch();
        System.out.println(d.helper.touches);
        System.out.println(d.keep().value);
        System.out.println(depth(300));
        try {
            System.out.println(d.fail());
        } catch (IllegalStateException e) {
            System.out.println("caught " + e.getMessage());
        }
        try {
            System.out.println(d.nullValue(null));
        } catch (NullPointerException e) {
            System.out.println("caught npe");
        }
        System.out.println(d.guarded());
        System.out.println(d.guardedNull(null));
        System.out.println(d.guardedThrow(new IllegalArgumentException("x")));
        System.out.println(d.guardedMessage());
        for (int i = 0; i < 3; i++) {
            System.out.println(d.guarded());
        }
        Helper h = d.helper;
        System.out.println(h.divInt(-17, 5));
        System.out.println(h.remInt(-17, 5));
        System.out.println(h.divInt(Integer.MIN_VALUE, -1));
        System.out.println(h.remInt(Integer.MIN_VALUE, -1));
        System.out.println(h.divLong(Long.MIN_VALUE, -1L));
        System.out.println(h.remLong(Long.MIN_VALUE, -1L));
        System.out.println(h.divLong(-17L, 5L));
        System.out.println(h.remLong(17L, -5L));
        System.out.println(h.divAssign(17, 5));
        System.out.println(h.remAssign(-17L, 5L));
        System.out.println(h.divLit(-100));
        System.out.println(h.remLit(-12345));
        int before = h.touches;
        for (int i = 0; i < 3; i++) {
            try {
                System.out.println(h.countedDiv(1, 0));
            } catch (ArithmeticException e) {
                System.out.println("caught " + e.getMessage() + " " + (h.touches - before));
            }
        }
        try {
            System.out.println(h.divLong(1L, 0L));
        } catch (RuntimeException e) {
            System.out.println("caught runtime " + e.getMessage());
        }
    }
}
