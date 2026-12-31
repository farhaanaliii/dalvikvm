import java.lang.reflect.Method;
import java.nio.ByteOrder;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.GregorianCalendar;
import java.util.Locale;
import java.util.TimeZone;

public class CalendarReflectBehavior {
    public static String greeting() {
        return "hello";
    }

    public static void main(String[] args) throws Exception {
        ByteOrder nativeOrder = ByteOrder.nativeOrder();
        System.out.println("nativeOrderKnown=" + (nativeOrder == ByteOrder.LITTLE_ENDIAN || nativeOrder == ByteOrder.BIG_ENDIAN));
        System.out.println("recordComponent=" + Class.forName("java.lang.reflect.RecordComponent").getName());

        GregorianCalendar calendar = new GregorianCalendar(TimeZone.getTimeZone("UTC"), Locale.US);
        System.out.println("defaultChange=" + calendar.getGregorianChange().getTime());
        calendar.setGregorianChange(new Date(0L));
        System.out.println("setChange=" + calendar.getGregorianChange().getTime());
        try {
            calendar.setGregorianChange(null);
            System.out.println("nullChange=no-throw");
        } catch (NullPointerException e) {
            System.out.println("nullChange=NullPointerException");
        }

        SimpleDateFormat format = new SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US);
        GregorianCalendar utc = new GregorianCalendar(TimeZone.getTimeZone("UTC"), Locale.US);
        format.setCalendar(utc);
        System.out.println("formatCalendarSame=" + (format.getCalendar() == utc));
        System.out.println("formatZone=" + format.getTimeZone().getID());
        System.out.println("formatted=" + format.format(new Date(1700000000000L)));
        format.setTimeZone(TimeZone.getTimeZone("GMT+02:00"));
        System.out.println("formatZone2=" + format.getTimeZone().getID() + " calendarZone=" + utc.getTimeZone().getID());
        System.out.println("formatted2=" + format.format(new Date(1700000000000L)));

        Method method = CalendarReflectBehavior.class.getMethod("greeting");
        System.out.println("staticInvokeIgnoresTarget=" + method.invoke(method));
        System.out.println("staticInvokeNull=" + method.invoke(null));
    }
}
