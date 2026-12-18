import java.util.List;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.Callable;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.Semaphore;
import java.util.concurrent.TimeUnit;

public class ConcurrentFutureBehavior {
    public static void main(String[] args) throws Exception {
        System.out.println("timeUnit=" + TimeUnit.SECONDS.toMillis(2) + " " + TimeUnit.MINUTES.toSeconds(3) + " " + TimeUnit.MILLISECONDS.convert(2, TimeUnit.SECONDS));

        Semaphore semaphore = new Semaphore(2);
        semaphore.acquire();
        System.out.println("semaphore=" + semaphore.availablePermits() + " " + semaphore.tryAcquire() + " " + semaphore.availablePermits());
        semaphore.release(2);
        System.out.println("semaphoreRelease=" + semaphore.availablePermits());

        ArrayBlockingQueue<String> queue = new ArrayBlockingQueue<>(2);
        System.out.println("queue=" + queue.offer("a") + " " + queue.offer("b") + " " + queue.offer("c") + " " + queue.poll() + " " + queue.remainingCapacity());

        CompletableFuture<Integer> future = CompletableFuture.supplyAsync(() -> 21)
            .thenApply(value -> value * 2)
            .thenCompose(value -> CompletableFuture.completedFuture(value + 1));
        System.out.println("future=" + future.get() + " " + future.isDone());
        System.out.println("futureError=" + CompletableFuture.failedFuture(new IllegalStateException("bad"))
            .exceptionally(error -> 7)
            .join());

        ExecutorService executor = Executors.newFixedThreadPool(2);
        List<Future<Integer>> futures = executor.invokeAll(List.of((Callable<Integer>) () -> 1, () -> 2));
        System.out.println("invokeAll=" + futures.get(0).get() + " " + futures.get(1).get());
        System.out.println("invokeAny=" + executor.invokeAny(List.of((Callable<Integer>) () -> 5)));
        executor.shutdown();
        System.out.println("shutdown=" + executor.awaitTermination(5, TimeUnit.SECONDS));
    }
}
