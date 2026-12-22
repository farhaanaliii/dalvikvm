import java.io.ByteArrayInputStream;
import java.security.Principal;
import java.security.PublicKey;
import java.security.cert.Certificate;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.security.interfaces.RSAKey;
import java.security.interfaces.RSAPublicKey;
import java.util.Arrays;
import java.util.Base64;
import javax.security.auth.x500.X500Principal;

public class SecurityDispatchBehavior {
    // Fixed self-signed SHA256withRSA test certificates, embedded so the
    // fixture output is deterministic.
    static final String CERT_B64 = ""
        + "MIIC5TCCAc2gAwIBAgIIIUw2DKAoFiAwDQYJKoZIhvcNAQELBQAwITEQMA4GA1UEChMHRXhhbXBs"
        + "ZTENMAsGA1UEAxMEVGVzdDAeFw0yNjEyMjIwMzQ4MjlaFw0zNjEyMTkwMzQ4MjlaMCExEDAOBgNV"
        + "BAoTB0V4YW1wbGUxDTALBgNVBAMTBFRlc3QwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIB"
        + "AQDf1MNIfaVX6WstlasDNvhlZpMKtfGCuJCKAupxX+y3vlPOjj1unWhrcErYq8CNDX37U2m9V/pH"
        + "cS3AJOeHDkqBEaUH+DxJeRmrfCU8q7yiWHVfIyEh/6yzrWu3kFEtgGpmhKM1re95vGCHsLhS7Wr5"
        + "SNlXJyE5705vTNvQ4+EgrofoBhiYVZMUj3RkQMJm4A3UAstpTSsruu33PeJ4pEqD6U3OKT0IJSDN"
        + "Vrco8ixbstRwHOKm8ue4jJTZuRspHs+2SH45oRYfpGU3k6rxBKcC/hV9RPnMMZyjP9konJzTcBOm"
        + "+ersP4aV2HNY0U7xK5lMzW5mH0afNmPbBHKJQlIxAgMBAAGjITAfMB0GA1UdDgQWBBSGcAujEmTi"
        + "VAP78zI4aAMeZsGIujANBgkqhkiG9w0BAQsFAAOCAQEAy9Zppi768qswctEMm6eMDLkT+kfPgsDn"
        + "78/zJJJlHc7fY5/CKc1B1Qb5LYmG2YJ/e721V7Y2Xw7YfOxJATlVsJ5OaMDI6Fn41/xrkKxXsUvb"
        + "iSyJ7W+6PzMOurxl0ivLY0W0Ro3uygi4zhoWfqkAzBhgZ3Ds0orJgvxWWNZ7w8c6ZGy52mbthqRh"
        + "jW1C24C2+c3aNAjs+du2m27B7dYfOhllM4zZSE+WtMvVclrGVkTQ3FLXAL2BLHk07TR3twwbmFv8"
        + "DzkGMxZMMeYtoP543thTovrdc9L5IxYPBFdhKe0MWfFTGIUpd4phX2gg+JUoROUcN5ZEnq69U1mM"
        + "ZgITbw==";
    static final String OTHER_CERT_B64 = ""
        + "MIIC5zCCAc+gAwIBAgIIVqfcqY3YrccwDQYJKoZIhvcNAQELBQAwIjEQMA4GA1UEChMHRXhhbXBs"
        + "ZTEOMAwGA1UEAxMFT3RoZXIwHhcNMjYxMjIyMDM0ODM2WhcNMzYxMjE5MDM0ODM2WjAiMRAwDgYD"
        + "VQQKEwdFeGFtcGxlMQ4wDAYDVQQDEwVPdGhlcjCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoC"
        + "ggEBALgfPvOPdHeOTvBkixVYPrgQ651VccxhMx5wMaKInHavFPg3RGGp+Evc2DdbfMCmIBzPerJw"
        + "vWhhRaF1ZJakqLo0o4oEp8XWSfVbHESpQfcZd2Ix8/cyOFixfeQgNDTXwblDrxstn9ZR4SB2QVsV"
        + "6EMhr06cwBhhtz/wL4Za8DuYKnTlUEOw/JCDqmONj2RLIK0IldzkmVeQUA+mb2gNxIspHBxzkLPS"
        + "ayilsHt+7hn/I8MkWkYoCDgC5P4QuBY5sWIO5qbnxxrVOKYTbW4McRlhX2O4u+lpVIZ2AWqrlz+q"
        + "8t7/dM8IcARNd7cgHXpaha1Yw6mg9KbZb8VQRsw7lRMCAwEAAaMhMB8wHQYDVR0OBBYEFF6OObgi"
        + "YWhej7F2pXhlXrQE3fKGMA0GCSqGSIb3DQEBCwUAA4IBAQBJuuZoLPPrcTdKbZfqfd7ZSPUgKbsY"
        + "p1km3wfNCbyIHL22SAoJICr2fwQNsho6bhMdnLrgoNeEXvF+vEKMSFqbmVewKvD5aS5yGf1hDQ4Q"
        + "jHoGy4euSTdw0yTem1aJF6glAC/1DF2RVpSWGTAHNI7OJdE1juzZt9PGYy8tw0Kh/8n8TqyR+iEa"
        + "MUxt74mqhPA2J2/p1ifBDkfIdwpE9cEucVkC8+7/CYq5bFBTAvHD+sKCZ12Y2fSXRBN76erXosYW"
        + "cfR1mGkFdHCGk7ABdE3rLSNzAGEAoEGaWlsKpNxYZc/FtBHTWKd0Xp01bxBgLs+SLj46TKBDeAmH"
        + "m5A/QnVX";

    static X509Certificate parse(String b64) throws Exception {
        byte[] der = Base64.getDecoder().decode(b64);
        CertificateFactory factory = CertificateFactory.getInstance("X.509");
        return (X509Certificate) factory.generateCertificate(new ByteArrayInputStream(der));
    }

    public static void main(String[] args) throws Exception {
        byte[] der = Base64.getDecoder().decode(CERT_B64);
        X509Certificate cert = parse(CERT_B64);
        X509Certificate other = parse(OTHER_CERT_B64);
        System.out.println("cert type=" + cert.getType()
            + " encodedLen=" + cert.getEncoded().length
            + " encodedEq=" + Arrays.equals(cert.getEncoded(), der)
            + " sigAlg=" + cert.getSigAlgName());
        Certificate asCert = cert;
        System.out.println("asCert type=" + asCert.getType()
            + " encodedLen=" + asCert.getEncoded().length);

        PublicKey publicKey = cert.getPublicKey();
        System.out.println("publicKey alg=" + publicKey.getAlgorithm()
            + " format=" + publicKey.getFormat() + " encodedLen=" + publicKey.getEncoded().length);
        RSAPublicKey rsa = (RSAPublicKey) publicKey;
        System.out.println("rsa alg=" + rsa.getAlgorithm() + " format=" + rsa.getFormat()
            + " encodedLen=" + rsa.getEncoded().length
            + " encodedEq=" + Arrays.equals(rsa.getEncoded(), publicKey.getEncoded())
            + " modulusLarge=" + (rsa.getModulus().bitLength() > 2000)
            + " exponent=" + rsa.getPublicExponent());
        RSAKey rsaKey = rsa;
        System.out.println("rsaKey modulusLarge=" + (rsaKey.getModulus().bitLength() > 2000)
            + " modulusEq=" + rsaKey.getModulus().equals(rsa.getModulus()));

        try {
            cert.verify(publicKey);
            System.out.println("verify self=ok");
        } catch (Exception e) {
            System.out.println("verify self ex=" + e.getClass().getSimpleName());
        }
        try {
            cert.verify(other.getPublicKey());
            System.out.println("verify other=ok");
        } catch (Exception e) {
            System.out.println("verify other ex=" + e.getClass().getSimpleName());
        }
        try {
            asCert.verify(publicKey);
            System.out.println("verify asCert=ok");
        } catch (Exception e) {
            System.out.println("verify asCert ex=" + e.getClass().getSimpleName());
        }

        X500Principal principal = new X500Principal("CN=Test, O=Example");
        System.out.println("principal nameHasCn=" + principal.getName().contains("CN=Test")
            + " nameHasOrg=" + principal.getName().contains("O=Example")
            + " encodedAttempted=" + (principal.getEncoded() == null || principal.getEncoded().length > 0));
        Principal asPrincipal = principal;
        System.out.println("asPrincipal nameHasCn=" + asPrincipal.getName().contains("CN=Test"));
        X500Principal subject = cert.getSubjectX500Principal();
        System.out.println("subject nonNull=" + (subject != null)
            + " nameNonNull=" + (subject.getName() != null));
        System.out.println("done");
    }
}
