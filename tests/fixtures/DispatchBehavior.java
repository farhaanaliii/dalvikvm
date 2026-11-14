public class DispatchBehavior {
    static class Animal {
        String name = "animal";
        static { System.out.println("clinit Animal"); }
        String speak() { return "..."; }
        String describe() { return "I am " + name + " says " + speak(); }
    }
    static class Dog extends Animal {
        static { System.out.println("clinit Dog"); }
        Dog() { name = "dog"; }
        String speak() { return "woof"; }
    }
    static class Puppy extends Dog {
        String speak() { return "yip"; }
    }
    interface Greeter { String greet(); default String hello() { return "hello:" + greet(); } }
    static class English implements Greeter { public String greet() { return "hi"; } }
    static class Spanish implements Greeter { public String greet() { return "hola"; } }
    static abstract class Shape { abstract double area(); String kind() { return "shape"; } }
    static class Square extends Shape { double s; Square(double s) { this.s = s; } double area() { return s * s; } }
    static class Over {
        String f(int x) { return "int:" + x; }
        String f(long x) { return "long:" + x; }
        String f(String x) { return "str:" + x; }
        String f(Object x) { return "obj:" + x; }
        String f(int x, int y) { return "pair:" + (x + y); }
        static String s(int x) { return "s-int:" + x; }
    }
    static class Base { static String who() { return "base"; } String virt() { return "base-virt"; } }
    static class Sub extends Base { static String who() { return "sub"; } String virt() { return "sub-virt"; } }
    class Inner { int getOuter() { return secret; } }
    private int secret = 77;
    static String order = initOrder();
    static String initOrder() { System.out.println("static-init order"); return "ord"; }
    public static void main(String[] args) {
        Animal a = new Dog();
        System.out.println("dispatch: " + a.speak() + " " + a.describe());
        Animal p = new Puppy();
        System.out.println("puppy: " + p.speak());
        System.out.println("direct-dog: " + new Dog().speak());
        Greeter g = new English();
        System.out.println("iface: " + g.greet() + " " + g.hello());
        Greeter g2 = new Spanish();
        System.out.println("iface2: " + g2.hello());
        Shape sh = new Square(3);
        System.out.println("abstract: " + sh.area() + " " + sh.kind());
        Over o = new Over();
        System.out.println("ov1: " + o.f(5));
        System.out.println("ov2: " + o.f(5L));
        System.out.println("ov3: " + o.f("x"));
        System.out.println("ov4: " + o.f((Object) "x"));
        System.out.println("ov5: " + o.f(2, 3));
        System.out.println("static-hide: " + Base.who() + " " + Sub.who());
        Base b = new Sub();
        System.out.println("virt-via-base: " + b.virt());
        DispatchBehavior outer = new DispatchBehavior();
        Inner in = outer.new Inner();
        System.out.println("inner: " + in.getOuter());
        System.out.println("order-field: " + order);
        System.out.println("instanceof: " + (a instanceof Dog) + " " + (a instanceof Animal) + " " + (a instanceof Greeter));
        System.out.println("cast: " + ((Dog) a).speak());
        System.out.println("done");
    }
}
