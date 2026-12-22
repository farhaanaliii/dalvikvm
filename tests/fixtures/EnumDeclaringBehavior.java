public class EnumDeclaringBehavior {
    enum Color {
        RED,
        GREEN {
            @Override
            public String toString() {
                return "green-body";
            }
        }
    }

    public static void main(String[] args) {
        System.out.println("redDecl=" + Color.RED.getDeclaringClass().getName());
        System.out.println("greenDecl=" + Color.GREEN.getDeclaringClass().getName());
        System.out.println("greenClass=" + Color.GREEN.getClass().getName());
        System.out.println("same=" + (Color.RED.getDeclaringClass() == Color.class));
        try {
            Color.valueOf("PURPLE");
            System.out.println("bad=no-throw");
        } catch (IllegalArgumentException e) {
            System.out.println("bad=" + e.getMessage());
        }
        try {
            Enum.valueOf(Color.class, "PURPLE");
            System.out.println("bad2=no-throw");
        } catch (IllegalArgumentException e) {
            System.out.println("bad2=" + e.getMessage());
        }
    }
}
