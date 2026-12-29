package rml.ingame;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/** Colours and checks of the text files the editor knows: YAML, JSON and properties. */
final class Syntax {
    static final int PLAIN = 0, YAML = 1, JSON = 2, PROPERTIES = 3;
    static final int TEXT = 0xD8D8D8, KEY = 0x8FC7FF, STR = 0xA5D68A, NUM = 0xF0B866, PUNCT = 0x9A9A9A, COMMENT = 0x8A938C;

    static final class Problem {
        /** From 0. */
        final int line;
        final String en, ru;

        Problem(int line, String en, String ru) {
            this.line = line;
            this.en = en;
            this.ru = ru;
        }
    }

    private Syntax() {}

    static int of(String name) {
        String n = name.toLowerCase(Locale.ROOT);
        if (n.endsWith(".yml") || n.endsWith(".yaml")) return YAML;
        if (n.endsWith(".json") || n.endsWith(".mcmeta") || n.endsWith(".bbmodel")) return JSON;
        if (n.endsWith(".properties") || n.startsWith("options") && n.endsWith(".txt")) return PROPERTIES;
        return PLAIN;
    }

    /** One colour per character of a line. */
    static int[] colors(int language, String s) {
        int[] c = new int[s.length()];
        java.util.Arrays.fill(c, TEXT);
        if (language == PLAIN) return c;
        int i = 0, n = s.length();
        while (i < n && s.charAt(i) == ' ') i++;
        if (i < n && (language != JSON && s.charAt(i) == '#' || language == PROPERTIES && s.charAt(i) == '!')) {
            java.util.Arrays.fill(c, i, n, COMMENT);
            return c;
        }
        if (language == PROPERTIES) {
            int sep = i;
            while (sep < n && s.charAt(sep) != '=' && s.charAt(sep) != ':') sep++;
            if (sep < n) {
                java.util.Arrays.fill(c, i, sep, KEY);
                c[sep] = PUNCT;
                word(c, s, sep + 1, n);
            }
            return c;
        }
        while (i < n) {
            char ch = s.charAt(i);
            int j = i + 1;
            if (ch == '"' || ch == '\'') {
                while (j < n && s.charAt(j) != ch) j += s.charAt(j) == '\\' && ch == '"' ? 2 : 1;
                j = Math.min(n, j + 1);
                int k = j;
                while (k < n && s.charAt(k) == ' ') k++;
                java.util.Arrays.fill(c, i, j, k < n && s.charAt(k) == ':' ? KEY : STR);
            } else if (language == YAML && ch == '#' && (i == 0 || s.charAt(i - 1) == ' ')) {
                java.util.Arrays.fill(c, i, n, COMMENT);
                return c;
            } else if ("{}[],:".indexOf(ch) >= 0 || language == YAML && ch == '-' && (j == n || s.charAt(j) == ' ') || ch == ' ') {
                c[i] = PUNCT;
            } else if (language == YAML) {
                while (j < n && !(s.charAt(j) == ':' && (j + 1 == n || s.charAt(j + 1) == ' ')) && !(s.charAt(j) == '#' && s.charAt(j - 1) == ' ')
                        && ",[]{}".indexOf(s.charAt(j)) < 0) j++;
                if (j < n && s.charAt(j) == ':') java.util.Arrays.fill(c, i, j, KEY);
                else word(c, s, i, j);
            } else {
                while (j < n && "{}[],: \"".indexOf(s.charAt(j)) < 0) j++;
                word(c, s, i, j);
            }
            i = j;
        }
        return c;
    }

    private static void word(int[] c, String s, int from, int to) {
        String w = s.substring(from, to).trim();
        java.util.Arrays.fill(c, from, to, number(w) || bool(w) || w.equals("null") ? NUM : STR);
    }

    private static boolean number(String s) { return s.matches("[-+]?(\\d+(\\.\\d*)?|\\.\\d+)([eE][-+]?\\d+)?"); }

    private static boolean bool(String s) { return s.equals("true") || s.equals("false"); }

    /** The first thing wrong with the text, or null. @param saved the text as on disk, for changed types; may be null */
    static Problem check(int language, String text, String saved) {
        if (language == JSON) return json(text);
        if (language == PROPERTIES) return properties(text);
        if (language != YAML) return null;
        Map<String, String> now = new HashMap<>(), was = new HashMap<>();
        Map<String, Integer> at = new HashMap<>();
        Problem p = yaml(text, now, at);
        if (p != null || saved == null || yaml(saved, was, new HashMap<>()) != null) return p;
        Problem first = null;
        for (Map.Entry<String, String> e : now.entrySet()) {
            String before = was.get(e.getKey());
            if (before == null || type(before).equals("text") || type(before).equals(type(e.getValue()))) continue;
            int line = at.get(e.getKey());
            boolean wasBool = type(before).equals("bool");
            if (first == null || line < first.line) first = new Problem(line, "was " + (wasBool ? "true/false" : "a number") + " before", "раньше было " + (wasBool ? "true/false" : "число"));
        }
        return first;
    }

    private static String type(String v) { return bool(v) ? "bool" : number(v) ? "number" : "text"; }

    // JSON

    private static final class Scan {
        final String s;
        int i, depth;

        Scan(String s) { this.s = s; }

        char peek() {
            while (i < s.length() && " \t\r\n\uFEFF".indexOf(s.charAt(i)) >= 0) i++;
            return i < s.length() ? s.charAt(i) : 0;
        }
    }

    static Problem json(String text) {
        Scan j = new Scan(text);
        String[] bad = value(j);
        if (bad == null && j.peek() != 0) bad = new String[] {"something after the end", "лишнее после конца"};
        if (bad == null) return null;
        return new Problem(Editor.line(text, Math.min(j.i, Math.max(0, text.length() - 1))), bad[0], bad[1]);
    }

    private static String[] value(Scan j) {
        char c = j.peek();
        if (c == '{' || c == '[') {
            if (++j.depth > 200) return new String[] {"nested too deep", "слишком глубокая вложенность"};
            char close = c == '{' ? '}' : ']';
            j.i++;
            if (j.peek() == close) { j.i++; j.depth--; return null; }
            while (true) {
                if (c == '{') {
                    if (j.peek() != '"') return new String[] {"a \"key\" is expected", "нужен \"ключ\""};
                    String[] bad = string(j);
                    if (bad != null) return bad;
                    if (j.peek() != ':') return new String[] {"a colon is expected", "нужно двоеточие"};
                    j.i++;
                }
                String[] bad = value(j);
                if (bad != null) return bad;
                char n = j.peek();
                if (n == ',') j.i++;
                else if (n == close) { j.i++; j.depth--; return null; }
                else return new String[] {"a comma or " + close + " is expected", "нужна запятая или " + close};
            }
        }
        if (c == '"') return string(j);
        int from = j.i;
        while (j.i < j.s.length() && (Character.isLetterOrDigit(j.s.charAt(j.i)) || "+-.".indexOf(j.s.charAt(j.i)) >= 0)) j.i++;
        String w = j.s.substring(from, j.i);
        if (bool(w) || w.equals("null") || w.matches("-?(0|[1-9]\\d*)(\\.\\d+)?([eE][-+]?\\d+)?")) return null;
        j.i = from;
        return new String[] {"a value is expected", "нужно значение"};
    }

    private static String[] string(Scan j) {
        for (int i = j.i + 1; i < j.s.length(); i++) {
            char c = j.s.charAt(i);
            if (c == '"') { j.i = i + 1; return null; }
            if (c == '\n') break;
            if (c == '\\' && (++i >= j.s.length() || "\"\\/bfnrtu".indexOf(j.s.charAt(i)) < 0
                    || j.s.charAt(i) == 'u' && !j.s.substring(i + 1, Math.min(j.s.length(), i + 5)).matches("[0-9a-fA-F]{4}"))) {
                j.i = i;
                return new String[] {"a wrong \\ escape", "неверная \\ последовательность"};
            }
        }
        return new String[] {"the text is not closed", "строка не закрыта"};
    }

    // Properties

    private static Problem properties(String text) {
        Map<String, Integer> seen = new HashMap<>();
        String[] lines = text.split("\n", -1);
        boolean more = false;
        for (int n = 0; n < lines.length; n++) {
            String s = lines[n].trim();
            boolean continuation = more;
            int slashes = 0;
            while (slashes < s.length() && s.charAt(s.length() - 1 - slashes) == '\\') slashes++;
            more = slashes % 2 == 1;
            if (continuation || s.isEmpty() || s.startsWith("#") || s.startsWith("!")) continue;
            for (int i = s.indexOf("\\u"); i >= 0; i = s.indexOf("\\u", i + 2)) {
                if (!s.substring(i + 2, Math.min(s.length(), i + 6)).matches("[0-9a-fA-F]{4}")) return new Problem(n, "a wrong \\u escape", "неверная \\u последовательность");
            }
            int sep = 0;
            while (sep < s.length() && "=: \t".indexOf(s.charAt(sep)) < 0) sep += s.charAt(sep) == '\\' ? 2 : 1;
            String key = s.substring(0, Math.min(sep, s.length()));
            if (seen.put(key, n) != null) return new Problem(n, "the key " + key + " is there twice", "ключ " + key + " повторяется");
        }
        return null;
    }

    // YAML: the parts of it that configs are made of

    /** The line without its comment, and in {@code open} what is left open: a quote or the depth of brackets. */
    private static final class Open {
        char quote;
        int depth;

        String strip(String s) {
            for (int i = 0; i < s.length(); i++) {
                char c = s.charAt(i);
                if (quote != 0) {
                    if (c == '\\' && quote == '"' || c == '\'' && quote == '\'' && s.startsWith("''", i)) i++;
                    else if (c == quote) quote = 0;
                } else if (c == '#' && (i == 0 || s.charAt(i - 1) == ' ' || s.charAt(i - 1) == '\t')) {
                    return s.substring(0, i);
                } else if ((c == '"' || c == '\'') && (i == 0 || " [{,:-".indexOf(s.charAt(i - 1)) >= 0) && starts(s, i)) {
                    quote = c;
                } else if ((c == '[' || c == '{') && (depth > 0 || starts(s, i))) {
                    depth++;
                } else if ((c == ']' || c == '}') && depth > 0) {
                    depth--;
                }
            }
            return s;
        }

        /** Whether a value may begin here: at the start, after "- " or ": ", or inside brackets. */
        private boolean starts(String s, int i) {
            String b = s.substring(0, i).trim();
            return b.isEmpty() || b.equals("-") || b.endsWith(":") && i > 0 && s.charAt(i - 1) == ' ' || depth > 0 || b.endsWith(" -");
        }
    }

    private static Problem yaml(String text, Map<String, String> values, Map<String, Integer> lines) {
        String[] all = text.split("\n", -1);
        // The mappings the current line is inside of: indent, path, keys seen.
        List<Object[]> stack = new ArrayList<>();
        Open open = new Open();
        int opened = 0, block = -1, plain = -1;
        for (int n = 0; n < all.length; n++) {
            String raw = all[n].endsWith("\r") ? all[n].substring(0, all[n].length() - 1) : all[n];
            if (open.quote != 0 || open.depth > 0) {
                open.strip(raw);
                continue;
            }
            int indent = 0;
            while (indent < raw.length() && raw.charAt(indent) == ' ') indent++;
            if (raw.trim().isEmpty()) continue;
            if (block >= 0 && indent > block) continue;
            block = -1;
            if (indent < raw.length() && raw.charAt(indent) == '\t') {
                if (raw.trim().startsWith("#")) continue;
                return new Problem(n, "a tab is used for indentation", "в отступе табуляция");
            }
            String s = open.strip(raw.substring(indent)).trim();
            if (s.isEmpty()) continue;
            opened = n;
            if (s.equals("---") || s.equals("...") || s.startsWith("%")) {
                stack.clear();
                continue;
            }
            // A plain value may go on in deeper lines.
            if (plain >= 0 && indent > plain && !s.matches("[^\"'\\[{]*?:( .*)?")) continue;
            plain = -1;
            boolean item = false;
            while (s.equals("-") || s.startsWith("- ")) {
                while (!stack.isEmpty() && (Integer) stack.get(stack.size() - 1)[0] > indent) stack.remove(stack.size() - 1);
                item = true;
                String rest = s.substring(1).trim();
                indent += s.length() - rest.length();
                s = rest;
            }
            if (s.isEmpty()) continue;
            boolean deeper = !stack.isEmpty() && indent > (Integer) stack.get(stack.size() - 1)[0];
            while (!stack.isEmpty() && (Integer) stack.get(stack.size() - 1)[0] > indent) stack.remove(stack.size() - 1);
            Object[] top = stack.isEmpty() ? null : stack.get(stack.size() - 1);
            int colon = colon(s);
            if (top != null && !deeper && !item && (Integer) top[0] != indent) return new Problem(n, "the indentation fits no level above", "отступ не совпадает ни с одним уровнем");
            if (colon < 0) {
                if (top != null && (Integer) top[0] == indent && !item && "{[\"'".indexOf(s.charAt(0)) < 0) return new Problem(n, "a colon is missing", "не хватает двоеточия");
                plain = indent - 1;
                continue;
            }
            String key = s.substring(0, colon).trim(), value = s.substring(colon + 1).trim();
            if (top == null || (Integer) top[0] != indent || item) {
                if (top != null && (Integer) top[0] == indent) stack.remove(stack.size() - 1);
                String parent = stack.isEmpty() ? "" : String.valueOf(stack.get(stack.size() - 1)[3]);
                stack.add(top = new Object[] {indent, parent + (item ? "/" + n : ""), new java.util.HashSet<String>(), ""});
            }
            @SuppressWarnings("unchecked")
            java.util.Set<String> keys = (java.util.Set<String>) top[2];
            if (!keys.add(key) && !key.equals("<<")) return new Problem(n, "the key " + key + " is there twice", "ключ " + key + " повторяется");
            String path = top[1] + "." + key;
            top[3] = path;
            if (value.matches("[&!]\\S+")) value = "";
            if (value.matches("([&!]\\S+ )?[|>][-+0-9]*")) block = indent;
            else if (!value.isEmpty()) {
                values.put(path, value);
                lines.put(path, n);
                if ("\"'[{".indexOf(value.charAt(0)) < 0) plain = indent;
                else if (open.quote == 0 && open.depth == 0 && (value.charAt(0) == '"' || value.charAt(0) == '\'') && value.charAt(value.length() - 1) != value.charAt(0))
                    return new Problem(n, "something follows the closing quote", "после закрывающей кавычки что-то есть");
            }
        }
        if (open.quote != 0) return new Problem(opened, "a quote is not closed", "кавычка не закрыта");
        if (open.depth > 0) return new Problem(opened, "a bracket is not closed", "скобка не закрыта");
        return null;
    }

    /** The colon that ends a key, or -1. */
    private static int colon(String s) {
        int i = 0;
        if (s.charAt(0) == '"' || s.charAt(0) == '\'') {
            i = s.indexOf(s.charAt(0), 1);
            if (i < 0) return -1;
        }
        for (; i < s.length(); i++) if (s.charAt(i) == ':' && (i + 1 == s.length() || s.charAt(i + 1) == ' ')) return i;
        return -1;
    }
}
