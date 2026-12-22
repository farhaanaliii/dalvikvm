import java.security.Principal;
import java.security.SecureRandom;
import java.security.Signature;
import javax.crypto.spec.DESKeySpec;
import javax.crypto.spec.SecretKeySpec;
import javax.security.auth.x500.X500Principal;

public class SecurityFieldGetterBehavior {
    public static void main(String[] args) throws Exception {
        Signature sig = Signature.getInstance("SHA256withRSA");
        System.out.println("sigAlg=" + sig.getAlgorithm());
        SecureRandom random = SecureRandom.getInstance("SHA1PRNG");
        System.out.println("randomAlg=" + random.getAlgorithm());
        SecretKeySpec secret = new SecretKeySpec(new byte[] {1, 2, 3, 4}, "AES");
        System.out.println("secretAlg=" + secret.getAlgorithm());
        DESKeySpec des = new DESKeySpec(new byte[] {1, 2, 3, 4, 5, 6, 7, 8});
        System.out.println("desKeyLen=" + des.getKey().length);
        Principal principal = new X500Principal("CN=Test");
        System.out.println("principalName=" + principal.getName());
    }
}
