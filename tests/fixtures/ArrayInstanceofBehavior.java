public class ArrayInstanceofBehavior {
    public static void main(String[] args) {
        Object strings = new String[2];
        Object ints = new int[2];
        Object bytes = new byte[2];
        Object nested = new String[2][];
        System.out.println("string array " + (strings instanceof String[]));
        System.out.println("charseq array " + (strings instanceof CharSequence[]));
        System.out.println("object array " + (strings instanceof Object[]));
        System.out.println("int array " + (ints instanceof int[]));
        System.out.println("int object array " + (ints instanceof Object[]));
        System.out.println("byte array " + (bytes instanceof byte[]));
        System.out.println("nested array " + (nested instanceof String[][]));
        System.out.println("nested charseq " + (nested instanceof CharSequence[][]));
        System.out.println("nested object " + (nested instanceof Object[]));
        System.out.println("byte class " + new byte[2].getClass().getName());
        System.out.println("string class " + new String[2].getClass().getName());
        System.out.println("class equal " + (new String[2].getClass() == String[].class));
    }
}
