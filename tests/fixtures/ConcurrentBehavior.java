import java.util.*;
import java.util.concurrent.*;

public class ConcurrentBehavior {
    public static void main(String[] args) throws Exception {
        ConcurrentLinkedQueue<String> queue = new ConcurrentLinkedQueue<>();
        queue.offer("x");
        queue.offer("y");
        System.out.println("peek=" + queue.peek() + " element=" + queue.element());
        System.out.println("remove=" + queue.remove() + " size=" + queue.size());
        System.out.println("removeObject=" + queue.remove("y") + " empty=" + queue.isEmpty());
        try {
            queue.remove();
            System.out.println("empty remove accepted");
        } catch (NoSuchElementException e) {
            System.out.println("empty remove rejected");
        }

        FutureTask<Integer> task = new FutureTask<>(() -> 5);
        System.out.println("done before=" + task.isDone());
        task.run();
        System.out.println("done after=" + task.isDone() + " get=" + task.get());
        FutureTask<String> runnable = new FutureTask<>(() -> {}, "done-result");
        runnable.run();
        System.out.println("runnable get=" + runnable.get());
        FutureTask<Integer> cancelled = new FutureTask<>(() -> 1);
        System.out.println("cancel=" + cancelled.cancel(true) + " isCancelled=" + cancelled.isCancelled()
            + " isDone=" + cancelled.isDone());

        ForkJoinPool pool = ForkJoinPool.commonPool();
        System.out.println("common same=" + (pool == ForkJoinPool.commonPool())
            + " shutdown=" + pool.isShutdown() + " parallelismPositive=" + (pool.getParallelism() > 0));
        Future<Integer> submitted = pool.submit(() -> 42);
        System.out.println("submitted=" + submitted.get());
    }
}
