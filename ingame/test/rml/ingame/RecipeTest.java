package rml.ingame;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.jar.JarFile;

/**
 * Tests without a framework: the recipe formats of 1.12, 1.13 to 1.20.4, 1.20.5 and 1.21.2 or later.
 * With paths of game jars as arguments it also reads those and prints the counts.
 */
public final class RecipeTest {
    private static int failed, passed;

    static void same(String what, Object want, Object got) {
        if (String.valueOf(want).equals(String.valueOf(got))) { passed++; return; }
        failed++;
        System.out.println("FAILED " + what + "\n  want " + want + "\n  got  " + got);
    }

    private static final class Fake implements JsonRecipes.Files {
        final Map<String, String> files = new LinkedHashMap<>();

        /** Single quotes for double ones, to keep the cases readable. */
        Fake put(String path, String json) {
            files.put(path, json.replace('\'', '"'));
            return this;
        }

        @Override public List<String> list(String folder) {
            List<String> l = new ArrayList<>();
            for (String f : files.keySet()) if (f.startsWith(folder)) l.add(f);
            return l;
        }

        @Override public String read(String path) { return files.get(path); }
    }

    private static String show(Book.Recipe r) {
        StringBuilder b = new StringBuilder(r.kind + " " + r.w + "x" + r.h);
        for (Book.Item[] c : r.cells) {
            b.append(' ');
            if (c == null) b.append('-');
            else for (int i = 0; i < c.length; i++) b.append(i > 0 ? "|" : "").append(c[i].id.replace("minecraft:", ""));
        }
        return b + " = " + r.count + " " + r.result.id.replace("minecraft:", "");
    }

    private static Book book(Fake f) throws Exception {
        Book b = new Book();
        same("has recipes", true, JsonRecipes.read(f, b));
        b.finish();
        return b;
    }

    private static String first(Fake f) throws Exception {
        Book b = book(f);
        return b.recipes.isEmpty() ? "none, skipped " + b.skipped : show(b.recipes.get(0));
    }

    public static void main(String[] args) throws Exception {
        MenuTest.run();
        json();
        formats();
        searching();
        same("Russian", true, Recipes.russian(java.util.Arrays.asList("fov:0.0", "lang:ru_ru")));
        same("Russian before 1.11", true, Recipes.russian(java.util.Arrays.asList("lang:ru_RU")));
        same("another language", false, Recipes.russian(java.util.Arrays.asList("lang:en_us", "x:ru")));
        same("no language", null, Recipes.russian(java.util.Arrays.asList("fov:0.0")));
        ItemTest.run();
        FilesTest.run();
        int[] sftp = SftpTest.run();
        passed += sftp[0];
        failed += sftp[1];
        for (String jar : args) jar(jar);
        System.out.println(passed + " passed, " + failed + " failed");
        if (failed > 0) System.exit(1);
    }

    private static void json() {
        same("values", "{a=[1.0, -2.5, true, null], b=x\"\nЖ}", Json.parse(" {\"a\": [1, -2.5, true, null], \"b\":\"x\\\"\\n\\u0416\"} "));
        same("empty", "{a={}, b=[]}", Json.parse("{\"a\":{},\"b\":[ ]}"));
        for (String bad : new String[] {"{", "[1,]", "{\"a\" 1}", "\"x", "{} x", "", "\"\\u12"}) {
            try {
                Json.parse(bad);
                same("rejects " + bad, "an error", "none");
            } catch (IllegalArgumentException e) {
                passed++;
            }
        }
    }

    private static void formats() throws Exception {
        String piston = "'pattern':['TTT','#X#','#R#']";
        String want = "crafting 3x3 planks|planks:1 planks|planks:1 planks|planks:1 cobblestone iron_ingot cobblestone cobblestone redstone cobblestone = 1 piston";
        same("1.12 shaped", want, first(new Fake().put("assets/minecraft/recipes/piston.json", "{'type':'crafting_shaped'," + piston
                + ",'key':{'R':{'item':'minecraft:redstone'},'#':{'item':'minecraft:cobblestone'},'T':[{'item':'minecraft:planks','data':0},{'item':'minecraft:planks','data':1}],"
                + "'X':{'item':'minecraft:iron_ingot'}},'result':{'item':'minecraft:piston'}}")));
        want = want.replace("planks:1", "b").replace("planks", "a");
        same("1.13 shaped, nested tag", want, first(new Fake()
                .put("data/minecraft/recipes/piston.json", "{'type':'minecraft:crafting_shaped'," + piston + ",'key':{'R':{'item':'minecraft:redstone'},'#':{'item':'minecraft:cobblestone'},"
                        + "'T':{'tag':'minecraft:planks'},'X':{'item':'minecraft:iron_ingot'}},'result':{'item':'minecraft:piston','count':1}}")
                .put("data/minecraft/tags/items/planks.json", "{'values':['minecraft:a','#minecraft:more']}")
                .put("data/minecraft/tags/items/more.json", "{'values':[{'id':'minecraft:b','required':false},'#minecraft:planks']}")));
        same("1.21.2 shaped", want, first(new Fake()
                .put("data/minecraft/recipe/piston.json", "{'type':'minecraft:crafting_shaped'," + piston + ",'key':{'R':'minecraft:redstone','#':'minecraft:cobblestone','T':'#minecraft:planks',"
                        + "'X':'minecraft:iron_ingot'},'result':{'id':'minecraft:piston'}}")
                .put("data/minecraft/tags/item/planks.json", "{'values':['minecraft:a','minecraft:b']}")));
        same("gaps in a pattern", "crafting 2x2 a - - a = 3 b", first(new Fake().put("data/minecraft/recipe/x.json",
                "{'type':'crafting_shaped','pattern':['a',' a'],'key':{'a':'a'},'result':{'id':'b','count':3}}")));
        same("shapeless", "shapeless 2x2 a a b - = 4 minecraft:dye:7".replace("minecraft:", ""), first(new Fake().put("assets/minecraft/recipes/x.json",
                "{'type':'crafting_shapeless','ingredients':[{'item':'minecraft:a'},{'item':'minecraft:a'},{'item':'minecraft:b'}],'result':{'item':'minecraft:dye','data':7,'count':4}}")));
        same("smelting with a bare result", "smelting 1x1 a|c = 1 b", first(new Fake().put("data/minecraft/recipes/x.json",
                "{'type':'minecraft:smelting','ingredient':[{'item':'minecraft:a'},{'item':'minecraft:c'}],'result':'minecraft:b','experience':0.1}")));
        same("stonecutting with its count outside", "stonecutting 1x1 a = 2 b", first(new Fake().put("data/minecraft/recipes/x.json",
                "{'type':'minecraft:stonecutting','ingredient':{'item':'minecraft:a'},'result':'minecraft:b','count':2}")));
        same("smithing", "smithing 3x1 t a n = 1 b", first(new Fake().put("data/minecraft/recipe/x.json",
                "{'type':'minecraft:smithing_transform','template':'t','base':'a','addition':'n','result':{'id':'b'}}")));
        same("special", "none, skipped 1", first(new Fake().put("data/minecraft/recipe/x.json", "{'type':'minecraft:crafting_special_repairitem'}")));
        same("empty tag", "none, skipped 1", first(new Fake().put("data/minecraft/recipe/x.json",
                "{'type':'crafting_shapeless','ingredients':['#nothing'],'result':{'id':'b'}}")));
        same("no files", false, JsonRecipes.read(new Fake(), new Book()));
    }

    private static void searching() throws Exception {
        Fake f = new Fake();
        for (String id : new String[] {"piston", "sticky_piston", "chest"}) f.put("data/minecraft/recipe/" + id + ".json", "{'type':'crafting_shapeless','ingredients':['slime'],'result':{'id':'" + id + "'}}");
        Book b = new Book();
        JsonRecipes.read(f, b);
        String[][] names = {{"piston", "Поршень", "Piston"}, {"sticky_piston", "Липкий поршень", "Sticky Piston"}, {"chest", "Сундук", "Chest"}};
        for (String[] n : names) { b.item("minecraft:" + n[0]).name = n[1]; b.item("minecraft:" + n[0]).english = n[2]; }
        b.finish();
        String[][] cases = {{"порш", "piston sticky_piston"}, {"PISTON", "piston sticky_piston"}, {"sticky_p", "sticky_piston"}, {"пор лип", "sticky_piston"}, {"che", "chest"}, {"zzz", ""},
            {"", "sticky_piston piston chest"}};
        for (String[] c : cases) {
            List<String> got = new ArrayList<>();
            for (Book.Item i : b.search(c[0])) got.add(i.id.replace("minecraft:", ""));
            same("search " + c[0], c[1], String.join(" ", got));
        }
        same("used in", 3, b.item("minecraft:slime").usedIn.size());
    }

    private static void jar(String path) throws Exception {
        try (JarFile jar = new JarFile(path)) {
            Book b = new Book();
            JsonRecipes.read(new JsonRecipes.Files() {
                @Override public List<String> list(String folder) {
                    List<String> l = new ArrayList<>();
                    for (java.util.jar.JarEntry e : Collections.list(jar.entries())) if (e.getName().startsWith(folder) && e.getName().endsWith(".json")) l.add(e.getName());
                    return l;
                }

                @Override public String read(String p) throws java.io.IOException { return jar.getEntry(p) == null ? null : Art.read(jar.getInputStream(jar.getEntry(p))); }
            }, b);
            b.finish();
            Map<String, Integer> kinds = new java.util.TreeMap<>();
            for (Book.Recipe r : b.recipes) kinds.merge(r.kind, 1, Integer::sum);
            System.out.println(path.replaceAll(".*/", "") + ": " + b.recipes.size() + " recipes " + kinds + ", " + b.skipped + " skipped, " + b.search("").size() + " items");
            for (Book.Recipe r : b.item("minecraft:piston").made) System.out.println("  " + show(r));
        }
    }
}
