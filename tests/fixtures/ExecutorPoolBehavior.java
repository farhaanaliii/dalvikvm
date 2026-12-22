import java.util.Arrays;
import java.util.List;
import java.util.concurrent.AbstractExecutorService;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.Callable;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.ForkJoinPool;
import java.util.concurrent.Future;
import java.util.concurrent.FutureTask;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

public class ExecutorPoolBehavior {
    static class DirectExecutor extends AbstractExecutorService {
        boolean shutdown;
        boolean executeCalled;
        public void execute(Runnable command) {
            executeCalled = true;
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

    public static void main(String[] args) throws Exception {
        Thread main = Thread.currentThread();

        ExecutorService single = Executors.newSingleThreadExecutor();
        final Thread[] executeThread = new Thread[1];
        CountDownLatch executed = new CountDownLatch(1);
        single.execute(() -> { executeThread[0] = Thread.currentThread(); executed.countDown(); });
        executed.await();
        StringBuilder order = new StringBuilder();
        final Thread[] worker = new Thread[1];
        final boolean[] sameWorker = {true};
        List<Future<Integer>> ordered = Arrays.asList(
            single.submit((Callable<Integer>) () -> { worker[0] = Thread.currentThread(); order.append(0); return 0; }),
            single.submit((Callable<Integer>) () -> { sameWorker[0] &= Thread.currentThread() == worker[0]; order.append(1); return 1; }),
            single.submit((Callable<Integer>) () -> { sameWorker[0] &= Thread.currentThread() == worker[0]; order.append(2); return 2; }),
            single.submit((Callable<Integer>) () -> { sameWorker[0] &= Thread.currentThread() == worker[0]; order.append(3); return 3; }),
            single.submit((Callable<Integer>) () -> { sameWorker[0] &= Thread.currentThread() == worker[0]; order.append(4); return 4; }));
        int orderedSum = 0;
        for (Future<Integer> future : ordered) {
            orderedSum += future.get();
        }
        Future<String> runnableResult = single.submit(() -> {}, "res");
        Future<Integer> bad = single.submit((Callable<Integer>) () -> {
            throw new IllegalStateException("boom");
        });
        String badCause;
        try {
            bad.get();
            badCause = "accepted";
        } catch (ExecutionException e) {
            badCause = e.getCause().getClass().getSimpleName() + ":" + e.getCause().getMessage()
                + " msg=" + e.getMessage();
        }
        System.out.println("single executeOther=" + (executeThread[0] != main)
            + " workerOther=" + (worker[0] != main) + " sameWorker=" + sameWorker[0]
            + " order=" + order + " sum=" + orderedSum + " runnableResult=" + runnableResult.get());
        System.out.println("single exception=" + badCause);
        single.shutdown();
        String rejected;
        try {
            single.submit(() -> {});
            rejected = "accepted";
        } catch (RejectedExecutionException e) {
            rejected = e.getClass().getSimpleName();
        }
        System.out.println("single shutdown=" + single.isShutdown()
            + " await=" + single.awaitTermination(5, TimeUnit.SECONDS)
            + " terminated=" + single.isTerminated() + " rejected=" + rejected);

        ExecutorService fixed = Executors.newFixedThreadPool(2);
        System.out.println("fixed other=" + fixed.submit(
            (Callable<Boolean>) () -> Thread.currentThread() != main).get());
        fixed.shutdown();
        System.out.println("fixed await=" + fixed.awaitTermination(5, TimeUnit.SECONDS));

        ExecutorService cached = Executors.newCachedThreadPool();
        System.out.println("cached other=" + cached.submit(
            (Callable<Boolean>) () -> Thread.currentThread() != main).get());
        cached.shutdown();
        System.out.println("cached await=" + cached.awaitTermination(5, TimeUnit.SECONDS));

        ExecutorService stealing = Executors.newWorkStealingPool(1);
        final Thread[] stealingThread = new Thread[1];
        CountDownLatch stealingDone = new CountDownLatch(1);
        stealing.execute(() -> { stealingThread[0] = Thread.currentThread(); stealingDone.countDown(); });
        stealingDone.await();
        System.out.println("stealing other=" + (stealingThread[0] != main));
        stealing.shutdown();
        System.out.println("stealing await=" + stealing.awaitTermination(5, TimeUnit.SECONDS));

        ThreadPoolExecutor bounded = new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(1));
        CountDownLatch boundedStarted = new CountDownLatch(1);
        CountDownLatch boundedRelease = new CountDownLatch(1);
        Future<?> blocking = bounded.submit(() -> {
            boundedStarted.countDown();
            try {
                boundedRelease.await();
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
        });
        boundedStarted.await();
        Future<Integer> queued = bounded.submit((Callable<Integer>) () -> 9);
        String boundedRejected;
        try {
            bounded.submit(() -> {});
            boundedRejected = "accepted";
        } catch (RejectedExecutionException e) {
            boundedRejected = e.getClass().getSimpleName();
        }
        System.out.println("bounded awaitTimeout=" + bounded.awaitTermination(10, TimeUnit.MILLISECONDS)
            + " rejected=" + boundedRejected + " queuedDone=" + queued.isDone());
        boundedRelease.countDown();
        blocking.get();
        System.out.println("bounded queued=" + queued.get());
        bounded.shutdown();
        System.out.println("bounded await=" + bounded.awaitTermination(5, TimeUnit.SECONDS)
            + " terminated=" + bounded.isTerminated());

        ExecutorService cancelling = Executors.newSingleThreadExecutor();
        CountDownLatch cancelStarted = new CountDownLatch(1);
        CountDownLatch cancelRelease = new CountDownLatch(1);
        Future<?> cancelBlocking = cancelling.submit(() -> {
            cancelStarted.countDown();
            try {
                cancelRelease.await();
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
        });
        cancelStarted.await();
        Future<Integer> cancelled = cancelling.submit((Callable<Integer>) () -> 2);
        boolean cancelResult = cancelled.cancel(false);
        String cancelGet;
        try {
            cancelled.get();
            cancelGet = "accepted";
        } catch (java.util.concurrent.CancellationException e) {
            cancelGet = e.getClass().getSimpleName();
        }
        System.out.println("cancel queued=" + cancelResult + " cancelled=" + cancelled.isCancelled()
            + " done=" + cancelled.isDone() + " get=" + cancelGet);
        cancelRelease.countDown();
        cancelBlocking.get();
        cancelling.shutdown();
        System.out.println("cancel await=" + cancelling.awaitTermination(5, TimeUnit.SECONDS));

        ExecutorService now = Executors.newSingleThreadExecutor();
        CountDownLatch nowStarted = new CountDownLatch(1);
        CountDownLatch nowRelease = new CountDownLatch(1);
        now.submit(() -> {
            nowStarted.countDown();
            try {
                nowRelease.await();
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
        });
        nowStarted.await();
        Future<Integer> nowQueued = now.submit((Callable<Integer>) () -> 9);
        List<Runnable> left = now.shutdownNow();
        System.out.println("shutdownNow left=" + left.size() + " shutdown=" + now.isShutdown()
            + " queuedDone=" + nowQueued.isDone() + " queuedCancelled=" + nowQueued.isCancelled());
        nowRelease.countDown();
        System.out.println("shutdownNow await=" + now.awaitTermination(5, TimeUnit.SECONDS)
            + " terminated=" + now.isTerminated());

        ExecutorService timed = Executors.newSingleThreadExecutor();
        CountDownLatch timedRelease = new CountDownLatch(1);
        Future<Integer> slow = timed.submit((Callable<Integer>) () -> {
            timedRelease.await();
            return 1;
        });
        String timedGet;
        try {
            slow.get(10, TimeUnit.MILLISECONDS);
            timedGet = "accepted";
        } catch (TimeoutException e) {
            timedGet = e.getClass().getSimpleName();
        }
        timedRelease.countDown();
        System.out.println("timed get=" + timedGet + " value=" + slow.get());
        timed.shutdown();
        System.out.println("timed await=" + timed.awaitTermination(5, TimeUnit.SECONDS));

        ExecutorService invoking = Executors.newFixedThreadPool(2);
        List<Future<Integer>> all = invoking.invokeAll(Arrays.asList(
            (Callable<Integer>) () -> { throw new IllegalArgumentException("y"); },
            (Callable<Integer>) () -> 2));
        String allCause;
        try {
            all.get(0).get();
            allCause = "accepted";
        } catch (ExecutionException e) {
            allCause = e.getCause().getClass().getSimpleName();
        }
        String anyCause;
        try {
            invoking.invokeAny(Arrays.asList(
                (Callable<Integer>) () -> { throw new IllegalArgumentException("x"); }));
            anyCause = "accepted";
        } catch (ExecutionException e) {
            anyCause = e.getCause().getClass().getSimpleName();
        }
        System.out.println("invokeAll cause=" + allCause + " second=" + all.get(1).get()
            + " invokeAny cause=" + anyCause
            + " invokeAny=" + invoking.invokeAny(Arrays.asList((Callable<Integer>) () -> 5)));
        invoking.shutdown();
        System.out.println("invoking await=" + invoking.awaitTermination(5, TimeUnit.SECONDS));

        ScheduledExecutorService scheduled = Executors.newSingleThreadScheduledExecutor();
        Future<Integer> delayed = scheduled.schedule((Callable<Integer>) () -> 11, 200L, TimeUnit.MILLISECONDS);
        boolean delayedDone = delayed.isDone();
        System.out.println("schedule doneBefore=" + delayedDone + " value=" + delayed.get());
        scheduled.shutdown();
        System.out.println("schedule await=" + scheduled.awaitTermination(5, TimeUnit.SECONDS));

        ThreadPoolExecutor callerRuns = new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(1), new ThreadPoolExecutor.CallerRunsPolicy());
        CountDownLatch callerStarted = new CountDownLatch(1);
        CountDownLatch callerRelease = new CountDownLatch(1);
        callerRuns.execute(() -> {
            callerStarted.countDown();
            try {
                callerRelease.await();
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
        });
        callerStarted.await();
        Future<Integer> callerQueued = callerRuns.submit((Callable<Integer>) () -> 3);
        final Thread[] callerThread = new Thread[1];
        callerRuns.execute(() -> { callerThread[0] = Thread.currentThread(); });
        callerRelease.countDown();
        System.out.println("callerRuns same=" + (callerThread[0] == main) + " queued=" + callerQueued.get());
        callerRuns.shutdown();
        System.out.println("callerRuns await=" + callerRuns.awaitTermination(5, TimeUnit.SECONDS));
        final boolean[] afterShutdownRan = {false};
        callerRuns.execute(() -> { afterShutdownRan[0] = true; });
        System.out.println("callerRuns afterShutdownRan=" + afterShutdownRan[0]);

        ForkJoinPool forkJoin = new ForkJoinPool(1);
        final Thread[] forkJoinThread = new Thread[1];
        CountDownLatch forkJoinDone = new CountDownLatch(1);
        forkJoin.execute(() -> { forkJoinThread[0] = Thread.currentThread(); forkJoinDone.countDown(); });
        forkJoinDone.await();
        System.out.println("forkJoin parallelism=" + forkJoin.getParallelism()
            + " other=" + (forkJoinThread[0] != main));
        forkJoin.shutdown();
        System.out.println("forkJoin await=" + forkJoin.awaitTermination(5, TimeUnit.SECONDS)
            + " terminated=" + forkJoin.isTerminated());
        ForkJoinPool common = ForkJoinPool.commonPool();
        final Thread[] commonThread = new Thread[1];
        CountDownLatch commonDone = new CountDownLatch(1);
        common.execute(() -> { commonThread[0] = Thread.currentThread(); commonDone.countDown(); });
        commonDone.await();
        System.out.println("common other=" + (commonThread[0] != main));
        common.shutdown();
        System.out.println("common shutdown=" + common.isShutdown()
            + " submitAfter=" + common.submit((Callable<Integer>) () -> 3).get());

        ExecutorService cancelRunning = Executors.newSingleThreadExecutor();
        CountDownLatch runningStarted = new CountDownLatch(1);
        CountDownLatch runningRelease = new CountDownLatch(1);
        Future<String> running = cancelRunning.submit((Callable<String>) () -> {
            runningStarted.countDown();
            runningRelease.await();
            return "ran";
        });
        runningStarted.await();
        boolean cancelNoInterrupt = running.cancel(false);
        boolean cancelInterruptAfter = running.cancel(true);
        runningRelease.countDown();
        String runningGet;
        try {
            running.get();
            runningGet = "accepted";
        } catch (java.util.concurrent.CancellationException e) {
            runningGet = e.getClass().getSimpleName();
        }
        System.out.println("cancelRunning noInterrupt=" + cancelNoInterrupt
            + " interruptAfter=" + cancelInterruptAfter + " get=" + runningGet
            + " next=" + cancelRunning.submit((Callable<Integer>) () -> 7).get());
        cancelRunning.shutdown();
        System.out.println("cancelRunning await=" + cancelRunning.awaitTermination(5, TimeUnit.SECONDS));

        ExecutorService failing = Executors.newSingleThreadExecutor();
        final Thread[] failedThread = new Thread[1];
        CountDownLatch failed = new CountDownLatch(1);
        failing.execute(() -> {
            failedThread[0] = Thread.currentThread();
            failed.countDown();
            throw new IllegalStateException("exec-boom");
        });
        failed.await();
        Thread replacement = failing.submit((Callable<Thread>) () -> Thread.currentThread()).get();
        System.out.println("executeException replaced=" + (replacement != failedThread[0])
            + " other=" + (replacement != main));
        failing.shutdown();
        System.out.println("failing await=" + failing.awaitTermination(5, TimeUnit.SECONDS));

        ExecutorService interrupting = Executors.newSingleThreadExecutor();
        CountDownLatch sleepStarted = new CountDownLatch(1);
        CountDownLatch sleepDone = new CountDownLatch(1);
        final String[] sleepOutcome = new String[1];
        interrupting.execute(() -> {
            sleepStarted.countDown();
            try {
                Thread.sleep(10000L);
                sleepOutcome[0] = "slept";
            } catch (InterruptedException e) {
                sleepOutcome[0] = "interrupted";
            }
            sleepDone.countDown();
        });
        sleepStarted.await();
        List<Runnable> interruptingLeft = interrupting.shutdownNow();
        sleepDone.await();
        System.out.println("shutdownNowInterrupt outcome=" + sleepOutcome[0]
            + " left=" + interruptingLeft.size()
            + " await=" + interrupting.awaitTermination(5, TimeUnit.SECONDS));

        FutureTask<Integer> directBad = new FutureTask<>(() -> {
            throw new IllegalStateException("direct");
        });
        directBad.run();
        String directCause;
        try {
            directBad.get();
            directCause = "accepted";
        } catch (ExecutionException e) {
            directCause = e.getCause().getClass().getSimpleName() + ":" + e.getCause().getMessage();
        }
        final boolean[] directRan = {false};
        FutureTask<Integer> directCancelled = new FutureTask<>(() -> { directRan[0] = true; return 1; });
        boolean directCancel = directCancelled.cancel(false);
        directCancelled.run();
        System.out.println("futureTask exception=" + directCause + " cancel=" + directCancel
            + " ranAfterCancel=" + directRan[0] + " done=" + directCancelled.isDone());

        DirectExecutor direct = new DirectExecutor();
        Future<Integer> directFuture = direct.submit((Callable<Integer>) () -> 42);
        System.out.println("direct executeCalled=" + direct.executeCalled + " value=" + directFuture.get());
        direct.shutdown();
        String forkJoinZero;
        try {
            new ForkJoinPool(0);
            forkJoinZero = "ok";
        } catch (IllegalArgumentException e) {
            forkJoinZero = "IllegalArgumentException";
        }
        String stealingZero;
        try {
            Executors.newWorkStealingPool(0);
            stealingZero = "ok";
        } catch (IllegalArgumentException e) {
            stealingZero = "IllegalArgumentException";
        }
        System.out.println("zero forkJoin=" + forkJoinZero + " stealing=" + stealingZero);
        System.out.println("parallelStream parallel=" + Arrays.asList(1, 2).parallelStream().isParallel()
            + " sequential=" + Arrays.asList(1, 2).stream().isParallel());
        System.out.println("done");
    }
}
