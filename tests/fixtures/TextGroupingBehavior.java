import java.text.*;

public class TextGroupingBehavior {
    public static void main(String[] args) {
        DecimalFormat df = new DecimalFormat();
        System.out.println("default grouping=" + df.isGroupingUsed() + " format=" + df.format(1234567));
        df.setGroupingUsed(false);
        System.out.println("off grouping=" + df.isGroupingUsed() + " format=" + df.format(1234567));
        df.setGroupingUsed(true);
        System.out.println("on grouping=" + df.isGroupingUsed() + " format=" + df.format(1234567));
        DecimalFormat plain = new DecimalFormat("0.00");
        System.out.println("plain grouping=" + plain.isGroupingUsed() + " format=" + plain.format(1234567.5));
        plain.setGroupingUsed(true);
        System.out.println("plain on format=" + plain.format(1234567.5));
        NumberFormat nf = NumberFormat.getInstance();
        nf.setGroupingUsed(false);
        System.out.println("nf format=" + nf.format(1234567));
    }
}
