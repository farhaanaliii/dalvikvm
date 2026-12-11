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
    }
}
