public class ClassNameMethodBehavior {
    public static void main(String[] args) throws Exception {
        System.out.println("int=" + int.class.getName());
        System.out.println("long=" + long.class.getName());
        System.out.println("bool=" + boolean.class.getName());
        System.out.println("void=" + void.class.getName());
        System.out.println("comp=" + int[].class.getComponentType().getName());
        System.out.println("arr=" + String[].class.getName());
        System.out.println("arrType=" + int[].class.getTypeName());
        System.out.println("str=" + String.class.getName());
        try {
            String.class.getMethod("noSuchMethodXyz");
            System.out.println("missing=no-throw");
        } catch (NoSuchMethodException e) {
            System.out.println("missing=" + e.getMessage());
        }
        try {
            String.class.getDeclaredMethod("noSuchMethodXyz");
            System.out.println("missingDecl=no-throw");
        } catch (NoSuchMethodException e) {
            System.out.println("missingDecl=" + e.getMessage());
        }
        System.out.println("length=" + String.class.getMethod("length").getName());
        System.out.println("toString=" + String.class.getMethod("toString").getName());
        System.out.println("substring=" + String.class.getMethod("substring", int.class, int.class).invoke("hello", 1, 3));
    }
}
