package rml.ingame;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** The text form of the game's item data. Values are Map (compound), List, Arr, String and Num. */
final class Snbt {
    /** A number with its type: b, s, i, l, f or d. */
    static final class Num {
        final String text;
        final char type;

        Num(String text, char type) {
            this.text = text;
            this.type = type;
        }

        Num(long v, char type) { this(Long.toString(v), type); }

        long whole() { return type == 'f' || type == 'd' ? (long) Double.parseDouble(text) : Long.parseLong(text); }

        @Override public boolean equals(Object o) { return o instanceof Num && ((Num) o).text.equals(text) && ((Num) o).type == type; }
        @Override public int hashCode() { return text.hashCode() * 31 + type; }
        @Override public String toString() { return type == 'i' ? text : text + (type == 'l' ? 'L' : type); }
    }

    /** An array of bytes (b), ints (i) or longs (l), which the game keeps apart from lists. */
    static final class Arr {
        final char type;
        final List<Num> values;

        Arr(char type, List<Num> values) {
            this.type = type;
            this.values = values;
        }

        @Override public boolean equals(Object o) { return o instanceof Arr && ((Arr) o).type == type && ((Arr) o).values.equals(values); }
        @Override public int hashCode() { return values.hashCode() + type; }
    }

    /** What is wrong with a text, and where. */
    static final class Bad extends Exception {
        final int at;
        final String en, ru;

        Bad(int at, String en, String ru) {
            super(en);
            this.at = at;
            this.en = en;
            this.ru = ru;
        }
    }

    private static final int DEEP = 200;
    private final String s;
    private int i, depth;

    private Snbt(String s) { this.s = s; }

    static Map<String, Object> parse(String text) throws Bad {
        Snbt p = new Snbt(text);
        if (p.peek() != '{') throw p.bad("Item data starts with {", "Данные предмета начинаются с {");
        Map<String, Object> m = p.compound();
        if (p.peek() != 0) throw p.bad("Extra text after the end", "Лишний текст после конца");
        return m;
    }

    private Bad bad(String en, String ru) { return new Bad(Math.min(i, s.length()), en, ru); }

    private char peek() {
        while (i < s.length() && Character.isWhitespace(s.charAt(i))) i++;
        return i < s.length() ? s.charAt(i) : 0;
    }

    private Object value() throws Bad {
        char c = peek();
        if (c == '{') return compound();
        if (c == '[') return list();
        if (c == '"' || c == '\'') return quoted();
        int from = i;
        String w = word();
        if (w.isEmpty()) throw bad("A value is missing", "Не хватает значения");
        Object v = plain(w);
        if (v == null) {
            i = from;
            throw bad("The number does not fit its type: " + w, "Число не помещается в свой тип: " + w);
        }
        return v;
    }

    private void enter() throws Bad {
        i++;
        if (++depth > DEEP) throw bad("Nested too deeply", "Слишком глубокая вложенность");
    }

    private Map<String, Object> compound() throws Bad {
        enter();
        Map<String, Object> m = new LinkedHashMap<>();
        while (peek() != '}') {
            int from = i;
            char c = peek();
            String k = c == '"' || c == '\'' ? quoted() : word();
            if (k.isEmpty() && c != '"' && c != '\'') throw bad(c == 0 ? "The closing } is missing" : "A name is missing", c == 0 ? "Не хватает закрывающей }" : "Не хватает имени");
            if (m.containsKey(k)) {
                i = from;
                throw bad("This name is there twice: " + k, "Имя повторяется: " + k);
            }
            if (peek() != ':') throw bad("A colon is missing after " + k, "Не хватает двоеточия после " + k);
            i++;
            m.put(k, value());
            if (peek() == ',') i++;
            else if (peek() != '}') throw bad("A comma or } is missing", "Не хватает запятой или }");
        }
        i++;
        depth--;
        return m;
    }

    private Object list() throws Bad {
        enter();
        char kind = 0;
        if (i + 1 < s.length() && s.charAt(i + 1) == ';') {
            kind = Character.toLowerCase(s.charAt(i));
            if ("bil".indexOf(kind) < 0) throw bad("Arrays start with B; I; or L;", "Массивы начинаются с B; I; или L;");
            i += 2;
        }
        List<Object> l = new ArrayList<>();
        while (peek() != ']') {
            if (peek() == 0) throw bad("The closing ] is missing", "Не хватает закрывающей ]");
            int from = i;
            Object v = value();
            if (kind != 0 && !(v instanceof Num) || !l.isEmpty() && kind == 0 && type(l.get(0)) != type(v)) {
                i = from;
                throw bad("All values of a list have the same type", "Все значения списка должны быть одного типа");
            }
            l.add(v);
            if (peek() == ',') i++;
            else if (peek() != ']') throw bad("A comma or ] is missing", "Не хватает запятой или ]");
        }
        i++;
        depth--;
        if (kind == 0) return l;
        List<Num> n = new ArrayList<>();
        for (Object o : l) {
            Num v = number(((Num) o).text, kind);
            if (v == null) throw bad("The number does not fit its type: " + ((Num) o).text, "Число не помещается в свой тип: " + ((Num) o).text);
            n.add(v);
        }
        return new Arr(kind, n);
    }

    /** The letter for a value's type, as the tree shows it. */
    static char type(Object v) {
        return v instanceof Map ? '{' : v instanceof List ? '[' : v instanceof Arr ? Character.toUpperCase(((Arr) v).type) : v instanceof String ? '"' : ((Num) v).type;
    }

    private String quoted() throws Bad {
        char q = s.charAt(i);
        int from = i;
        StringBuilder b = new StringBuilder();
        for (i++; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == q) {
                i++;
                return b.toString();
            }
            if (c == '\\') {
                if (++i >= s.length()) break;
                c = s.charAt(i);
                if (c != '\\' && c != '"' && c != '\'') throw bad("Only \\\\ and \\\" can follow a backslash", "После \\ может стоять только \\ или кавычка");
            }
            b.append(c);
        }
        i = from;
        throw bad("The closing quote is missing", "Не хватает закрывающей кавычки");
    }

    static boolean bare(char c) { return c >= '0' && c <= '9' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c == '_' || c == '-' || c == '.' || c == '+'; }

    private String word() {
        int from = i;
        while (i < s.length() && bare(s.charAt(i))) i++;
        return s.substring(from, i);
    }

    /** A number or an unquoted text; null for a number out of range. */
    private static Object plain(String w) {
        if (w.equals("true") || w.equals("false")) return new Num(w.equals("true") ? 1 : 0, 'b');
        boolean whole = w.matches("[-+]?(0|[1-9][0-9]*)[bBsSlL]?");
        if (!whole && !w.matches("[-+]?([0-9]+\\.?[0-9]*|\\.[0-9]+)([eE][-+]?[0-9]+)?[fFdD]?")) return w;
        char end = Character.toLowerCase(w.charAt(w.length() - 1));
        if (Character.isLetter(end)) return number(w.substring(0, w.length() - 1), end);
        // 007 is a text for the game, not a number.
        return whole ? number(w, 'i') : w.indexOf('.') < 0 && w.toLowerCase(java.util.Locale.ROOT).indexOf('e') < 0 ? w : number(w, 'd');
    }

    static Num number(String text, char type) {
        try {
            switch (type) {
                case 'b': return new Num(Byte.toString(Byte.parseByte(text)), type);
                case 's': return new Num(Short.toString(Short.parseShort(text)), type);
                case 'i': return new Num(Integer.toString(Integer.parseInt(text)), type);
                case 'l': return new Num(Long.toString(Long.parseLong(text)), type);
                case 'f': return Float.isInfinite(Float.parseFloat(text)) ? null : new Num(Float.toString(Float.parseFloat(text)), type);
                default: return Double.isInfinite(Double.parseDouble(text)) ? null : new Num(Double.toString(Double.parseDouble(text)), type);
            }
        } catch (NumberFormatException e) {
            return null;
        }
    }

    // Writing

    /** One line without spaces, as commands take it in every version: double quotes only. */
    static String line(Object v) {
        StringBuilder b = new StringBuilder();
        write(b, v, -1);
        return b.toString();
    }

    /** One value per line, for people. */
    static String pretty(Object v) {
        StringBuilder b = new StringBuilder();
        write(b, v, 0);
        return b.toString();
    }

    static String quote(String s, boolean either) {
        char q = either && s.indexOf('"') >= 0 && s.indexOf('\'') < 0 ? '\'' : '"';
        return q + s.replace("\\", "\\\\").replace("" + q, "\\" + q) + q;
    }

    static String key(String k) {
        for (int i = 0; i < k.length(); i++) if (!bare(k.charAt(i))) return quote(k, false);
        return k.isEmpty() ? "\"\"" : k;
    }

    private static void next(StringBuilder b, int depth) {
        if (depth < 0) return;
        b.append('\n');
        for (int i = 0; i < depth; i++) b.append("  ");
    }

    private static void write(StringBuilder b, Object v, int depth) {
        int in = depth < 0 ? -1 : depth + 1;
        if (v instanceof Map) {
            b.append('{');
            String sep = "";
            for (Map.Entry<?, ?> e : ((Map<?, ?>) v).entrySet()) {
                b.append(sep);
                next(b, in);
                b.append(key((String) e.getKey())).append(depth < 0 ? ":" : ": ");
                write(b, e.getValue(), in);
                sep = ",";
            }
            if (!sep.isEmpty()) next(b, depth);
            b.append('}');
        } else if (v instanceof List) {
            b.append('[');
            String sep = "";
            for (Object o : (List<?>) v) {
                b.append(sep);
                next(b, in);
                write(b, o, in);
                sep = ",";
            }
            if (!sep.isEmpty()) next(b, depth);
            b.append(']');
        } else if (v instanceof Arr) {
            Arr a = (Arr) v;
            b.append('[').append(Character.toUpperCase(a.type)).append(';');
            for (int i = 0; i < a.values.size(); i++) b.append(i > 0 ? "," : "").append(a.values.get(i));
            b.append(']');
        } else {
            b.append(v instanceof String ? quote((String) v, depth >= 0) : v.toString());
        }
    }

    /** A deep copy, so that a draft never shares parts with what was read. */
    static Object copy(Object v) {
        if (v instanceof Map) {
            Map<String, Object> m = new LinkedHashMap<>();
            for (Map.Entry<?, ?> e : ((Map<?, ?>) v).entrySet()) m.put((String) e.getKey(), copy(e.getValue()));
            return m;
        }
        if (!(v instanceof List)) return v;
        List<Object> l = new ArrayList<>();
        for (Object o : (List<?>) v) l.add(copy(o));
        return l;
    }
}
