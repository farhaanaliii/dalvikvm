import java.util.regex.*;

// Slice 4 Regex Matcher consolidation fixture. Expected output from
// Temurin 17.0.21.1+2. Held out as pre-existing divergence, probed
// JDK versus VM before coding, not fixed in this slice:
// - start/end/appendReplacement no-match message: JDK "No match
//   available", VM "No match found" (type asserted, message not).
// - group(-1)/start(-2) message: JDK prints -1/-2, VM prints the
//   unsigned value. find(-1) message and find past end: JDK throws
//   IndexOutOfBoundsException "Illegal start index" for both, VM
//   throws with empty message for negative and returns false past
//   end.
// - compile(null)/matcher(null) NPE messages differ (type asserted).
//   replaceAll/replaceFirst null replacement, appendReplacement/
//   appendTail null buffer or replacement, reset(null): JDK throws
//   NullPointerException, VM does not throw.
// - group() after replaceAll: JDK resets matcher state and throws
//   IllegalStateException, VM keeps the match. After replaceFirst
//   both keep the match.
// - appendReplacement return value: JDK returns the Matcher, VM
//   returns the StringBuffer. appendTail returns the buffer in both.
// - Dex CharSequence implementation as matcher input: JDK matches
//   its text, VM reads empty text. StringBuilder input agrees.
// - groupCount before first match: JDK reports the pattern group
//   count, VM reports 0 until a match is stored. After a match and
//   after reset both report the stored count (asserted).
// - PatternSyntaxException getMessage is unimplemented in the VM
//   (type asserted, message not).
// - Pattern.split with MULTILINE/DOTALL: JDK applies the flags, VM
//   split builder applies only CASE_INSENSITIVE.
public class RegexMatcherConsolidationBehavior {
    static void t(String name, Runnable r) {
        try {
            r.run();
            System.out.println(name + " ok");
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName() + ": " + e.getMessage());
        }
    }

    static void tt(String name, Runnable r) {
        try {
            r.run();
            System.out.println(name + " ok");
        } catch (Throwable e) {
            System.out.println(name + " threw " + e.getClass().getSimpleName());
        }
    }

    public static void main(String[] args) {
        Matcher m = Pattern.compile("(\\d+)-(\\d+)").matcher("abc 123-456 def 78-90");
        while (m.find()) {
            System.out.println("find " + m.group() + " " + m.group(1) + "/" + m.group(2)
                + " " + m.start() + "-" + m.end() + " " + m.start(1) + "-" + m.end(1)
                + " " + m.start(2) + "-" + m.end(2) + " gc=" + m.groupCount() + " hit=" + m.hitEnd());
        }
        System.out.println("find exhausted hit=" + m.hitEnd());
        t("group after exhausted", () -> m.group());

        Matcher empty = Pattern.compile("x*").matcher("abc");
        while (empty.find()) {
            System.out.println("empty [" + empty.group() + "] " + empty.start() + "-" + empty.end() + " hit=" + empty.hitEnd());
        }
        System.out.println("empty done hit=" + empty.hitEnd());
        Matcher mixed = Pattern.compile("\\d*").matcher("a1b2");
        StringBuilder mixedOut = new StringBuilder();
        while (mixed.find()) {
            mixedOut.append("[").append(mixed.group()).append("@").append(mixed.start()).append("]");
        }
        System.out.println("mixed empty " + mixedOut);

        Matcher alt = Pattern.compile("(a)|(b)").matcher("b");
        System.out.println("alt find=" + alt.find() + " g0=" + alt.group() + " g1=" + alt.group(1)
            + " s1=" + alt.start(1) + " e1=" + alt.end(1) + " g2=" + alt.group(2)
            + " s2=" + alt.start(2) + " e2=" + alt.end(2) + " gc=" + alt.groupCount());
        Matcher opt = Pattern.compile("(a)(b)?").matcher("a");
        System.out.println("opt find=" + opt.find() + " g2=" + opt.group(2) + " s2=" + opt.start(2) + " gc=" + opt.groupCount());
        Matcher named = Pattern.compile("(?<y>\\d{4})-(?<mo>\\d{2})").matcher("2023-11");
        System.out.println("named find=" + named.find() + " " + named.group("y") + "/" + named.group("mo"));
        t("named unknown", () -> named.group("zz"));
        Matcher namedAlt = Pattern.compile("(?<x>a)|(?<y>b)").matcher("b");
        System.out.println("named alt find=" + namedAlt.find() + " x=" + namedAlt.group("x") + " y=" + namedAlt.group("y"));

        Matcher before = Pattern.compile("(a)").matcher("a");
        t("group before", () -> before.group());
        tt("start before", () -> before.start());
        tt("end before", () -> before.end(1));
        Matcher namedBefore = Pattern.compile("(?<x>a)").matcher("a");
        t("named before", () -> namedBefore.group("x"));
        Matcher fail = Pattern.compile("z").matcher("abc");
        System.out.println("fail find=" + fail.find() + " hit=" + fail.hitEnd());
        t("group after fail", () -> fail.group());

        Matcher bounds = Pattern.compile("(a)").matcher("a");
        bounds.find();
        t("group big", () -> bounds.group(2));
        t("start big", () -> bounds.start(5));
        t("end big", () -> bounds.end(2));
        tt("find negative", () -> bounds.find(-1));
        tt("compile null", () -> Pattern.compile(null));
        tt("matcher null", () -> Pattern.compile("a").matcher(null));
        tt("bad pattern", () -> Pattern.compile("(["));
        System.out.println("find restart=" + bounds.find(0) + " g=" + bounds.group() + " at=" + bounds.start());

        Matcher la = Pattern.compile("ab").matcher("abc");
        System.out.println("lookingAt=" + la.lookingAt() + " " + la.start() + "-" + la.end() + " hit=" + la.hitEnd());
        System.out.println("matches after la=" + la.matches());
        t("group after failed matches", () -> la.group());
        Matcher full = Pattern.compile("a.c").matcher("abc");
        System.out.println("matches=" + full.matches() + " " + full.start() + "-" + full.end() + " g=" + full.group());
        Matcher notFull = Pattern.compile("\\d+").matcher("abc123");
        System.out.println("lookingAt digit=" + notFull.lookingAt() + " matches digit=" + notFull.matches());
        Matcher cur = Pattern.compile("\\d").matcher("a1b2");
        cur.find();
        System.out.println("cur1=" + cur.group() + " matches=" + cur.matches() + " lookingAt=" + cur.lookingAt());
        System.out.println("cur find2=" + cur.find() + " g=" + cur.group() + " at=" + cur.start());

        Matcher rep = Pattern.compile("(\\d)").matcher("a1b2");
        rep.find();
        System.out.println("replaceFirst=" + rep.replaceFirst("<$1>") + " group after=" + rep.group());
        System.out.println("replaceAll=" + Pattern.compile("(\\d)").matcher("a1b2").replaceAll("<$1>"));
        System.out.println("replace named=" + Pattern.compile("(?<x>a)").matcher("a").replaceAll("<${x}>"));
        System.out.println("replace empty all=[" + Pattern.compile("x*").matcher("abc").replaceAll("-") + "]");
        System.out.println("replace empty first=[" + Pattern.compile("x*").matcher("abc").replaceFirst("-") + "]");
        System.out.println("replace no match=" + Pattern.compile("z").matcher("abc").replaceAll("x"));
        System.out.println("replace escaped=" + Pattern.compile("price").matcher("price").replaceAll("\\$5\\\\"));
        System.out.println("quoteReplacement=" + Matcher.quoteReplacement("$5\\x"));
        t("replace bad ref", () -> Pattern.compile("a").matcher("a").replaceAll("$2"));

        Pattern pp = Pattern.compile("a");
        Matcher i1 = pp.matcher("a a");
        Matcher i2 = pp.matcher("a a");
        System.out.println("pattern same=" + (i1.pattern() == pp) + " pattern str=" + pp.pattern() + " flags=" + pp.flags());
        i1.find();
        i2.find();
        i1.find();
        System.out.println("independent i1=" + i1.start() + " i2=" + i2.start());
        System.out.println("reset id=" + (i1.reset() == i1) + " reset input id=" + (i1.reset("b a") == i1)
            + " find=" + i1.find() + " at=" + i1.start());
        Matcher resetGc = Pattern.compile("(a)(b)?").matcher("a");
        resetGc.find();
        resetGc.reset();
        System.out.println("gc after reset=" + resetGc.groupCount());
        t("group after reset", () -> resetGc.group());

        StringBuffer buf = new StringBuffer();
        Matcher am = Pattern.compile("\\d").matcher("a1b2");
        while (am.find()) {
            am.appendReplacement(buf, "<" + am.group() + ">");
        }
        System.out.println("appendTail id=" + (am.appendTail(buf) == buf) + " buf=" + buf);
        tt("appendReplacement before find",
            () -> Pattern.compile("a").matcher("a").appendReplacement(new StringBuffer(), "x"));

        System.out.println("ci matches=" + Pattern.compile("HELLO", Pattern.CASE_INSENSITIVE).matcher("hello").matches());
        System.out.println("dotall matches=" + Pattern.compile("a.b", Pattern.DOTALL).matcher("a\nb").matches());
        Matcher ml = Pattern.compile("^b", Pattern.MULTILINE).matcher("a\nb\nb");
        int mlCount = 0;
        while (ml.find()) mlCount++;
        System.out.println("multiline count=" + mlCount);
        System.out.println("flags value=" + Pattern.compile("a", Pattern.CASE_INSENSITIVE | Pattern.DOTALL).flags());

        Matcher sbm = Pattern.compile("\\d+").matcher(new StringBuilder("x7y"));
        System.out.println("stringbuilder find=" + sbm.find() + " g=" + sbm.group() + " at=" + sbm.start());
    }
}
