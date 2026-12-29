package rml.ingame;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The fields of an item inside its data, and the commands that give it, for each group of versions. */
final class ItemData {
    /** OLD: up to 1.2.5, numbers only. MIDDLE: 1.3 to 1.12. MODERN: 1.13 to 1.20.4. COMPONENT: 1.20.5 and later. */
    enum Kind {
        OLD, MIDDLE, MODERN, COMPONENT;

        /** Text ids without numbers of variants. */
        boolean flat() { return this == MODERN || this == COMPONENT; }
    }

    /** Before 1.21.5 components keep text as JSON and enchantments inside "levels". */
    static boolean json() { return Version.running() >= 0 && Version.running() < Commands.PLAIN_TEXT; }

    /** A message for the player, in both languages. */
    static final class Problem extends Exception {
        final String en, ru;

        Problem(String en, String ru) {
            super(en);
            this.en = en;
            this.ru = ru;
        }
    }

    /** Names by the number they have up to 1.12; those without a number came later. */
    static final Map<String, Integer> ENCHANTMENTS = new LinkedHashMap<>();

    static {
        String t = "protection 0 fire_protection 1 feather_falling 2 blast_protection 3 projectile_protection 4 respiration 5 aqua_affinity 6 thorns 7 depth_strider 8 frost_walker 9 "
                + "binding_curse 10 sharpness 16 smite 17 bane_of_arthropods 18 knockback 19 fire_aspect 20 looting 21 sweeping 22 efficiency 32 silk_touch 33 unbreaking 34 fortune 35 "
                + "power 48 punch 49 flame 50 infinity 51 luck_of_the_sea 61 lure 62 mending 70 vanishing_curse 71 loyalty -1 impaling -1 riptide -1 channeling -1 multishot -1 "
                + "quick_charge -1 piercing -1 soul_speed -1 swift_sneak -1";
        String[] w = t.split(" ");
        for (int i = 0; i < w.length; i += 2) ENCHANTMENTS.put(w[i], Integer.parseInt(w[i + 1]));
    }

    private ItemData() {}

    /** @param id as the book has it: "4", "35:14", "minecraft:stone" or "minecraft:planks:1" */
    static Map<String, Object> create(Kind kind, String id) {
        Map<String, Object> m = new LinkedHashMap<>();
        m.put("id", "");
        if (kind == Kind.COMPONENT) m.put("count", new Snbt.Num(1, 'i'));
        else m.put("Count", new Snbt.Num(1, 'b'));
        if (!kind.flat()) m.put("Damage", new Snbt.Num(0, 's'));
        item(kind, m, id);
        return m;
    }

    /** For another type: takes name, description and enchantments off, or moves them to where the new type keeps them. */
    static void changed(Kind kind, Map<String, Object> m, String id, boolean keep) {
        if (kind == Kind.COMPONENT) {
            Object e = parts(m, false) == null ? null : parts(m, false).remove(enchantmentsAt(kind, m));
            item(kind, m, id);
            if (!keep) m.remove("components");
            else if (e != null) parts(m, true).put(enchantmentsAt(kind, m), e);
            return;
        }
        Map<String, Object> t = tag(m, false);
        Object e = t == null ? null : t.remove(enchantmentsAt(kind, m));
        item(kind, m, id);
        if (keep) {
            if (e != null) tag(m, true).put(enchantmentsAt(kind, m), e);
        } else {
            if (display(m) != null) {
                display(m).remove("Name");
                display(m).remove("Lore");
            }
            clean(m);
        }
    }

    /** Makes it another item; count, name and enchantments stay. */
    static void item(Kind kind, Map<String, Object> m, String id) {
        Matcher p = Pattern.compile("(\\d+|[a-z0-9_.-]+:[a-z0-9_./-]+?)(?::(\\d+))?").matcher(id);
        if (!p.matches()) throw new IllegalArgumentException(id);
        m.put("id", Character.isDigit(p.group(1).charAt(0)) && p.group(1).indexOf(':') < 0 ? new Snbt.Num(p.group(1), 's') : p.group(1));
        if (!kind.flat()) m.put("Damage", new Snbt.Num(p.group(2) == null ? "0" : p.group(2), 's'));
        else if (kind == Kind.COMPONENT) {
            if (parts(m, false) != null) parts(m, false).remove("minecraft:damage");
            clean(m);
        } else if (tag(m, false) != null) {
            tag(m, false).remove("Damage");
            clean(m);
        }
    }

    static String id(Map<String, Object> m) {
        Object o = m.get("id");
        return o instanceof Snbt.Num ? ((Snbt.Num) o).text : o instanceof String ? (String) o : "";
    }

    private static long num(Object o, long other) { return o instanceof Snbt.Num ? ((Snbt.Num) o).whole() : other; }

    static int count(Map<String, Object> m) { return (int) num(m.get(m.containsKey("count") ? "count" : "Count"), 0); }

    static void count(Map<String, Object> m, int n) {
        if (m.containsKey("count")) m.put("count", new Snbt.Num(n, 'i'));
        else m.put("Count", new Snbt.Num(n, 'b'));
    }

    static int damage(Kind kind, Map<String, Object> m) {
        if (kind == Kind.COMPONENT) return (int) num(parts(m, false) == null ? null : parts(m, false).get("minecraft:damage"), 0);
        return (int) num(!kind.flat() ? m.get("Damage") : tag(m, false) == null ? null : tag(m, false).get("Damage"), 0);
    }

    private static int number(String s, int min, int max) throws Problem {
        try {
            int n = Integer.parseInt(s.trim());
            if (n >= min && n <= max) return n;
        } catch (NumberFormatException e) {
            // The same message.
        }
        throw new Problem("Enter a number from " + min + " to " + max, "Введите число от " + min + " до " + max);
    }

    static void count(Map<String, Object> m, String s) throws Problem { count(m, s, 64); }

    static void count(Map<String, Object> m, String s, int max) throws Problem { count(m, number(s, 1, max)); }

    static void damage(Kind kind, Map<String, Object> m, String s) throws Problem {
        int n = number(s, 0, Short.MAX_VALUE);
        if (!kind.flat()) m.put("Damage", new Snbt.Num(n, 's'));
        else if (kind == Kind.COMPONENT) {
            if (n > 0) parts(m, true).put("minecraft:damage", new Snbt.Num(n, 'i'));
            else if (parts(m, false) != null) parts(m, false).remove("minecraft:damage");
            clean(m);
        } else if (n > 0 || tag(m, false) != null) tag(m, true).put("Damage", new Snbt.Num(n, 'i'));
    }

    private static Map<String, Object> child(Map<String, Object> m, String key, boolean make) {
        Map<String, Object> c = Json.map(m.get(key));
        if (c == null && make) m.put(key, c = new LinkedHashMap<>());
        return c;
    }

    private static Map<String, Object> tag(Map<String, Object> m, boolean make) { return child(m, "tag", make); }

    private static Map<String, Object> parts(Map<String, Object> m, boolean make) { return child(m, "components", make); }

    private static Map<String, Object> display(Map<String, Object> m) { return tag(m, false) == null ? null : child(tag(m, false), "display", false); }

    /** The game has no empty parts; two stacks that differ only by one would not pile up. */
    private static void clean(Map<String, Object> m) {
        if (parts(m, false) != null && parts(m, false).isEmpty()) m.remove("components");
        Map<String, Object> t = tag(m, false);
        if (t == null) return;
        if (display(m) != null && display(m).isEmpty()) t.remove("display");
        if (t.isEmpty()) m.remove("tag");
    }

    /** Text of a chat component, whatever its styles. */
    static String plain(Object o) {
        if (o instanceof String) return (String) o;
        StringBuilder b = new StringBuilder();
        if (o instanceof List) for (Object x : (List<?>) o) b.append(plain(x));
        if (o instanceof Map) {
            if (Json.get(o, "text") != null) b.append(plain(Json.get(o, "text")));
            else if (Json.get(o, "translate") != null) b.append(plain(Json.get(o, "translate")));
            if (Json.get(o, "extra") != null) b.append(plain(Json.get(o, "extra")));
        }
        return b.toString();
    }

    private static String shown(Kind kind, Object o) {
        if (kind == Kind.COMPONENT && !json()) return o == null ? "" : plain(o);
        if (!(o instanceof String)) return "";
        if (!kind.flat()) return (String) o;
        try {
            return plain(Json.parse((String) o));
        } catch (IllegalArgumentException e) {
            return (String) o;
        }
    }

    private static String stored(Kind kind, String s) {
        if (!kind.flat() || kind == Kind.COMPONENT && !json()) return s;
        StringBuilder b = new StringBuilder("{\"text\":\"");
        for (char c : s.toCharArray()) {
            if (c == '"' || c == '\\') b.append('\\');
            b.append(c);
        }
        return b.append("\"}").toString();
    }

    static String name(Kind kind, Map<String, Object> m) {
        if (kind == Kind.COMPONENT) return parts(m, false) == null ? "" : shown(kind, parts(m, false).get("minecraft:custom_name"));
        return display(m) == null ? "" : shown(kind, display(m).get("Name"));
    }

    static void name(Kind kind, Map<String, Object> m, String s) {
        if (kind == Kind.COMPONENT) {
            if (!s.isEmpty()) parts(m, true).put("minecraft:custom_name", stored(kind, s));
            else if (parts(m, false) != null) parts(m, false).remove("minecraft:custom_name");
            clean(m);
            return;
        }
        if (s.isEmpty()) {
            if (display(m) != null) display(m).remove("Name");
            clean(m);
        } else {
            child(tag(m, true), "display", true).put("Name", stored(kind, s));
        }
    }

    /** Lines are separated by |. */
    static String lore(Kind kind, Map<String, Object> m) {
        StringBuilder b = new StringBuilder();
        List<Object> l = kind == Kind.COMPONENT ? parts(m, false) == null ? null : Json.list(parts(m, false).get("minecraft:lore"))
                : display(m) == null ? null : Json.list(display(m).get("Lore"));
        if (l != null) for (int i = 0; i < l.size(); i++) b.append(i > 0 ? " | " : "").append(shown(kind, l.get(i)));
        return b.toString();
    }

    static void lore(Kind kind, Map<String, Object> m, String s) {
        if (s.trim().isEmpty()) {
            if (parts(m, false) != null) parts(m, false).remove("minecraft:lore");
            if (display(m) != null) display(m).remove("Lore");
            clean(m);
            return;
        }
        List<Object> l = new ArrayList<>();
        for (String line : s.split("\\|", -1)) l.add(stored(kind, line.trim()));
        if (kind == Kind.COMPONENT) parts(m, true).put("minecraft:lore", l);
        else child(tag(m, true), "display", true).put("Lore", l);
    }

    private static String enchantmentsAt(Kind kind, Map<String, Object> m) {
        String id = id(m);
        if (kind == Kind.COMPONENT) return id.equals("minecraft:enchanted_book") ? "minecraft:stored_enchantments" : "minecraft:enchantments";
        return id.equals("minecraft:enchanted_book") || id.equals("403") ? "StoredEnchantments" : kind == Kind.MODERN ? "Enchantments" : "ench";
    }

    static String enchantments(Kind kind, Map<String, Object> m) {
        StringBuilder b = new StringBuilder();
        if (kind == Kind.COMPONENT) {
            Map<String, Object> e = parts(m, false) == null ? null : Json.map(parts(m, false).get(enchantmentsAt(kind, m)));
            if (e != null && Json.map(e.get("levels")) != null) e = Json.map(e.get("levels"));
            if (e != null) for (Map.Entry<String, Object> x : e.entrySet()) b.append(b.length() > 0 ? ", " : "").append(x.getKey().replaceFirst("^minecraft:", "")).append(' ').append(num(x.getValue(), 1));
            return b.toString();
        }
        List<Object> l = tag(m, false) == null ? null : Json.list(tag(m, false).get(enchantmentsAt(kind, m)));
        if (l != null) for (Object e : l) {
            Object id = Json.get(e, "id");
            String n = id instanceof String ? ((String) id).replaceFirst("^minecraft:", "") : "" + num(id, 0);
            if (id instanceof Snbt.Num) for (Map.Entry<String, Integer> k : ENCHANTMENTS.entrySet()) if (k.getValue() == num(id, 0)) n = k.getKey();
            b.append(b.length() > 0 ? ", " : "").append(n).append(' ').append(num(Json.get(e, "lvl"), 1));
        }
        return b.toString();
    }

    /** "sharpness 5, unbreaking 3"; without a number the level is 1. */
    static void enchantments(Kind kind, Map<String, Object> m, String s) throws Problem {
        List<Object> l = new ArrayList<>();
        for (String part : s.split(",")) {
            String p = part.trim().toLowerCase(java.util.Locale.ROOT).replaceFirst("^minecraft:", "");
            if (p.isEmpty()) continue;
            Matcher w = Pattern.compile("([a-z0-9_:./ -]*?)(?:\\s+(\\d+))?").matcher(p);
            String n = w.matches() ? w.group(1).trim().replace(' ', '_') : p;
            Integer number = n.matches("\\d{1,4}") && !kind.flat() ? Integer.valueOf(n) : ENCHANTMENTS.get(n);
            boolean other = kind.flat() && n.matches("[a-z0-9_.-]+:[a-z0-9_./-]+");
            if (!other && (number == null || !kind.flat() && number < 0)) throw new Problem("Unknown enchantment: " + n, "Неизвестное зачарование: " + n);
            int level = w.matches() && w.group(2) != null ? number(w.group(2), 1, kind.flat() ? 255 : Short.MAX_VALUE) : 1;
            Map<String, Object> e = new LinkedHashMap<>();
            e.put("id", kind.flat() ? (Object) (other ? n : "minecraft:" + n) : new Snbt.Num(number, 's'));
            e.put("lvl", new Snbt.Num(level, 's'));
            l.add(e);
        }
        if (kind == Kind.COMPONENT) {
            Map<String, Object> levels = new LinkedHashMap<>();
            for (Object e : l) levels.put((String) Json.get(e, "id"), new Snbt.Num(((Snbt.Num) Json.get(e, "lvl")).whole(), 'i'));
            if (levels.isEmpty()) {
                if (parts(m, false) != null) parts(m, false).remove(enchantmentsAt(kind, m));
            } else {
                Object value = levels;
                if (json()) {
                    Map<String, Object> in = new LinkedHashMap<>();
                    in.put("levels", levels);
                    value = in;
                }
                parts(m, true).put(enchantmentsAt(kind, m), value);
            }
        } else if (!l.isEmpty()) tag(m, true).put(enchantmentsAt(kind, m), l);
        else if (tag(m, false) != null) tag(m, false).remove(enchantmentsAt(kind, m));
        clean(m);
    }

    static String someEnchantments(Kind kind) {
        StringBuilder b = new StringBuilder();
        for (Map.Entry<String, Integer> e : ENCHANTMENTS.entrySet()) if (kind.flat() || e.getValue() >= 0) b.append(b.length() > 0 ? ", " : "").append(e.getKey());
        return b.toString();
    }

    /** What the game cannot take, said before it is asked. */
    static void check(Map<String, Object> m) throws Problem {
        Object id = m.get("id");
        if (id instanceof String ? ((String) id).isEmpty() : !(id instanceof Snbt.Num)) throw new Problem("The id is missing", "Не указан id предмета");
        boolean parts = m.containsKey("count");
        if (parts ? count(m) < 1 || count(m) > 99 : !(m.get("Count") instanceof Snbt.Num) || count(m) < 1 || count(m) > 64) throw new Problem("Count must be from 1 to 64", "Count должен быть от 1 до 64");
        if (m.containsKey("components") && !(m.get("components") instanceof Map)) throw new Problem("components must be { }", "components должен быть { }");
        if (m.containsKey("Damage") && !(m.get("Damage") instanceof Snbt.Num)) throw new Problem("Damage must be a number", "Damage должен быть числом");
        if (m.containsKey("tag") && !(m.get("tag") instanceof Map)) throw new Problem("tag must be { }", "tag должен быть { }");
    }

    /**
     * The command without its slash.
     * @param to   the player's name, or a selector
     * @param slot the slot to replace, as {@link Slots} numbers it, or -1 to give
     */
    static String command(Kind kind, String to, int slot, Map<String, Object> m) throws Problem { return command(kind, to, slot, m, true); }

    /** @param item whether the server has /item; before 1.17 it is /replaceitem. A null m empties the slot. */
    static String command(Kind kind, String to, int slot, Map<String, Object> m, boolean item) throws Problem {
        if (kind == Kind.COMPONENT) {
            // Since 1.20.5 the server always has /item.
            String at = slot < 0 ? "give " + to + " " : "item replace entity " + to + " " + Slots.command(kind, slot) + " with ";
            if (m == null) return at + "air";
            StringBuilder b = new StringBuilder();
            if (parts(m, false) != null) for (Map.Entry<String, Object> e : parts(m, false).entrySet()) b.append(b.length() > 0 ? "," : "").append(e.getKey()).append('=').append(Snbt.line(e.getValue()));
            return at + id(m) + (b.length() > 0 ? "[" + b + "]" : "") + " " + count(m);
        }
        String replace = slot < 0 ? "" : (kind != Kind.MODERN || !item ? "replaceitem entity " : "item replace entity ") + to + " " + Slots.command(kind, slot) + (kind == Kind.MODERN && item ? " with " : " ");
        if (m == null) return replace + (kind == Kind.MODERN ? "air" : "minecraft:air");
        String id = id(m);
        Map<String, Object> t = tag(m, false);
        String data = t == null || t.isEmpty() ? "" : Snbt.line(t);
        int damage = damage(kind, m);
        if (kind == Kind.MODERN) return (slot < 0 ? "give " + to + " " : replace) + id + data + " " + count(m);
        boolean text = m.get("id") instanceof String;
        if (!text && !data.isEmpty()) throw new Problem("In this version /give cannot set names or enchantments", "В этой версии /give не умеет задавать имя и зачарования");
        if (kind == Kind.OLD) {
            if (damage != 0) throw new Problem("In this version /give cannot set damage or variant", "В этой версии /give не умеет задавать прочность и вариант");
            return "give " + to + " " + id + " " + count(m);
        }
        return (slot < 0 || !text ? "give " + to + " " : replace) + id + " " + count(m) + " " + damage + (data.isEmpty() ? "" : " " + data);
    }

    /**
     * Servers disconnect a player who sends longer or other text; better to say so.
     * @param max what this version allows, with the slash
     */
    static void sendable(String command, int max) throws Problem {
        if (command.length() + 1 > max) throw new Problem("Too long for a command (" + (command.length() + 1) + " of " + max + " characters)", "Слишком длинно для команды (" + (command.length() + 1) + " из " + max + " символов)");
        for (char c : command.toCharArray()) if (c == '§' || c < ' ' || c == 127) throw new Problem("Servers do not accept the character § in commands", "Серверы не принимают символ § в командах");
    }
}
