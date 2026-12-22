import java.lang.ref.WeakReference;

public class LangFieldGetterBehavior {
    static class MyThread extends Thread {
        public void run() {
        }
    }

    public static void main(String[] args) throws Exception {
        System.out.println("package=" + String.class.getPackage().getName());
        Object referent = new Object();
        WeakReference<Object> ref = new WeakReference<Object>(referent);
        System.out.println("enqueued=" + ref.isEnqueued());
        System.out.println("referentSame=" + (ref.get() == referent));
        MyThread thread = new MyThread();
        System.out.println("daemonBefore=" + thread.isDaemon());
        thread.setDaemon(true);
        System.out.println("daemonAfter=" + thread.isDaemon());
        System.out.println("aliveBefore=" + thread.isAlive());
        thread.start();
        thread.join();
        System.out.println("aliveAfterJoin=" + thread.isAlive());
        System.out.println("mainDaemon=" + Thread.currentThread().isDaemon());
        System.out.println("mainAlive=" + Thread.currentThread().isAlive());
    }
}
