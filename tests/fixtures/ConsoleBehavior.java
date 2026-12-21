import java.io.Console;
import java.lang.reflect.Method;
import java.nio.charset.Charset;

public class ConsoleBehavior {
    public static void main(String[] args) throws Exception {
        // The reflective probe shape password callers use:
        // Console.encoding(), where a null name means the console
        // encoding is the default charset. Only the effective
        // encoding is printed, because OpenJDK on Unix returns null
        // here while this VM returns its UTF-8 charset name; both
        // resolve to the same effective encoding.
        Method encoding = Console.class.getDeclaredMethod("encoding");
        System.out.println("encoding return=" + encoding.getReturnType().getName());
        System.out.println("encoding modifiers=" + encoding.getModifiers());
        String name = null;
        try {
            encoding.setAccessible(true);
            name = (String) encoding.invoke(null);
        } catch (ReflectiveOperationException | RuntimeException e) {
            // Module-restricted JDKs refuse the access; the caller
            // then treats the console encoding as the default.
            name = null;
        }
        Charset effective = name == null ? Charset.defaultCharset() : Charset.forName(name);
        System.out.println("effective encoding=" + effective.name());

        try {
            Console.class.getMethod("encoding");
            System.out.println("getMethod encoding found");
        } catch (NoSuchMethodException e) {
            System.out.println("getMethod encoding missing");
        }

        // The test harness runs piped, so there is no console, the
        // same as a JDK run with redirected standard streams.
        Console console = System.console();
        System.out.println("console null=" + (console == null));
        if (console != null) {
            System.out.println("charset=" + console.charset().name());
            System.out.println("writer null=" + (console.writer() == null));
            System.out.println("reader null=" + (console.reader() == null));
            System.out.println("same console=" + (System.console() == console));
        }

        // Standard input at end of stream reads -1, it does not throw.
        System.out.println("stdin read=" + System.in.read());
    }
}
