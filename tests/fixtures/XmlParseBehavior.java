import javax.xml.parsers.*;
import org.w3c.dom.*;
import java.io.*;
import java.util.*;

public class XmlParseBehavior {
    static Document parse(String xml, boolean ns) throws Exception {
        DocumentBuilderFactory f = DocumentBuilderFactory.newInstance();
        f.setNamespaceAware(ns);
        return f.newDocumentBuilder().parse(new ByteArrayInputStream(xml.getBytes("UTF-8")));
    }

    public static void main(String[] args) throws Exception {
        String xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
            + "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"com.example\">\n"
            + "  <uses-sdk android:minSdkVersion=\"21\" android:targetSdkVersion=\"34\"/>\n"
            + "  <!-- comment -->\n"
            + "  <application android:label=\"App &amp; Co\">text<![CDATA[<raw>]]><?pi data?></application>\n"
            + "</manifest>";
        Document doc = parse(xml, true);
        Element root = doc.getDocumentElement();
        System.out.println("root=" + root.getTagName() + " local=" + root.getLocalName() + " ns=" + root.getNamespaceURI());
        System.out.println("package=" + root.getAttribute("package"));
        System.out.println("encoding=" + doc.getXmlEncoding() + " version=" + doc.getXmlVersion()
            + " standalone=" + doc.getXmlStandalone() + " input=" + doc.getInputEncoding());
        System.out.println("lookup=" + root.lookupNamespaceURI("android") + " prefix="
            + root.lookupPrefix("http://schemas.android.com/apk/res/android"));

        NodeList kids = root.getChildNodes();
        System.out.println("children=" + kids.getLength());
        for (int i = 0; i < kids.getLength(); i++) {
            Node n = kids.item(i);
            String value = n.getNodeValue() == null ? "null" : n.getNodeValue().replace("\n", "\\n");
            System.out.println("child " + i + " type=" + n.getNodeType() + " name=" + n.getNodeName() + " value=[" + value + "]");
        }

        Element sdk = (Element) root.getElementsByTagName("uses-sdk").item(0);
        System.out.println("min=" + sdk.getAttributeNS("http://schemas.android.com/apk/res/android", "minSdkVersion"));
        Attr attr = sdk.getAttributeNodeNS("http://schemas.android.com/apk/res/android", "targetSdkVersion");
        System.out.println("attr=" + attr.getName() + " local=" + attr.getLocalName() + " prefix=" + attr.getPrefix()
            + " value=" + attr.getValue() + " owner=" + (attr.getOwnerElement() == sdk) + " specified=" + attr.getSpecified());

        NamedNodeMap attrs = root.getAttributes();
        String[] names = new String[attrs.getLength()];
        for (int i = 0; i < attrs.getLength(); i++) {
            names[i] = attrs.item(i).getNodeName();
        }
        Arrays.sort(names);
        System.out.println("root attrs=" + Arrays.toString(names));

        Element app = (Element) root.getElementsByTagNameNS(null, "application").item(0);
        System.out.println("app text=[" + app.getTextContent() + "] label="
            + app.getAttributeNS("http://schemas.android.com/apk/res/android", "label"));

        String withDoctype = "<!DOCTYPE root [<!ENTITY greet \"hello &amp; bye\">"
            + "<!ATTLIST root mode CDATA \"auto\">]><root>&greet;</root>";
        Document d2 = parse(withDoctype, true);
        System.out.println("doctype=" + d2.getDoctype().getName() + " text=" + d2.getDocumentElement().getTextContent()
            + " default=" + d2.getDocumentElement().getAttribute("mode")
            + " specified=" + d2.getDocumentElement().getAttributeNode("mode").getSpecified());
        System.out.println("entities=" + d2.getDoctype().getEntities().getLength());

        Document d3 = parse("<root xmlns:p=\"urn:p\"><p:item/><item/></root>", true);
        System.out.println("ns items=" + d3.getElementsByTagNameNS("urn:p", "item").getLength()
            + " all items=" + d3.getElementsByTagName("item").getLength()
            + " star=" + d3.getElementsByTagNameNS("*", "item").getLength());

        Document d4 = parse(xml, false);
        Element root4 = d4.getDocumentElement();
        System.out.println("non-ns local=" + root4.getLocalName() + " ns=" + root4.getNamespaceURI()
            + " attrNS=[" + root4.getAttributeNS("http://schemas.android.com/apk/res/android", "minSdkVersion") + "]");

        Document empty = DocumentBuilderFactory.newInstance().newDocumentBuilder().newDocument();
        Element emptyNs = empty.createElementNS("", "manifest");
        System.out.println("empty ns element ns=" + emptyNs.getNamespaceURI() + " prefix=" + emptyNs.getPrefix()
            + " local=" + emptyNs.getLocalName());
        Attr emptyAttr = empty.createAttributeNS("", "package");
        System.out.println("empty ns attr ns=" + emptyAttr.getNamespaceURI() + " prefix=" + emptyAttr.getPrefix()
            + " local=" + emptyAttr.getLocalName());

        System.out.println("instanceof node=" + (root instanceof Node) + " element=" + (root instanceof Element)
            + " class=" + Class.forName("org.w3c.dom.Document").getName());
    }
}
