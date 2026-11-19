import java.util.Arrays;

public class ArrayCopyStoreBehavior {
    static void t(String label, Object[] src, Object[] dst) {
        String res;
        try {
            System.arraycopy(src, 0, dst, 0, src.length);
            res = "OK dst=" + Arrays.deepToString(dst);
        } catch (ArrayStoreException e) {
            res = "ASE dst=" + Arrays.deepToString(dst);
        }
        System.out.println(label + ": " + res);
    }

    public static void main(String[] args) {
        t("String[]->Object[]", new String[]{"a", "b"}, new Object[2]);
        t("int[]elem->Object[]", new Object[]{new int[]{1, 2}}, new Object[1]);
        t("String[]elem->String[]", new Object[]{new String[]{"x"}}, new String[1]);
        t("String[][]->Object[][]", new String[][]{{"a"}}, new Object[1][]);
        t("Integer[][]->String[][]", new Integer[][]{{7}}, new String[1][]);
        t("int[][]->Object[][]", new int[][]{{1, 2}}, new Object[1][]);
        t("mixed->String[] partial", new Object[]{"ok", new String[]{"x"}, "after"}, new String[3]);
        t("String[]->Cloneable[]", new Object[]{new String[]{"q"}}, new Cloneable[1]);
        t("String[]->Serializable[]", new Object[]{new String[]{"q"}}, new java.io.Serializable[1]);
        t("int[]->Cloneable[]", new Object[]{new int[]{9}}, new Cloneable[1]);
        t("String[][]->Object[] flat", new String[][]{{"z"}}, new Object[1]);
        t("int[]elem->String[]", new Object[]{new int[]{3}}, new String[1]);
        t("int[]elem->Number[]", new Object[]{new int[]{3}}, new Number[1]);
        t("String[][]->CharSequence[][]", new String[][]{{"s"}}, new CharSequence[1][]);
        t("Object[][]->String[][] elem is Object[]", new Object[][]{new Object[]{"o"}}, new String[1][]);
        t("null elem->String[]", new Object[]{null}, new String[1]);
        t("String[]->Object[][] too shallow", new Object[]{new String[]{"a"}}, new Object[1][]);
    }
}
