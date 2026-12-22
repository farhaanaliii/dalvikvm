import java.io.StringReader;
import javax.xml.parsers.SAXParserFactory;
import org.xml.sax.Attributes;
import org.xml.sax.InputSource;
import org.xml.sax.XMLReader;
import org.xml.sax.helpers.DefaultHandler;
import org.xml.sax.ext.Attributes2;
import org.xml.sax.helpers.AttributesImpl;

public class AttributesDispatchBehavior {
    static Attributes captured;

    static class Handler extends DefaultHandler {
        public void startElement(String uri, String local, String qName, Attributes atts) {
            if (qName.equals("root")) {
                captured = atts;
            }
        }
    }

    public static void main(String[] args) throws Exception {
        AttributesImpl atts = new AttributesImpl();
        atts.addAttribute("urn:a", "label", "a:label", "CDATA", "one");
        atts.addAttribute("", "id", "id", "ID", "42");
        System.out.println("impl len=" + atts.getLength()
            + " uri=" + atts.getURI(0) + " local=" + atts.getLocalName(0)
            + " qname=" + atts.getQName(0) + " type=" + atts.getType(0)
            + " value=" + atts.getValue(0) + " valueNs=" + atts.getValue("urn:a", "label")
            + " typeNs=" + atts.getType("urn:a", "label")
            + " index=" + atts.getIndex("a:label") + " indexNs=" + atts.getIndex("urn:a", "label")
            + " missing=" + atts.getIndex("nope") + " oob=" + atts.getValue(9)
            + " neg=" + atts.getQName(-1));
        atts.setValue(0, "changed");
        atts.setQName(1, "ident");
        atts.setType(1, "CDATA");
        atts.setURI(1, "urn:b");
        atts.setLocalName(1, "ident");
        System.out.println("impl set value=" + atts.getValue(0) + " qname1=" + atts.getQName(1)
            + " type1=" + atts.getType(1) + " uri1=" + atts.getURI(1)
            + " local1=" + atts.getLocalName(1));

        Attributes asAttributes = atts;
        System.out.println("asAttributes len=" + asAttributes.getLength()
            + " qname=" + asAttributes.getQName(0) + " value=" + asAttributes.getValue(0)
            + " valueNs=" + asAttributes.getValue("urn:a", "label")
            + " index=" + asAttributes.getIndex("a:label"));

        AttributesImpl copy = new AttributesImpl(atts);
        copy.removeAttribute(0);
        System.out.println("copy len=" + copy.getLength() + " qname=" + copy.getQName(0)
            + " origLen=" + atts.getLength());
        copy.clear();
        System.out.println("copy cleared len=" + copy.getLength());
        copy.setAttributes(atts);
        System.out.println("copy reset len=" + copy.getLength() + " value=" + copy.getValue(0));
        copy.setAttribute(0, "urn:c", "name", "c:name", "CDATA", "three");
        System.out.println("copy setAttribute qname=" + copy.getQName(0)
            + " value=" + copy.getValue(0) + " uri=" + copy.getURI(0));

        XMLReader reader = SAXParserFactory.newInstance().newSAXParser().getXMLReader();
        reader.setContentHandler(new Handler());
        reader.parse(new InputSource(new StringReader(
            "<root xmlns:a=\"urn:a\" a:label=\"one\" id=\"42\"/>")));
        Attributes2 asAttributes2 = (Attributes2) captured;
        System.out.println("asAttributes2 len=" + asAttributes2.getLength()
            + " qname0=" + asAttributes2.getQName(0) + " value0=" + asAttributes2.getValue(0)
            + " qname1=" + asAttributes2.getQName(1) + " value1=" + asAttributes2.getValue(1)
            + " declared0=" + asAttributes2.isDeclared(0)
            + " specified0=" + asAttributes2.isSpecified(0)
            + " specified1=" + asAttributes2.isSpecified(1));
        Attributes capturedAsAttributes = captured;
        System.out.println("captured len=" + capturedAsAttributes.getLength()
            + " valueNs=" + capturedAsAttributes.getValue("urn:a", "label"));
        System.out.println("done");
    }
}
