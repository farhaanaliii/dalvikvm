public class BoxedTypeBehavior {
    enum Mode { DEBUG, RELEASE }

    public static void main(String[] args) {
        Object mode = Mode.DEBUG;
        System.out.println(mode.toString().toLowerCase(java.util.Locale.ROOT));
        System.out.println(((Enum<?>) mode).toString());
        Object num = Long.valueOf(21L);
        System.out.println(num instanceof Number);
        System.out.println(((Number) num).toString());
        Object[] vals = {Integer.valueOf(21), Long.valueOf(21), Double.valueOf(1.5), Boolean.TRUE, "x", Mode.DEBUG, Character.valueOf('a'), Byte.valueOf((byte) 1), Short.valueOf((short) 2), Float.valueOf(1.5f)};
        for (Object o : vals) {
            System.out.println(o.getClass().getName()
                + " Number=" + (o instanceof Number)
                + " Comparable=" + (o instanceof Comparable)
                + " CharSequence=" + (o instanceof CharSequence)
                + " Enum=" + (o instanceof Enum)
                + " Serializable=" + (o instanceof java.io.Serializable));
        }
        System.out.println(Number.class.isAssignableFrom(Integer.class));
        System.out.println(Comparable.class.isAssignableFrom(Boolean.class));
        System.out.println(Integer.class.getSuperclass().getName());
        System.out.println(Boolean.class.getSuperclass().getName());
        System.out.println(Number.class.getSuperclass().getName());
        System.out.println(java.io.Serializable.class.isAssignableFrom(Integer.class));
        System.out.println(Comparable.class.isAssignableFrom(Mode.class));
        System.out.println(Mode.DEBUG.name().toLowerCase(java.util.Locale.ROOT));
        System.out.println(Integer.valueOf("21").toString());
    }
}
