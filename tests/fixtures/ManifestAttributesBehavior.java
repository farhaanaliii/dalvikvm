import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;
import java.util.TreeSet;
import java.util.jar.Attributes;
import java.util.jar.Manifest;

public class ManifestAttributesBehavior {
    static class SubMap extends HashMap<String, Integer> {
    }

    public static void main(String[] args) throws Exception {
        Manifest manifest = new Manifest();
        Attributes main = manifest.getMainAttributes();
        main.putValue("Signature-Version", "1.0");
        main.putValue("Created-By", "fixture");
        System.out.println("main size=" + main.size()
                + " version=" + main.getValue(Attributes.Name.SIGNATURE_VERSION)
                + " by=" + main.getValue("Created-By")
                + " missing=" + main.getValue("Nope"));
        TreeSet<String> names = new TreeSet<>();
        for (Map.Entry<Object, Object> entry : main.entrySet()) {
            names.add(entry.getKey().toString() + "=" + entry.getValue());
        }
        System.out.println("main entries=" + names + " keys=" + main.keySet().size()
                + " values=" + main.values().size());
        Attributes copy = (Attributes) main.clone();
        System.out.println("clone size=" + copy.size()
                + " version=" + copy.getValue(Attributes.Name.SIGNATURE_VERSION)
                + " class=" + copy.getClass().getName());

        String text = "Manifest-Version: 1.0\r\nCreated-By: parsed\r\n\r\n"
                + "Name: a.txt\r\nSHA-256-Digest: abc\r\n\r\n";
        Manifest parsed = new Manifest(new ByteArrayInputStream(text.getBytes(StandardCharsets.UTF_8)));
        Attributes parsedMain = parsed.getMainAttributes();
        Attributes section = parsed.getEntries().get("a.txt");
        System.out.println("parsed main=" + parsedMain.size()
                + " version=" + parsedMain.getValue(Attributes.Name.MANIFEST_VERSION)
                + " entries=" + parsed.getEntries().size()
                + " digest=" + section.getValue("SHA-256-Digest")
                + " sectionSize=" + section.size()
                + " sectionEntries=" + section.entrySet().size());

        SubMap sub = new SubMap();
        sub.put("x", 1);
        sub.put("y", 2);
        System.out.println("submap size=" + sub.size() + " x=" + sub.get("x")
                + " entries=" + sub.entrySet().size() + " keys=" + sub.keySet().size()
                + " values=" + sub.values().size() + " contains=" + sub.containsKey("y"));
        System.out.println("submap compute=" + sub.computeIfAbsent("z", key -> 3)
                + " remove=" + sub.remove("x") + " size=" + sub.size() + " x=" + sub.get("x"));
    }
}
