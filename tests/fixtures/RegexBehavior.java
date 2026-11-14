import java.util.regex.*;

public class RegexBehavior {
    static void t(String name, Runnable r) {
        try {
            r.run();
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName());
        }
    }

    public static void main(String[] args) {
        Pattern p = Pattern.compile("(\\d+)-(\\d+)");
        Matcher m = p.matcher("abc 123-456 def 78-90");
        while (m.find()) {
            System.out.println("find: " + m.group() + " g1=" + m.group(1) + " g2=" + m.group(2) + " at " + m.start() + "-" + m.end() + " gc=" + m.groupCount());
        }
        System.out.println("matches full: " + Pattern.matches("\\d+", "12345") + " " + Pattern.matches("\\d+", "123a"));
        Matcher m2 = Pattern.compile("\\d+").matcher("abc123def");
        System.out.println("lookingAt: " + m2.lookingAt());
        Matcher m3 = Pattern.compile("abc").matcher("abc123");
        System.out.println("lookingAt2: " + m3.lookingAt() + " matches: " + m3.matches());
        String[] parts = "a1b22c333d".split("\\d+");
        System.out.println("split: " + String.join("|", parts));
        String[] parts2 = "a1b22c333d".split("\\d+", 2);
        System.out.println("split limit: " + String.join("|", parts2));
        String[] parts3 = "boo:and:foo".split(":", 2);
        System.out.println("split2: " + String.join("|", parts3));
        String[] trail = "a,b,,".split(",");
        System.out.println("split trail: " + trail.length);
        String[] trail2 = "a,b,,".split(",", -1);
        System.out.println("split trail -1: " + trail2.length);
        System.out.println("replaceAll: " + "hello world".replaceAll("o", "0"));
        System.out.println("replaceAll groups: " + "2023-11-14".replaceAll("(\\d+)-(\\d+)-(\\d+)", "$3/$2/$1"));
        System.out.println("replaceFirst: " + "aaa".replaceFirst("a", "b"));
        System.out.println("replace literal: " + "a.b.c".replace(".", "-"));
        System.out.println("replaceAll dollar: " + "price".replaceAll("price", "\\$5"));
        t("replace bad group", () -> "x".replaceAll("x", "$5"));
        Matcher m4 = Pattern.compile("\\d+").matcher("a1b22c333");
        StringBuffer sb = new StringBuffer();
        while (m4.find()) {
            m4.appendReplacement(sb, "<" + m4.group() + ">");
        }
        m4.appendTail(sb);
        System.out.println("append: " + sb);
        System.out.println("quote: " + Pattern.quote("a.b*c") + " matches: " + Pattern.matches(Pattern.quote("a.b*c"), "a.b*c"));
        System.out.println("quoteReplacement: " + Matcher.quoteReplacement("$5\\x"));
        Pattern ci = Pattern.compile("hello", Pattern.CASE_INSENSITIVE);
        System.out.println("case: " + ci.matcher("HeLLo").matches());
        Pattern dot = Pattern.compile("a.b", Pattern.DOTALL);
        System.out.println("dotall: " + dot.matcher("a\nb").matches());
        Pattern ml = Pattern.compile("^b", Pattern.MULTILINE);
        Matcher mlm = ml.matcher("a\nb\nb");
        int mlCount = 0;
        while (mlm.find()) mlCount++;
        System.out.println("multiline count: " + mlCount);
        System.out.println("lazy: " + Pattern.compile("<.+?>").matcher("<a><b>").find());
        Matcher lazy = Pattern.compile("<(.+?)>").matcher("<a><b>");
        StringBuilder lazyOut = new StringBuilder();
        while (lazy.find()) lazyOut.append(lazy.group(1)).append(",");
        System.out.println("lazy groups: " + lazyOut);
        Matcher greedy = Pattern.compile("<(.+)>").matcher("<a><b>");
        System.out.println("greedy: " + (greedy.find() ? greedy.group(1) : "none"));
        System.out.println("classes: " + Pattern.matches("[a-cx-z]+", "abcxyz") + " " + Pattern.matches("[^0-9]+", "abc") + " " + Pattern.matches("\\p{Lower}+", "abc"));
        System.out.println("boundaries: " + Pattern.compile("\\bcat\\b").matcher("the cat sat").find() + " " + Pattern.compile("\\bcat\\b").matcher("concatenate").find());
        System.out.println("anchors: " + Pattern.matches("^abc$", "abc"));
        Matcher named = Pattern.compile("(?<year>\\d{4})-(?<month>\\d{2})").matcher("2023-11");
        System.out.println("named: " + (named.find() ? named.group("year") + "/" + named.group("month") : "none"));
        System.out.println("alternation: " + Pattern.matches("cat|dog", "dog"));
        System.out.println("quantifiers: " + Pattern.matches("a{2,4}", "aaa") + " " + Pattern.matches("a{2,4}", "a") + " " + Pattern.matches("colou?r", "color"));
        System.out.println("escape in class: " + Pattern.matches("[\\d]+", "123"));
        Matcher empty = Pattern.compile("x*").matcher("abc");
        System.out.println("empty match find: " + empty.find() + " group=[" + empty.group() + "]");
        Pattern compiledFlags = Pattern.compile("a", Pattern.CASE_INSENSITIVE | Pattern.DOTALL);
        System.out.println("flags: " + compiledFlags.flags());
        System.out.println("pattern str: " + p.pattern());
        Matcher state = Pattern.compile("\\d").matcher("a1");
        t("group before find", () -> state.group());
        state.find();
        System.out.println("start after find: " + state.start());
        t("bad pattern", () -> Pattern.compile("(["));
        t("bad group name", () -> named.group("nope"));
        System.out.println("reset: " + m2.reset("zz9").find());
        System.out.println("region-less hitEnd: " + m2.hitEnd());
        System.out.println("unicode class: " + Pattern.matches("\\p{L}+", "abc"));
        System.out.println("posix: " + Pattern.matches("\\p{Alnum}+", "abc123"));
        String html = "<p>one</p><p>two</p>";
        Matcher tags = Pattern.compile("<p>(.*?)</p>").matcher(html);
        StringBuilder tagOut = new StringBuilder();
        while (tags.find()) tagOut.append(tags.group(1)).append(";");
        System.out.println("tags: " + tagOut);
    }
}
