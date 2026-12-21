import java.util.*;

public class MapWrapperKeyBehavior {
    public static void main(String[] args) {
        Float f1 = Float.intBitsToFloat(0x7fc00001);
        Float f2 = Float.intBitsToFloat(0xffc12345);
        Double d1 = Double.longBitsToDouble(0x7ff8000000000001L);
        Double d2 = Double.longBitsToDouble(0xfff8123456789abcL);

        Map<Float, String> fm = new HashMap<>();
        fm.put(f1, "f");
        System.out.println("float nan map get: " + fm.get(f2));
        fm.put(f2, "g");
        System.out.println("float nan map size: " + fm.size() + " get: " + fm.get(f1));
        Set<Float> fs = new HashSet<>();
        fs.add(f1);
        System.out.println("float nan set contains: " + fs.contains(f2) + " add dup: " + fs.add(f2) + " size: " + fs.size());

        Map<Double, String> dm = new HashMap<>();
        dm.put(d1, "d");
        System.out.println("double nan map get: " + dm.get(d2));
        Set<Double> ds = new HashSet<>();
        ds.add(d1);
        System.out.println("double nan set contains: " + ds.contains(d2) + " add dup: " + ds.add(d2) + " size: " + ds.size());

        TreeMap<Float, String> tf = new TreeMap<>();
        tf.put(f1, "f");
        System.out.println("tree float nan get: " + tf.get(f2));
        tf.put(f2, "g");
        System.out.println("tree float nan size: " + tf.size());
        TreeMap<Double, String> td = new TreeMap<>();
        td.put(d1, "d");
        System.out.println("tree double nan get: " + td.get(d2));
        td.put(d2, "e");
        System.out.println("tree double nan size: " + td.size());
        TreeSet<Float> tsf = new TreeSet<>();
        tsf.add(f1);
        System.out.println("tree float set contains: " + tsf.contains(f2) + " add dup: " + tsf.add(f2));

        Map<Float, String> zm = new HashMap<>();
        zm.put(Float.valueOf(0.0f), "pos");
        zm.put(Float.valueOf(-0.0f), "neg");
        System.out.println("float zero size: " + zm.size() + " pos: " + zm.get(Float.valueOf(0.0f)) + " neg: " + zm.get(Float.valueOf(-0.0f)));
        Map<Double, String> zd = new HashMap<>();
        zd.put(Double.valueOf(0.0), "pos");
        zd.put(Double.valueOf(-0.0), "neg");
        System.out.println("double zero size: " + zd.size() + " pos: " + zd.get(Double.valueOf(0.0)) + " neg: " + zd.get(Double.valueOf(-0.0)));

        Map<Byte, String> bm = new HashMap<>();
        bm.put(Byte.valueOf((byte) -1), "b");
        System.out.println("byte map get: " + bm.get(Byte.valueOf((byte) -1)) + " size: " + bm.size());
        Map<Short, String> sm = new HashMap<>();
        sm.put(Short.valueOf((short) -1), "s");
        System.out.println("short map get: " + sm.get(Short.valueOf((short) -1)) + " size: " + sm.size());

        System.out.println("float nan hash: " + f1.hashCode() + " " + f2.hashCode());
        System.out.println("double nan hash: " + d1.hashCode() + " " + d2.hashCode());
        System.out.println("byte hash: " + Byte.valueOf((byte) -1).hashCode() + " short hash: " + Short.valueOf((short) -1).hashCode());
        System.out.println("char hash: " + Character.valueOf((char) 0xffff).hashCode());
        System.out.println("int hash: " + Integer.valueOf(-7).hashCode() + " long hash: " + Long.valueOf(-7L).hashCode());
        System.out.println("bool hash: " + Boolean.TRUE.hashCode() + " " + Boolean.FALSE.hashCode());
        System.out.println("float hash: " + Float.valueOf(1.5f).hashCode() + " double hash: " + Double.valueOf(1.5).hashCode());
        System.out.println("floatToIntBits nan: " + Integer.toHexString(Float.floatToIntBits(f2)) + " raw: " + Integer.toHexString(Float.floatToRawIntBits(f2)));
        System.out.println("doubleToLongBits nan: " + Long.toHexString(Double.doubleToLongBits(d2)) + " raw: " + Long.toHexString(Double.doubleToRawLongBits(d2)));
        System.out.println("objects hash byte: " + Objects.hashCode(Byte.valueOf((byte) -1)));
        System.out.println("arrays hash float nan: " + Arrays.hashCode(new float[] {f2}));
        System.out.println("arrays hash double nan: " + Arrays.hashCode(new double[] {d2}));

        Map<String, Integer> m = new LinkedHashMap<>();
        m.put("a", 1);
        m.put("b", 2);
        m.put("c", 3);
        Set<Map.Entry<String, Integer>> es = m.entrySet();
        System.out.println("entrySet size: " + es.size() + " hash eq map: " + (es.hashCode() == m.hashCode()));
        for (Map.Entry<String, Integer> e : es) {
            System.out.println("entry: " + e.getKey() + "=" + e.getValue());
        }
        System.out.println("entrySet contains b=2: " + es.contains(new AbstractMap.SimpleEntry<>("b", 2)));
        System.out.println("entrySet contains b=9: " + es.contains(new AbstractMap.SimpleEntry<>("b", 9)));
        System.out.println("entrySet remove b=2: " + es.remove(new AbstractMap.SimpleEntry<>("b", 2)) + " map: " + m);
        m.put("d", 4);
        System.out.println("entrySet after map put: " + es + " size: " + es.size());
        Iterator<Map.Entry<String, Integer>> it = es.iterator();
        while (it.hasNext()) {
            Map.Entry<String, Integer> e = it.next();
            if (e.getKey().equals("c")) {
                it.remove();
            }
        }
        System.out.println("after iterator remove: map " + m + " entrySet " + es);
        Set<Map.Entry<String, Integer>> other = new HashSet<>();
        other.add(new AbstractMap.SimpleEntry<>("a", 1));
        other.add(new AbstractMap.SimpleEntry<>("d", 4));
        System.out.println("entrySet equals other: " + es.equals(other) + " hash eq: " + (es.hashCode() == other.hashCode()));
        System.out.println("entrySet containsAll other: " + es.containsAll(other));
        es.clear();
        System.out.println("after clear: map " + m + " size: " + es.size());

        Map<String, Integer> hm = new HashMap<>();
        hm.put("x", 10);
        hm.put("y", 20);
        System.out.println("hashmap entrySet contains x: " + hm.entrySet().contains(new AbstractMap.SimpleEntry<>("x", 10)));
        System.out.println("hashmap entrySet remove x: " + hm.entrySet().remove(new AbstractMap.SimpleEntry<>("x", 10)) + " map: " + hm);

        Map<String, Integer> nm = new LinkedHashMap<>();
        nm.put(null, 1);
        nm.put("k", null);
        System.out.println("null entrySet contains: " + nm.entrySet().contains(new AbstractMap.SimpleEntry<String, Integer>(null, 1)));
        System.out.println("null value entrySet contains: " + nm.entrySet().contains(new AbstractMap.SimpleEntry<String, Integer>("k", null)));
        System.out.println("null entrySet remove: " + nm.entrySet().remove(new AbstractMap.SimpleEntry<String, Integer>(null, 1)) + " map: " + nm);

        Map<String, Integer> vm = new LinkedHashMap<>();
        vm.put("p", 1);
        vm.put("q", 2);
        try {
            vm.entrySet().add(new AbstractMap.SimpleEntry<>("r", 3));
            System.out.println("entrySet add: no throw");
        } catch (UnsupportedOperationException e) {
            System.out.println("entrySet add: UnsupportedOperationException");
        }
        try {
            vm.keySet().add("r");
            System.out.println("keySet add: no throw");
        } catch (UnsupportedOperationException e) {
            System.out.println("keySet add: UnsupportedOperationException");
        }
        System.out.println("keySet remove p: " + vm.keySet().remove("p") + " map: " + vm);
        System.out.println("values remove 2: " + vm.values().remove(Integer.valueOf(2)) + " map: " + vm);
    }
}
