public class SystemLineSeparatorBehavior {
    public static void main(String[] args) {
        String sep = System.lineSeparator();
        System.out.println(sep.equals(System.getProperty("line.separator")));
        System.out.println(sep.equals("\n") || sep.equals("\r\n"));
        System.out.println(sep.length() == 1 || sep.length() == 2);
    }
}
