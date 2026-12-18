import javax.lang.model.SourceVersion;

public class SourceVersionBehavior {
    public static void main(String[] args) {
        System.out.println(SourceVersion.valueOf("RELEASE_8"));
        System.out.println(SourceVersion.valueOf("RELEASE_12").ordinal());
        System.out.println(SourceVersion.RELEASE_8 == SourceVersion.valueOf("RELEASE_8"));
        System.out.println(SourceVersion.RELEASE_8.name());
        System.out.println(SourceVersion.RELEASE_12.compareTo(SourceVersion.RELEASE_8) > 0);
        try {
            System.out.println(SourceVersion.valueOf("RELEASE_99"));
        } catch (IllegalArgumentException e) {
            System.out.println("illegal:" + e.getMessage());
        }
        try {
            System.out.println(SourceVersion.valueOf((String) null));
        } catch (NullPointerException e) {
            System.out.println("npe");
        }
    }
}
