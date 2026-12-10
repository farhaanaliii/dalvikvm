import java.lang.ref.PhantomReference;
import java.lang.ref.ReferenceQueue;
import java.lang.ref.SoftReference;
import java.lang.ref.WeakReference;
import java.util.WeakHashMap;
public class WeakReferenceBehavior {
    public static void main(String[] args) {
        Object referent = new Object();
        WeakReference<Object> weak = new WeakReference<>(referent);
        System.out.println("weak same=" + (weak.get() == referent) + " notNull=" + (weak.get() != null));
        weak.clear();
        System.out.println("weak afterClear=" + weak.get());

        Object softReferent = new Object();
        SoftReference<Object> soft = new SoftReference<>(softReferent);
        System.out.println("soft same=" + (soft.get() == softReferent) + " notNull=" + (soft.get() != null));

        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        System.out.println("queue pollEmpty=" + queue.poll());
        Object phantomReferent = new Object();
        PhantomReference<Object> phantom = new PhantomReference<>(phantomReferent, queue);
        System.out.println("phantom get=" + phantom.get() + " referentHeld=" + (phantomReferent != null));

        Object queuedReferent = new Object();
        WeakReference<Object> queued = new WeakReference<>(queuedReferent, queue);
        System.out.println("queued getSame=" + (queued.get() == queuedReferent) + " enqueue=" + queued.enqueue());
        System.out.println("queue pollSame=" + (queue.poll() == queued) + " pollAgain=" + queue.poll());

        String keyOne = new String("alpha");
        String keyTwo = new String("beta");
        WeakHashMap<String, Integer> map = new WeakHashMap<>();
        System.out.println("map putOne=" + map.put(keyOne, 1) + " putTwo=" + map.put(keyTwo, 2) + " size=" + map.size());
        System.out.println("map getOne=" + map.get(keyOne) + " getTwo=" + map.get(keyTwo) + " containsOne=" + map.containsKey(keyOne) + " containsMissing=" + map.containsKey(new String("gamma")));
        System.out.println("map removeOne=" + map.remove(keyOne) + " size=" + map.size() + " containsOne=" + map.containsKey(keyOne) + " getOne=" + map.get(keyOne) + " getTwo=" + map.get(keyTwo));
        System.out.println("map removeMissing=" + map.remove(keyOne) + " size=" + map.size());

        Object[] holder = makeDeadRefs();
        WeakReference<Object> deadWeak = (WeakReference<Object>) holder[0];
        ReferenceQueue<Object> deadQueue = (ReferenceQueue<Object>) holder[1];
        WeakHashMap<Object, Integer> deadMap = (WeakHashMap<Object, Integer>) holder[2];
        holder = null;
        for (int i = 0; i < 20000; i++) {
            new Object();
        }
        System.gc();
        Object polled = null;
        for (int i = 0; i < 100 && polled == null; i++) {
            polled = deadQueue.poll();
            if (polled == null) {
                System.gc();
                try {
                    Thread.sleep(10);
                } catch (InterruptedException e) {
                }
            }
        }
        System.out.println("deadWeak get=" + deadWeak.get() + " pollSame=" + (polled == deadWeak));
        System.out.println("deadMap size=" + deadMap.size() + " isEmpty=" + deadMap.isEmpty());

        String built = new String("interned-value");
        String interned = built.intern();
        System.out.println("intern same=" + (interned == new String("interned-value").intern()) + " equals=" + interned.equals(built) + " literalSame=" + (interned == "interned-value"));
    }
    static Object[] makeDeadRefs() {
        Object dead = new Object();
        ReferenceQueue<Object> deadQueue = new ReferenceQueue<>();
        WeakReference<Object> deadWeak = new WeakReference<>(dead, deadQueue);
        Object deadKey = new Object();
        WeakHashMap<Object, Integer> deadMap = new WeakHashMap<>();
        deadMap.put(deadKey, 7);
        return new Object[] {deadWeak, deadQueue, deadMap};
    }
}
