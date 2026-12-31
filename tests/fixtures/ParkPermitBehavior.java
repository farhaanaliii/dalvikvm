import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.locks.LockSupport;

interface Greeter {
    String greet();
}

class AardvarkBase implements Greeter {
    public String greet() {
        return "from base";
    }
}

class MiddleLayer extends AardvarkBase {
}

class LeafLayer extends MiddleLayer {
}

class QuietProblem extends Exception {
    QuietProblem(String message) {
        super(message);
    }
}

public class ParkPermitBehavior {
    public static void main(String[] args) throws Exception {
        System.out.println("wrappers " + new Boolean(true) + " " + new Byte((byte) 3) + " "
            + new Character('x') + " " + new Short((short) 4) + " " + new Integer(5) + " "
            + new Long(6L) + " " + new Float(1.5f) + " " + new Double(2.5));
        System.out.println("wrapper strings " + new Integer("7") + " " + new Long("8")
            + " " + new Double("3.5") + " " + new Boolean("true"));

        System.setProperty("park.long", "0x2a");
        System.setProperty("park.int", "010");
        System.setProperty("park.hash", "#ff");
        System.out.println("getLong " + Long.getLong("park.long", 7L) + " "
            + Long.getLong("park.missing", 7L) + " " + Long.getLong("park.missing") + " "
            + Long.getLong("park.hash", Long.valueOf(1L)));
        System.out.println("getInteger " + Integer.getInteger("park.int", 7) + " "
            + Integer.getInteger("park.missing", 7) + " " + Integer.getInteger("park.missing"));

        ScheduledThreadPoolExecutor pool = new ScheduledThreadPoolExecutor(1);
        System.out.println("policies " + pool.getRemoveOnCancelPolicy() + " "
            + pool.getExecuteExistingDelayedTasksAfterShutdownPolicy() + " "
            + pool.getContinueExistingPeriodicTasksAfterShutdownPolicy());
        pool.setRemoveOnCancelPolicy(true);
        pool.setExecuteExistingDelayedTasksAfterShutdownPolicy(false);
        pool.setContinueExistingPeriodicTasksAfterShutdownPolicy(true);
        System.out.println("policies set " + pool.getRemoveOnCancelPolicy() + " "
            + pool.getExecuteExistingDelayedTasksAfterShutdownPolicy() + " "
            + pool.getContinueExistingPeriodicTasksAfterShutdownPolicy());
        pool.shutdown();

        Thread main = Thread.currentThread();
        LockSupport.unpark(main);
        LockSupport.park();
        System.out.println("permit before park returned");
        Thread waker = new Thread(() -> {
            try {
                Thread.sleep(30);
            } catch (InterruptedException e) {
                throw new RuntimeException(e);
            }
            LockSupport.unpark(main);
        });
        waker.start();
        long start = System.nanoTime();
        LockSupport.parkNanos(10_000_000_000L);
        long elapsedMs = (System.nanoTime() - start) / 1_000_000L;
        System.out.println("parkNanos woke early " + (elapsedMs < 5000));
        waker.join();
        LockSupport.parkUntil(System.currentTimeMillis() - 1000);
        System.out.println("parkUntil past returned");

        Object plain = new StringBuilder("plain");
        Object problem = new QuietProblem("quiet");
        System.out.println("instanceof plain throwable " + (plain instanceof Throwable));
        System.out.println("instanceof plain exception " + (plain instanceof Exception));
        System.out.println("instanceof problem throwable " + (problem instanceof Throwable));
        System.out.println("instanceof problem exception " + (problem instanceof Exception));
        Greeter greeter = new LeafLayer();
        System.out.println("interface dispatch " + greeter.greet());
        System.out.println("superclass " + LeafLayer.class.getSuperclass().getSimpleName()
            + " " + MiddleLayer.class.getSuperclass().getSimpleName());

        Thread thrower = new Thread(() -> {
            try {
                throw new QuietProblem("from thread");
            } catch (QuietProblem e) {
                System.out.println("thread caught " + e.getMessage());
            }
        });
        thrower.start();
        thrower.join();
        System.out.println("done");
    }
}
