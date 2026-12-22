import java.util.Date;
import java.util.concurrent.Callable;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.FutureTask;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.locks.Condition;
import java.util.concurrent.locks.Lock;
import java.util.concurrent.locks.ReentrantLock;
import java.util.concurrent.locks.ReentrantReadWriteLock;

public class LockDispatchBehavior {
    static class MyLock extends ReentrantLock {
    }

    static class MyReadWriteLock extends ReentrantReadWriteLock {
    }

    static class MyPolicy extends ThreadPoolExecutor.CallerRunsPolicy {
    }

    static class MyTask extends FutureTask<Integer> {
        MyTask(Callable<Integer> callable) {
            super(callable);
        }
    }

    public static void main(String[] args) throws Exception {
        ReentrantLock lock = new MyLock();
        System.out.println("tryLock free=" + lock.tryLock());
        System.out.println("tryLock reentrant=" + lock.tryLock()
            + " timed=" + lock.tryLock(0L, TimeUnit.MILLISECONDS)
            + " held=" + lock.isHeldByCurrentThread() + " count=" + lock.getHoldCount());
        lock.unlock();
        lock.unlock();
        lock.unlock();
        System.out.println("after unlock held=" + lock.isHeldByCurrentThread() + " locked=" + lock.isLocked());
        lock.lockInterruptibly();
        System.out.println("lockInterruptibly held=" + lock.isHeldByCurrentThread());
        lock.unlock();
        lock.lock();
        System.out.println("lock held=" + lock.isHeldByCurrentThread());
        lock.unlock();
        String unlockError;
        try {
            lock.unlock();
            unlockError = "accepted";
        } catch (IllegalMonitorStateException e) {
            unlockError = e.getClass().getSimpleName();
        }
        System.out.println("unlock unheld=" + unlockError);

        ReentrantReadWriteLock rw = new MyReadWriteLock();
        Lock read = rw.readLock();
        Lock write = rw.writeLock();
        System.out.println("read identity=" + (read == rw.readLock())
            + " write identity=" + (write == rw.writeLock())
            + " distinct=" + (read != write));
        read.lock();
        read.unlock();
        System.out.println("read lock unlock ok");
        write.lock();
        write.unlock();
        System.out.println("write lock unlock ok");

        Condition condition = lock.newCondition();
        lock.lock();
        try {
            System.out.println("await timeout=" + condition.await(10L, TimeUnit.MILLISECONDS));
            System.out.println("awaitNanos expired=" + (condition.awaitNanos(1000000L) <= 0L));
            System.out.println("awaitUntil timeout="
                + condition.awaitUntil(new Date(System.currentTimeMillis() + 10L)));
            String nullError;
            try {
                condition.awaitUntil(null);
                nullError = "accepted";
            } catch (NullPointerException e) {
                nullError = e.getClass().getSimpleName();
            }
            System.out.println("awaitUntil null=" + nullError);
            condition.signal();
            condition.signalAll();
            System.out.println("signal no waiters ok");
            final boolean[] signalled = new boolean[1];
            Thread signaler = new Thread(() -> {
                lock.lock();
                try {
                    signalled[0] = true;
                    condition.signal();
                } finally {
                    lock.unlock();
                }
            });
            signaler.start();
            condition.await();
            signaler.join();
            System.out.println("await signalled=" + signalled[0]);
            final boolean[] signalledAll = new boolean[1];
            Thread signalerAll = new Thread(() -> {
                lock.lock();
                try {
                    signalledAll[0] = true;
                    condition.signalAll();
                } finally {
                    lock.unlock();
                }
            });
            signalerAll.start();
            condition.awaitUninterruptibly();
            signalerAll.join();
            System.out.println("awaitUninterruptibly signalled=" + signalledAll[0]);
        } finally {
            lock.unlock();
        }

        FutureTask<Integer> cancelled = new MyTask(() -> 1);
        System.out.println("task before done=" + cancelled.isDone() + " cancelled=" + cancelled.isCancelled());
        System.out.println("task cancel=" + cancelled.cancel(true)
            + " done=" + cancelled.isDone() + " cancelled=" + cancelled.isCancelled());
        FutureTask<Integer> ran = new MyTask(() -> 3);
        ran.run();
        System.out.println("task ran done=" + ran.isDone() + " cancelled=" + ran.isCancelled()
            + " get=" + ran.get() + " cancel after=" + ran.cancel(false));

        ThreadPoolExecutor executor = new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(4));
        final int[] box = new int[1];
        new MyPolicy().rejectedExecution(() -> { box[0] = 9; }, executor);
        System.out.println("callerRuns ran=" + box[0]);
        executor.shutdown();
        System.out.println("done");
    }
}
