import java.lang.reflect.*;
import java.util.*;

public class GenericReflectBehavior {
    static class Box<T> {
        public T value;
        public List<T> items;
        public Map<String, List<Integer>> counts;
    }

    static class NoCtor {
        final int x;
        String s;
        NoCtor(int x) {
            this.x = x;
        }
    }

    enum Color {
        RED, GREEN
    }

    interface Shape {
    }

    public static void main(String[] args) throws Exception {
        ThreadLocal<String> local = new ThreadLocal<>();
        System.out.println("tl0=" + local.get());
        local.set("a");
        System.out.println("tl1=" + local.get());
        local.set(null);
        System.out.println("tl2=" + local.get());
        local.remove();
        ThreadLocal<Integer> supplied = ThreadLocal.withInitial(() -> 41);
        System.out.println("tl3=" + (supplied.get() + 1));

        InheritableThreadLocal<String> inherited = new InheritableThreadLocal<>();
        inherited.set("parent");
        String[] childSeen = new String[1];
        Thread child = new Thread(() -> childSeen[0] = inherited.get());
        child.start();
        child.join();
        System.out.println("tl4=" + childSeen[0]);

        System.out.println("iface=" + List.class.isInterface() + " " + Map.class.isInterface()
            + " " + Shape.class.isInterface() + " " + String.class.isInterface());
        System.out.println("enum=" + Color.class.isEnum() + " record=" + String.class.isRecord()
            + " member=" + Box.class.isMemberClass() + " anon=" + Box.class.isAnonymousClass());
        System.out.println("super=" + List.class.getSuperclass() + " " + ArrayList.class.getSuperclass());
        System.out.println("ifaces=" + Arrays.toString(List.class.getInterfaces()));
        System.out.println("declaring=" + Box.class.getDeclaringClass());
        System.out.println("cast=" + String.class.cast("x"));
        try {
            String.class.cast(Integer.valueOf(3));
            System.out.println("castBad=none");
        } catch (ClassCastException e) {
            System.out.println("castBad=ClassCastException");
        }

        Field items = Box.class.getDeclaredField("items");
        Type itemsType = items.getGenericType();
        System.out.println("itemsType=" + itemsType);
        ParameterizedType pt = (ParameterizedType) itemsType;
        System.out.println("itemsRaw=" + pt.getRawType() + " owner=" + pt.getOwnerType()
            + " arg=" + pt.getActualTypeArguments()[0]);
        Field counts = Box.class.getDeclaredField("counts");
        System.out.println("countsType=" + counts.getGenericType());
        System.out.println("boxParams=" + Arrays.toString(Box.class.getTypeParameters()));
        System.out.println("listGenericIfaces=" + Arrays.toString(List.class.getGenericInterfaces()));
        System.out.println("listParams=" + Arrays.toString(List.class.getTypeParameters())
            + " decl=" + List.class.getTypeParameters()[0].getGenericDeclaration());
        System.out.println("mapParams=" + Arrays.toString(Map.class.getTypeParameters()));
        System.out.println("arrayListSuper=" + ArrayList.class.getGenericSuperclass());

        Class<?> unsafeClass = Class.forName("sun.misc.Unsafe");
        Field theUnsafe = unsafeClass.getDeclaredField("theUnsafe");
        theUnsafe.setAccessible(true);
        Object unsafe = theUnsafe.get(null);
        Method allocate = unsafeClass.getMethod("allocateInstance", Class.class);
        NoCtor allocated = (NoCtor) allocate.invoke(unsafe, NoCtor.class);
        System.out.println("allocated=" + allocated.x + " " + allocated.s);
        Field x = NoCtor.class.getDeclaredField("x");
        x.setAccessible(true);
        x.setInt(allocated, 5);
        System.out.println("allocatedSet=" + allocated.x);
        try {
            allocate.invoke(unsafe, List.class);
            System.out.println("allocIface=none");
        } catch (InvocationTargetException e) {
            System.out.println("allocIface=" + e.getCause().getClass().getSimpleName());
        }

        Field[] fields = Box.class.getDeclaredFields();
        String[] names = new String[fields.length];
        for (int i = 0; i < fields.length; i++) {
            names[i] = fields[i].getName() + ":" + fields[i].getGenericType();
        }
        Arrays.sort(names);
        System.out.println("fields=" + Arrays.toString(names));
        System.out.println("done");
    }
}
