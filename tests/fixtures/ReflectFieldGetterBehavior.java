import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Type;
import java.util.List;

public class ReflectFieldGetterBehavior {
    public static class Holder {
        public List<String> names;
        private int count;

        public Holder(String name, int count) {
            this.count = count;
        }

        public String greet(String who) {
            return who;
        }
    }

    public static void main(String[] args) throws Exception {
        Field names = Holder.class.getField("names");
        System.out.println("fieldName=" + names.getName());
        System.out.println("fieldType=" + names.getType().getName());
        System.out.println("fieldDeclaring=" + names.getDeclaringClass().getName());
        System.out.println("fieldModifiersPublic=" + ((names.getModifiers() & 1) != 0));
        Type generic = names.getGenericType();
        System.out.println("genericIsParam=" + (generic instanceof ParameterizedType));
        if (generic instanceof ParameterizedType) {
            System.out.println("rawTypeName=" + ((Class<?>) ((ParameterizedType) generic).getRawType()).getName());
        }
        Field count = Holder.class.getDeclaredField("count");
        System.out.println("countName=" + count.getName());
        System.out.println("countTypeIsInt=" + (count.getType() == Integer.TYPE));
        System.out.println("countPrivate=" + ((count.getModifiers() & 2) != 0));
        Method greet = Holder.class.getMethod("greet", String.class);
        System.out.println("methodName=" + greet.getName());
        System.out.println("methodDeclaring=" + greet.getDeclaringClass().getName());
        System.out.println("methodPublic=" + ((greet.getModifiers() & 1) != 0));
        Constructor<Holder> ctor = Holder.class.getConstructor(String.class, int.class);
        System.out.println("ctorDeclaring=" + ctor.getDeclaringClass().getName());
        System.out.println("ctorPublic=" + ((ctor.getModifiers() & 1) != 0));
        Class<?>[] params = ctor.getParameterTypes();
        System.out.println("ctorParams=" + params.length + "," + params[0].getName() + "," + (params[1] == Integer.TYPE));
    }
}
