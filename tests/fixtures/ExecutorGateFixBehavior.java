import java.io.File;
import java.io.RandomAccessFile;
import java.nio.ByteBuffer;
import java.nio.channels.FileChannel;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.Callable;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.Phaser;
import java.util.concurrent.RejectedExecutionHandler;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.ThreadFactory;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.concurrent.atomic.AtomicInteger;

// Gate-fix regressions for executor pools. Chunked digest sections
// mirror the signing content-digest shape: fixed pool, one Callable
// per chunk, per-task MessageDigest, results assembled in submission
// order and compared against the same computation inline.
public class ExecutorGateFixBehavior {
    static final int CHUNK = 256 * 1024;
    static final int CHUNKS = 32;

    static byte[] data() {
        byte[] data = new byte[CHUNK * CHUNKS];
        long x = 0x2545F4914F6CDD1DL;
        for (int i = 0; i < data.length; i++) {
            x = x * 6364136223846793005L + 1442695040888963407L;
            data[i] = (byte) (x >>> 33);
        }
        return data;
    }

    static byte[] chunkDigest(byte[] data, int index) throws Exception {
        MessageDigest md = MessageDigest.getInstance("SHA-256");
        md.update((byte) 0xa5);
        md.update((byte) CHUNK);
        md.update((byte) (CHUNK >>> 8));
        md.update((byte) (CHUNK >>> 16));
        md.update((byte) (CHUNK >>> 24));
        md.update(ByteBuffer.wrap(data, index * CHUNK, CHUNK).slice());
        return md.digest();
    }

    static String hex(byte[] bytes) {
        StringBuilder sb = new StringBuilder();
        for (byte b : bytes) {
            sb.append(String.format("%02x", b));
        }
        return sb.toString();
    }

    static String topDigest(byte[][] digests) throws Exception {
        MessageDigest md = MessageDigest.getInstance("SHA-256");
        md.update((byte) 0x5a);
        md.update((byte) digests.length);
        for (byte[] digest : digests) {
            md.update(digest);
        }
        return hex(md.digest());
    }

    public static void main(String[] args) throws Exception {
        byte[] data = data();
        byte[][] inline = new byte[CHUNKS][];
        for (int i = 0; i < CHUNKS; i++) {
            inline[i] = chunkDigest(data, i);
        }
        String expected = topDigest(inline);
        System.out.println("chunk inline=" + expected);

        for (int round = 0; round < 3; round++) {
            ExecutorService pool = Executors.newFixedThreadPool(4);
            List<Callable<byte[]>> tasks = new ArrayList<>();
            for (int i = 0; i < CHUNKS; i++) {
                final int index = i;
                tasks.add(() -> chunkDigest(data, index));
            }
            List<Future<byte[]>> futures = pool.invokeAll(tasks);
            byte[][] digests = new byte[CHUNKS][];
            for (int i = 0; i < CHUNKS; i++) {
                digests[i] = futures.get(i).get();
            }
            pool.shutdown();
            System.out.println("chunk invokeAll" + round + " match=" + topDigest(digests).equals(expected));
        }

        File tmp = File.createTempFile("chunkdigest", ".bin");
        try (RandomAccessFile raf = new RandomAccessFile(tmp, "rw")) {
            raf.write(data);
        }
        for (int round = 0; round < 3; round++) {
            final FileChannel channel = new RandomAccessFile(tmp, "r").getChannel();
            ExecutorService pool = Executors.newFixedThreadPool(4);
            List<Callable<byte[]>> tasks = new ArrayList<>();
            for (int i = 0; i < CHUNKS; i++) {
                final int index = i;
                tasks.add(() -> {
                    ByteBuffer buf = ByteBuffer.allocate(CHUNK);
                    long pos = (long) index * CHUNK;
                    while (buf.hasRemaining()) {
                        int read = channel.read(buf, pos + buf.position());
                        if (read < 0) {
                            break;
                        }
                    }
                    buf.flip();
                    MessageDigest md = MessageDigest.getInstance("SHA-256");
                    md.update((byte) 0xa5);
                    md.update((byte) CHUNK);
                    md.update((byte) (CHUNK >>> 8));
                    md.update((byte) (CHUNK >>> 16));
                    md.update((byte) (CHUNK >>> 24));
                    md.update(buf);
                    return md.digest();
                });
            }
            List<Future<byte[]>> futures = pool.invokeAll(tasks);
            byte[][] digests = new byte[CHUNKS][];
            for (int i = 0; i < CHUNKS; i++) {
                digests[i] = futures.get(i).get();
            }
            pool.shutdown();
            channel.close();
            System.out.println("chunk channel" + round + " match=" + topDigest(digests).equals(expected));
        }
        tmp.delete();

        byte[][] shared = new byte[CHUNKS][];
        ExecutorService sharedPool = Executors.newFixedThreadPool(4);
        List<Future<?>> sharedFutures = new ArrayList<>();
        MessageDigest prototype = MessageDigest.getInstance("SHA-256");
        for (int i = 0; i < CHUNKS; i++) {
            final int index = i;
            sharedFutures.add(sharedPool.submit(() -> {
                MessageDigest md = (MessageDigest) prototype.clone();
                md.update((byte) 0xa5);
                md.update((byte) CHUNK);
                md.update((byte) (CHUNK >>> 8));
                md.update((byte) (CHUNK >>> 16));
                md.update((byte) (CHUNK >>> 24));
                md.update(ByteBuffer.wrap(data, index * CHUNK, CHUNK).slice());
                shared[index] = md.digest();
                return null;
            }));
        }
        for (Future<?> future : sharedFutures) {
            future.get();
        }
        sharedPool.shutdown();
        System.out.println("chunk sharedArray match=" + topDigest(shared).equals(expected));

        // Busy spin on isDone with no yield, sleep, or block: the
        // worker only runs if guest preemption accounting counts it.
        ExecutorService spinPool = Executors.newSingleThreadExecutor();
        Future<Integer> spinFuture = spinPool.submit((Callable<Integer>) () -> 7);
        long spins = 0;
        while (!spinFuture.isDone() && spins < 200_000_000L) {
            spins++;
        }
        System.out.println("spin done=" + spinFuture.isDone() + " value=" + spinFuture.get());
        spinPool.shutdown();

        // Core 0 pool: the first queued task must still get a worker.
        ThreadPoolExecutor zeroCore = new ThreadPoolExecutor(0, 1, 60L, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(10));
        String zeroCoreResult;
        try {
            zeroCoreResult = "value=" + zeroCore.submit((Callable<Integer>) () -> 11)
                .get(5, TimeUnit.SECONDS);
        } catch (TimeoutException e) {
            zeroCoreResult = "timeout";
        }
        System.out.println("zeroCore " + zeroCoreResult);
        zeroCore.shutdown();
        System.out.println("zeroCore await=" + zeroCore.awaitTermination(5, TimeUnit.SECONDS));

        // Worker dies from an uncaught task exception after shutdown
        // with work still queued: a replacement must drain the queue
        // and isTerminated must stay false until it has.
        ExecutorService dying = Executors.newSingleThreadExecutor();
        CountDownLatch dyingStarted = new CountDownLatch(1);
        CountDownLatch dyingRelease = new CountDownLatch(1);
        dying.execute(() -> {
            dyingStarted.countDown();
            try {
                dyingRelease.await();
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
            throw new IllegalStateException("worker-death");
        });
        dyingStarted.await();
        Future<Integer> dyingQueued = dying.submit((Callable<Integer>) () -> 13);
        dying.shutdown();
        dyingRelease.countDown();
        String dyingResult;
        try {
            dyingResult = "value=" + dyingQueued.get(5, TimeUnit.SECONDS);
        } catch (TimeoutException e) {
            dyingResult = "timeout";
        }
        System.out.println("workerDeath " + dyingResult
            + " await=" + dying.awaitTermination(5, TimeUnit.SECONDS)
            + " terminated=" + dying.isTerminated());

        // Rejection handler referenced only by an inactive pool must
        // survive GC and still receive the rejection.
        final int[] handlerCalls = {0};
        RejectedExecutionHandler handler = (task, executor) -> handlerCalls[0]++;
        ThreadPoolExecutor handled = new ThreadPoolExecutor(1, 1, 60L, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(1), handler);
        handler = null;
        for (int i = 0; i < 200_000; i++) {
            Object garbage = new Object();
            if (garbage.hashCode() == 123456789) {
                System.out.println("unreachable");
            }
        }
        System.gc();
        CountDownLatch handledStarted = new CountDownLatch(1);
        CountDownLatch handledRelease = new CountDownLatch(1);
        handled.execute(() -> {
            handledStarted.countDown();
            try {
                handledRelease.await();
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
        });
        handledStarted.await();
        handled.execute(() -> {});
        handled.execute(() -> {});
        System.out.println("handlerRoot calls=" + handlerCalls[0]);
        handledRelease.countDown();
        handled.shutdown();
        System.out.println("handlerRoot await=" + handled.awaitTermination(5, TimeUnit.SECONDS));

        // ThreadFactory decides worker name and daemon flag.
        ThreadFactory daemonFactory = runnable -> {
            Thread thread = new Thread(runnable, "gate-worker");
            thread.setDaemon(true);
            return thread;
        };
        ExecutorService factoryPool = Executors.newSingleThreadExecutor(daemonFactory);
        String factoryInfo = factoryPool.submit((Callable<String>) () -> {
            Thread current = Thread.currentThread();
            return current.getName() + " daemon=" + current.isDaemon();
        }).get();
        System.out.println("factory " + factoryInfo);
        factoryPool.shutdown();
        System.out.println("factory await=" + factoryPool.awaitTermination(5, TimeUnit.SECONDS));

        ThreadPoolExecutor factoryTpe = new ThreadPoolExecutor(1, 1, 60L, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(1), daemonFactory);
        String factoryTpeInfo = factoryTpe.submit((Callable<String>) () -> {
            Thread current = Thread.currentThread();
            return current.getName() + " daemon=" + current.isDaemon();
        }).get();
        System.out.println("factoryTpe " + factoryTpeInfo);
        factoryTpe.shutdown();
        System.out.println("factoryTpe await=" + factoryTpe.awaitTermination(5, TimeUnit.SECONDS));

        // schedule returns a ScheduledFuture with a real getDelay.
        ScheduledExecutorService scheduled = Executors.newSingleThreadScheduledExecutor();
        ScheduledFuture<Integer> later = scheduled.schedule((Callable<Integer>) () -> 21,
            400L, TimeUnit.MILLISECONDS);
        ScheduledFuture<Integer> sooner = scheduled.schedule((Callable<Integer>) () -> 22,
            100L, TimeUnit.MILLISECONDS);
        long laterDelay = later.getDelay(TimeUnit.MILLISECONDS);
        System.out.println("scheduled isScheduledFuture=" + (later instanceof ScheduledFuture)
            + " delayPositive=" + (laterDelay > 0 && laterDelay <= 400)
            + " compareLater=" + (later.compareTo(sooner) > 0)
            + " compareSooner=" + (sooner.compareTo(later) < 0));
        System.out.println("scheduled sooner=" + sooner.get() + " later=" + later.get()
            + " delayAfter=" + (later.getDelay(TimeUnit.MILLISECONDS) <= 0));
        scheduled.shutdown();
        System.out.println("scheduled await=" + scheduled.awaitTermination(5, TimeUnit.SECONDS));

        // The queue object is the pool queue: identity, prefilled
        // tasks, visible size, poll removal, and direct offer.
        BlockingQueue<Runnable> queue = new LinkedBlockingQueue<>();
        final boolean[] prefilledRan = {false};
        queue.offer(() -> prefilledRan[0] = true);
        ThreadPoolExecutor queued = new ThreadPoolExecutor(1, 1, 60L, TimeUnit.SECONDS, queue);
        System.out.println("queue same=" + (queued.getQueue() == queue)
            + " prefilledSize=" + queue.size());
        CountDownLatch queuedStarted = new CountDownLatch(1);
        CountDownLatch queuedRelease = new CountDownLatch(1);
        queued.execute(() -> {
            queuedStarted.countDown();
            try {
                queuedRelease.await();
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
        });
        queuedStarted.await();
        final boolean[] polledRan = {false};
        Runnable polledTask = () -> polledRan[0] = true;
        queued.execute(polledTask);
        System.out.println("queue sizeWhileBlocked=" + queue.size()
            + " peekIsPolled=" + (queue.peek() == polledTask));
        Runnable polled = queue.poll();
        final boolean[] offeredRan = {false};
        CountDownLatch offeredDone = new CountDownLatch(1);
        queue.offer(() -> {
            offeredRan[0] = true;
            offeredDone.countDown();
        });
        queuedRelease.countDown();
        offeredDone.await();
        System.out.println("queue prefilledRan=" + prefilledRan[0]
            + " polledSame=" + (polled == polledTask)
            + " polledRan=" + polledRan[0]
            + " offeredRan=" + offeredRan[0]
            + " sizeAfter=" + queue.size());
        queued.shutdown();
        System.out.println("queue await=" + queued.awaitTermination(5, TimeUnit.SECONDS));

        // Phaser parties, arrival, phase advance, deregistration,
        // and termination are real state, not no-ops.
        Phaser phaser = new Phaser(1);
        int registeredPhase = phaser.register();
        int firstArrival = phaser.arrive();
        System.out.println("phaser registerPhase=" + registeredPhase
            + " parties=" + phaser.getRegisteredParties()
            + " arrived=" + phaser.getArrivedParties()
            + " unarrived=" + phaser.getUnarrivedParties()
            + " firstArrival=" + firstArrival);
        int advancedPhase = phaser.arriveAndAwaitAdvance();
        System.out.println("phaser advanced=" + advancedPhase
            + " phase=" + phaser.getPhase()
            + " arrivedAfter=" + phaser.getArrivedParties());
        phaser.bulkRegister(2);
        int bulkParties = phaser.getRegisteredParties();
        int deregisteredPhase = phaser.arriveAndDeregister();
        System.out.println("phaser bulkParties=" + bulkParties
            + " deregisterPhase=" + deregisteredPhase
            + " partiesAfter=" + phaser.getRegisteredParties());
        phaser.forceTermination();
        System.out.println("phaser terminated=" + phaser.isTerminated()
            + " arriveAfterTerminationNegative=" + (phaser.arrive() < 0));
        Phaser solo = new Phaser(1);
        solo.arriveAndDeregister();
        System.out.println("phaser soloTerminated=" + solo.isTerminated()
            + " soloPhaseNegative=" + (solo.getPhase() < 0));

        // Chunked digest completion shape used by signing tools:
        // bounded pool, small queue, caller-runs rejection, workers
        // claim chunks from a shared atomic supplier and write chunk
        // digests into a shared concat array, completion is awaited
        // only through a Phaser, then the pool is shut down hard.
        // A no-op Phaser lets the caller read the concat array
        // before any worker has written it.
        byte[] concatInline = new byte[5 + CHUNKS * 32];
        concatInline[0] = 0x5a;
        concatInline[1] = (byte) CHUNKS;
        for (int i = 0; i < CHUNKS; i++) {
            System.arraycopy(inline[i], 0, concatInline, 5 + i * 32, 32);
        }
        String concatExpected = hex(MessageDigest.getInstance("SHA-256").digest(concatInline));
        for (int round = 0; round < 3; round++) {
            byte[] concat = new byte[5 + CHUNKS * 32];
            concat[0] = 0x5a;
            concat[1] = (byte) CHUNKS;
            AtomicInteger nextChunk = new AtomicInteger(0);
            int parallelism = Math.min(32, Runtime.getRuntime().availableProcessors());
            ExecutorService phaserPool = new ThreadPoolExecutor(parallelism, parallelism,
                0L, TimeUnit.MILLISECONDS, new ArrayBlockingQueue<Runnable>(4),
                new ThreadPoolExecutor.CallerRunsPolicy());
            Phaser tasks = new Phaser(1);
            for (int i = 0; i < parallelism; i++) {
                Runnable task = () -> {
                    try {
                        MessageDigest md = MessageDigest.getInstance("SHA-256");
                        byte[] prefix = new byte[5];
                        prefix[0] = (byte) 0xa5;
                        prefix[1] = (byte) CHUNK;
                        prefix[2] = (byte) (CHUNK >>> 8);
                        prefix[3] = (byte) (CHUNK >>> 16);
                        prefix[4] = (byte) (CHUNK >>> 24);
                        int index;
                        while ((index = nextChunk.getAndIncrement()) < CHUNKS) {
                            ByteBuffer buffer = ByteBuffer.allocate(CHUNK);
                            buffer.put(data, index * CHUNK, CHUNK);
                            buffer.rewind();
                            md.update(prefix, 0, 5);
                            md.update(buffer);
                            md.digest(concat, 5 + index * 32, 32);
                        }
                    } catch (Exception e) {
                        throw new IllegalStateException(e);
                    }
                    tasks.arriveAndDeregister();
                };
                tasks.register();
                phaserPool.execute(task);
            }
            tasks.arriveAndAwaitAdvance();
            phaserPool.shutdownNow();
            MessageDigest top = MessageDigest.getInstance("SHA-256");
            System.out.println("chunk phaser" + round + " match="
                + hex(top.digest(concat)).equals(concatExpected));
        }
        System.out.println("done");
    }
}
