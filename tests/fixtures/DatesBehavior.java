import java.time.*;
import java.time.format.*;
import java.time.temporal.*;
import java.util.*;

public class DatesBehavior {
    interface R { void run() throws Exception; }
    static void p(String l, Object v) { System.out.println(l + "=" + v); }
    static void t(String l, R b) {
        try { b.run(); } catch (Throwable e) {
            System.out.println(l + " EX " + e.getClass().getName() + ":" + e.getMessage());
        }
    }
    public static void main(String[] a) {
        LocalDate d = LocalDate.of(2024, 2, 29);
        p("leap", d); p("leapPlusYear", d.plusYears(1)); p("leapPlus4", d.plusYears(4));
        p("monthEnd", LocalDate.of(2023,1,31).plusMonths(1));
        p("monthEnd2", LocalDate.of(2024,1,31).plusMonths(1));
        p("dow", d.getDayOfWeek()); p("doy", d.getDayOfYear()); p("epochDay", d.toEpochDay());
        p("fromEpoch", LocalDate.ofEpochDay(0)); p("fromEpochNeg", LocalDate.ofEpochDay(-1));
        p("parse", LocalDate.parse("2024-02-29"));
        t("parseBadDay", () -> p("x", LocalDate.parse("2023-02-29")));
        t("parseBadFmt", () -> p("x", LocalDate.parse("29/02/2024")));
        t("ofBad", () -> p("x", LocalDate.of(2024, 13, 1)));
        t("ofBadDay", () -> p("x", LocalDate.of(2024, 4, 31)));
        p("until", LocalDate.of(2024,1,1).until(LocalDate.of(2024,3,1), ChronoUnit.DAYS));
        p("period", Period.between(LocalDate.of(2023,1,31), LocalDate.of(2024,3,1)));
        p("periodParse", Period.parse("P1Y2M3D")); p("periodNeg", Period.of(1,-2,3).normalized());
        LocalTime tm = LocalTime.of(23, 59, 58);
        p("timePlus", tm.plusSeconds(5)); p("timeNano", LocalTime.of(1,2,3,123456789));
        p("timeParse", LocalTime.parse("12:30:45.123"));
        t("timeBad", () -> p("x", LocalTime.of(24,0)));
        t("timeParseBad", () -> p("x", LocalTime.parse("25:00")));
        p("duration", Duration.parse("PT2H30M")); p("durNeg", Duration.ofMinutes(-90));
        p("durParts", Duration.ofSeconds(90061).toHours() + "/" + Duration.ofSeconds(90061).toMinutesPart());
        t("durBad", () -> p("x", Duration.parse("2 hours")));
        LocalDateTime ldt = LocalDateTime.of(2024,3,10,2,30);
        ZoneId ny = ZoneId.of("America/New_York");
        p("dstGap", ldt.atZone(ny)); p("dstGapOffset", ldt.atZone(ny).getOffset());
        LocalDateTime fall = LocalDateTime.of(2024,11,3,1,30);
        p("dstOverlap", fall.atZone(ny)); p("dstOverlapEarlier", fall.atZone(ny).withEarlierOffsetAtOverlap().getOffset());
        p("dstOverlapLater", fall.atZone(ny).withLaterOffsetAtOverlap().getOffset());
        ZoneId karachi = ZoneId.of("Asia/Karachi");
        p("karachiOffset", ZonedDateTime.of(2024,6,1,12,0,0,0,karachi).getOffset());
        p("londonWinter", ZonedDateTime.of(2024,1,15,12,0,0,0,ZoneId.of("Europe/London")).getOffset());
        p("londonSummer", ZonedDateTime.of(2024,7,15,12,0,0,0,ZoneId.of("Europe/London")).getOffset());
        t("zoneBad", () -> p("x", ZoneId.of("Mars/Olympus")));
        p("offsetParse", ZoneOffset.of("+05:30")); p("offsetTotal", ZoneOffset.of("-04:00").getTotalSeconds());
        t("offsetBad", () -> p("x", ZoneOffset.of("+19:00")));
        Instant inst = Instant.ofEpochSecond(1700000000L, 123456789);
        p("instant", inst); p("instantMilli", inst.toEpochMilli());
        p("instantParse", Instant.parse("2024-01-01T00:00:00Z"));
        t("instantBad", () -> p("x", Instant.parse("2024-01-01")));
        p("instantPlus", inst.plus(Duration.ofDays(1)));
        p("instantZone", inst.atZone(karachi).toLocalDateTime());
        t("instantOverflow", () -> p("x", Instant.MAX.plusSeconds(1)));
        p("ldtParse", LocalDateTime.parse("2024-02-29T23:59:58"));
        p("odtParse", OffsetDateTime.parse("2024-02-29T12:00:00+05:00"));
        p("odtOffsetChange", OffsetDateTime.parse("2024-02-29T12:00:00+05:00").withOffsetSameInstant(ZoneOffset.UTC));
        DateTimeFormatter f = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm", Locale.ROOT);
        p("fmt", f.format(ldt)); p("fmtParse", LocalDateTime.parse("2024-03-10 02:30", f));
        DateTimeFormatter f2 = DateTimeFormatter.ofPattern("dd MMM yyyy", Locale.ENGLISH);
        p("fmtMonth", f2.format(d)); p("fmtMonthParse", LocalDate.parse("29 Feb 2024", f2));
        t("fmtStrict", () -> p("x", LocalDate.parse("2023-02-29",
            DateTimeFormatter.ISO_LOCAL_DATE.withResolverStyle(ResolverStyle.STRICT))));
        p("fmtSmart", LocalDate.parse("2023-02-29",
            DateTimeFormatter.ISO_LOCAL_DATE.withResolverStyle(ResolverStyle.SMART)));
        p("yearMonth", YearMonth.of(2024,2).lengthOfMonth());
        p("yearLeap", Year.of(2000).isLeap() + "/" + Year.of(1900).isLeap());
        p("monthDay", MonthDay.of(2,29).isValidYear(2023));
        p("trunc", ldt.truncatedTo(ChronoUnit.HOURS));
        p("adjuster", d.with(TemporalAdjusters.lastDayOfMonth()));
        p("adjusterNext", d.with(TemporalAdjusters.next(DayOfWeek.MONDAY)));
        p("weekFields", d.get(WeekFields.ISO.weekOfWeekBasedYear()));
        // legacy
        Date date = new Date(1700000000000L);
        p("dateTime", date.getTime()); p("dateInstant", date.toInstant());
        p("dateBefore", new Date(0).before(date));
        Calendar cal = Calendar.getInstance(TimeZone.getTimeZone("UTC"), Locale.ROOT);
        cal.setTimeInMillis(1700000000000L);
        p("calFields", cal.get(Calendar.YEAR) + "-" + (cal.get(Calendar.MONTH)+1) + "-" + cal.get(Calendar.DAY_OF_MONTH)
            + " " + cal.get(Calendar.HOUR_OF_DAY) + ":" + cal.get(Calendar.MINUTE));
        cal.add(Calendar.MONTH, 1); p("calAddMonth", cal.getTimeInMillis());
        Calendar cal2 = Calendar.getInstance(TimeZone.getTimeZone("America/New_York"), Locale.ROOT);
        cal2.clear(); cal2.set(2024, 2, 10, 2, 30, 0);
        p("calDstGap", cal2.getTimeInMillis() + "/" + cal2.get(Calendar.HOUR_OF_DAY));
        Calendar lenient = Calendar.getInstance(TimeZone.getTimeZone("UTC"), Locale.ROOT);
        lenient.clear(); lenient.set(2024, 0, 32);
        p("calLenient", lenient.get(Calendar.YEAR) + "-" + (lenient.get(Calendar.MONTH)+1) + "-" + lenient.get(Calendar.DAY_OF_MONTH));
        Calendar strict = Calendar.getInstance(TimeZone.getTimeZone("UTC"), Locale.ROOT);
        strict.setLenient(false); strict.clear(); strict.set(2024, 0, 32);
        t("calStrict", () -> p("x", strict.getTimeInMillis()));
        p("tzOffset", TimeZone.getTimeZone("Asia/Karachi").getRawOffset());
        p("tzDst", TimeZone.getTimeZone("America/New_York").useDaylightTime());
        p("tzBadId", TimeZone.getTimeZone("Nope/Nope").getID());
        java.text.SimpleDateFormat sdf = new java.text.SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.ROOT);
        sdf.setTimeZone(TimeZone.getTimeZone("UTC"));
        p("sdfFmt", sdf.format(date));
        t("sdfParse", () -> p("sdfParse", sdf.parse("2024-02-29 12:00:00").getTime()));
        t("sdfParseBad", () -> p("x", sdf.parse("not a date").getTime()));
        p("sqlDate", java.sql.Date.valueOf("2024-02-29").toLocalDate());
        t("sqlDateBad", () -> p("x", java.sql.Date.valueOf("2023-02-29")));
        p("overflowPlus", LocalDate.MAX.minusDays(1).plusDays(1));
        t("overflowBad", () -> p("x", LocalDate.MAX.plusDays(1)));
        p("compare", d.compareTo(LocalDate.of(2024,3,1)));
        p("hashEq", d.equals(LocalDate.of(2024,2,29)));
    }
}
