import java.util.*;
import java.util.concurrent.*;
import java.util.concurrent.atomic.*;
import java.util.concurrent.locks.*;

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
        // ConcurrentHashMap null rules, replace, remove, and bulk ops.
        ConcurrentHashMap<String, Integer> map = new ConcurrentHashMap<>();
        map.put("a", 1);
        map.put("b", 3);
        try { map.put(null, 1); System.out.println("null key accepted"); }
        catch (NullPointerException e) { System.out.println("null key rejected"); }
        try { map.put("x", null); System.out.println("null value accepted"); }
        catch (NullPointerException e) { System.out.println("null value rejected"); }
        try { map.get(null); System.out.println("null get accepted"); }
        catch (NullPointerException e) { System.out.println("null get rejected"); }
        Map<String, Integer> mapView = map;
        try { mapView.put(null, 1); System.out.println("null view key accepted"); }
        catch (NullPointerException e) { System.out.println("null view key rejected"); }
        System.out.println("replace=" + map.replace("a", 10) + "/" + map.replace("a", 10, 11)
            + "/" + map.replace("missing", 1) + "/" + map.get("a"));
        System.out.println("removeKv=" + map.remove("a", 999) + "/" + map.remove("a", 11)
            + "/" + map.remove("b", null) + "/" + map.containsKey("b"));
        map.put("c", 5);
        map.put("d", 7);
        List<String> keys = new ArrayList<>(map.keySet());
        Collections.sort(keys);
        int[] sum = {0};
        map.forEach((k, v) -> sum[0] += v);
        System.out.println("keys=" + keys + " size=" + map.size() + "/" + map.mappingCount()
            + " forEachSum=" + sum[0]);
        System.out.println("search=" + map.search(1, (k, v) -> v > 6 ? k : null)
            + " reduceValues=" + map.reduceValues(1, Integer::sum)
            + " containsValue=" + map.containsValue(5));
        try { map.compute(null, (k, v) -> 1); System.out.println("null compute accepted"); }
        catch (NullPointerException e) { System.out.println("null compute rejected"); }
        try { map.merge("c", null, Integer::sum); System.out.println("null merge accepted"); }
        catch (NullPointerException e) { System.out.println("null merge rejected"); }

        // Queues.
        ConcurrentLinkedQueue<Integer> clq = new ConcurrentLinkedQueue<>(Arrays.asList(1, 2, 3));
        System.out.println("clq=" + clq.poll() + "/" + clq.peek() + "/" + clq.size());
        ArrayBlockingQueue<Integer> abq = new ArrayBlockingQueue<>(2);
        System.out.println("abqOffer=" + abq.offer(1) + "/" + abq.offer(2) + "/" + abq.offer(3));
        try { abq.add(9); System.out.println("abq add full accepted"); }
        catch (IllegalStateException e) { System.out.println("abq add full rejected"); }
        LinkedBlockingQueue<Integer> lbq = new LinkedBlockingQueue<>(3);
        lbq.put(1);
        lbq.put(2);
        System.out.println("lbq=" + lbq.take() + "/" + lbq.poll(10, TimeUnit.MILLISECONDS)
            + "/" + lbq.poll(10, TimeUnit.MILLISECONDS));
        PriorityBlockingQueue<Integer> pbq = new PriorityBlockingQueue<>(Arrays.asList(5, 1, 3));
        System.out.println("pbq=" + pbq.poll() + "/" + pbq.poll() + "/" + pbq.poll() + "/" + pbq.poll());
        DelayQueue<Delayed> dq = new DelayQueue<>();
        System.out.println("dqPollEmpty=" + dq.poll() + " dqPeek=" + dq.peek());
        SynchronousQueue<Integer> sq = new SynchronousQueue<>();
        System.out.println("sqOfferNoTaker=" + sq.offer(1) + " sqPoll=" + sq.poll());
        Thread sqTaker = new Thread(() -> {
            try { System.out.println("sqTake=" + sq.take()); }
            catch (InterruptedException e) { System.out.println("sqTake interrupted"); }
        });
        sqTaker.start();
        sq.put(42);
        sqTaker.join();

        // Atomics.
        AtomicInteger ai = new AtomicInteger(10);
        System.out.println("ai=" + ai.incrementAndGet() + "/" + ai.updateAndGet(x -> x * 2)
            + "/" + ai.accumulateAndGet(3, Integer::sum)
            + "/" + ai.compareAndExchange(25, 30) + "/" + ai.get());
        AtomicLong al = new AtomicLong(Long.MAX_VALUE);
        System.out.println("alOverflow=" + al.incrementAndGet() + " alUpdate=" + al.updateAndGet(x -> x + 1));
        LongAdder adder = new LongAdder();
        adder.add(5);
        adder.increment();
        System.out.println("adder=" + adder.sum() + "/" + adder.sumThenReset() + "/" + adder.sum());
        LongAccumulator accumulator = new LongAccumulator(Long::max, 0);
        accumulator.accumulate(7);
        accumulator.accumulate(3);
        System.out.println("accumulator=" + accumulator.get() + "/" + accumulator.getThenReset()
            + "/" + accumulator.get());

        // Locks and synchronizers.
        ReentrantLock lock = new ReentrantLock();
        lock.lock();
        lock.lock();
        System.out.println("lock=" + lock.isLocked() + "/" + lock.getHoldCount()
            + "/" + lock.isHeldByCurrentThread());
        lock.unlock();
        lock.unlock();
        System.out.println("tryLock=" + lock.tryLock() + "/" + lock.isLocked());
        lock.unlock();
        try { new ReentrantLock().unlock(); System.out.println("unlock unheld accepted"); }
        catch (IllegalMonitorStateException e) { System.out.println("unlock unheld rejected"); }
        ReentrantReadWriteLock rw = new ReentrantReadWriteLock();
        rw.readLock().lock();
        rw.readLock().lock();
        System.out.println("rwRead=" + rw.getReadLockCount() + "/" + rw.getReadHoldCount()
            + "/" + rw.isWriteLocked());
        rw.readLock().unlock();
        rw.readLock().unlock();
        rw.writeLock().lock();
        System.out.println("rwWrite=" + rw.isWriteLocked() + "/" + rw.getWriteHoldCount()
            + "/" + rw.isWriteLockedByCurrentThread());
        rw.writeLock().unlock();
        try { rw.readLock().unlock(); System.out.println("rw unlock unheld accepted"); }
        catch (IllegalMonitorStateException e) { System.out.println("rw unlock unheld rejected"); }
        Semaphore sem = new Semaphore(2);
        System.out.println("sem=" + sem.tryAcquire() + "/" + sem.availablePermits());
        sem.acquire();
        System.out.println("semEmpty=" + sem.tryAcquire() + "/" + sem.availablePermits());
        sem.release(2);
        System.out.println("semReleased=" + sem.availablePermits());
        CountDownLatch latch = new CountDownLatch(2);
        latch.countDown();
        System.out.println("latch=" + latch.getCount() + "/" + latch.await(10, TimeUnit.MILLISECONDS));
        latch.countDown();
        System.out.println("latchOpen=" + latch.await(10, TimeUnit.MILLISECONDS));
        CyclicBarrier barrier = new CyclicBarrier(1);
        System.out.println("barrier=" + barrier.await(1, TimeUnit.SECONDS) + "/" + barrier.getParties());
        Phaser phaser = new Phaser(1);
        System.out.println("phaser=" + phaser.arriveAndAwaitAdvance() + "/" + phaser.getPhase());

        // Executor exception, shutdown, and rejection.
        ExecutorService es = Executors.newFixedThreadPool(2);
        List<Future<Integer>> futures = new ArrayList<>();
        for (int i = 0; i < 4; i++) {
            int v = i;
            futures.add(es.submit(() -> v * v));
        }
        int total = 0;
        for (Future<Integer> f : futures) {
            total += f.get();
        }
        System.out.println("execSum=" + total);
        Future<?> bad = es.submit(() -> { throw new IllegalStateException("boom"); });
        try { bad.get(); System.out.println("exec bad accepted"); }
        catch (ExecutionException e) {
            System.out.println("execBad=" + e.getCause().getClass().getSimpleName()
                + ":" + e.getCause().getMessage());
        }
        es.shutdown();
        System.out.println("execTerm=" + es.awaitTermination(5, TimeUnit.SECONDS) + "/" + es.isShutdown());
        try { es.submit(() -> 1); System.out.println("exec after shutdown accepted"); }
        catch (RejectedExecutionException e) { System.out.println("exec after shutdown rejected"); }

        // Concurrent map written from guest threads.
        ConcurrentHashMap<Integer, Integer> threaded = new ConcurrentHashMap<>();
        ExecutorService es2 = Executors.newFixedThreadPool(4);
        List<Future<?>> pending = new ArrayList<>();
        for (int i = 0; i < 100; i++) {
            int v = i;
            pending.add(es2.submit(() -> { threaded.put(v, v * 2); return null; }));
        }
        for (Future<?> f : pending) {
            f.get();
        }
        es2.shutdown();
        es2.awaitTermination(5, TimeUnit.SECONDS);
        System.out.println("threadedMap=" + threaded.size() + "/" + threaded.get(99));

        // Copy-on-write snapshot iterator.
        CopyOnWriteArrayList<Integer> cow = new CopyOnWriteArrayList<>(Arrays.asList(1, 2, 3));
        Iterator<Integer> it = cow.iterator();
        cow.add(4);
        int seen = 0;
        while (it.hasNext()) {
            it.next();
            seen++;
        }
        System.out.println("cowSnapshot=" + seen + "/" + cow.size() + "/" + cow.get(3));
        try { cow.iterator().remove(); System.out.println("cow iterator remove accepted"); }
        catch (UnsupportedOperationException e) { System.out.println("cow iterator remove rejected"); }

        // Concurrent skip list map.
        ConcurrentSkipListMap<Integer, String> skip = new ConcurrentSkipListMap<>();
        skip.put(3, "c");
        skip.put(1, "a");
        skip.put(2, "b");
        System.out.println("skip=" + skip.firstKey() + "/" + skip.lastKey()
            + "/" + skip.ceilingKey(2) + "/" + skip.floorKey(2)
            + "/" + skip.subMap(1, 3).keySet());
        try { skip.put(null, "x"); System.out.println("skip null key accepted"); }
        catch (NullPointerException e) { System.out.println("skip null key rejected"); }

    }
}
