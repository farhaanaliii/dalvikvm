import java.lang.reflect.Constructor;
import java.lang.reflect.Method;

public class ReflectOverloadBehavior {
    static class Target {
        public String pick(long v) { return "long:" + v; }
        public String pick(int a, int b) { return "intint:" + (a + b); }
        public String pick(int v) { return "int:" + v; }
        public String dbl(double d) { return "double:" + d; }
        public String flt(float f) { return "float:" + f; }
        public String chr(int v) { return "chrint:" + v; }
        public String who(String s) { return "string:" + s; }
        public String who(Object o) { return "object:" + o; }
    }

    static class CtorTarget {
        final String desc;
        public CtorTarget(long v) { desc = "ctor-long:" + v; }
        public CtorTarget(int a, int b) { desc = "ctor-intint:" + (a + b); }
        public CtorTarget(String s) { desc = "ctor-string:" + s; }
    }

    static void call(String label, Method m, Object target, Object... args) {
        try {
            System.out.println(label + " -> " + m.invoke(target, args));
        } catch (Exception e) {
            System.out.println(label + " -> " + e.getClass().getSimpleName() + (e.getCause() != null ? "/" + e.getCause().getClass().getSimpleName() : ""));
        }
    }

    public static void main(String[] args) throws Exception {
        Target t = new Target();
        Method pickLong = Target.class.getMethod("pick", long.class);
        Method pickII = Target.class.getMethod("pick", int.class, int.class);
        Method pickInt = Target.class.getMethod("pick", int.class);
        call("pick(long) Integer 5", pickLong, t, Integer.valueOf(5));
        call("pick(long) Integer -1", pickLong, t, Integer.valueOf(-1));
        call("pick(long) Long 7", pickLong, t, Long.valueOf(7L));
        call("pick(long) Byte 3", pickLong, t, Byte.valueOf((byte) 3));
        call("pick(long) Short -2", pickLong, t, Short.valueOf((short) -2));
        call("pick(long) Character a", pickLong, t, Character.valueOf('a'));
        call("pick(int,int) 3,4", pickII, t, Integer.valueOf(3), Integer.valueOf(4));
        call("pick(int) Long 9", pickInt, t, Long.valueOf(9L));
        call("pick(int) null", pickInt, t, new Object[]{null});
        call("pick(int) String", pickInt, t, "x");
        Method dbl = Target.class.getMethod("dbl", double.class);
        call("dbl Integer 4", dbl, t, Integer.valueOf(4));
        call("dbl Float 1.5", dbl, t, Float.valueOf(1.5f));
        call("dbl Long 6", dbl, t, Long.valueOf(6L));
        Method flt = Target.class.getMethod("flt", float.class);
        call("flt Integer 2", flt, t, Integer.valueOf(2));
        call("flt Double 2.5", flt, t, Double.valueOf(2.5));
        Method chr = Target.class.getMethod("chr", int.class);
        call("chr Character A", chr, t, Character.valueOf('A'));
        Method whoS = Target.class.getMethod("who", String.class);
        Method whoO = Target.class.getMethod("who", Object.class);
        call("who(String) str", whoS, t, "hi");
        call("who(Object) str", whoO, t, "hi");
        Constructor<CtorTarget> cLong = CtorTarget.class.getConstructor(long.class);
        Constructor<CtorTarget> cII = CtorTarget.class.getConstructor(int.class, int.class);
        Constructor<CtorTarget> cStr = CtorTarget.class.getConstructor(String.class);
        System.out.println("newInstance(long) Integer 11 -> " + cLong.newInstance(Integer.valueOf(11)).desc);
        System.out.println("newInstance(int,int) 1,2 -> " + cII.newInstance(Integer.valueOf(1), Integer.valueOf(2)).desc);
        System.out.println("newInstance(String) -> " + cStr.newInstance("hey").desc);
        try {
            cLong.newInstance(Long.valueOf(5L));
            System.out.println("newInstance(long) Long 5 -> ok");
        } catch (Exception e) {
            System.out.println("newInstance(long) Long 5 -> " + e.getClass().getSimpleName());
        }
        try {
            cII.newInstance(Long.valueOf(1L), Integer.valueOf(2));
            System.out.println("newInstance(int,int) Long -> ok");
        } catch (Exception e) {
            System.out.println("newInstance(int,int) Long -> " + e.getClass().getSimpleName());
        }
    }
}
