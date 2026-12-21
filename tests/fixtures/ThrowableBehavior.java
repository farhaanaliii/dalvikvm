import java.io.*;
import java.nio.file.*;
import java.util.zip.*;
import org.xml.sax.*;
import javax.xml.transform.*;

public class ThrowableBehavior {
    public static void main(String[] args) {
        IOException io = new IOException("disk full");
        System.out.println("io message=" + io.getMessage());
        ZipException zip = new ZipException("bad zip");
        System.out.println("zip message=" + zip.getMessage());
        IllegalStateException ise = new IllegalStateException("state", io);
        System.out.println("cause=" + ise.getCause().getMessage());
        RuntimeException rt = new RuntimeException(io);
        System.out.println("rt message=" + rt.getMessage() + " cause=" + rt.getCause().getMessage());
        Exception bare = new Exception();
        System.out.println("bare message=" + bare.getMessage() + " cause=" + bare.getCause());
        bare.initCause(zip);
        System.out.println("initCause=" + bare.getCause().getMessage());
        try {
            bare.initCause(io);
            System.out.println("second initCause accepted");
        } catch (IllegalStateException e) {
            System.out.println("second initCause rejected");
        }
        FileAlreadyExistsException fae = new FileAlreadyExistsException("/tmp/x");
        System.out.println("fae file=" + fae.getFile() + " message=" + fae.getMessage());
        AccessDeniedException ade = new AccessDeniedException("/tmp/y", "/tmp/z", "denied");
        System.out.println("ade file=" + ade.getFile() + " other=" + ade.getOtherFile() + " reason=" + ade.getReason());
        SAXParseException spe = new SAXParseException("parse bad", null, io);
        System.out.println("sax message=" + spe.getMessage() + " exception=" + spe.getException().getMessage());
        TransformerConfigurationException tce = new TransformerConfigurationException("cfg bad");
        System.out.println("tce message=" + tce.getMessage() + " locator=" + tce.getLocator());
        System.out.println("toString=" + io.toString());
    }
}
