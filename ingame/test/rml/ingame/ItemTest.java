package rml.ingame;

import java.util.Map;

/** Tests of what the item section works out by itself: the data format, the fields, the commands and the rights. */
final class ItemTest {
    private static final ItemData.Kind OLD = ItemData.Kind.OLD, MIDDLE = ItemData.Kind.MIDDLE, MODERN = ItemData.Kind.MODERN;

    private ItemTest() {}

    static void run() throws Exception {
        snbt();
        fields();
        commands();
        rights();
        keys();
        names();
        InventoryTest.run();
    }

    private static String line(String s) {
        try {
            return Snbt.line(Snbt.parse(s));
        } catch (Snbt.Bad e) {
            return e.at + " " + e.en;
        }
    }

    private static void snbt() throws Exception {
        String all = "{b:1b,s:-2s,i:3,l:4L,f:1.5f,d:0.25d,t:\"a \\\"q\\\" \\\\ Ж\",list:[1,2],e:[],c:{},ba:[B;1b,-1b],ia:[I;5],la:[L;6L],\"a key\":\"x\"}";
        RecipeTest.same("every type", all, line(all));
        RecipeTest.same("pretty reads back", Snbt.parse(all), Snbt.parse(Snbt.pretty(Snbt.parse(all))));
        RecipeTest.same("pretty", "{\n  id: \"minecraft:stone\",\n  tag: {\n    n: '{\"text\":\"it\"}',\n    l: [\n      1s\n    ]\n  }\n}",
                Snbt.pretty(Snbt.parse("{id:'minecraft:stone',tag:{n:'{\"text\":\"it\"}',l:[1s]}}")));
        RecipeTest.same("both quotes", "{a:\"it's \\\"\"}", line(Snbt.pretty(Snbt.parse("{a:\"it's \\\"\"}"))));
        RecipeTest.same("words and numbers", "{a:\"stone\",b:1b,c:0b,d:\"007\",e:1.0E10d,f:\"1.2.3\",g:5b}", line("{a: stone, b: true, c: false, d: 007, e: 1e10, f: 1.2.3, g: 5B,}"));
        String[][] bad = {{"", "0 Item data starts with {"}, {"[]", "0 Item data starts with {"}, {"{a:1", "4 A comma or } is missing"}, {"{", "1 The closing } is missing"}, {"{a}", "2 A colon is missing after a"},
            {"{a:}", "3 A value is missing"}, {"{a:1,a:2}", "5 This name is there twice: a"}, {"{a:\"x}", "3 The closing quote is missing"}, {"{a:300b}", "3 The number does not fit its type: 300b"},
            {"{a:[1,b]}", "6 All values of a list have the same type"}, {"{a:[I;x]}", "6 All values of a list have the same type"}, {"{a:[1", "5 A comma or ] is missing"}, {"{} x", "3 Extra text after the end"},
            {"{a:[X;1]}", "4 Arrays start with B; I; or L;"}, {"{a:99999999999}", "3 The number does not fit its type: 99999999999"}};
        for (String[] b : bad) RecipeTest.same("rejects " + b[0], b[1], line(b[0]));
        StringBuilder deep = new StringBuilder("{a:");
        for (int i = 0; i < 5000; i++) deep.append('[');
        RecipeTest.same("too deep", true, line(deep.toString()).endsWith("Nested too deeply"));
    }

    private interface Change { void on(Map<String, Object> m) throws Exception; }

    private static String after(ItemData.Kind k, String id, Change... cs) throws Exception {
        Map<String, Object> m = ItemData.create(k, id);
        for (Change c : cs) {
            try {
                c.on(m);
            } catch (ItemData.Problem p) {
                return p.en;
            }
        }
        return Snbt.line(m);
    }

    private static void fields() throws Exception {
        RecipeTest.same("old", "{id:35s,Count:1b,Damage:14s}", after(OLD, "35:14"));
        RecipeTest.same("1.12 variant", "{id:\"minecraft:planks\",Count:1b,Damage:2s}", after(MIDDLE, "minecraft:planks:2"));
        RecipeTest.same("modern", "{id:\"minecraft:stone\",Count:64b}", after(MODERN, "minecraft:stone", m -> ItemData.count(m, " 64 ")));
        for (String s : new String[] {"0", "65", "x", ""}) RecipeTest.same("count " + s, "Enter a number from 1 to 64", after(OLD, "1", m -> ItemData.count(m, s)));
        RecipeTest.same("modern damage", "{id:\"minecraft:bow\",Count:1b,tag:{Damage:7}}", after(MODERN, "minecraft:bow", m -> ItemData.damage(MODERN, m, "7")));
        RecipeTest.same("another item has no wear", "{id:\"minecraft:dirt\",Count:1b}", after(MODERN, "minecraft:bow", m -> ItemData.damage(MODERN, m, "7"), m -> ItemData.item(MODERN, m, "minecraft:dirt")));
        String full = "{id:\"minecraft:bow\",Count:1b,tag:{display:{Name:\"{\\\"text\\\":\\\"a \\\\\\\"b\\\\\\\"\\\"}\",Lore:[\"{\\\"text\\\":\\\"x\\\"}\",\"{\\\"text\\\":\\\"y\\\"}\"]},"
                + "Enchantments:[{id:\"minecraft:power\",lvl:5s},{id:\"my:own\",lvl:1s}]}}";
        Change[] c = {m -> ItemData.name(MODERN, m, "a \"b\""), m -> ItemData.lore(MODERN, m, "x | y"), m -> ItemData.enchantments(MODERN, m, "Power 5, my:own")};
        RecipeTest.same("modern name, lore, enchantments", full, after(MODERN, "minecraft:bow", c));
        Map<String, Object> m = Snbt.parse(full);
        RecipeTest.same("read back", "a \"b\"/x | y/power 5, my:own 1", ItemData.name(MODERN, m) + "/" + ItemData.lore(MODERN, m) + "/" + ItemData.enchantments(MODERN, m));
        RecipeTest.same("removing them leaves nothing", "{id:\"minecraft:bow\",Count:1b}", after(MODERN, "minecraft:bow", c[0], c[1], c[2], x -> ItemData.name(MODERN, x, ""), x -> ItemData.lore(MODERN, x, ""),
                x -> ItemData.enchantments(MODERN, x, "")));
        RecipeTest.same("1.12 name and enchantment", "{id:\"minecraft:bow\",Count:1b,Damage:0s,tag:{display:{Name:\"Лук\"},ench:[{id:48s,lvl:5s}]}}",
                after(MIDDLE, "minecraft:bow", x -> ItemData.name(MIDDLE, x, "Лук"), x -> ItemData.enchantments(MIDDLE, x, "power 5")));
        RecipeTest.same("1.12 numbers", "silk_touch 1, 99 2", ItemData.enchantments(MIDDLE, Snbt.parse("{id:a,tag:{ench:[{id:33s,lvl:1s},{id:99s,lvl:2s}]}}")));
        RecipeTest.same("books store them", "{id:\"minecraft:enchanted_book\",Count:1b,tag:{StoredEnchantments:[{id:\"minecraft:mending\",lvl:1s}]}}",
                after(MODERN, "minecraft:enchanted_book", x -> ItemData.enchantments(MODERN, x, "mending")));
        RecipeTest.same("unknown enchantment", "Unknown enchantment: sharp", after(MODERN, "minecraft:bow", x -> ItemData.enchantments(MODERN, x, "sharp 5")));
        RecipeTest.same("too new for 1.12", "Unknown enchantment: riptide", after(MIDDLE, "minecraft:bow", x -> ItemData.enchantments(MIDDLE, x, "riptide 1")));
        RecipeTest.same("styled name", "Big sword", ItemData.name(MODERN, Snbt.parse("{id:a,tag:{display:{Name:'[{\"text\":\"Big\",\"color\":\"red\"},{\"text\":\" \",\"extra\":[\"sword\"]}]'}}}")));
        for (String[] b : new String[][] {{"{Count:1b}", "The id is missing"}, {"{id:a,Count:0b}", "Count must be from 1 to 64"}, {"{id:a}", "Count must be from 1 to 64"}, {"{id:a,Count:1b,tag:1}", "tag must be { }"},
            {"{id:a,Count:1b,Damage:x}", "Damage must be a number"}}) {
            String got = "accepted";
            try {
                ItemData.check(Snbt.parse(b[0]));
            } catch (ItemData.Problem p) {
                got = p.en;
            }
            RecipeTest.same("check " + b[0], b[1], got);
        }
    }

    private static String command(ItemData.Kind k, int slot, String data) throws Exception {
        try {
            String c = ItemData.command(k, k == MODERN ? "@s" : "Bob", slot, Snbt.parse(data));
            ItemData.sendable(c, k == OLD ? 100 : 256);
            return c;
        } catch (ItemData.Problem p) {
            return p.en;
        }
    }

    private static void commands() throws Exception {
        String sword = "{id:\"minecraft:bow\",Count:2b,tag:{a:1b,b:\"x y\"}}", old = "{id:35s,Count:3b,Damage:0s}";
        RecipeTest.same("modern give", "give @s minecraft:bow{a:1b,b:\"x y\"} 2", command(MODERN, -1, sword));
        RecipeTest.same("modern replace", "item replace entity @s hotbar.4 with minecraft:bow{a:1b,b:\"x y\"} 2", command(MODERN, 4, sword));
        RecipeTest.same("1.12 give", "give Bob minecraft:bow 2 0 {a:1b,b:\"x y\"}", command(MIDDLE, -1, sword));
        RecipeTest.same("1.12 replace", "replaceitem entity Bob slot.hotbar.4 minecraft:bow 2 0 {a:1b,b:\"x y\"}", command(MIDDLE, 4, sword));
        RecipeTest.same("1.5 give", "give Bob 35 3 0", command(MIDDLE, 4, old));
        RecipeTest.same("old give", "give Bob 35 3", command(OLD, -1, old));
        RecipeTest.same("old has no variants", "In this version /give cannot set damage or variant", command(OLD, -1, "{id:35s,Count:1b,Damage:2s}"));
        RecipeTest.same("1.5 has no data", "In this version /give cannot set names or enchantments", command(MIDDLE, -1, "{id:35s,Count:1b,Damage:2s,tag:{a:1}}"));
        RecipeTest.same("no section sign", "Servers do not accept the character § in commands", command(MIDDLE, -1, "{id:\"a:b\",Count:1b,tag:{a:\"§c\"}}"));
        StringBuilder x = new StringBuilder();
        for (int i = 0; i < 250; i++) x.append('x');
        RecipeTest.same("too long", "Too long for a command (280 of 256 characters)", command(MODERN, -1, "{id:\"minecraft:bow\",Count:1b,tag:{a:\"" + x + "\"}}"));
    }

    private static void rights() {
        RecipeTest.same("own world", Rights.YES, Rights.of(true, false, false, true));
        RecipeTest.same("creative on a server", Rights.YES, Rights.of(false, true, false, false));
        RecipeTest.same("operator", Rights.YES, Rights.of(false, false, true, false));
        RecipeTest.same("ordinary player", Rights.NO, Rights.of(false, false, false, false));
        RecipeTest.same("silent server", Rights.UNKNOWN, Rights.of(false, false, null, false));
        RecipeTest.same("silent server that refused", Rights.NO, Rights.of(false, false, null, true));
        for (boolean ru : new boolean[] {false, true}) {
            RecipeTest.same("denial fits the status line", true, Rights.denied(ru).length() <= 66);
            RecipeTest.same("silence fits the status line", true, Rights.unheeded(ru).length() <= 66);
        }
        for (String s : new String[] {"§cYou do not have permission to use this command.", "Unknown command. Type \"help\" for help.", "У вас нет прав на эту команду"}) RecipeTest.same("refusal " + s, true, Rights.refusal(s));
        for (String s : new String[] {"Giving Bob some 35", "<Bob> hello", "Given [Bow] * 1 to Bob"}) RecipeTest.same("no refusal " + s, false, Rights.refusal(s));
    }

    private static void keys() {
        Editor e = new Editor(true);
        for (char c : "ab {".toCharArray()) e.type(c);
        e.key(Keys.ENTER, false, false, null, false);
        RecipeTest.same("enter indents", "ab {\n  ", e.text());
        e.key(Keys.UP, false, false, null, false);
        e.key(Keys.END, false, true, null, false);
        e.type('!');
        RecipeTest.same("typing replaces the selection", "ab!\n  ", e.text());
        e.key(Keys.BACKSPACE, true, false, null, false);
        RecipeTest.same("nothing when locked", false, e.key(Keys.DELETE, false, false, null, true));
        e.key(Keys.A, true, false, null, false);
        e.key(Keys.DELETE, false, false, null, false);
        RecipeTest.same("delete all", "", e.text());
        e.key(Keys.UP, false, false, null, false);
        e.key(Keys.LEFT, true, false, null, false);
        e.key(Keys.PAGE_DOWN, false, true, null, false);
        RecipeTest.same("moving in an empty text", "", e.text());
    }

    private static void names() throws Exception {
        java.util.Set<String> ids = new java.util.HashSet<>();
        String text = new String(java.nio.file.Files.readAllBytes(java.nio.file.Paths.get("res/items.txt")), "UTF-8");
        for (String l : text.trim().split("\n")) RecipeTest.same("item table: " + l, true, l.matches("\\d+ [ -~]+\\|[А-Яа-яЁё ,()0-9A-Za-z]+") && ids.add(l.substring(0, l.indexOf(' '))));
    }
}
