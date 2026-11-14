public class EnumsSwitchBehavior {
    enum Color {
        RED(1), GREEN(2), BLUE(3);
        final int code;
        Color(int c) { code = c; }
        String label() { return "color-" + code; }
    }
    enum Planet {
        EARTH(1), MARS(2);
        final int n;
        Planet(int n) { this.n = n; }
    }
    static String colorName(Color c) {
        switch (c) {
            case RED: return "red";
            case GREEN: return "green";
            default: return "other";
        }
    }
    static String exprSwitch(int x) {
        return switch (x) {
            case 1 -> "one";
            case 2, 3 -> "few";
            default -> "many";
        };
    }
    static String exprYield(String s) {
        return switch (s) {
            case "a": yield "A";
            case "b": yield "B";
            default: yield "?";
        };
    }
    public static void main(String[] args) {
        System.out.println("values: " + Color.values().length);
        System.out.println("valueOf: " + Color.valueOf("GREEN") + " ord=" + Color.GREEN.ordinal());
        System.out.println("label: " + Color.BLUE.label() + " code=" + Color.BLUE.code);
        System.out.println("name: " + Color.RED.name() + " toString=" + Color.RED);
        System.out.println("planet: " + Planet.MARS + " n=" + Planet.MARS.n);
        System.out.println("sw-enum1: " + colorName(Color.RED));
        System.out.println("sw-enum2: " + colorName(Color.GREEN));
        System.out.println("sw-enum3: " + colorName(Color.BLUE));
        String s = "banana";
        switch (s) {
            case "apple": System.out.println("sw-str: apple"); break;
            case "banana": System.out.println("sw-str: banana"); break;
            default: System.out.println("sw-str: other");
        }
        String s2 = "zzz";
        switch (s2) {
            case "apple": System.out.println("sw-str2: apple"); break;
            default: System.out.println("sw-str2: other");
        }
        int fall = 0;
        switch (2) {
            case 1: fall += 1;
            case 2: fall += 10;
            case 3: fall += 100; break;
            case 4: fall += 1000;
        }
        System.out.println("fallthrough: " + fall);
        int d = 9;
        switch (d) { case 1: System.out.println("d1"); break; default: System.out.println("d-default"); }
        System.out.println("expr1: " + exprSwitch(1));
        System.out.println("expr2: " + exprSwitch(3));
        System.out.println("expr3: " + exprSwitch(9));
        System.out.println("yield1: " + exprYield("b"));
        System.out.println("yield2: " + exprYield("q"));
        Color c = Color.GREEN;
        String r = switch (c) { case RED -> "R"; case GREEN -> "G"; case BLUE -> "B"; };
        System.out.println("expr-enum: " + r);
        System.out.println("compare: " + (Color.RED.compareTo(Color.BLUE) < 0));
        System.out.println("done");
    }
}
