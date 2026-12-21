import javax.xml.parsers.*;
import org.xml.sax.*;
import org.xml.sax.helpers.*;
import org.xml.sax.ext.*;
import java.io.*;
import java.util.*;

public class XmlSaxBehavior {
    static class Handler extends DefaultHandler2 {
        Locator locator;

        public void setDocumentLocator(Locator l) {
            locator = l;
        }

        public void startDocument() {
            System.out.println("startDocument");
        }

        public void endDocument() {
            System.out.println("endDocument");
        }

        public void startPrefixMapping(String prefix, String uri) {
            System.out.println("prefix " + prefix + "=" + uri);
        }

        public void endPrefixMapping(String prefix) {
            System.out.println("end prefix " + prefix);
        }

        public void startElement(String uri, String local, String qName, Attributes atts) {
            TreeMap<String, String> sorted = new TreeMap<String, String>();
            for (int i = 0; i < atts.getLength(); i++) {
                sorted.put(atts.getQName(i), atts.getValue(i));
            }
            System.out.println("start " + qName + " uri=" + uri + " local=" + local
                + " line=" + locator.getLineNumber() + " col=" + locator.getColumnNumber() + " atts=" + sorted);
        }

        public void endElement(String uri, String local, String qName) {
            System.out.println("end " + qName + " line=" + locator.getLineNumber() + " col=" + locator.getColumnNumber());
        }

        public void characters(char[] ch, int start, int length) {
            String text = new String(ch, start, length).trim();
            if (!text.isEmpty()) {
                System.out.println("chars [" + text + "]");
            }
        }

        public void processingInstruction(String target, String data) {
            System.out.println("pi " + target + " " + data);
        }

        public void skippedEntity(String name) {
            System.out.println("skipped " + name);
        }

        public void comment(char[] ch, int start, int length) {
            System.out.println("comment [" + new String(ch, start, length) + "]");
        }

        public InputSource resolveEntity(String name, String publicId, String baseURI, String systemId) {
            // External entities are never fetched by this runtime;
            // the resolver supplies the content instead.
            return new InputSource(new StringReader("resolved"));
        }

        public void fatalError(SAXParseException e) {
            System.out.println("fatal handler line=" + e.getLineNumber() + " col=" + e.getColumnNumber());
        }
    }

    public static void main(String[] args) throws Exception {
        String xml = "<manifest xmlns:android=\"urn:android\" package=\"com.example\">\n"
            + "  <uses-sdk android:minSdkVersion=\"21\"/>\n"
            + "  <!-- note -->\n"
            + "  <application>label</application>\n"
            + "</manifest>";
        SAXParserFactory factory = SAXParserFactory.newInstance();
        factory.setNamespaceAware(true);
        SAXParser parser = factory.newSAXParser();
        XMLReader reader = parser.getXMLReader();
        Handler handler = new Handler();
        reader.setContentHandler(handler);
        reader.setErrorHandler(handler);
        reader.setProperty("http://xml.org/sax/properties/lexical-handler", handler);
        System.out.println("feature namespaces=" + reader.getFeature("http://xml.org/sax/features/namespaces"));
        reader.parse(new InputSource(new StringReader(xml)));

        String external = "<!DOCTYPE root [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><root>&x;</root>";
        parser.parse(new ByteArrayInputStream(external.getBytes("UTF-8")), new Handler());

        try {
            reader.parse(new InputSource(new StringReader("<root>\n<child></root>")));
            System.out.println("bad xml accepted");
        } catch (SAXParseException e) {
            System.out.println("caught line=" + e.getLineNumber() + " col=" + e.getColumnNumber());
        }

        AttributesImpl atts = new AttributesImpl();
        atts.addAttribute("urn:a", "label", "a:label", "CDATA", "value");
        System.out.println("attributes impl=" + atts.getLength() + " " + atts.getQName(0)
            + " " + atts.getValue("urn:a", "label") + " index=" + atts.getIndex("a:label"));
    }
}
