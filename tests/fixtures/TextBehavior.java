import java.text.*;
import java.util.*;

public class TextBehavior {
    interface RT {
        void run() throws Exception;
    }

    static void t(String name, RT r) {
        try {
            r.run();
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName());
        }
    }

    public static void main(String[] args) throws Exception {
        TimeZone utc = TimeZone.getTimeZone("UTC");
        SimpleDateFormat sdf = new SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US);
        sdf.setTimeZone(utc);
        Date d = new Date(1700000000000L);
        System.out.println("sdf: " + sdf.format(d));
        System.out.println("sdf parse: " + sdf.parse("2023-11-14 22:13:20").getTime());
        SimpleDateFormat sdf2 = new SimpleDateFormat("EEE, MMM d, ''yy", Locale.US);
        sdf2.setTimeZone(utc);
        System.out.println("sdf2: " + sdf2.format(d));
        SimpleDateFormat sdf3 = new SimpleDateFormat("h:mm a", Locale.US);
        sdf3.setTimeZone(utc);
        System.out.println("sdf3: " + sdf3.format(d));
        t("sdf bad parse", () -> sdf.parse("not a date"));
        SimpleDateFormat sdf4 = new SimpleDateFormat("yyyy-DDD", Locale.US);
        sdf4.setTimeZone(utc);
        System.out.println("sdf4 doy: " + sdf4.format(d));
        System.out.println("tz id: " + utc.getID() + " offset: " + utc.getOffset(1700000000000L));
        System.out.println("tz display: " + TimeZone.getTimeZone("GMT+02:00").getID());

        long jan = 1705320000000L;
        long jul = 1721044800000L;
        String[] zones = {"America/New_York", "Europe/London", "Asia/Karachi", "Australia/Sydney"};
        for (String zid : zones) {
            TimeZone z = TimeZone.getTimeZone(zid);
            System.out.println("tz " + zid + " raw: " + z.getRawOffset() + " jan: " + z.getOffset(jan) + " jul: " + z.getOffset(jul));
            GregorianCalendar zc = new GregorianCalendar(z);
            zc.setTimeInMillis(jan);
            System.out.println("tz cal jan " + zid + ": " + zc.get(Calendar.HOUR_OF_DAY) + " zo=" + zc.get(Calendar.ZONE_OFFSET) + " dst=" + zc.get(Calendar.DST_OFFSET));
            zc.setTimeInMillis(jul);
            System.out.println("tz cal jul " + zid + ": " + zc.get(Calendar.HOUR_OF_DAY) + " zo=" + zc.get(Calendar.ZONE_OFFSET) + " dst=" + zc.get(Calendar.DST_OFFSET));
            SimpleDateFormat zf = new SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US);
            zf.setTimeZone(z);
            System.out.println("tz sdf " + zid + ": " + zf.format(new Date(jan)) + " | " + zf.format(new Date(jul)));
        }
        Calendar nyc = Calendar.getInstance(TimeZone.getTimeZone("America/New_York"), Locale.US);
        nyc.setTimeInMillis(jul);
        System.out.println("tz getInstance ny jul: " + nyc.get(Calendar.HOUR_OF_DAY) + " dst=" + nyc.get(Calendar.DST_OFFSET));

        Calendar cal = Calendar.getInstance(utc, Locale.US);
        cal.setTime(d);
        System.out.println("cal: " + cal.get(Calendar.YEAR) + "-" + (cal.get(Calendar.MONTH) + 1) + "-" + cal.get(Calendar.DAY_OF_MONTH) + " " + cal.get(Calendar.HOUR_OF_DAY) + ":" + cal.get(Calendar.MINUTE) + ":" + cal.get(Calendar.SECOND) + " dow=" + cal.get(Calendar.DAY_OF_WEEK) + " doy=" + cal.get(Calendar.DAY_OF_YEAR));
        cal.add(Calendar.DAY_OF_MONTH, 40);
        System.out.println("cal add: " + sdf.format(cal.getTime()));
        cal.add(Calendar.MONTH, -14);
        System.out.println("cal add2: " + sdf.format(cal.getTime()));
        Calendar cal2 = Calendar.getInstance(utc, Locale.US);
        cal2.set(2024, 1, 29, 12, 0, 0);
        System.out.println("cal leap: " + sdf.format(cal2.getTime()));
        System.out.println("cal compare: " + cal.compareTo(cal2) + " " + cal2.compareTo(cal));
        System.out.println("cal max day: " + cal2.getActualMaximum(Calendar.DAY_OF_MONTH));
        cal2.roll(Calendar.MONTH, 1);
        System.out.println("cal roll: " + sdf.format(cal2.getTime()));

        DecimalFormat df = new DecimalFormat("#,##0.00", DecimalFormatSymbols.getInstance(Locale.US));
        System.out.println("df: " + df.format(1234567.891));
        System.out.println("df neg: " + df.format(-42.5));
        System.out.println("df round: " + df.format(0.125) + " " + df.format(0.375));
        DecimalFormat df2 = new DecimalFormat("0.0%", DecimalFormatSymbols.getInstance(Locale.US));
        System.out.println("df pct: " + df2.format(0.856));
        DecimalFormat df3 = new DecimalFormat("00000", DecimalFormatSymbols.getInstance(Locale.US));
        System.out.println("df pad: " + df3.format(42));
        DecimalFormat df4 = new DecimalFormat("#.##", DecimalFormatSymbols.getInstance(Locale.US));
        System.out.println("df opt: " + df4.format(3.14159) + " " + df4.format(3.0));
        t("df parse", () -> System.out.println("df parse: " + df.parse("1,234,567.89")));
        NumberFormat nf = NumberFormat.getInstance(Locale.US);
        System.out.println("nf: " + nf.format(1234567.891));
        NumberFormat cf = NumberFormat.getCurrencyInstance(Locale.US);
        System.out.println("cf: " + cf.format(1234.5));
        NumberFormat pf = NumberFormat.getPercentInstance(Locale.US);
        System.out.println("pf: " + pf.format(0.856));

        MessageFormat mf = new MessageFormat("{0} has {1} messages, {0}!", Locale.US);
        System.out.println("mf: " + mf.format(new Object[]{"bob", 5}));
        MessageFormat mf2 = new MessageFormat("{0,number,#,##0.0} kg", Locale.US);
        System.out.println("mf2: " + mf2.format(new Object[]{1234.56}));
        System.out.println("mf quote: " + new MessageFormat("it''s {0}", Locale.US).format(new Object[]{"ok"}));

        String pat = "yyyy-MM-dd";
        System.out.println("pattern roundtrip: " + new SimpleDateFormat(pat, Locale.US).toPattern());

        GregorianCalendar gc = new GregorianCalendar(utc, Locale.US);
        gc.setTime(d);
        System.out.println("gc leap 2024: " + gc.isLeapYear(2024) + " " + gc.isLeapYear(2023) + " " + gc.isLeapYear(2000) + " " + gc.isLeapYear(1900));
    }
}
