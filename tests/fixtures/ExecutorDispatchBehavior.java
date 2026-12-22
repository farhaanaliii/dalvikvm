import java.util.Arrays;
import java.util.List;
import java.util.concurrent.AbstractExecutorService;
import java.util.concurrent.Callable;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.ForkJoinPool;
import java.util.concurrent.Future;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

public class ExecutorDispatchBehavior {
    static class DirectExecutor extends AbstractExecutorService {
        boolean shutdown;
        public void execute(Runnable command) {
            if (shutdown) {
                throw new RejectedExecutionException("shutdown");
            }
            command.run();
        }
        public void shutdown() { shutdown = true; }
        public List<Runnable> shutdownNow() { shutdown = true; return Arrays.asList(); }
        public boolean isShutdown() { return shutdown; }
        public boolean isTerminated() { return shutdown; }
        public boolean awaitTermination(long timeout, TimeUnit unit) { return shutdown; }
    }

    static void exercise(String label, ExecutorService executor, boolean checkRejected) throws Exception {
        final int[] box = new int[1];
        final CountDownLatch latch = new CountDownLatch(1);
        executor.execute(() -> { box[0] = 7; latch.countDown(); });
        latch.await();
        Future<?> runnable = executor.submit(() -> { box[0] = 8; });
        runnable.get();
        Future<Integer> callable = executor.submit((Callable<Integer>) () -> 42);
        List<Future<Integer>> all = executor.invokeAll(Arrays.asList(
            (Callable<Integer>) () -> 1, (Callable<Integer>) () -> 2));
        Integer any = executor.invokeAny(Arrays.asList((Callable<Integer>) () -> 5));
        System.out.println(label + " execute=" + box[0] + " callable=" + callable.get()
            + " invokeAll=" + all.get(0).get() + "," + all.get(1).get() + " invokeAny=" + any
            + " shutdown=" + executor.isShutdown() + " terminated=" + executor.isTerminated()
            + " await=" + executor.awaitTermination(10, TimeUnit.MILLISECONDS));
        executor.shutdown();
        String rejected = "skipped";
        if (checkRejected) {
            try {
                executor.submit(() -> {});
                rejected = "accepted";
            } catch (RejectedExecutionException e) {
                rejected = e.getClass().getSimpleName();
            }
        }
        System.out.println(label + " afterShutdown shutdown=" + executor.isShutdown()
            + " await=" + executor.awaitTermination(5, TimeUnit.SECONDS)
            + " terminated=" + executor.isTerminated() + " rejected=" + rejected);
    }

    public static void main(String[] args) throws Exception {
        exercise("threadPool", new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(4)), true);
        exercise("scheduledPool", new ScheduledThreadPoolExecutor(1), true);
        exercise("forkJoin", new ForkJoinPool(1), true);
        exercise("direct", new DirectExecutor(), false);
        exercise("fixedFactory", Executors.newFixedThreadPool(1), true);

        ScheduledExecutorService scheduled = new ScheduledThreadPoolExecutor(1);
        Future<Integer> delayed = scheduled.schedule((Callable<Integer>) () -> 11, 0L, TimeUnit.MILLISECONDS);
        final int[] box = new int[1];
        Future<?> delayedRunnable = scheduled.schedule(() -> { box[0] = 12; }, 0L, TimeUnit.MILLISECONDS);
        delayedRunnable.get();
        System.out.println("schedule callable=" + delayed.get() + " runnable=" + box[0]);
        System.out.println("shutdownNow size=" + scheduled.shutdownNow().size()
            + " shutdown=" + scheduled.isShutdown()
            + " await=" + scheduled.awaitTermination(5, TimeUnit.SECONDS));

        ExecutorService now = new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(4));
        System.out.println("threadPool shutdownNow size=" + now.shutdownNow().size()
            + " shutdown=" + now.isShutdown()
            + " await=" + now.awaitTermination(5, TimeUnit.SECONDS)
            + " terminated=" + now.isTerminated());
        System.out.println("done");
    }
}
