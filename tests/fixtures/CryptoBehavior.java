import java.security.*;
import java.security.spec.*;
import java.util.*;
import javax.crypto.*;
import javax.crypto.spec.*;

public class CryptoBehavior {
    interface R { void run() throws Exception; }

    static String hex(byte[] bs) {
        StringBuilder sb = new StringBuilder();
        for (byte b : bs) sb.append(String.format("%02x", b & 0xff));
        return sb.toString();
    }

    // Exception class only: several crypto error messages differ from
    // the JDK while the type and throw site match.
    static void err(String label, R body) {
        try {
            body.run();
            System.out.println(label + ": no-exception");
        } catch (Throwable e) {
            System.out.println(label + ": " + e.getClass().getName());
        }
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

        // HexFormat, digest and Mac edges. Random key material below
        // is only ever printed as lengths, formats and round-trip
        // booleans, never as bytes.
        System.out.println("hexfmt: " + HexFormat.of().formatHex(new byte[]{0x00, 0x0f, (byte) 0xff, 0x7f}));
        System.out.println("hexupper: " + HexFormat.of().withUpperCase().formatHex(new byte[]{(byte) 0xab, (byte) 0xcd}));
        System.out.println("hexlower: " + HexFormat.of().withUpperCase().withLowerCase().formatHex(new byte[]{(byte) 0xab}));
        System.out.println("hexparse: " + Arrays.toString(HexFormat.of().parseHex("00ff7f")));
        System.out.println("hexrange: " + HexFormat.of().formatHex(new byte[]{1, 2, 3}, 1, 3));
        err("hex-bad", () -> HexFormat.of().parseHex("zz"));
        err("hex-odd", () -> HexFormat.of().parseHex("abc"));
        err("b64-badchar", () -> Base64.getDecoder().decode("aGVs!G8="));
        err("b64-badlen", () -> Base64.getDecoder().decode("a"));
        System.out.println("b64mime: " + Base64.getMimeEncoder().encodeToString(new byte[60]).replace("\r", "R").replace("\n", "N"));
        System.out.println("sha512-len: " + MessageDigest.getInstance("SHA-512").digest("abc".getBytes("UTF-8")).length);
        MessageDigest stream = MessageDigest.getInstance("SHA-256");
        stream.update("ab".getBytes("UTF-8"));
        stream.update((byte) 'c');
        System.out.println("sha256-stream: " + hex(stream.digest()));
        System.out.println("sha256-after-digest: " + hex(stream.digest()));
        err("digest-badalg", () -> MessageDigest.getInstance("SHA-999"));
        Mac mac1 = Mac.getInstance("HmacSHA1");
        mac1.init(new SecretKeySpec(new byte[20], "HmacSHA1"));
        System.out.println("hmacsha1-len: " + mac1.doFinal("data".getBytes("UTF-8")).length);
        err("mac-badalg", () -> Mac.getInstance("HmacNope"));

        byte[] pt = HexFormat.of().parseHex("00112233445566778899aabbccddeeff");
        Cipher ecbNoPad = Cipher.getInstance("AES/ECB/NoPadding");
        ecbNoPad.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(key, "AES"));
        byte[] ecbCt = ecbNoPad.doFinal(pt);
        System.out.println("aes-ecb-nopad: " + hex(ecbCt));
        Cipher ecbNoPadDec = Cipher.getInstance("AES/ECB/NoPadding");
        ecbNoPadDec.init(Cipher.DECRYPT_MODE, new SecretKeySpec(key, "AES"));
        System.out.println("aes-ecb-nopad-dec: " + hex(ecbNoPadDec.doFinal(ecbCt)));
        Cipher ecbPad = Cipher.getInstance("AES/ECB/PKCS5Padding");
        ecbPad.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(key, "AES"));
        System.out.println("aes-ecb-pad-len: " + ecbPad.doFinal(new byte[16]).length);
        err("aes-badpad", () -> {
            Cipher bad = Cipher.getInstance("AES/ECB/PKCS5Padding");
            bad.init(Cipher.DECRYPT_MODE, new SecretKeySpec(key, "AES"));
            bad.doFinal(new byte[16]);
        });
        err("aes-badkeylen", () -> {
            Cipher bad = Cipher.getInstance("AES/ECB/NoPadding");
            bad.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(new byte[10], "AES"));
        });
        err("aes-badtransform", () -> Cipher.getInstance("AES/XXX/NoPadding"));
        err("aes-nopad-odd", () -> {
            Cipher bad = Cipher.getInstance("AES/ECB/NoPadding");
            bad.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(key, "AES"));
            bad.doFinal(new byte[10]);
        });
        Cipher upd = Cipher.getInstance("AES/ECB/PKCS5Padding");
        upd.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(key, "AES"));
        byte[] part = upd.update("hello ".getBytes("UTF-8"));
        byte[] rest = upd.doFinal("world".getBytes("UTF-8"));
        System.out.println("aes-update-len: " + (part == null ? 0 : part.length) + "/" + rest.length);
        for (int size : new int[]{128, 192, 256}) {
            KeyGenerator kg = KeyGenerator.getInstance("AES");
            kg.init(size);
            System.out.println("aes-keygen-" + size + ": " + kg.generateKey().getEncoded().length);
        }
        err("aes-keygen-badsize", () -> KeyGenerator.getInstance("AES").init(999));

        KeyPairGenerator kpg = KeyPairGenerator.getInstance("RSA");
        kpg.initialize(1024);
        KeyPair kp = kpg.generateKeyPair();
        System.out.println("rsa-formats: " + kp.getPublic().getFormat() + "/" + kp.getPublic().getAlgorithm() + " " + kp.getPrivate().getFormat());
        Cipher rsa = Cipher.getInstance("RSA/ECB/PKCS1Padding");
        rsa.init(Cipher.ENCRYPT_MODE, kp.getPublic());
        byte[] rsaCt = rsa.doFinal("secret".getBytes("UTF-8"));
        System.out.println("rsa-ct-len: " + rsaCt.length);
        Cipher rsaDec = Cipher.getInstance("RSA/ECB/PKCS1Padding");
        rsaDec.init(Cipher.DECRYPT_MODE, kp.getPrivate());
        System.out.println("rsa-roundtrip: " + new String(rsaDec.doFinal(rsaCt), "UTF-8"));
        err("rsa-too-long", () -> {
            Cipher bad = Cipher.getInstance("RSA/ECB/PKCS1Padding");
            bad.init(Cipher.ENCRYPT_MODE, kp.getPublic());
            bad.doFinal(new byte[200]);
        });
        err("rsa-badpad", () -> {
            Cipher bad = Cipher.getInstance("RSA/ECB/PKCS1Padding");
            bad.init(Cipher.DECRYPT_MODE, kp.getPrivate());
            bad.doFinal(new byte[128]);
        });
        KeyFactory kf = KeyFactory.getInstance("RSA");
        PublicKey pub2 = kf.generatePublic(new X509EncodedKeySpec(kp.getPublic().getEncoded()));
        System.out.println("x509-roundtrip: " + Arrays.equals(pub2.getEncoded(), kp.getPublic().getEncoded()));
        PrivateKey priv2 = kf.generatePrivate(new PKCS8EncodedKeySpec(kp.getPrivate().getEncoded()));
        System.out.println("pkcs8-roundtrip: " + Arrays.equals(priv2.getEncoded(), kp.getPrivate().getEncoded()));
        err("x509-bad", () -> kf.generatePublic(new X509EncodedKeySpec(new byte[]{1, 2, 3})));
        err("pkcs8-bad", () -> kf.generatePrivate(new PKCS8EncodedKeySpec(new byte[]{1, 2, 3})));
        err("kpg-badalg", () -> KeyPairGenerator.getInstance("Nope"));
        err("kpg-badsize", () -> KeyPairGenerator.getInstance("RSA").initialize(100));
        Signature sig = Signature.getInstance("SHA256withRSA");
        sig.initSign(kp.getPrivate());
        sig.update("data".getBytes("UTF-8"));
        byte[] signature = sig.sign();
        System.out.println("sig-len: " + signature.length);
        Signature ver = Signature.getInstance("SHA256withRSA");
        ver.initVerify(kp.getPublic());
        ver.update("data".getBytes("UTF-8"));
        System.out.println("sig-verify: " + ver.verify(signature));
        Signature ver2 = Signature.getInstance("SHA256withRSA");
        ver2.initVerify(kp.getPublic());
        ver2.update("other".getBytes("UTF-8"));
        System.out.println("sig-verify-bad: " + ver2.verify(signature));
        java.util.zip.CRC32 crc = new java.util.zip.CRC32();
        crc.update("abc".getBytes("UTF-8"));
        System.out.println("crc32: " + crc.getValue());
        java.util.zip.Adler32 adler = new java.util.zip.Adler32();
        adler.update("abc".getBytes("UTF-8"));
        System.out.println("adler32: " + adler.getValue());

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
