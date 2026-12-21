import javax.xml.parsers.*;
import org.w3c.dom.*;
import org.xml.sax.*;
import java.io.*;

public class XmlErrorBehavior {
    static void expect(String name, String xml) {
        try {
            DocumentBuilderFactory f = DocumentBuilderFactory.newInstance();
            f.setNamespaceAware(true);
            DocumentBuilder b = f.newDocumentBuilder();
            b.setErrorHandler(new org.xml.sax.helpers.DefaultHandler());
            b.setEntityResolver(new EntityResolver() {
                public InputSource resolveEntity(String publicId, String systemId) {
                    return new InputSource(new StringReader(""));
                }
            });
            Document d = b.parse(new ByteArrayInputStream(xml.getBytes("UTF-8")));
            System.out.println(name + " accepted text=[" + d.getDocumentElement().getTextContent() + "]");
        } catch (SAXParseException e) {
            System.out.println(name + " SAXParseException line=" + e.getLineNumber());
        } catch (Exception e) {
            System.out.println(name + " " + e.getClass().getName());
        }
    }

    public static void main(String[] args) throws Exception {
        expect("mismatch", "<root>\n<child></root>");
        expect("unbound", "<p:root/>");
        expect("duplicate", "<root a=\"1\" a=\"2\"/>");
        expect("undefined entity", "<root>&missing;</root>");
        expect("bad char ref", "<root>&#xD800;</root>");
        expect("text after root", "<root/>trailing");
        expect("unclosed", "<root><child>");
        expect("bad encoding", "<?xml version=\"1.0\" encoding=\"x-no-such-encoding\"?><root/>");
        expect("external entity", "<!DOCTYPE root [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><root>&x;</root>");
        expect("recursive entity", "<!DOCTYPE root [<!ENTITY a \"&a;\">]><root>&a;</root>");

        StringBuilder bomb = new StringBuilder("<!DOCTYPE root [<!ENTITY a \"0123456789\">");
        String prev = "a";
        for (int i = 1; i <= 8; i++) {
            String name = "e" + i;
            bomb.append("<!ENTITY ").append(name).append(" \"");
            for (int j = 0; j < 10; j++) {
                bomb.append("&").append(prev).append(";");
            }
            bomb.append("\">");
            prev = name;
        }
        bomb.append("]><root>&").append(prev).append(";</root>");
        expect("entity expansion", bomb.toString());

        StringBuilder deep = new StringBuilder();
        for (int i = 0; i < 200; i++) {
            deep.append("<n>");
        }
        deep.append("x");
        for (int i = 0; i < 200; i++) {
            deep.append("</n>");
        }
        expect("deep 200", deep.toString());
    }
}
