import java.lang.reflect.Constructor;
import java.lang.reflect.Method;

public class KnownReflectionBasics {
    static class Target {
        int value;

        Target(int v) {
            value = v;
        }

        public int add(int a, int b) {
            return a + b;
        }
    }

    public static void main(String[] args) throws Exception {
        System.out.println("simple: " + Target.class.getSimpleName());
        Constructor<Target> c = Target.class.getDeclaredConstructor(int.class);
        Target t = c.newInstance(42);
        System.out.println("ctor field: " + t.value);
        Method m = Target.class.getMethod("add", int.class, int.class);
        System.out.println("invoke: " + m.invoke(t, 3, 4));
    }
}
