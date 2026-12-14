import java.lang.reflect.*;
public class ReflectionBehavior {
    public static class Target {
        public int pubField = 11;
        private String privField = "secret";
        public static int counter = 5;
        public long longField;
        public Target() {}
        public Target(int x) { pubField = x; }
        public Target(long v) { longField = v; }
        public long getLong() { return longField; }
        public String greet(String who) { return "hi " + who; }
        public int add(int a, int b) { return a + b; }
        public long addLong(long a, long b) { return a + b; }
        public double mul(double a, double b) { return a * b; }
        public String mix(int i, long l, String s) { return i + ":" + l + ":" + s; }
        public static long staticAddLong(long a, long b) { return a + b; }
        private String hidden() { return "hidden!"; }
        public String getPriv() { return privField; }
    }
    interface Iface1 {}
    interface Iface2 {}
    static class Impl implements Iface1, Iface2 {}
    static class Child extends Target {}
    public static void main(String[] args) throws Exception {
        Class<?> c = Class.forName("ReflectionBehavior$Target");
        System.out.println("forName: " + c.getName());
        System.out.println("class-name: " + Target.class.getName());
        System.out.println("simple: " + Target.class.getSimpleName());
        System.out.println("simple-array: " + int[].class.getSimpleName() + " " + Target[].class.getSimpleName() + " " + String.class.getSimpleName());
        Object anon = new Runnable() { public void run() {} };
        System.out.println("simple-anon: '" + anon.getClass().getSimpleName() + "'");
        Object o = c.getDeclaredConstructor().newInstance();
        System.out.println("newInstance: " + (o instanceof Target));
        Constructor<Target> ctor = Target.class.getDeclaredConstructor(int.class);
        System.out.println("ctor-params: " + ctor.getParameterCount());
        Target t42 = ctor.newInstance(42);
        System.out.println("ctor-args: " + t42.pubField);
        Method m = c.getMethod("greet", String.class);
        System.out.println("invoke: " + m.invoke(o, "bob"));
        Method add = c.getMethod("add", int.class, int.class);
        System.out.println("invoke-prim: " + add.invoke(o, 3, 4));
        Method addLong = c.getMethod("addLong", long.class, long.class);
        System.out.println("invoke-long: " + addLong.invoke(o, 5000000000L, 7L));
        Method mul = c.getMethod("mul", double.class, double.class);
        System.out.println("invoke-double: " + mul.invoke(o, 1.5, 2.25));
        Method mix = c.getMethod("mix", int.class, long.class, String.class);
        System.out.println("invoke-mix: " + mix.invoke(o, 3, 9000000000L, "x"));
        Method sadd = c.getMethod("staticAddLong", long.class, long.class);
        System.out.println("invoke-static-long: " + sadd.invoke(null, 4000000000L, 2L));
        Constructor<Target> lctor = Target.class.getDeclaredConstructor(long.class);
        Target lt = lctor.newInstance(6000000000L);
        System.out.println("ctor-long: " + lt.getLong());
        System.out.println("method-meta: " + m.getName() + " ret=" + m.getReturnType().getSimpleName() + " params=" + m.getParameterCount());
        Method hid = c.getDeclaredMethod("hidden");
        hid.setAccessible(true);
        System.out.println("private-method: " + hid.invoke(o));
        Field f = c.getField("pubField");
        System.out.println("field-get: " + f.getInt(o));
        f.setInt(o, 99);
        System.out.println("field-set: " + ((Target) o).pubField);
        Field pf = c.getDeclaredField("privField");
        pf.setAccessible(true);
        System.out.println("priv-field: " + pf.get(o));
        pf.set(o, "changed");
        System.out.println("priv-field2: " + ((Target) o).getPriv());
        Field sf = c.getField("counter");
        System.out.println("static-field: " + sf.getInt(null));
        sf.setInt(null, 8);
        System.out.println("static-field2: " + Target.counter);
        try { Class.forName("no.such.Clazz"); System.out.println("cnf: none"); }
        catch (ClassNotFoundException e) { System.out.println("cnf caught"); }
        System.out.println("superclass: " + Child.class.getSuperclass().getName());
        Class<?>[] ifs = Impl.class.getInterfaces();
        System.out.println("ifaces: " + ifs.length + " " + ifs[0].getName() + " " + ifs[1].getName());
        System.out.println("isInstance: " + Target.class.isInstance(o));
        System.out.println("isInstance-neg: " + Target.class.isInstance("x") + " " + Target.class.isInstance(null) + " " + String.class.isInstance(o));
        System.out.println("isInstance-pos2: " + Object.class.isInstance(o) + " " + Iface1.class.isInstance(new Impl()) + " " + Target.class.isInstance(new Child()));
        System.out.println("assignable: " + Target.class.isAssignableFrom(Child.class) + " " + Child.class.isAssignableFrom(Target.class) + " " + Object.class.isAssignableFrom(Target.class) + " " + Iface2.class.isAssignableFrom(Impl.class));
        System.out.println("primitive: " + int.class.isPrimitive() + " " + String.class.isPrimitive());
        System.out.println("modifier: " + Modifier.isPublic(c.getModifiers()) + " " + Modifier.isPublic(pf.getModifiers()));
        try {
            Method suppressed = Throwable.class.getMethod("addSuppressed", Throwable.class);
            RuntimeException holder = new RuntimeException("holder");
            suppressed.invoke(holder, new RuntimeException("inner"));
            System.out.println("suppressed: " + holder.getSuppressed().length + " " + suppressed.getParameterTypes().length);
        } catch (Exception e) {
            System.out.println("suppressed: " + e.getClass().getSimpleName());
        }
        System.out.println("done");
    }
}
