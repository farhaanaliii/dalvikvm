import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;

public class AtomicsConsolidationBehavior {
    // Atomic get and arithmetic methods are final in the JDK, so a dex
    // subclass cannot override them from Java source. toString and
    // AtomicBoolean.weakCompareAndSet are the non-final surface.
    static class MyInt extends AtomicInteger {
        MyInt(int v) { super(v); }
        @Override public String toString() { return "myint:" + get(); }
    }

    static class MyBool extends AtomicBoolean {
        MyBool(boolean v) { super(v); }
        @Override public boolean weakCompareAndSet(boolean expect, boolean update) {
            return super.weakCompareAndSet(expect, update);
        }
    }

    static class PlainInt extends AtomicInteger {
        PlainInt(int v) { super(v); }
    }

    public static void main(String[] args) throws Exception {
        AtomicInteger i = new AtomicInteger();
        System.out.println("int default=" + i.get());
        i.set(-5);
        System.out.println("int set=" + i.get() + " intValue=" + i.intValue() + " longValue=" + i.longValue());
        i.lazySet(7);
        System.out.println("int lazySet=" + i.get() + " getAndSet=" + i.getAndSet(10) + " now=" + i.get());
        System.out.println("int cas fail=" + i.compareAndSet(9, 11) + " now=" + i.get());
        System.out.println("int cas ok=" + i.compareAndSet(10, 11) + " now=" + i.get());
        System.out.println("int weak fail=" + i.weakCompareAndSet(10, 12) + " now=" + i.get());
        System.out.println("int weak ok=" + i.weakCompareAndSet(11, 12) + " now=" + i.get());

        AtomicInteger w = new AtomicInteger(Integer.MAX_VALUE);
        System.out.println("int wrap getAndIncrement=" + w.getAndIncrement() + " now=" + w.get());
        System.out.println("int wrap incrementAndGet=" + w.incrementAndGet() + " now=" + w.get());
        w.set(Integer.MIN_VALUE);
        System.out.println("int wrap getAndDecrement=" + w.getAndDecrement() + " now=" + w.get());
        System.out.println("int wrap decrementAndGet=" + w.decrementAndGet() + " now=" + w.get());
        w.set(Integer.MAX_VALUE);
        System.out.println("int getAndAdd=" + w.getAndAdd(2) + " now=" + w.get());
        System.out.println("int addAndGet=" + w.addAndGet(-3) + " now=" + w.get());
        w.set(5);
        System.out.println("int addAndGet extreme=" + w.addAndGet(Integer.MIN_VALUE) + " now=" + w.get());
        System.out.println("int toString=" + new AtomicInteger(-2147483648).toString() + "," + i.toString());

        AtomicBoolean b = new AtomicBoolean();
        System.out.println("bool default=" + b.get());
        b.set(true);
        System.out.println("bool set=" + b.get() + " getAndSet=" + b.getAndSet(false) + " now=" + b.get());
        b.lazySet(true);
        System.out.println("bool lazySet=" + b.get());
        System.out.println("bool cas fail=" + b.compareAndSet(false, false) + " now=" + b.get());
        System.out.println("bool cas ok=" + b.compareAndSet(true, false) + " now=" + b.get());
        System.out.println("bool weak ok=" + b.weakCompareAndSet(false, true) + " now=" + b.get());
        System.out.println("bool weak fail=" + b.weakCompareAndSet(false, false) + " now=" + b.get());
        System.out.println("bool init=" + new AtomicBoolean(true).get() + "," + new AtomicBoolean(false).get());

        AtomicLong l = new AtomicLong();
        System.out.println("long default=" + l.get());
        l.set(-1L);
        System.out.println("long set=" + l.get() + " longValue=" + l.longValue());
        l.lazySet(0x1_0000_0005L);
        System.out.println("long lazySet=" + l.get() + " getAndSet=" + l.getAndSet(-4294967296L) + " now=" + l.get());
        System.out.println("long cas fail=" + l.compareAndSet(0L, 1L) + " now=" + l.get());
        System.out.println("long cas ok=" + l.compareAndSet(-4294967296L, Long.MAX_VALUE) + " now=" + l.get());
        System.out.println("long weak ok=" + l.weakCompareAndSet(Long.MAX_VALUE, Long.MIN_VALUE) + " now=" + l.get());
        System.out.println("long weak fail=" + l.weakCompareAndSet(Long.MAX_VALUE, 0L) + " now=" + l.get());
        System.out.println("long wrap getAndIncrement=" + l.getAndIncrement() + " now=" + l.get());
        l.set(Long.MAX_VALUE);
        System.out.println("long wrap incrementAndGet=" + l.incrementAndGet() + " now=" + l.get());
        System.out.println("long wrap getAndDecrement=" + l.getAndDecrement() + " now=" + l.get());
        l.set(Long.MIN_VALUE);
        System.out.println("long wrap decrementAndGet=" + l.decrementAndGet() + " now=" + l.get());
        l.set(0xffffffffL);
        System.out.println("long getAndAdd carry=" + l.getAndAdd(1L) + " now=" + l.get());
        System.out.println("long addAndGet borrow=" + l.addAndGet(-2L) + " now=" + l.get());
        System.out.println("long addAndGet extreme=" + l.addAndGet(Long.MIN_VALUE) + " now=" + l.get());

        AtomicInteger a1 = new AtomicInteger(1);
        AtomicInteger a2 = new AtomicInteger(1);
        a1.incrementAndGet();
        System.out.println("identity same=" + (a1 == a2) + " a1=" + a1.get() + " a2=" + a2.get());

        MyInt mi = new MyInt(3);
        System.out.println("dex subclass override toString=" + mi.toString() + " inherited incrementAndGet=" + mi.incrementAndGet() + " toString=" + mi.toString());
        PlainInt pi = new PlainInt(4);
        System.out.println("dex subclass inherited get=" + pi.get() + " cas=" + pi.compareAndSet(4, 6) + " now=" + pi.get());
        MyBool mb = new MyBool(false);
        System.out.println("dex subclass override weak=" + mb.weakCompareAndSet(false, true) + " now=" + mb.get());

        AtomicInteger seq = new AtomicInteger(100);
        System.out.println("seq " + seq.getAndAdd(5) + " " + seq.addAndGet(-15) + " " + seq.getAndSet(0)
            + " " + seq.compareAndSet(0, 42) + " " + seq.get());

        AtomicInteger counter = new AtomicInteger(0);
        Thread t = new Thread(() -> {
            for (int k = 0; k < 1000; k++) {
                counter.incrementAndGet();
            }
        });
        t.start();
        t.join();
        System.out.println("thread counter=" + counter.get());

        // Null receiver exception type asserted only: the JDK message
        // names the local slot, the VM message is Android style with a
        // pc. Pre-existing divergence, message held out.
        AtomicInteger nullInt = null;
        try {
            nullInt.get();
            System.out.println("null int get accepted");
        } catch (NullPointerException e) {
            System.out.println("null int get npe");
        }
        AtomicLong nullLong = null;
        try {
            nullLong.set(1L);
            System.out.println("null long set accepted");
        } catch (NullPointerException e) {
            System.out.println("null long set npe");
        }
        AtomicBoolean nullBool = null;
        try {
            nullBool.compareAndSet(false, true);
            System.out.println("null bool cas accepted");
        } catch (NullPointerException e) {
            System.out.println("null bool cas npe");
        }
    }
}
