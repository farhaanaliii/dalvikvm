import java.io.FileReader;
import java.io.FileWriter;
import java.nio.CharBuffer;
import java.text.DecimalFormat;
import java.util.AbstractList;
import java.util.Properties;
import java.util.concurrent.TimeUnit;

public class IdentityResolutionBehavior {
    static class EmptySeq implements CharSequence {
        public int length() { return 0; }
        public char charAt(int i) { throw new IndexOutOfBoundsException(); }
        public CharSequence subSequence(int a, int b) { return this; }
        public String toString() { return ""; }
    }

    static class MyList extends AbstractList<String> {
        String[] data = {"a", "b", "c"};
        public String get(int i) { return data[i]; }
        public int size() { return data.length; }
    }

    public static void main(String[] args) throws Exception {
        FileWriter writer = new FileWriter("identity-resolution.txt");
        System.out.println("fileWriterEncoding=" + (writer.getEncoding() != null));
        writer.append("hi");
        writer.close();

        FileReader reader = new FileReader("identity-resolution.txt");
        System.out.println("fileReaderEncoding=" + (reader.getEncoding() != null));
        System.out.println("fileReaderRead=" + reader.read());
        reader.close();

        System.out.println("charBufferHasRemaining=" + CharBuffer.allocate(5).hasRemaining());
        System.out.println("charBufferIsEmpty=" + CharBuffer.allocate(0).isEmpty());
        System.out.println("timeUnitName=" + TimeUnit.SECONDS.name());
        System.out.println("timeUnitCompare=" + (TimeUnit.SECONDS.compareTo(TimeUnit.MINUTES) < 0));
        System.out.println("decimalFormatInstance=" + (DecimalFormat.getInstance() != null));
        System.out.println("choiceFormatInstance=" + (java.text.ChoiceFormat.getInstance() != null));

        Properties properties = new Properties();
        properties.setProperty("a", "1");
        System.out.println("propertiesEntrySet=" + properties.entrySet().size());
        System.out.println("stringBuilderChars=" + new StringBuilder("ab").chars().sum());
        System.out.println("emptySeqIsEmpty=" + new EmptySeq().isEmpty());
        System.out.println("abstractListStream=" + new MyList().stream().count());
        System.out.println("arrayListClone=" + new java.util.ArrayList<>(java.util.Arrays.asList(1, 2)).clone());
        System.out.println("hashMapClone=" + new java.util.HashMap<>(java.util.Map.of("a", 1)).clone());
    }
}
