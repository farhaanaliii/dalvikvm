import javax.xml.parsers.*;
import org.w3c.dom.*;
import java.io.*;
import javax.xml.transform.*;
import javax.xml.transform.dom.*;
import javax.xml.transform.stream.*;

public class XmlSerializeBehavior {
    static Document parse(String xml) throws Exception {
        DocumentBuilderFactory f = DocumentBuilderFactory.newInstance();
        f.setNamespaceAware(true);
        return f.newDocumentBuilder().parse(new ByteArrayInputStream(xml.getBytes("UTF-8")));
    }

    static String write(Node node, Transformer t) throws Exception {
        StringWriter sw = new StringWriter();
        t.transform(new DOMSource(node), new StreamResult(sw));
        return sw.toString();
    }

    public static void main(String[] args) throws Exception {
        Document doc = parse("<manifest xmlns:android=\"urn:android\" package=\"com.example\">"
            + "<uses-sdk android:minSdkVersion=\"21\"/>"
            + "<application android:label=\"App &amp; &lt;Co&gt;\">text</application></manifest>");
        Transformer t = TransformerFactory.newInstance().newTransformer();
        String out = write(doc, t);
        System.out.println("roundtrip source=[" + out + "]");
        Document again = parse(out);
        Element sdk = (Element) again.getElementsByTagName("uses-sdk").item(0);
        System.out.println("reparsed min=" + sdk.getAttributeNS("urn:android", "minSdkVersion")
            + " label=" + ((Element) again.getElementsByTagName("application").item(0))
                .getAttributeNS("urn:android", "label"));

        t.setOutputProperty(OutputKeys.OMIT_XML_DECLARATION, "yes");
        System.out.println("omit=[" + write(doc.getDocumentElement(), t) + "]");

        Document created = DocumentBuilderFactory.newInstance().newDocumentBuilder().newDocument();
        Element root = created.createElementNS("urn:android", "android:root");
        root.setAttributeNS("urn:android", "android:label", "x");
        created.appendChild(root);
        Transformer t2 = TransformerFactory.newInstance().newTransformer();
        System.out.println("created=[" + write(created, t2) + "]");

        Document nested = parse("<root><a><b/></a><c>text</c></root>");
        Transformer t3 = TransformerFactory.newInstance().newTransformer();
        t3.setOutputProperty(OutputKeys.INDENT, "yes");
        t3.setOutputProperty("{http://xml.apache.org/xslt}indent-amount", "2");
        System.out.println("indent=[" + write(nested, t3) + "]");

        Transformer t4 = TransformerFactory.newInstance().newTransformer();
        t4.setOutputProperty(OutputKeys.DOCTYPE_PUBLIC, "-//Example//DTD Root//EN");
        t4.setOutputProperty(OutputKeys.DOCTYPE_SYSTEM, "root.dtd");
        t4.setOutputProperty(OutputKeys.OMIT_XML_DECLARATION, "yes");
        System.out.println("doctype=[" + write(parse("<root/>"), t4) + "]");

        Transformer t5 = TransformerFactory.newInstance().newTransformer();
        t5.setOutputProperty(OutputKeys.CDATA_SECTION_ELEMENTS, "script");
        t5.setOutputProperty(OutputKeys.OMIT_XML_DECLARATION, "yes");
        System.out.println("cdata=[" + write(parse("<root><script>a &lt; b</script></root>"), t5) + "]");

        Transformer t6 = TransformerFactory.newInstance().newTransformer();
        t6.setOutputProperty(OutputKeys.ENCODING, "ISO-8859-1");
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        t6.transform(new DOMSource(parse("<root>caf\u00e9 \u20ac</root>")), new StreamResult(bos));
        byte[] latinBytes = bos.toByteArray();
        boolean hasE9 = false;
        for (byte b : latinBytes) {
            if (b == (byte) 0xe9) {
                hasE9 = true;
            }
        }
        System.out.println("latin1 length=" + latinBytes.length + " hasE9=" + hasE9
            + " charRef=" + new String(latinBytes, "US-ASCII").contains("&#8364;"));

        Transformer t7 = TransformerFactory.newInstance().newTransformer();
        t7.setOutputProperty(OutputKeys.METHOD, "text");
        System.out.println("text=[" + write(parse("<root>a<b>b</b>c</root>"), t7) + "]");

        DOMResult result = new DOMResult();
        TransformerFactory.newInstance().newTransformer().transform(
            new StreamSource(new StringReader("<root><a>1</a></root>")), result);
        Document resultDoc = (Document) result.getNode();
        System.out.println("stream to dom=" + resultDoc.getDocumentElement().getTagName()
            + " text=" + resultDoc.getDocumentElement().getTextContent());

        StringWriter sw = new StringWriter();
        TransformerFactory.newInstance().newTransformer().transform(
            new StreamSource(new StringReader("<root a=\"1\">x</root>")), new StreamResult(sw));
        System.out.println("stream to stream=[" + sw.toString() + "]");

        System.out.println("feature=" + TransformerFactory.newInstance().getFeature(DOMSource.FEATURE)
            + " unknown=" + TransformerFactory.newInstance().getFeature("http://example.com/none"));
    }
}
