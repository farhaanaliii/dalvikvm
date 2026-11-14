import java.util.concurrent.*;
import java.util.concurrent.atomic.*;

public class ConcurrencyBehavior {
    static class Counter {
        private int v;
        synchronized void inc() { v++; }
        synchronized int get() { return v; }
    }

    public static void main(String[] args) throws Exception {
        AtomicInteger ai = new AtomicInteger(10);
        System.out.println("ai-getAndInc: " + ai.getAndIncrement() + " now=" + ai.get());
        System.out.println("ai-incAndGet: " + ai.incrementAndGet());
        System.out.println("ai-addAndGet: " + ai.addAndGet(5));
        System.out.println("ai-cas-ok: " + ai.compareAndSet(17, 20) + " v=" + ai.get());
        System.out.println("ai-cas-fail: " + ai.compareAndSet(17, 99) + " v=" + ai.get());
        System.out.println("ai-getAndSet: " + ai.getAndSet(42) + " v=" + ai.get());

        AtomicLong al = new AtomicLong(100L);
        al.addAndGet(23L);
        System.out.println("al: " + al.get() + " dec=" + al.decrementAndGet());

        AtomicBoolean ab = new AtomicBoolean(false);
        System.out.println("ab-cas: " + ab.compareAndSet(false, true) + " v=" + ab.get());

        Counter counter = new Counter();
        counter.inc();
        counter.inc();
        counter.inc();
        System.out.println("sync-main: " + counter.get());

        Counter shared = new Counter();
        Runnable inc1000 = () -> { for (int i = 0; i < 1000; i++) shared.inc(); };
        Thread t1 = new Thread(inc1000);
        Thread t2 = new Thread(inc1000);
        t1.start();
        t2.start();
        t1.join();
        t2.join();
        System.out.println("thread-counter: " + shared.get());

        StringBuilder sb = new StringBuilder();
        Thread a1 = new Thread(() -> { synchronized (sb) { sb.append("A"); } });
        Thread a2 = new Thread(() -> { synchronized (sb) { sb.append("B"); } });
        a1.start();
        a1.join();
        a2.start();
        a2.join();
        System.out.println("append-order: " + sb);

        int[] holder = new int[1];
        Thread worker = new Thread(() -> { holder[0] = 42; });
        worker.start();
        worker.join();
        System.out.println("join-flag: " + holder[0]);
        System.out.println("thread-alive: " + worker.isAlive());

        CountDownLatch latch = new CountDownLatch(2);
        System.out.println("latch-initial: " + latch.getCount());
        Thread w1 = new Thread(() -> latch.countDown());
        Thread w2 = new Thread(() -> latch.countDown());
        w1.start();
        w2.start();
        latch.await();
        System.out.println("latch-count: " + latch.getCount());
        System.out.println("main-after-latch");

        System.out.println("cur-thread: " + Thread.currentThread().getName());
        System.out.println("done");
    }
}
