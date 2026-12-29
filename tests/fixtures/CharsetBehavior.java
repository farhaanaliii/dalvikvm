import java.nio.charset.Charset;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

public class CharsetBehavior {
    public static void main(String[] args) throws Exception {
        System.out.println("usAscii=" + StandardCharsets.US_ASCII.name());
        System.out.println("iso88591=" + StandardCharsets.ISO_8859_1.name());
        System.out.println("utf8=" + StandardCharsets.UTF_8.name());
        System.out.println("utf16be=" + StandardCharsets.UTF_16BE.name());
        System.out.println("utf16le=" + StandardCharsets.UTF_16LE.name());
        System.out.println("utf16=" + StandardCharsets.UTF_16.name());

        System.out.println("supportedUtf8=" + Charset.isSupported("UTF-8"));
        System.out.println("supportedIso=" + Charset.isSupported("iso8859-1"));
        System.out.println("supportedUtf16=" + Charset.isSupported("UTF-16"));
        System.out.println("supportedUnknown=" + Charset.isSupported("nope-xyz"));

        try {
            Charset.isSupported(null);
            System.out.println("supportedNull=no-throw");
        } catch (Throwable t) {
            System.out.println("supportedNull=" + t.getClass().getSimpleName());
        }

        try {
            Charset.isSupported("bad name!");
            System.out.println("supportedBad=no-throw");
        } catch (Throwable t) {
            System.out.println("supportedBad=" + t.getClass().getSimpleName());
        }

        byte[] iso = "caf\u00e9".getBytes(StandardCharsets.ISO_8859_1);

        System.out.println("isoBytes=" + Arrays.toString(iso));
        System.out.println("isoRoundTrip=" + new String(iso, StandardCharsets.ISO_8859_1).codePointAt(3));
        System.out.println("utf16RoundTrip=" + new String("hello".getBytes(StandardCharsets.UTF_16), StandardCharsets.UTF_16));
        System.out.println("isoByName=" + Arrays.toString("caf\u00e9".getBytes("ISO-8859-1")));
        System.out.println("isoDecodeByName=" + new String(new byte[] {99, 97, 102, -23}, "ISO-8859-1").codePointAt(3));
        System.out.println("asciiReplace=" + Arrays.toString("caf\u00e9".getBytes(StandardCharsets.US_ASCII)));
    }
}
