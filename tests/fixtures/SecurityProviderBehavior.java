import java.security.*;

public class SecurityProviderBehavior {
    public static void main(String[] args) {
        Provider[] providers = Security.getProviders();
        System.out.println("providers nonempty=" + (providers.length > 0));
        Provider sun = Security.getProvider("SUN");
        System.out.println("sun present=" + (sun != null) + " name=" + sun.getName());
        System.out.println("missing=" + Security.getProvider("NoSuchProviderXYZ"));
        Object old = sun.setProperty("test.key", "test.value");
        System.out.println("setProperty old=" + old + " get=" + sun.getProperty("test.key"));
        System.out.println("version positive=" + (sun.getVersion() > 0));
    }
}
