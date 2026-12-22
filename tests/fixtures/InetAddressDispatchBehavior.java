import java.net.Inet4Address;
import java.net.Inet6Address;
import java.net.InetAddress;
import java.util.Arrays;

public class InetAddressDispatchBehavior {
    static String flags4(Inet4Address a) {
        return a.isAnyLocalAddress() + "," + a.isLoopbackAddress() + "," + a.isLinkLocalAddress()
            + "," + a.isSiteLocalAddress() + "," + a.isMulticastAddress() + "," + a.isMCNodeLocal()
            + "," + a.isMCLinkLocal() + "," + a.isMCSiteLocal() + "," + a.isMCOrgLocal()
            + "," + a.isMCGlobal();
    }

    static String flags6(Inet6Address a) {
        return a.isAnyLocalAddress() + "," + a.isLoopbackAddress() + "," + a.isLinkLocalAddress()
            + "," + a.isSiteLocalAddress() + "," + a.isMulticastAddress() + "," + a.isMCNodeLocal()
            + "," + a.isMCLinkLocal() + "," + a.isMCSiteLocal() + "," + a.isMCOrgLocal()
            + "," + a.isMCGlobal();
    }

    static Inet4Address v4(int a, int b, int c, int d) throws Exception {
        return (Inet4Address) Inet4Address.getByAddress(
            new byte[] {(byte) a, (byte) b, (byte) c, (byte) d});
    }

    static Inet6Address v6(String literal) throws Exception {
        return (Inet6Address) Inet6Address.getByName(literal);
    }

    public static void main(String[] args) throws Exception {
        Inet4Address named = (Inet4Address) Inet4Address.getByAddress("myhost",
            new byte[] {1, 2, 3, 4});
        System.out.println("named host=" + named.getHostName() + " addr=" + named.getHostAddress()
            + " bytes=" + Arrays.toString(named.getAddress()) + " string=" + named.toString()
            + " hash=" + named.hashCode() + " class=" + named.getClass().getSimpleName());
        Inet4Address same = v4(1, 2, 3, 4);
        Inet4Address other = v4(1, 2, 3, 5);
        System.out.println("equals same=" + named.equals(same) + " other=" + named.equals(other)
            + " null=" + named.equals(null) + " text=" + named.equals("1.2.3.4")
            + " hashEq=" + (named.hashCode() == same.hashCode()) + " unnamed=" + same.toString());

        InetAddress byName4 = Inet4Address.getByName("192.168.1.10");
        Inet4Address cast4 = (Inet4Address) byName4;
        System.out.println("byName4=" + cast4.getHostAddress() + " host=" + cast4.getHostName()
            + " canonicalNonNull=" + (cast4.getCanonicalHostName() != null)
            + " class=" + cast4.getClass().getSimpleName());
        InetAddress[] all4 = Inet4Address.getAllByName("10.0.0.7");
        System.out.println("all4 len=" + all4.length + " first="
            + ((Inet4Address) all4[0]).getHostAddress());
        InetAddress loop4 = Inet4Address.getLoopbackAddress();
        System.out.println("loop4=" + ((Inet4Address) loop4).getHostAddress()
            + " isLoop=" + ((Inet4Address) loop4).isLoopbackAddress());

        Inet6Address loop6 = v6("::1");
        System.out.println("loop6 addr=" + loop6.getHostAddress() + " hostNonNull=" + (loop6.getHostName() != null)
            + " canonicalNonNull=" + (loop6.getCanonicalHostName() != null)
            + " bytesLen=" + loop6.getAddress().length + " last=" + loop6.getAddress()[15]
            + " class=" + loop6.getClass().getSimpleName() + " stringNonNull=" + (loop6.toString() != null));
        Inet6Address named6 = (Inet6Address) Inet6Address.getByAddress("v6host",
            new byte[] {0x20, 0x01, 0x0d, (byte) 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1});
        System.out.println("named6 host=" + named6.getHostName() + " addr=" + named6.getHostAddress()
            + " string=" + named6.toString() + " hashNonZero=" + (named6.hashCode() != 0));
        Inet6Address same6 = v6("2001:db8::1");
        System.out.println("equals6 same=" + named6.equals(same6) + " loop=" + named6.equals(loop6)
            + " hashEq=" + (named6.hashCode() == same6.hashCode()));
        InetAddress[] all6 = Inet6Address.getAllByName("::1");
        System.out.println("all6 len=" + all6.length + " first="
            + ((Inet6Address) all6[0]).getHostAddress());
        InetAddress loopVia6 = Inet6Address.getLoopbackAddress();
        System.out.println("loopVia6=" + loopVia6.getHostAddress()
            + " class=" + loopVia6.getClass().getSimpleName());

        System.out.println("flags any=" + flags4(v4(0, 0, 0, 0)));
        System.out.println("flags loop=" + flags4(v4(127, 0, 0, 1)));
        System.out.println("flags link=" + flags4(v4(169, 254, 1, 1)));
        System.out.println("flags site=" + flags4(v4(192, 168, 1, 1)));
        System.out.println("flags mcLink=" + flags4(v4(224, 0, 0, 1)));
        System.out.println("flags mcSite=" + flags4(v4(239, 255, 0, 1)));
        System.out.println("flags mcOrg=" + flags4(v4(239, 192, 0, 1)));
        System.out.println("flags mcGlobal=" + flags4(v4(233, 0, 0, 1)));
        System.out.println("flags plain=" + flags4(v4(8, 8, 8, 8)));
        System.out.println("flags6 any=" + flags6(v6("::")));
        System.out.println("flags6 loop=" + flags6(v6("::1")));
        System.out.println("flags6 link=" + flags6(v6("fe80::1")));
        System.out.println("flags6 site=" + flags6(v6("fec0::1")));
        System.out.println("flags6 mcNode=" + flags6(v6("ff01::1")));
        System.out.println("flags6 mcLink=" + flags6(v6("ff02::1")));
        System.out.println("flags6 mcSite=" + flags6(v6("ff05::1")));
        System.out.println("flags6 mcOrg=" + flags6(v6("ff08::1")));
        System.out.println("flags6 mcGlobal=" + flags6(v6("ff0e::1")));
        System.out.println("flags6 plain=" + flags6(v6("2001:db8::1")));

        try {
            InetAddress local4 = Inet4Address.getLocalHost();
            System.out.println("localHost4 attempted=" + (local4 != null));
        } catch (Exception e) {
            System.out.println("localHost4 attempted=" + (e.getClass() != null));
        }
        try {
            InetAddress local6 = Inet6Address.getLocalHost();
            System.out.println("localHost6 attempted=" + (local6 != null));
        } catch (Exception e) {
            System.out.println("localHost6 attempted=" + (e.getClass() != null));
        }
        System.out.println("done");
    }
}
