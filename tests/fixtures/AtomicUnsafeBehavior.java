import java.lang.reflect.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.concurrent.atomic.*;

public class AtomicUnsafeBehavior {
    static class Holder {
        volatile long lv = 5;
        volatile int iv = 3;
        volatile Object ref = "init";
    }

    static class Note extends AbstractMap.SimpleImmutableEntry<String, Integer> {
        final String tag;
        Note(String k, Integer v, String tag) {
            super(k, v);
            this.tag = tag;
        }
    }

    static class LinkQueue extends AbstractQueue<String> {
        final List<String> items = new ArrayList<>();
        public boolean offer(String s) {
            items.add(s);
            return true;
        }
        public String peek() {
            return items.isEmpty() ? null : items.get(0);
        }
        public String poll() {
            return items.isEmpty() ? null : items.remove(0);
        }
        public Iterator<String> iterator() {
            return items.iterator();
        }
        public int size() {
            return items.size();
        }
    }

    static class PutMap extends AbstractMap<String, Integer> {
        final Map<String, Integer> map = new LinkedHashMap<>();
        final Map<Integer, String> inverse = new LinkedHashMap<>();
        public Integer put(String k, Integer v) {
            inverse.put(v, k);
            return map.put(k, v);
        }
        public Set<Map.Entry<String, Integer>> entrySet() {
            return map.entrySet();
        }
    }

    static class MyTask extends FutureTask<Integer> {
        MyTask(Callable<Integer> c) {
            super(c);
        }
    }

    static class MyExec extends AbstractExecutorService {
        boolean shutdown;
        public void execute(Runnable r) {
            r.run();
        }
        protected <T> RunnableFuture<T> newTaskFor(Callable<T> c) {
            @SuppressWarnings("unchecked")
            RunnableFuture<T> task = (RunnableFuture<T>) new MyTask((Callable<Integer>) c);
            return task;
        }
        public void shutdown() {
            shutdown = true;
        }
        public List<Runnable> shutdownNow() {
            shutdown = true;
            return Collections.emptyList();
        }
        public boolean isShutdown() {
            return shutdown;
        }
        public boolean isTerminated() {
            return shutdown;
        }
        public boolean awaitTermination(long t, TimeUnit u) {
            return true;
        }
    }

    public static void main(String[] args) throws Exception {
        AtomicLongArray la = new AtomicLongArray(3);
        la.set(1, 1234567890123L);
        System.out.println("la=" + la.length() + "," + la.get(1) + "," + la.getAndIncrement(1) + "," + la.get(1));
        System.out.println("laCas=" + la.compareAndSet(1, 1234567890124L, 7L) + "," + la.get(1));
        AtomicIntegerArray ia = new AtomicIntegerArray(new int[] {5, 6});
        System.out.println("ia=" + ia.length() + "," + ia.addAndGet(0, 2) + "," + ia);
        AtomicReferenceArray<String> ra = new AtomicReferenceArray<>(2);
        ra.set(0, "hi");
        System.out.println("ra=" + ra.length() + "," + ra.get(0) + "," + ra);
        try {
            la.get(9);
            System.out.println("laOob=none");
        } catch (IndexOutOfBoundsException e) {
            System.out.println("laOob=IndexOutOfBoundsException");
        }

        Holder h = new Holder();
        AtomicLongFieldUpdater<Holder> lu = AtomicLongFieldUpdater.newUpdater(Holder.class, "lv");
        System.out.println("lu=" + lu.get(h) + "," + lu.getAndAdd(h, 2) + "," + lu.get(h));
        AtomicIntegerFieldUpdater<Holder> iu = AtomicIntegerFieldUpdater.newUpdater(Holder.class, "iv");
        System.out.println("iu=" + iu.incrementAndGet(h));
        AtomicReferenceFieldUpdater<Holder, Object> ru =
            AtomicReferenceFieldUpdater.newUpdater(Holder.class, Object.class, "ref");
        System.out.println("ru=" + ru.compareAndSet(h, "init", "next") + "," + ru.get(h));
        try {
            AtomicLongFieldUpdater.newUpdater(Holder.class, "missing");
            System.out.println("luMissing=none");
        } catch (RuntimeException e) {
            System.out.println("luMissing=RuntimeException");
        }

        Field f = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
        f.setAccessible(true);
        Object unsafe = f.get(null);
        Class<?> uc = unsafe.getClass();
        long lvOff = (Long) uc.getMethod("objectFieldOffset", Field.class)
            .invoke(unsafe, Holder.class.getDeclaredField("lv"));
        long ivOff = (Long) uc.getMethod("objectFieldOffset", Field.class)
            .invoke(unsafe, Holder.class.getDeclaredField("iv"));
        long refOff = (Long) uc.getMethod("objectFieldOffset", Field.class)
            .invoke(unsafe, Holder.class.getDeclaredField("ref"));
        Method casLong = uc.getMethod("compareAndSwapLong", Object.class, long.class, long.class, long.class);
        Method getLong = uc.getMethod("getLongVolatile", Object.class, long.class);
        Method casInt = uc.getMethod("compareAndSwapInt", Object.class, long.class, int.class, int.class);
        Method getObject = uc.getMethod("getObjectVolatile", Object.class, long.class);
        Method putObject = uc.getMethod("putObjectVolatile", Object.class, long.class, Object.class);
        System.out.println("unsafeLong=" + getLong.invoke(unsafe, h, lvOff)
            + "," + casLong.invoke(unsafe, h, lvOff, 7L, 9L) + "," + h.lv);
        System.out.println("unsafeInt=" + casInt.invoke(unsafe, h, ivOff, 4, 6) + "," + h.iv);
        putObject.invoke(unsafe, h, refOff, "unsafeRef");
        System.out.println("unsafeRef=" + getObject.invoke(unsafe, h, refOff));
        int base = (Integer) uc.getMethod("arrayBaseOffset", Class.class).invoke(unsafe, long[].class);
        int scale = (Integer) uc.getMethod("arrayIndexScale", Class.class).invoke(unsafe, long[].class);
        long[] arr = {10L, 20L};
        Method putLong = uc.getMethod("putLongVolatile", Object.class, long.class, long.class);
        putLong.invoke(unsafe, arr, (long) base + scale, 25L);
        System.out.println("unsafeArr=" + arr[0] + "," + arr[1] + "," + (scale == 8));

        Iterable<Integer> it = Arrays.asList(1, 2, 3);
        Iterator<Integer> iter = it.iterator();
        System.out.println("iterable=" + iter.next() + "," + iter.next());

        LinkQueue q = new LinkQueue();
        q.add("a");
        q.add("b");
        System.out.println("queue=" + q.peek() + "," + q.poll() + "," + q.size());

        PutMap pm = new PutMap();
        pm.putAll(Map.of("x", 1));
        System.out.println("putAll=" + pm + "," + pm.inverse);

        Note note = new Note("k", 42, "tagged");
        System.out.println("note=" + note.getKey() + "," + note.getValue() + "," + note.tag);

        MyExec exec = new MyExec();
        Future<Integer> fut = exec.submit(() -> 21);
        System.out.println("exec=" + fut.getClass().getSimpleName() + "," + fut.get());
    }
}
