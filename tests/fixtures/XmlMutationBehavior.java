import javax.xml.parsers.*;
import org.w3c.dom.*;
import java.io.*;

public class XmlMutationBehavior {
    public static void main(String[] args) throws Exception {
        DocumentBuilderFactory f = DocumentBuilderFactory.newInstance();
        f.setNamespaceAware(true);
        Document doc = f.newDocumentBuilder().newDocument();
        Element root = doc.createElementNS("urn:app", "app:root");
        doc.appendChild(root);

        Element first = doc.createElement("first");
        first.setAttribute("id", "one");
        root.appendChild(first);
        Element second = doc.createElement("second");
        root.appendChild(second);

        NodeList kids = root.getChildNodes();
        System.out.println("live before=" + kids.getLength());
        Element third = doc.createElement("third");
        root.insertBefore(third, second);
        System.out.println("live after=" + kids.getLength() + " order="
            + kids.item(0).getNodeName() + "," + kids.item(1).getNodeName() + "," + kids.item(2).getNodeName());
        System.out.println("siblings=" + third.getPreviousSibling().getNodeName() + "/"
            + third.getNextSibling().getNodeName() + " parent=" + (third.getParentNode() == root));

        root.removeChild(third);
        System.out.println("after remove=" + kids.getLength() + " parent=" + third.getParentNode());

        Element replacement = doc.createElement("replacement");
        Node replaced = root.replaceChild(replacement, second);
        System.out.println("replaced=" + replaced.getNodeName() + " now=" + kids.item(1).getNodeName());

        first.setAttributeNS("urn:app", "app:label", "First");
        System.out.println("label=" + first.getAttributeNS("urn:app", "label")
            + " plain=" + first.getAttribute("app:label") + " has=" + first.hasAttributeNS("urn:app", "label"));
        Attr label = first.getAttributeNodeNS("urn:app", "label");
        first.setAttributeNS("urn:app", "app:label", "Changed");
        System.out.println("attr identity=" + (first.getAttributeNodeNS("urn:app", "label") == label)
            + " value=" + label.getValue());
        first.removeAttributeNS("urn:app", "label");
        System.out.println("after remove attr has=" + first.hasAttribute("app:label") + " owner=" + label.getOwnerElement());

        first.appendChild(doc.createTextNode("hello "));
        first.appendChild(doc.createTextNode("world"));
        System.out.println("text kids=" + first.getChildNodes().getLength() + " content=" + first.getTextContent());
        first.normalize();
        System.out.println("normalized kids=" + first.getChildNodes().getLength());
        Text text = (Text) first.getFirstChild();
        Text tail = text.splitText(5);
        System.out.println("split=" + text.getNodeValue() + "|" + tail.getNodeValue()
            + " whole=" + text.getWholeText());

        Element clone = (Element) root.cloneNode(true);
        System.out.println("clone same=" + (clone == root) + " kids=" + clone.getChildNodes().getLength()
            + " kid same=" + (clone.getFirstChild() == first) + " equal=" + clone.isEqualNode(root));

        Document other = f.newDocumentBuilder().newDocument();
        Element foreign = other.createElement("foreign");
        try {
            root.appendChild(foreign);
            System.out.println("wrong doc accepted");
        } catch (DOMException e) {
            System.out.println("wrong doc code=" + e.code);
        }
        Node imported = doc.importNode(foreign, true);
        root.appendChild(imported);
        System.out.println("imported owner=" + (imported.getOwnerDocument() == doc)
            + " parent=" + (imported.getParentNode() == root));

        try {
            doc.appendChild(doc.createElement("second-root"));
            System.out.println("second root accepted");
        } catch (DOMException e) {
            System.out.println("second root code=" + e.code);
        }
        try {
            root.removeChild(doc.createElement("orphan"));
            System.out.println("orphan remove accepted");
        } catch (DOMException e) {
            System.out.println("orphan remove code=" + e.code);
        }
        try {
            root.appendChild(root);
            System.out.println("self append accepted");
        } catch (DOMException e) {
            System.out.println("self append code=" + e.code);
        }
        try {
            doc.createElement("1bad");
            System.out.println("bad name accepted");
        } catch (DOMException e) {
            System.out.println("bad name code=" + e.code);
        }

        first.setIdAttribute("id", true);
        System.out.println("by id=" + (doc.getElementById("one") == first));
        replacement.setTextContent("only text");
        System.out.println("set text=" + replacement.getTextContent() + " kids=" + replacement.getChildNodes().getLength());

        DocumentFragment fragment = doc.createDocumentFragment();
        fragment.appendChild(doc.createElement("frag-a"));
        fragment.appendChild(doc.createElement("frag-b"));
        root.appendChild(fragment);
        System.out.println("fragment kids=" + fragment.getChildNodes().getLength()
            + " root kids=" + root.getChildNodes().getLength()
            + " last=" + root.getLastChild().getNodeName());
    }
}
