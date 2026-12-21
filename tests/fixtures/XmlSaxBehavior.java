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

        SAXException saxError = new SAXException("sax-msg");
        System.out.println("sax message=" + saxError.getMessage() + " localized=" + saxError.getLocalizedMessage()
            + " string=" + saxError.toString());
        SAXParseException parseError = new SAXParseException("parse-msg", null, "sys", 3, 4);
        System.out.println("parse message=" + parseError.getMessage() + " string=" + parseError.toString());
        SAXException wrapped = new SAXException(new Exception("inner"));
        System.out.println("wrapped message=" + wrapped.getMessage() + " string=" + wrapped.toString());
        System.out.println("not recognized=" + new SAXNotRecognizedException("nope").toString());
        System.out.println("config=" + new ParserConfigurationException("cfg").toString());

        SAXParserFactory prefixFactory = SAXParserFactory.newInstance();
        prefixFactory.setNamespaceAware(true);
        prefixFactory.setFeature("http://xml.org/sax/features/namespace-prefixes", true);
        prefixFactory.setFeature("http://xml.org/sax/features/xmlns-uris", true);
        XMLReader prefixReader = prefixFactory.newSAXParser().getXMLReader();
        System.out.println("reader prefixes=" + prefixReader.getFeature("http://xml.org/sax/features/namespace-prefixes")
            + " xmlns-uris=" + prefixReader.getFeature("http://xml.org/sax/features/xmlns-uris"));
        final int[] rootAtts = new int[1];
        prefixReader.setContentHandler(new DefaultHandler() {
            public void startElement(String uri, String local, String qName, Attributes atts) {
                if (qName.equals("manifest")) {
                    rootAtts[0] = atts.getLength();
                    System.out.println("xmlns attr uri=" + atts.getURI(0) + " local=" + atts.getLocalName(0)
                        + " q=" + atts.getQName(0));
                }
            }
        });
        prefixReader.parse(new InputSource(new StringReader(xml)));
        System.out.println("prefix root atts=" + rootAtts[0]);

        XMLReader secureReader = SAXParserFactory.newInstance().newSAXParser().getXMLReader();
        System.out.println("feature defaults disallow="
            + secureReader.getFeature("http://apache.org/xml/features/disallow-doctype-decl")
            + " loadExternalDtd=" + secureReader.getFeature("http://apache.org/xml/features/nonvalidating/load-external-dtd")
            + " externalGeneral=" + secureReader.getFeature("http://xml.org/sax/features/external-general-entities"));
        secureReader.setFeature("http://apache.org/xml/features/nonvalidating/load-external-dtd", false);
        secureReader.setFeature("http://xml.org/sax/features/external-general-entities", false);
        secureReader.setFeature("http://xml.org/sax/features/external-parameter-entities", false);
        System.out.println("feature set loadExternalDtd="
            + secureReader.getFeature("http://apache.org/xml/features/nonvalidating/load-external-dtd"));
        secureReader.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
        secureReader.setContentHandler(new DefaultHandler());
        secureReader.setErrorHandler(new DefaultHandler() {
            public void fatalError(SAXParseException e) {
                System.out.println("disallow fatal line=" + e.getLineNumber() + " col=" + e.getColumnNumber());
            }
        });
        try {
            secureReader.parse(new InputSource(new StringReader(
                "<!DOCTYPE root [<!ENTITY x \"y\">]><root>&x;</root>")));
            System.out.println("doctype accepted");
        } catch (SAXParseException e) {
            System.out.println("disallow caught=" + e.getMessage());
        }

        AttributesImpl atts = new AttributesImpl();
        atts.addAttribute("urn:a", "label", "a:label", "CDATA", "value");
        System.out.println("attributes impl=" + atts.getLength() + " " + atts.getQName(0)
            + " " + atts.getValue("urn:a", "label") + " index=" + atts.getIndex("a:label"));
    }
}
