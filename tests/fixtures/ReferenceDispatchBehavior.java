import java.lang.ref.PhantomReference;
import java.lang.ref.Reference;
import java.lang.ref.ReferenceQueue;
import java.lang.ref.SoftReference;
import java.lang.ref.WeakReference;
import java.lang.reflect.Field;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Type;
import java.util.List;
import java.util.Map;

public class ReferenceDispatchBehavior {
    public List<String> names;
    public Map<String, Integer> counts;

    static class MyWeak extends WeakReference<String> {
        MyWeak(String referent, ReferenceQueue<String> queue) {
            super(referent, queue);
        }
    }

    static class MySoft extends SoftReference<String> {
        MySoft(String referent, ReferenceQueue<String> queue) {
            super(referent, queue);
        }
    }

    public static void main(String[] args) throws Exception {
        String weakTarget = new String("weak-target");
        String softTarget = new String("soft-target");
        String phantomTarget = new String("phantom-target");
        String subTarget = new String("sub-target");

        ReferenceQueue<String> weakQueue = new ReferenceQueue<String>();
        WeakReference<String> weak = new WeakReference<String>(weakTarget, weakQueue);
        System.out.println("weak get=" + weak.get() + " enqueued=" + weak.isEnqueued()
            + " enqueue=" + weak.enqueue() + " isEnqueued=" + weak.isEnqueued()
            + " enqueueAgain=" + weak.enqueue() + " pollSame=" + (weakQueue.poll() == weak));
        weak.clear();
        System.out.println("weak cleared get=" + weak.get());

        ReferenceQueue<String> softQueue = new ReferenceQueue<String>();
        SoftReference<String> soft = new SoftReference<String>(softTarget, softQueue);
        System.out.println("soft get=" + soft.get() + " enqueued=" + soft.isEnqueued()
            + " enqueue=" + soft.enqueue() + " isEnqueued=" + soft.isEnqueued()
            + " pollSame=" + (softQueue.poll() == soft));
        soft.clear();
        System.out.println("soft cleared get=" + soft.get());

        ReferenceQueue<String> phantomQueue = new ReferenceQueue<String>();
        PhantomReference<String> phantom = new PhantomReference<String>(phantomTarget, phantomQueue);
        System.out.println("phantom get=" + phantom.get() + " enqueued=" + phantom.isEnqueued()
            + " enqueue=" + phantom.enqueue() + " isEnqueued=" + phantom.isEnqueued()
            + " pollSame=" + (phantomQueue.poll() == phantom));
        phantom.clear();
        System.out.println("phantom cleared get=" + phantom.get());

        WeakReference<String> noQueue = new WeakReference<String>(weakTarget);
        System.out.println("noQueue enqueue=" + noQueue.enqueue()
            + " isEnqueued=" + noQueue.isEnqueued());

        ReferenceQueue<String> subQueue = new ReferenceQueue<String>();
        MyWeak sub = new MyWeak(subTarget, subQueue);
        System.out.println("sub get=" + sub.get() + " enqueued=" + sub.isEnqueued()
            + " enqueue=" + sub.enqueue() + " isEnqueued=" + sub.isEnqueued()
            + " pollSame=" + (subQueue.poll() == sub));
        sub.clear();
        System.out.println("sub cleared get=" + sub.get());

        MySoft subSoft = new MySoft(softTarget, new ReferenceQueue<String>());
        System.out.println("subSoft get=" + subSoft.get() + " enqueue=" + subSoft.enqueue()
            + " isEnqueued=" + subSoft.isEnqueued());
        subSoft.clear();
        System.out.println("subSoft cleared get=" + subSoft.get());

        Reference<String> asReference = new WeakReference<String>(weakTarget);
        System.out.println("asReference get=" + asReference.get());
        asReference.clear();
        System.out.println("asReference cleared get=" + asReference.get());

        Field namesField = ReferenceDispatchBehavior.class.getField("names");
        Type namesType = namesField.getGenericType();
        ParameterizedType namesParam = (ParameterizedType) namesType;
        System.out.println("names typeName=" + namesParam.getTypeName()
            + " viaType=" + namesType.getTypeName()
            + " raw=" + ((Class<?>) namesParam.getRawType()).getSimpleName());
        Field countsField = ReferenceDispatchBehavior.class.getField("counts");
        ParameterizedType countsParam = (ParameterizedType) countsField.getGenericType();
        System.out.println("counts typeName=" + countsParam.getTypeName());
        System.out.println("keep=" + weakTarget + "," + softTarget + "," + phantomTarget + "," + subTarget);
        System.out.println("done");
    }
}
