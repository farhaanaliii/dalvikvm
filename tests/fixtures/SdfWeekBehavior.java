import java.text.SimpleDateFormat;
import java.util.Calendar;
import java.util.GregorianCalendar;
import java.util.Locale;
import java.util.TimeZone;

public class SdfWeekBehavior {
    public static void main(String[] args) {
        SimpleDateFormat f = new SimpleDateFormat("yyyy-MM-dd EEE w=ww W=W F=F D=D", Locale.US);
        f.setTimeZone(TimeZone.getTimeZone("UTC"));
        Calendar c = new GregorianCalendar(TimeZone.getTimeZone("UTC"));
        int[][] dates = { {2022, 11, 26}, {2022, 11, 31}, {2023, 0, 1}, {2023, 0, 7}, {2023, 0, 8}, {2023, 11, 24},
            {2023, 11, 30}, {2023, 11, 31}, {2024, 0, 1}, {2024, 0, 6}, {2024, 11, 29}, {2024, 11, 31}, {2025, 0, 1},
            {2020, 11, 27}, {2020, 11, 31}, {2021, 0, 1}, {2026, 0, 1}, {2023, 6, 1}, {2023, 6, 31}, {2023, 9, 1},
            {2024, 1, 1}, {2024, 1, 29}, {2023, 0, 29}, {2023, 4, 31}, {2023, 4, 1} };
        for (int[] d : dates) {
            c.clear();
            c.set(d[0], d[1], d[2]);
            System.out.println(f.format(c.getTime()));
        }
    }
}
