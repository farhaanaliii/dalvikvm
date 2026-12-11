public class NewThrowBehavior {
    static class Box {
        final int value;
        final int next;

        Box(int value) {
            this(value, value + 1);
        }

        Box(int value, int next) {
            this.value = value;
            this.next = next;
        }
    }

    static class Holder {
        int base;

        Holder(int base) {
            this.base = base;
        }

        Box wrap() {
            return new Box(base + 1);
        }

        int check() {
            if (base < 0) {
                throw new IllegalStateException("negative base");
            }
            return base;
        }
    }

    static Box make(int value) {
        return new Box(value);
    }

    static int require(int x) {
        if (x < 0) {
            throw new IllegalArgumentException("negative");
        }
        return x * 2;
    }

    static void fail() {
        throw new IllegalStateException("boom");
    }

    static Box makeChecked(int value) {
        Box box = make(value);
        if (box.value < 0) {
            throw new IllegalArgumentException("bad box");
        }
        return box;
    }

    public static void main(String[] args) {
        Box a = make(41);
        System.out.println(a.value + " " + a.next);
        System.out.println(new Holder(7).wrap().value);
        System.out.println(require(21));
        System.out.println(new Holder(9).check());
        System.out.println(makeChecked(3).next);
        try {
            System.out.println(require(-1));
        } catch (IllegalArgumentException e) {
            System.out.println("caught-require " + e.getMessage());
        }
        try {
            fail();
        } catch (IllegalStateException e) {
            System.out.println("caught-fail " + e.getMessage());
        }
        try {
            System.out.println(new Holder(-2).check());
        } catch (IllegalStateException e) {
            System.out.println("caught-check " + e.getMessage());
        }
        try {
            System.out.println(makeChecked(-5).value);
        } catch (IllegalArgumentException e) {
            System.out.println("caught-makeChecked " + e.getMessage());
        }
        long total = 0;
        for (int i = 0; i < 200000; i++) {
            total += makeChecked(i % 97).value + require(i % 13);
        }
        System.out.println(total);
    }
}
