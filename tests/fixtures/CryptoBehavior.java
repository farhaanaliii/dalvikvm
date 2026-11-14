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

        byte[] raw = "hello crypto".getBytes("UTF-8");
        String enc = Base64.getEncoder().encodeToString(raw);
        System.out.println("b64: " + enc);
        System.out.println("b64-back: " + new String(Base64.getDecoder().decode(enc), "UTF-8"));
        System.out.println("b64-bytes-eq: " + Arrays.equals(Base64.getDecoder().decode("aGVsbG8="), "hello".getBytes("UTF-8")));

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
        System.out.println("done");
    }
}
