import java.lang.reflect.*;
public class ReflectionBehavior {
    public static class Target {
        public int pubField = 11;
        private String privField = "secret";
        public static int counter = 5;
        public Target() {}
        public Target(int x) { pubField = x; }
        public String greet(String who) { return "hi " + who; }
        public int add(int a, int b) { return a + b; }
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
        Object o = c.getDeclaredConstructor().newInstance();
        System.out.println("newInstance: " + (o instanceof Target));
        Method m = c.getMethod("greet", String.class);
        System.out.println("invoke: " + m.invoke(o, "bob"));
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
        System.out.println("primitive: " + int.class.isPrimitive() + " " + String.class.isPrimitive());
        System.out.println("modifier: " + Modifier.isPublic(c.getModifiers()) + " " + Modifier.isPublic(pf.getModifiers()));
        System.out.println("done");
    }
}
