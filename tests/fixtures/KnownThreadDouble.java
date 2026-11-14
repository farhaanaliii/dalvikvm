public class KnownThreadDouble {
    static int counter;

    static synchronized void bump() {
        for (int i = 0; i < 1000; i++) counter++;
    }

    public static void main(String[] args) throws Exception {
        Runnable r = () -> bump();
        Thread a = new Thread(r);
        Thread b = new Thread(r);
        a.start();
        b.start();
        a.join();
        b.join();
        System.out.println("count: " + counter);
    }
}
