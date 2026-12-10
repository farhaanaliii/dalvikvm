import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.locks.LockSupport;

public class ThreadCoordinationBehavior {
    static final List<Integer> queue = new ArrayList<>();
    static volatile boolean done;

    public static void main(String[] args) throws Exception {
        Thread.sleep(20);
        System.out.println("sleep ok");
        Object lock = new Object();
        synchronized (lock) {
            lock.wait(20);
        }
        System.out.println("wait ok");
        LockSupport.parkNanos(20000000L);
        System.out.println("park ok");
        CountDownLatch latch = new CountDownLatch(1);
        System.out.println("latch timeout " + latch.await(20, TimeUnit.MILLISECONDS));
        latch.countDown();
        latch.await();
        System.out.println("latch ok");

        Thread worker = new Thread(() -> {
            for (int i = 0; i < 50; i++) {
                synchronized (queue) {
                    while (queue.size() >= 5) {
                        try {
                            queue.wait(10);
                        } catch (InterruptedException e) {
                        }
                    }
                    queue.add(i);
                    queue.notifyAll();
                }
            }
            done = true;
            synchronized (queue) {
                queue.notifyAll();
            }
        });
        worker.start();
        int sum = 0;
        int count = 0;
        while (count < 50) {
            synchronized (queue) {
                while (queue.isEmpty()) {
                    queue.wait(10);
                }
                sum += queue.remove(0);
                count++;
                queue.notifyAll();
            }
        }
        worker.join();
        System.out.println("count=" + count + " sum=" + sum + " done=" + done + " alive=" + worker.isAlive());
    }
}
