import java.util.Calendar;
import java.util.GregorianCalendar;

public class CalendarWeeksBehavior {
    static void show(int y, int mo, int d) {
        Calendar c = new GregorianCalendar(y, mo, d, 12, 0, 0);
        c.set(Calendar.MILLISECOND, 0);
        System.out.println(y + "-" + (mo + 1) + "-" + d
            + " ERAmax=" + c.getActualMaximum(Calendar.ERA)
            + " YEARmax=" + c.getActualMaximum(Calendar.YEAR)
            + " WOYmax=" + c.getActualMaximum(Calendar.WEEK_OF_YEAR)
            + " WOMmax=" + c.getActualMaximum(Calendar.WEEK_OF_MONTH)
            + " DOWIMmax=" + c.getActualMaximum(Calendar.DAY_OF_WEEK_IN_MONTH)
            + " WOY=" + c.get(Calendar.WEEK_OF_YEAR)
            + " WOM=" + c.get(Calendar.WEEK_OF_MONTH)
            + " DOWIM=" + c.get(Calendar.DAY_OF_WEEK_IN_MONTH)
            + " ERAmin=" + c.getActualMinimum(Calendar.ERA));
    }

    public static void main(String[] args) {
        for (int y = 2019; y <= 2027; y++) {
            show(y, 6, 15);
            show(y, 11, 28);
            show(y, 11, 31);
            show(y, 0, 1);
        }
        show(2023, 11, 31);
        show(2024, 0, 1);
        show(2022, 0, 1);
        show(2022, 11, 31);
        show(2023, 0, 1);
        show(2023, 0, 29);
        show(2023, 0, 30);
        show(2023, 0, 31);
        show(2023, 1, 28);
        show(2024, 1, 29);
    }
}
