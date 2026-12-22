import java.io.IOException;
import java.net.HttpURLConnection;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.URI;
import java.net.URL;
import java.net.URLConnection;

public class NetFieldGetterBehavior {
    static class MyConnection extends URLConnection {
        MyConnection(URL url) {
            super(url);
        }

        public void connect() throws IOException {
        }
    }

    public static void main(String[] args) throws Exception {
        URL url = new URL("http://example.com:8080/a/b?x=1#frag");
        System.out.println("protocol=" + url.getProtocol());
        System.out.println("host=" + url.getHost());
        System.out.println("path=" + url.getPath());
        System.out.println("query=" + url.getQuery());
        System.out.println("ref=" + url.getRef());
        System.out.println("url=" + url.toString());
        System.out.println("external=" + url.toExternalForm());
        URI uri = new URI("http://example.com/a?x=1");
        System.out.println("uri=" + uri.toString());
        InetSocketAddress addr = new InetSocketAddress("example.com", 1234);
        System.out.println("addrPort=" + addr.getPort());
        System.out.println("addrAddressNull=" + (addr.getAddress() == null));
        MyConnection mine = new MyConnection(url);
        System.out.println("mineDoOutput=" + mine.getDoOutput());
        mine.setDoOutput(true);
        mine.setConnectTimeout(111);
        mine.setReadTimeout(222);
        System.out.println("mineDoOutput2=" + mine.getDoOutput());
        System.out.println("mineConnectTimeout=" + mine.getConnectTimeout());
        System.out.println("mineReadTimeout=" + mine.getReadTimeout());
        HttpURLConnection http = (HttpURLConnection) url.openConnection();
        System.out.println("method=" + http.getRequestMethod());
        System.out.println("errorStreamNull=" + (http.getErrorStream() == null));
        System.out.println("httpDoOutput=" + http.getDoOutput());
        ServerSocket server = new ServerSocket();
        System.out.println("serverBound=" + server.isBound());
        server.close();
        Socket socket = new Socket();
        System.out.println("socketBound=" + socket.isBound());
        socket.close();
    }
}
