import java.security.*;
import java.util.*;
import javax.crypto.*;
import javax.crypto.spec.*;

public class CryptoBehavior {
    static String hex(byte[] bs) {
        StringBuilder sb = new StringBuilder();
        for (byte b : bs) sb.append(String.format("%02x", b & 0xff));
        return sb.toString();
    }

    public static void main(String[] args) throws Exception {
        MessageDigest sha = MessageDigest.getInstance("SHA-256");
        System.out.println("sha256-abc: " + hex(sha.digest("abc".getBytes("UTF-8"))));
        MessageDigest sha2 = MessageDigest.getInstance("SHA-256");
        sha2.update("ab".getBytes("UTF-8"));
        sha2.update("c".getBytes("UTF-8"));
        System.out.println("sha256-chunks: " + hex(sha2.digest()));
        System.out.println("sha256-empty: " + hex(MessageDigest.getInstance("SHA-256").digest()));
        MessageDigest md5 = MessageDigest.getInstance("MD5");
        System.out.println("md5-abc: " + hex(md5.digest("abc".getBytes("UTF-8"))));
        MessageDigest sha1 = MessageDigest.getInstance("SHA-1");
        System.out.println("sha1-abc: " + hex(sha1.digest("abc".getBytes("UTF-8"))));
        System.out.println("digest-meta: " + sha.getAlgorithm() + "/" + sha.getDigestLength() + " " + md5.getAlgorithm() + "/" + md5.getDigestLength() + " " + sha1.getAlgorithm() + "/" + sha1.getDigestLength());
        byte[] dg1 = MessageDigest.getInstance("SHA-256").digest("abc".getBytes("UTF-8"));
        byte[] dg2 = MessageDigest.getInstance("SHA-256").digest("abc".getBytes("UTF-8"));
        byte[] dg3 = MessageDigest.getInstance("SHA-256").digest("abd".getBytes("UTF-8"));
        System.out.println("md-isequal: " + MessageDigest.isEqual(dg1, dg2) + " " + MessageDigest.isEqual(dg1, dg3) + " " + MessageDigest.isEqual(dg1, new byte[16]));

        byte[] raw = "hello crypto".getBytes("UTF-8");
        String enc = Base64.getEncoder().encodeToString(raw);
        System.out.println("b64: " + enc);
        System.out.println("b64-back: " + new String(Base64.getDecoder().decode(enc), "UTF-8"));
        System.out.println("b64-bytes-eq: " + Arrays.equals(Base64.getDecoder().decode("aGVsbG8="), "hello".getBytes("UTF-8")));
        byte[] bin = new byte[]{(byte) 0xfb, (byte) 0xff, 0x00, 0x01};
        System.out.println("b64url: " + Base64.getUrlEncoder().encodeToString(bin));
        System.out.println("b64url-back: " + Arrays.toString(Base64.getUrlDecoder().decode("-_8AAQ==")));
        System.out.println("b64url-nopad-eq: " + Arrays.equals(Base64.getUrlDecoder().decode("-_8AAQ"), bin));
        System.out.println("b64url-nopad: " + Base64.getUrlEncoder().withoutPadding().encodeToString(bin));
        System.out.println("b64-nopad: " + Base64.getEncoder().withoutPadding().encodeToString("hi".getBytes("UTF-8")));

        Mac mac = Mac.getInstance("HmacSHA256");
        mac.init(new SecretKeySpec("Jefe".getBytes("UTF-8"), "HmacSHA256"));
        System.out.println("hmac: " + hex(mac.doFinal("what do ya want for nothing?".getBytes("UTF-8"))));
        System.out.println("hmac-len: " + mac.getMacLength() + " algo=" + mac.getAlgorithm());

        byte[] key = new byte[16];
        byte[] iv = new byte[16];
        for (int i = 0; i < 16; i++) { key[i] = (byte) i; iv[i] = (byte) (16 - i); }
        Cipher c = Cipher.getInstance("AES/CBC/PKCS5Padding");
        c.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(key, "AES"), new IvParameterSpec(iv));
        byte[] ct = c.doFinal("Secret Dalvik Payload".getBytes("UTF-8"));
        System.out.println("aes-ct: " + hex(ct));
        System.out.println("aes-blocksize: " + c.getBlockSize());
        Cipher c2 = Cipher.getInstance("AES/CBC/PKCS5Padding");
        c2.init(Cipher.DECRYPT_MODE, new SecretKeySpec(key, "AES"), new IvParameterSpec(iv));
        System.out.println("aes-roundtrip: " + new String(c2.doFinal(ct), "UTF-8"));
        Cipher ecb = Cipher.getInstance("AES/ECB/PKCS5Padding");
        ecb.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(key, "AES"));
        System.out.println("aes-ecb: " + hex(ecb.doFinal("0123456789abcdef".getBytes("UTF-8"))));

        SecureRandom sr = SecureRandom.getInstance("SHA1PRNG");
        sr.setSeed(42L);
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < 4; i++) sb.append(sr.nextInt()).append(",");
        System.out.println("sr-ints: " + sb);
        byte[] srb = new byte[8];
        sr.nextBytes(srb);
        System.out.println("sr-bytes: " + hex(srb));
        SecureRandom sr2 = SecureRandom.getInstance("SHA1PRNG");
        sr2.setSeed(12345L);
        byte[] sr2b = new byte[8];
        sr2.nextBytes(sr2b);
        System.out.println("sr-12345: " + hex(sr2b));
        SecureRandom sr3 = SecureRandom.getInstance("SHA1PRNG");
        sr3.setSeed(7L);
        System.out.println("sr-mixed: " + sr3.nextLong() + " " + sr3.nextBoolean() + " " + sr3.nextDouble());
        SecureRandom sr4 = SecureRandom.getInstance("SHA1PRNG");
        sr4.setSeed(99L);
        System.out.println("sr-bounded: " + sr4.nextInt(100) + "," + sr4.nextInt(100) + "," + sr4.nextInt(7) + "," + sr4.nextInt(1000));
        SecureRandom srd = new SecureRandom();
        byte[] db = new byte[16];
        srd.nextBytes(db);
        System.out.println("sr-default-len: " + db.length + " algo=" + sr.getAlgorithm());
        System.out.println("done");
    }
}
