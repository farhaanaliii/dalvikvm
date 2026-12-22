import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;

public class UrlConnectionDispatchBehavior {
    static HttpURLConnection open() throws Exception {
        return (HttpURLConnection) new URL("http://127.0.0.1:1/path?q=1").openConnection();
    }

    public static void main(String[] args) throws Exception {
        HttpURLConnection conn = open();
        System.out.println("url=" + conn.getURL() + " method=" + conn.getRequestMethod()
            + " doInput=" + conn.getDoInput() + " doOutput=" + conn.getDoOutput()
            + " connectTimeout=" + conn.getConnectTimeout() + " readTimeout=" + conn.getReadTimeout()
            + " errorStream=" + conn.getErrorStream()
            + " instanceFollow=" + conn.getInstanceFollowRedirects()
            + " follow=" + HttpURLConnection.getFollowRedirects());

        conn.setConnectTimeout(1234);
        conn.setReadTimeout(5678);
        System.out.println("timeouts=" + conn.getConnectTimeout() + "," + conn.getReadTimeout());
        try {
            conn.setConnectTimeout(-1);
            System.out.println("negativeTimeout accepted");
        } catch (IllegalArgumentException e) {
            System.out.println("negativeTimeout ex=" + e.getClass().getSimpleName());
        }
        try {
            conn.setReadTimeout(-2);
            System.out.println("negativeReadTimeout accepted");
        } catch (IllegalArgumentException e) {
            System.out.println("negativeReadTimeout ex=" + e.getClass().getSimpleName());
        }

        conn.setRequestMethod("PUT");
        System.out.println("methodPut=" + conn.getRequestMethod());
        try {
            conn.setRequestMethod("BOGUS");
            System.out.println("bogusMethod accepted");
        } catch (Exception e) {
            System.out.println("bogusMethod ex=" + e.getClass().getSimpleName()
                + " method=" + conn.getRequestMethod());
        }
        conn.setRequestMethod("GET");

        conn.setRequestProperty("X-Test", "one");
        conn.addRequestProperty("X-Other", "two");
        System.out.println("props=" + conn.getRequestProperty("X-Test") + ","
            + conn.getRequestProperty("x-other") + "," + conn.getRequestProperty("X-Missing"));
        conn.setRequestProperty("X-Test", "replaced");
        System.out.println("propReplaced=" + conn.getRequestProperty("X-Test"));

        conn.setDoInput(false);
        System.out.println("doInputFalse=" + conn.getDoInput());
        try {
            conn.getInputStream();
            System.out.println("inputStream accepted");
        } catch (Exception e) {
            System.out.println("inputStream ex=" + e.getClass().getSimpleName());
        }
        conn.setDoInput(true);
        System.out.println("doInputTrue=" + conn.getDoInput());

        try {
            conn.getOutputStream();
            System.out.println("outputStream accepted");
        } catch (Exception e) {
            System.out.println("outputStream ex=" + e.getClass().getSimpleName());
        }
        HttpURLConnection outConn = open();
        outConn.setDoOutput(true);
        OutputStream out = outConn.getOutputStream();
        System.out.println("doOutputTrue=" + outConn.getDoOutput() + " outNonNull=" + (out != null)
            + " methodAfterOut=" + outConn.getRequestMethod());
        HttpURLConnection toggle = open();
        toggle.setDoOutput(true);
        toggle.setDoOutput(false);
        System.out.println("doOutputFalse=" + toggle.getDoOutput());

        conn.setInstanceFollowRedirects(false);
        System.out.println("instanceFollowFalse=" + conn.getInstanceFollowRedirects());
        conn.setInstanceFollowRedirects(true);
        System.out.println("instanceFollowTrue=" + conn.getInstanceFollowRedirects());
        HttpURLConnection.setFollowRedirects(false);
        System.out.println("followFalse=" + HttpURLConnection.getFollowRedirects()
            + " newInstanceFollow=" + open().getInstanceFollowRedirects());
        HttpURLConnection.setFollowRedirects(true);
        System.out.println("followTrue=" + HttpURLConnection.getFollowRedirects());

        HttpURLConnection chunked = open();
        chunked.setChunkedStreamingMode(1024);
        System.out.println("chunked set=true");
        try {
            chunked.setFixedLengthStreamingMode(10);
            System.out.println("fixedAfterChunked accepted");
        } catch (IllegalStateException e) {
            System.out.println("fixedAfterChunked ex=" + e.getClass().getSimpleName());
        }
        HttpURLConnection fixed = open();
        fixed.setFixedLengthStreamingMode(10);
        System.out.println("fixed set=true");
        try {
            fixed.setChunkedStreamingMode(0);
            System.out.println("chunkedAfterFixed accepted");
        } catch (IllegalStateException e) {
            System.out.println("chunkedAfterFixed ex=" + e.getClass().getSimpleName());
        }
        HttpURLConnection fixedLong = open();
        fixedLong.setFixedLengthStreamingMode(12345678901L);
        System.out.println("fixedLong set=true");
        try {
            open().setFixedLengthStreamingMode(-1);
            System.out.println("fixedNegative accepted");
        } catch (IllegalArgumentException e) {
            System.out.println("fixedNegative ex=" + e.getClass().getSimpleName());
        }

        conn.disconnect();
        System.out.println("disconnected errorStream=" + conn.getErrorStream()
            + " url=" + conn.getURL());
        System.out.println("done");
    }
}
