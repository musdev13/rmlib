package rml.ingame;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** Small JSON reader: Map, List, String, Double, Boolean and null. */
final class Json {
    private final String s;
    private int i;

    private Json(String s) { this.s = s; }

    static Object parse(String text) {
        Json j = new Json(text);
        Object v = j.value();
        if (j.peek() != 0) throw j.bad();
        return v;
    }

    // Accessors that answer null (or a default) for a missing or differently typed value.
    @SuppressWarnings("unchecked")
    static Map<String, Object> map(Object o) { return o instanceof Map ? (Map<String, Object>) o : null; }

    @SuppressWarnings("unchecked")
    static List<Object> list(Object o) { return o instanceof List ? (List<Object>) o : null; }

    static Object get(Object o, String key) { return o instanceof Map ? ((Map<?, ?>) o).get(key) : null; }

    static String str(Object o) { return o instanceof String ? (String) o : null; }

    static double num(Object o, double other) { return o instanceof Number ? ((Number) o).doubleValue() : other; }

    private IllegalArgumentException bad() { return new IllegalArgumentException("bad JSON at " + i); }

    private char peek() {
        while (i < s.length() && (s.charAt(i) <= ' ' || s.charAt(i) == '\uFEFF')) i++;
        return i < s.length() ? s.charAt(i) : 0;
    }

    private boolean eat(char c) {
        if (peek() != c) return false;
        i++;
        return true;
    }

    private Object value() {
        char c = peek();
        if (c == '{') {
            i++;
            Map<String, Object> m = new LinkedHashMap<>();
            if (eat('}')) return m;
            do {
                if (peek() != '"') throw bad();
                String k = string();
                if (!eat(':')) throw bad();
                m.put(k, value());
            } while (eat(','));
            if (!eat('}')) throw bad();
            return m;
        }
        if (c == '[') {
            i++;
            List<Object> l = new ArrayList<>();
            if (eat(']')) return l;
            do l.add(value()); while (eat(','));
            if (!eat(']')) throw bad();
            return l;
        }
        if (c == '"') return string();
        int from = i;
        while (i < s.length() && "+-.".indexOf(s.charAt(i)) >= 0 || i < s.length() && Character.isLetterOrDigit(s.charAt(i))) i++;
        String w = s.substring(from, i);
        if (w.equals("true") || w.equals("false")) return w.equals("true");
        if (w.equals("null")) return null;
        try {
            return Double.valueOf(w);
        } catch (NumberFormatException e) {
            throw bad();
        }
    }

    private String string() {
        StringBuilder b = new StringBuilder();
        for (i++; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '"') {
                i++;
                return b.toString();
            }
            if (c == '\\') {
                if (++i >= s.length()) break;
                c = s.charAt(i);
                if (c == 'u') {
                    if (i + 5 > s.length()) break;
                    c = (char) Integer.parseInt(s.substring(i + 1, i + 5), 16);
                    i += 4;
                } else {
                    int k = "nrtbf".indexOf(c);
                    if (k >= 0) c = "\n\r\t\b\f".charAt(k);
                }
            }
            b.append(c);
        }
        throw bad();
    }
}
