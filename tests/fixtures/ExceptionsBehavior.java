public class ExceptionsBehavior {
    static class MyError extends RuntimeException {
        MyError(String msg) { super(msg); }
        MyError(String msg, Throwable cause) { super(msg, cause); }
    }
    static class Zq extends RuntimeException {
        final int code;
        Zq(int code, Throwable cause) { super("zq", cause); this.code = code; }
    }
    static class Res implements AutoCloseable {
        String name;
        Res(String n) { name = n; System.out.println("open " + name); }
        public void close() { System.out.println("close " + name); }
    }
    static int div(int a, int b) { return a / b; }
    static void rethrower() {
        try { throw new IllegalArgumentException("inner"); }
        catch (IllegalArgumentException e) { System.out.println("caught-then-rethrow: " + e.getMessage()); throw e; }
    }
    static void wrapThrow() {
        try { div(1, 0); }
        catch (ArithmeticException e) { throw new MyError("wrapped", e); }
    }
    public static void main(String[] args) {
        try { div(10, 0); System.out.println("no-throw"); }
        catch (ArithmeticException e) { System.out.println("arith: " + e.getMessage()); }
        finally { System.out.println("finally-1"); }
        try { String s = null; System.out.println(s.length()); }
        catch (NullPointerException | IllegalStateException e) { System.out.println("multi: " + e.getClass().getSimpleName()); }
        try { rethrower(); }
        catch (IllegalArgumentException e) { System.out.println("outer: " + e.getMessage()); }
        try { throw new MyError("custom-42"); }
        catch (MyError e) { System.out.println("custom: " + e.getMessage()); }
        try { wrapThrow(); }
        catch (MyError e) { System.out.println("cause: " + e.getCause().getClass().getSimpleName() + " msg=" + e.getCause().getMessage()); }
        try {
            try { throw new IllegalStateException("deep"); }
            finally { System.out.println("inner-finally"); }
        } catch (IllegalStateException e) { System.out.println("nested: " + e.getMessage()); }
        int after = 0;
        try { div(8, 2); after = 1; } catch (Exception e) { after = -1; } finally { after += 10; }
        System.out.println("after-finally: " + after);
        try (Res r = new Res("r1")) { System.out.println("body r1"); }
        try (Res a = new Res("a"); Res b = new Res("b")) { System.out.println("body ab"); }
        catch (Exception e) { System.out.println("twr caught"); }
        try { Integer.parseInt("xyz"); }
        catch (NumberFormatException e) { System.out.println("nfe caught"); }
        Throwable t = new MyError("chain", new IllegalStateException("root"));
        System.out.println("chain: " + t.getMessage() + " cause=" + t.getCause().getMessage());
        System.out.println("suppressed: " + new MyError("s").getSuppressed().length);
        try { throw new AssertionError("assert-msg"); }
        catch (AssertionError e) { System.out.println("assert: " + e.getMessage()); }
        try { int[] arr = { 10, 20 }; System.out.println("aget: " + arr[5]); }
        catch (ArrayIndexOutOfBoundsException e) { System.out.println("aget-oob: " + e.getClass().getSimpleName()); }
        try { int[] arr = { 10, 20 }; System.out.println("aget-neg: " + arr[-1]); }
        catch (ArrayIndexOutOfBoundsException e) { System.out.println("aget-neg-oob: " + e.getClass().getSimpleName()); }
        try { throw new MyError("runtime-catch"); }
        catch (RuntimeException e) { System.out.println("runtime-catch: " + e.getMessage()); }
        try { throw new Zq(7, new Zq(3, null)); }
        catch (RuntimeException e) {
            Zq z = (Zq) e;
            System.out.println("zq code=" + z.code + " causeCode=" + ((Zq) z.getCause()).code);
        }
        try {
            java.util.Arrays.asList(1, 2, 3).forEach(x -> { throw new Zq(9, null); });
        } catch (Zq e) { System.out.println("callback-preserve code=" + e.code); }
        try { RuntimeException nothing = null; throw nothing; }
        catch (NullPointerException e) { System.out.println("throw-null npe"); }
        System.out.println("done");
    }
}
