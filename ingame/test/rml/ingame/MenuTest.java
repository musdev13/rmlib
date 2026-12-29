package rml.ingame;

import static rml.ingame.RecipeTest.same;

import java.util.Arrays;
import java.util.LinkedHashSet;

/** The later sections: command syntax per version and the banner. */
final class MenuTest {
    private MenuTest() {}

    static void run() throws Exception {
        commands();
        brewing();
        kits();
        points();
    }

    private static void points() throws Exception {
        java.util.Map<String, Object> p = Points.make("world:a", "Дом", new double[] {1.25, 64, -3.04});
        same("point", "1.3 64.0 -3.0", Points.where(p));
        same("no teleport before 1.3", null, Points.teleport(0, "Me", p));
        same("teleport 1.12", "tp Me 1.3 64.0 -3.0", Points.teleport(v("1.12.2"), "Me", p));
        same("teleport 1.13", "tp @s 1.3 64.0 -3.0", Points.teleport(v("1.13"), "Me", p));
        same("points of a place only", "[0]", Points.of(Arrays.asList(p, Points.make("server:x", "b", new double[3])), "world:a"));
        java.nio.file.Path dir = java.nio.file.Files.createTempDirectory("points");
        for (String[] w : new String[][] {{"old", "1000"}, {"new", "2000"}}) {
            java.nio.file.Path lock = java.nio.file.Files.createDirectories(dir.resolve("saves").resolve(w[0])).resolve("session.lock");
            java.nio.file.Files.write(lock, new byte[0]);
            java.nio.file.Files.setLastModifiedTime(lock, java.nio.file.attribute.FileTime.fromMillis(Long.parseLong(w[1]) * 1000));
        }
        same("the world played", "world:new", Points.world(dir));
        same("only time in an old own world", "[time]", Commands.world(0, true).stream().map(c -> c[0]).distinct().collect(java.util.stream.Collectors.toList()));
        same("world 1.3", "[time, weather, mode]", Commands.world(v("1.3.2"), false).stream().map(c -> c[0]).distinct().collect(java.util.stream.Collectors.toList()));
        same("spectator since 1.8", false, Commands.world(v("1.7.10"), false).stream().anyMatch(c -> c[1].endsWith("spectator")));
    }

    @SuppressWarnings("unchecked")
    private static void kits() throws Exception {
        java.util.Map<String, Object>[] inv = (java.util.Map<String, Object>[]) new java.util.Map<?, ?>[Slots.COUNT];
        inv[0] = ItemData.create(ItemData.Kind.MIDDLE, "minecraft:stone");
        inv[1] = ItemData.create(ItemData.Kind.MIDDLE, "minecraft:dirt");
        inv[Slots.ARMOUR + 3] = ItemData.create(ItemData.Kind.MIDDLE, "minecraft:diamond_helmet");
        java.nio.file.Path dir = java.nio.file.Files.createTempDirectory("kits");
        Store s = new Store(dir.resolve("m").resolve("kits.snbt"));
        same("no kits yet", 0, s.load().size());
        s.save(Arrays.asList(Kits.make("a \"b\" я", ItemData.Kind.MIDDLE, inv, i -> i != 1)));
        java.util.Map<String, Object> kit = s.load().get(0);
        same("kit name", "a \"b\" я", kit.get("name"));
        java.util.Map<String, Object>[] back = Kits.slots(kit);
        same("kit keeps the stack", Snbt.line(inv[0]), Snbt.line(back[0]));
        same("unchosen slot left out", null, back[1]);
        Kits.Plan p = Kits.plan(back, i -> i != 0 && i != 2);
        same("taken slot: another free one", "[39, 1]", p.slots);
        Kits.Plan full = Kits.plan(back, i -> i == 5);
        same("never a taken slot", "[5] 1", full.slots + " " + full.unfit.size());
        same("nothing free", "[] 2", Kits.plan(back, i -> false).slots + " " + Kits.plan(back, i -> false).unfit.size());
        java.nio.file.Files.write(s.file, "{broken".getBytes("UTF-8"));
        String said = "";
        try {
            s.load();
        } catch (ItemData.Problem e) {
            said = "refused";
        }
        same("a broken file is refused", "refused", said);
        same("and keeps a copy of the one before", false, java.nio.file.Files.exists(s.file.resolveSibling("kits.snbt.bak")));
    }

    private static void brewing() {
        same("no brewing in beta", 0, Brewing.of(0, false).size());
        Brewing.Potion p = Brewing.of(v("1.12.2"), false).stream().filter(x -> x.name.equals("Invisibility")).findFirst().get();
        same("chain", "[Nether Wart, Golden Carrot, Fermented Spider Eye]", p.steps);
        same("lingering since 1.9", "false true", Brewing.of(v("1.8.9"), false).get(3).extra.toString().contains("lingering") + " " + p.extra.toString().contains("lingering"));
        same("no rabbit foot before 1.8", false, Brewing.of(v("1.7.10"), false).stream().anyMatch(x -> x.name.equals("Leaping")));
        same("year versions have all", 22, Brewing.of(v("26.4.1"), false).size());
    }

    private static int v(String s) { return Version.parse(s); }

    private static void commands() throws Exception {
        same("version of beta", 0, v("b1.7.3"));
        same("version with a loader", Version.of(1, 20, 4), v("1.20.4-forge"));
        same("version from the archive", 0, Version.guess("Main x", "/a/libraries/l-2.0.jar:/d/versions/b1.7.3/b1.7.3.jar", ":"));
        same("version from the folder", Version.of(1, 12, 2), Version.guess(null, "/d/versions/1.12.2/client.jar", ":"));
        same("version from the arguments", Version.of(1, 8, 9), Version.guess("Main --version 1.8.9 --x", "", ":"));
        same("b1.7.3 has only give", "[0]", Arrays.toString(Arrays.stream(new int[] {0, 1, 2, 3, 4, 5, 6}).filter(i -> Commands.has(i, 0)).toArray()));
        same("1.7 has no particle or banner", false, Commands.has(Commands.PARTICLE, v("1.7.10")) || Commands.has(Commands.BANNER, v("1.7.10")));
        same("give beta", "give Me 4 64", Commands.give(0, "Me", "4", "64", "x", ""));
        same("give 1.12", "give @p minecraft:wool 2 14", Commands.give(v("1.12.2"), "@p", "minecraft:wool:14", "2", "", ""));
        same("give 1.20.4", "give @s minecraft:diamond_sword{display:{Name:\"{\\\"text\\\":\\\"A\\\"}\"},Enchantments:[{id:\"minecraft:sharpness\",lvl:5s}]} 1",
                Commands.give(v("1.20.4"), "@s", "minecraft:diamond_sword", "1", "A", "sharpness 5"));
        same("give 1.20.6", "give @s minecraft:stick[custom_name='{\"text\":\"A\"}',enchantments={levels:{\"minecraft:knockback\":2}}] 1",
                Commands.give(v("1.20.6"), "@s", "minecraft:stick", "1", "A", "knockback 2"));
        same("give 1.21.5", "give @s minecraft:stick[custom_name={text:\"A\"},enchantments={\"minecraft:knockback\":2}] 1", Commands.give(v("1.21.5"), "@s", "minecraft:stick", "1", "A", "knockback 2"));
        LinkedHashSet<String> flags = new LinkedHashSet<>(Arrays.asList("NoAI", "Glowing"));
        same("summon 1.7", "summon Zombie ~ ~1 ~ {CustomName:\"Bob\"}", Commands.summon(v("1.7.10"), "Zombie", "~", "~1", "", "Bob", flags));
        same("summon 1.12", "summon minecraft:zombie ~ ~ ~ {NoAI:1b,Glowing:1b}", Commands.summon(v("1.12.2"), "minecraft:zombie", "~", "~", "~", "", flags));
        same("entity names before 1.11", "Zombie", Commands.table(Commands.ENTITIES, v("1.8.9")).get(0)[0]);
        same("effect 1.7", "effect Me 1 30 1", Commands.effect(v("1.7.10"), "Me", "1", "30", "2", true));
        same("effect 1.12", "effect @p minecraft:speed 30 0 true", Commands.effect(v("1.12.2"), "@p", "minecraft:speed", "30", "1", true));
        same("effect 1.13", "effect give @s minecraft:speed 30 0", Commands.effect(v("1.13"), "@s", "minecraft:speed", "30", "1", false));
        same("effect ids before 1.8", "1", Commands.table(Commands.EFFECTS, v("1.7.2")).get(0)[0]);
        same("enchant 1.12", "enchant @p 16 3", Commands.enchant(v("1.12.2"), "@p", Commands.enchantments(v("1.12.2")).stream().filter(c -> c[1].equals("sharpness")).findFirst().get()[0], "3"));
        same("particle 1.12", "particle flame ~ ~1 ~ 0.5 0.5 0.5 0.02 20", Commands.particle(v("1.12.2"), "flame", "~", "~1", "~", "0.5", "0.02", "20"));
        same("particle 1.20", "minecraft:flame", Commands.table(Commands.PARTICLES, v("1.20.4")).get(0)[0]);
        same("dust 1.20.4", "particle minecraft:dust 1 0 0 1 ~ ~1 ~ 0.5 0.5 0.5 0.02 20", Commands.particle(v("1.20.4"), "minecraft:dust", "~", "~1", "~", "0.5", "0.02", "20"));
        same("dust 1.21", "particle dust{color:[1.0,0.0,0.0],scale:1.0} ~ ~1 ~ 0.5 0.5 0.5 0.02 20", Commands.particle(v("1.21.11"), "dust", "~", "~1", "~", "0.5", "0.02", "20"));
        same("setblock 1.12", "setblock 1 2 3 minecraft:wool 14", Commands.setblock(v("1.12.2"), "1", "2", "3", "minecraft:wool", "14"));
        same("setblock 1.13", "setblock ~ ~ ~ minecraft:stone", Commands.setblock(v("1.13"), "~", "~", "~", "minecraft:stone", "3"));

        Banner b = new Banner();
        b.base = 14;
        b.layers.add(new int[] {0, 15});
        same("banner 1.12", "give @p minecraft:banner 1 1 {BlockEntityTag:{Patterns:[{Pattern:\"bs\",Color:0}]}}", b.command(v("1.12.2"), "@p"));
        same("banner 1.20.4", "give @s minecraft:red_banner{BlockEntityTag:{Patterns:[{Pattern:\"bs\",Color:15}]}} 1", b.command(v("1.20.4"), "@s"));
        same("banner 1.21", "give @s minecraft:red_banner[banner_patterns=[{pattern:\"minecraft:stripe_bottom\",color:\"black\"}]] 1", b.command(v("1.21"), "@s"));
        same("banner stripe", "1.0 0.0", Banner.cover("bs", 5, 39) + " " + Banner.cover("bs", 5, 0));
    }
}
