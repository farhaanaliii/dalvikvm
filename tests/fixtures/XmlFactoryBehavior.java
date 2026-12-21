import javax.xml.parsers.*;
import org.w3c.dom.*;
import org.xml.sax.*;
import java.io.*;

public class XmlFactoryBehavior {
    static Document parse(DocumentBuilderFactory f, String xml) throws Exception {
        return f.newDocumentBuilder().parse(new ByteArrayInputStream(xml.getBytes("UTF-8")));
    }

    public static void main(String[] args) throws Exception {
        DocumentBuilderFactory f = DocumentBuilderFactory.newInstance();
        System.out.println("defaults ns=" + f.isNamespaceAware() + " validating=" + f.isValidating()
            + " coalescing=" + f.isCoalescing() + " expand=" + f.isExpandEntityReferences()
            + " comments=" + f.isIgnoringComments() + " ws=" + f.isIgnoringElementContentWhitespace());
        SAXParserFactory sf = SAXParserFactory.newInstance();
        System.out.println("sax defaults ns=" + sf.isNamespaceAware() + " validating=" + sf.isValidating());

        String xml = "<root><!-- note --><a>x</a><![CDATA[y]]></root>";
        f.setIgnoringComments(true);
        Document d = parse(f, xml);
        System.out.println("ignoring comments kids=" + d.getDocumentElement().getChildNodes().getLength()
            + " text=" + d.getDocumentElement().getTextContent());

        DocumentBuilderFactory f2 = DocumentBuilderFactory.newInstance();
        f2.setCoalescing(true);
        Document d2 = parse(f2, "<root>x<![CDATA[y]]>z</root>");
        System.out.println("coalescing kids=" + d2.getDocumentElement().getChildNodes().getLength()
            + " text=" + d2.getDocumentElement().getTextContent());

        String entity = "<!DOCTYPE root [<!ENTITY greet \"hello\">]><root>&greet;</root>";
        DocumentBuilderFactory f3 = DocumentBuilderFactory.newInstance();
        f3.setExpandEntityReferences(false);
        Document d3 = parse(f3, entity);
        Node ref = d3.getDocumentElement().getFirstChild();
        System.out.println("expand off type=" + ref.getNodeType() + " name=" + ref.getNodeName()
            + " text=[" + d3.getDocumentElement().getTextContent() + "]");
        Document d4 = parse(DocumentBuilderFactory.newInstance(), entity);
        System.out.println("expand on text=" + d4.getDocumentElement().getTextContent());

        String ws = "<!DOCTYPE root [<!ELEMENT root (a)><!ELEMENT a (#PCDATA)>]><root>  <a>x</a>  </root>";
        DocumentBuilderFactory f5 = DocumentBuilderFactory.newInstance();
        f5.setIgnoringElementContentWhitespace(true);
        Document d5 = parse(f5, ws);
        System.out.println("ignoring ws kids=" + d5.getDocumentElement().getChildNodes().getLength());
        Document d6 = parse(DocumentBuilderFactory.newInstance(), ws);
        System.out.println("keeping ws kids=" + d6.getDocumentElement().getChildNodes().getLength()
            + " ws flag=" + ((Text) d6.getDocumentElement().getFirstChild()).isElementContentWhitespace());

        try {
            DocumentBuilderFactory.newInstance().setFeature("http://example.com/unknown", true);
            System.out.println("unknown feature accepted");
        } catch (ParserConfigurationException e) {
            System.out.println("unknown feature ParserConfigurationException");
        }
        try {
            DocumentBuilderFactory.newInstance().setAttribute("http://example.com/unknown", "x");
            System.out.println("unknown attribute accepted");
        } catch (IllegalArgumentException e) {
            System.out.println("unknown attribute IllegalArgumentException");
        }

        InputSource source = new InputSource(new StringReader("<root>reader</root>"));
        Document d7 = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(source);
        System.out.println("reader source=" + d7.getDocumentElement().getTextContent());

        byte[] latin = "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><root>caf".getBytes("UTF-8");
        byte[] latinFull = new byte[latin.length + 8];
        System.arraycopy(latin, 0, latinFull, 0, latin.length);
        latinFull[latin.length] = (byte) 0xe9;
        System.arraycopy("</root>".getBytes("UTF-8"), 0, latinFull, latin.length + 1, 7);
        latin = latinFull;
        Document d8 = DocumentBuilderFactory.newInstance().newDocumentBuilder()
            .parse(new ByteArrayInputStream(latin));
        System.out.println("latin1 text=" + d8.getDocumentElement().getTextContent()
            + " encoding=" + d8.getXmlEncoding());

        DocumentBuilder builder = DocumentBuilderFactory.newInstance().newDocumentBuilder();
        System.out.println("implementation feature=" + builder.getDOMImplementation().hasFeature("XML", "1.0")
            + " core=" + builder.getDOMImplementation().hasFeature("Core", "3.0")
            + " unknown=" + builder.getDOMImplementation().hasFeature("Nope", "1.0"));
        Document created = builder.getDOMImplementation().createDocument("urn:x", "x:root", null);
        System.out.println("createDocument root=" + created.getDocumentElement().getTagName()
            + " ns=" + created.getDocumentElement().getNamespaceURI());
    }
}
