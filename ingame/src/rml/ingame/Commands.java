package rml.ingame;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** The commands the generator writes, without their slash, for each range of versions. */
final class Commands {
    static final int GIVE = 0, SUMMON = 1, EFFECT = 2, ENCHANT = 3, PARTICLE = 4, SETBLOCK = 5, BANNER = 6;
    /** The command's name and the first version that has it. */
    static final String[] NAMES = {"give", "summon", "effect", "enchant", "particle", "setblock", "give"};
    private static final int[] SINCE = {0, Version.of(1, 7, 2), Version.of(1, 5, 0), Version.of(1, 3, 0), Version.of(1, 8, 0), Version.of(1, 7, 2), Version.of(1, 8, 0)};

    static final int V13 = Version.of(1, 3, 0), V8 = Version.of(1, 8, 0), FLAT = Version.of(1, 13, 0), COMPONENTS = Version.of(1, 20, 5), PLAIN_TEXT = Version.of(1, 21, 5);

    /** id:number:since(minor):English:Russian */
    static final String[] EFFECTS = ("speed:1:5:Speed:Скорость,slowness:2:5:Slowness:Медлительность,haste:3:5:Haste:Спешка,mining_fatigue:4:5:Mining Fatigue:Усталость,strength:5:5:Strength:Сила,"
            + "instant_health:6:5:Instant Health:Лечение,instant_damage:7:5:Instant Damage:Урон,jump_boost:8:5:Jump Boost:Прыгучесть,nausea:9:5:Nausea:Тошнота,regeneration:10:5:Regeneration:Регенерация,"
            + "resistance:11:5:Resistance:Сопротивление,fire_resistance:12:5:Fire Resistance:Огнестойкость,water_breathing:13:5:Water Breathing:Подводное дыхание,invisibility:14:5:Invisibility:Невидимость,"
            + "blindness:15:5:Blindness:Слепота,night_vision:16:5:Night Vision:Ночное зрение,hunger:17:5:Hunger:Голод,weakness:18:5:Weakness:Слабость,poison:19:5:Poison:Отравление,wither:20:5:Wither:Иссушение,"
            + "health_boost:21:6:Health Boost:Запас здоровья,absorption:22:6:Absorption:Поглощение,saturation:23:6:Saturation:Насыщение,glowing:24:9:Glowing:Свечение,levitation:25:9:Levitation:Левитация,"
            + "luck:26:9:Luck:Удача,unluck:27:9:Bad Luck:Невезение,slow_falling:28:13:Slow Falling:Плавное падение,conduit_power:29:13:Conduit Power:Сила источника,dolphins_grace:30:13:Dolphin's Grace:Грация дельфина,"
            + "bad_omen:31:14:Bad Omen:Дурное знамение,hero_of_the_village:32:14:Hero of the Village:Герой деревни,darkness:33:19:Darkness:Тьма").split(",");

    /** id:name up to 1.10:since(minor):English:Russian */
    static final String[] ENTITIES = ("zombie:Zombie:0:Zombie:Зомби,skeleton:Skeleton:0:Skeleton:Скелет,creeper:Creeper:0:Creeper:Крипер,spider:Spider:0:Spider:Паук,cave_spider:CaveSpider:0:Cave Spider:Пещерный паук,"
            + "enderman:Enderman:0:Enderman:Эндермен,witch:Witch:0:Witch:Ведьма,slime:Slime:0:Slime:Слизень,ghast:Ghast:0:Ghast:Гаст,blaze:Blaze:0:Blaze:Всполох,magma_cube:LavaSlime:0:Magma Cube:Лавовый куб,"
            + "zombified_piglin:PigZombie:0:Zombie Pigman:Зомби-свиночеловек,silverfish:Silverfish:0:Silverfish:Чешуйница,wither:WitherBoss:0:Wither:Иссушитель,ender_dragon:EnderDragon:0:Ender Dragon:Дракон Края,"
            + "iron_golem:VillagerGolem:0:Iron Golem:Железный голем,snow_golem:SnowMan:0:Snow Golem:Снежный голем,pig:Pig:0:Pig:Свинья,cow:Cow:0:Cow:Корова,sheep:Sheep:0:Sheep:Овца,chicken:Chicken:0:Chicken:Курица,"
            + "wolf:Wolf:0:Wolf:Волк,ocelot:Ozelot:0:Ocelot:Оцелот,squid:Squid:0:Squid:Спрут,mooshroom:MushroomCow:0:Mooshroom:Грибная корова,villager:Villager:0:Villager:Житель,bat:Bat:0:Bat:Летучая мышь,"
            + "horse:EntityHorse:0:Horse:Лошадь,rabbit:Rabbit:8:Rabbit:Кролик,guardian:Guardian:8:Guardian:Страж,endermite:Endermite:8:Endermite:Эндермит,armor_stand:ArmorStand:8:Armor Stand:Стойка для брони,"
            + "boat:Boat:0:Boat:Лодка,minecart:MinecartRideable:0:Minecart:Вагонетка,tnt:PrimedTnt:0:Primed TNT:Зажжённый динамит,lightning_bolt:LightningBolt:0:Lightning:Молния,end_crystal:EnderCrystal:0:End Crystal:Кристалл Края,"
            + "polar_bear:PolarBear:10:Polar Bear:Белый медведь,shulker:Shulker:9:Shulker:Шалкер,llama:llama:11:Llama:Лама,parrot:parrot:12:Parrot:Попугай,phantom:phantom:13:Phantom:Фантом,drowned:drowned:13:Drowned:Утопленник,"
            + "dolphin:dolphin:13:Dolphin:Дельфин,fox:fox:14:Fox:Лиса,panda:panda:14:Panda:Панда,pillager:pillager:14:Pillager:Разбойник,bee:bee:15:Bee:Пчела,piglin:piglin:16:Piglin:Пиглин,axolotl:axolotl:17:Axolotl:Аксолотль,"
            + "goat:goat:17:Goat:Коза,warden:warden:19:Warden:Варден,allay:allay:19:Allay:Тихоня,frog:frog:19:Frog:Лягушка").split(",");

    /** id from 1.13:name up to 1.12:English:Russian */
    static final String[] PARTICLES = ("flame:flame:Flame:Пламя,heart:heart:Heart:Сердце,happy_villager:happyVillager:Happy villager:Радость жителя,angry_villager:angryVillager:Angry villager:Гнев жителя,"
            + "note:note:Note:Нота,portal:portal:Portal:Портал,enchant:enchantmenttable:Enchant:Руны,crit:crit:Critical hit:Критический удар,enchanted_hit:magicCrit:Magic hit:Магический удар,smoke:smoke:Smoke:Дым,"
            + "large_smoke:largesmoke:Large smoke:Густой дым,cloud:cloud:Cloud:Облако,explosion:largeexplode:Explosion:Взрыв,firework:fireworksSpark:Firework:Искры,lava:lava:Lava:Лава,dripping_water:dripWater:Water drip:Капли воды,"
            + "dripping_lava:dripLava:Lava drip:Капли лавы,witch:witchMagic:Witch:Магия ведьмы,splash:splash:Splash:Брызги,item_snowball:snowballpoof:Snowball:Снежок,item_slime:slime:Slime:Слизь").split(",");

    private Commands() {}

    static boolean has(int which, int v) { return v >= 0 && v >= SINCE[which]; }

    /** Who a command is for: "@s" since 1.13, else the player's name, and "@p" where that is not known. */
    static String self(int v, String name) { return v >= FLAT ? "@s" : name != null ? name : "@p"; }

    /** The rows of a table that this version has: {value, English, Russian}. */
    static List<String[]> table(String[] t, int v) {
        List<String[]> l = new ArrayList<>();
        for (String row : t) {
            String[] p = row.split(":");
            if (t == PARTICLES) l.add(new String[] {v >= FLAT ? "minecraft:" + p[0] : p[1], p[2], p[3]});
            else if (v >= Version.of(1, Integer.parseInt(p[2]), 0)) {
                // Summon names became ids in 1.11, effect names work since 1.8.
                String value = t == ENTITIES ? v >= Version.of(1, 11, 0) ? "minecraft:" + (p[0].equals("zombified_piglin") && v < Version.of(1, 16, 0) ? "zombie_pigman" : p[0]) : p[1]
                        : v >= V8 ? "minecraft:" + p[0] : p[1];
                l.add(new String[] {value, p[3], p[4]});
            }
        }
        return l;
    }

    static List<String[]> enchantments(int v) {
        List<String[]> l = new ArrayList<>();
        for (Map.Entry<String, Integer> e : ItemData.ENCHANTMENTS.entrySet()) {
            if (v < FLAT && e.getValue() < 0) continue;
            l.add(new String[] {v >= FLAT ? "minecraft:" + e.getKey() : "" + e.getValue(), e.getKey(), e.getKey()});
        }
        return l;
    }

    /** The buttons of the World section: {group, command, English, Russian, group in English, in Russian}. */
    static List<String[]> world(int v, boolean bare) {
        List<String[]> l = new ArrayList<>();
        String[][] time = {{"1000", "Day", "День"}, {"6000", "Noon", "Полдень"}, {"13000", "Night", "Ночь"}, {"18000", "Midnight", "Полночь"}};
        for (String[] t : time) l.add(new String[] {"time", "time set " + t[0], t[1], t[2], "Time", "Время"});
        if (bare || v < V13) return l;
        String[][] sky = {{"clear", "Clear", "Ясно"}, {"rain", "Rain", "Дождь"}, {"thunder", "Thunder", "Гроза"}};
        for (String[] s : sky) l.add(new String[] {"weather", "weather " + s[0], s[1], s[2], "Weather", "Погода"});
        String[][] modes = {{"survival", "Survival", "Выживание"}, {"creative", "Creative", "Творческий"}, {"adventure", "Adventure", "Приключение"}, {"spectator", "Spectator", "Наблюдатель"}};
        for (String[] m : modes) if (v >= V8 || !m[0].equals("spectator")) l.add(new String[] {"mode", "gamemode " + m[0], m[1], m[2], "Game mode", "Режим игры"});
        String[][] hard = {{"peaceful", "Peaceful", "Мирный"}, {"easy", "Easy", "Лёгкий"}, {"normal", "Normal", "Обычный"}, {"hard", "Hard", "Сложный"}};
        if (v >= Version.of(1, 4, 2)) for (String[] d : hard) l.add(new String[] {"difficulty", "difficulty " + d[0], d[1], d[2], "Difficulty", "Сложность"});
        return l;
    }

    static int number(String s, int min, int max) throws ItemData.Problem {
        try {
            int n = Integer.parseInt(s.trim());
            if (n >= min && n <= max) return n;
        } catch (NumberFormatException e) {
            // The same message.
        }
        throw new ItemData.Problem("Enter a number from " + min + " to " + max, "Введите число от " + min + " до " + max);
    }

    private static String id(String s) throws ItemData.Problem {
        String t = s.trim();
        if (!t.matches("[A-Za-z0-9_.:/-]+")) throw new ItemData.Problem("The id is missing", "Не указан id");
        return t;
    }

    /** "~", "~-2", "10.5". */
    static String coordinate(String s) throws ItemData.Problem {
        String t = s.trim();
        if (t.isEmpty()) return "~";
        if (!t.matches("~(-?\\d+(\\.\\d+)?)?|-?\\d+(\\.\\d+)?")) throw new ItemData.Problem("Bad coordinate: " + t, "Неверная координата: " + t);
        return t;
    }

    /** A name in NBT, as each version writes text. */
    static String text(int v, String s) {
        if (v < FLAT) return Snbt.quote(s, false);
        String json = "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
        if (v >= PLAIN_TEXT) return "{text:" + json + "}";
        return "'" + ("{\"text\":" + json + "}").replace("\\", "\\\\").replace("'", "\\'") + "'";
    }

    static String give(int v, String to, String item, String count, String name, String enchantments) throws ItemData.Problem {
        if (item.trim().isEmpty()) throw new ItemData.Problem("The id is missing", "Не указан id предмета");
        int n = number(count, 1, 64);
        if (v >= COMPONENTS) {
            List<String> parts = new ArrayList<>();
            if (!name.isEmpty()) parts.add("custom_name=" + text(v, name));
            StringBuilder e = new StringBuilder();
            for (String one : enchantments.split(",")) {
                if (one.trim().isEmpty()) continue;
                String[] w = one.trim().toLowerCase(java.util.Locale.ROOT).split("\\s+");
                e.append(e.length() > 0 ? "," : "").append("\"minecraft:").append(id(w[0]).replaceFirst("^minecraft:", "")).append("\":").append(w.length > 1 ? number(w[1], 1, 255) : 1);
            }
            if (e.length() > 0) parts.add(v >= PLAIN_TEXT ? "enchantments={" + e + "}" : "enchantments={levels:{" + e + "}}");
            return "give " + to + " " + id(item) + (parts.isEmpty() ? "" : "[" + String.join(",", parts) + "]") + " " + n;
        }
        ItemData.Kind k = v >= FLAT ? ItemData.Kind.MODERN : v >= V13 ? ItemData.Kind.MIDDLE : ItemData.Kind.OLD;
        String full = item.trim();
        Map<String, Object> m;
        try {
            m = ItemData.create(k, full);
        } catch (IllegalArgumentException e) {
            throw new ItemData.Problem("Bad id: " + full, "Неверный id: " + full);
        }
        ItemData.count(m, count);
        if (k != ItemData.Kind.OLD) {
            ItemData.name(k, m, name);
            ItemData.enchantments(k, m, enchantments);
        }
        return ItemData.command(k, to, -1, m);
    }

    /** @param flags NBT names set to 1b */
    static String summon(int v, String entity, String x, String y, String z, String name, Set<String> flags) throws ItemData.Problem {
        List<String> tag = new ArrayList<>();
        if (!name.isEmpty()) tag.add("CustomName:" + text(v, name));
        for (String f : flags) if (flag(f, v)) tag.add(f + ":1b");
        return "summon " + id(entity) + " " + coordinate(x) + " " + coordinate(y) + " " + coordinate(z) + (tag.isEmpty() ? "" : " {" + String.join(",", tag) + "}");
    }

    static boolean flag(String flag, int v) {
        if (flag.equals("NoGravity")) return v >= Version.of(1, 10, 0);
        if (flag.equals("Glowing")) return v >= Version.of(1, 9, 0);
        if (flag.equals("NoAI") || flag.equals("Silent")) return v >= V8;
        return true;
    }

    static String effect(int v, String to, String effect, String seconds, String level, boolean hide) throws ItemData.Problem {
        String tail = " " + number(seconds, 1, 1000000) + " " + (number(level, 1, 256) - 1) + (hide && v >= V8 ? " true" : "");
        return (v >= FLAT ? "effect give " : "effect ") + to + " " + id(effect) + tail;
    }

    static String enchant(int v, String to, String enchantment, String level) throws ItemData.Problem {
        return "enchant " + to + " " + id(enchantment) + " " + number(level, 1, 255);
    }

    static String particle(int v, String name, String x, String y, String z, String spread, String speed, String count) throws ItemData.Problem {
        String d;
        try {
            double s = Double.parseDouble(spread.trim());
            if (!(s >= 0 && s <= 100)) throw new NumberFormatException();
            d = spread.trim();
        } catch (NumberFormatException e) {
            throw new ItemData.Problem("Spread must be a number from 0 to 100", "Разброс: число от 0 до 100");
        }
        return "particle " + id(name) + dust(v, name) + " " + coordinate(x) + " " + coordinate(y) + " " + coordinate(z) + " " + d + " " + d + " " + d + " " + speed(speed) + " " + number(count, 1, 1000);
    }

    /** Since 1.13 dust is refused without a colour and a size: the red of redstone, as the preview shows it. */
    private static String dust(int v, String name) {
        if (v < FLAT || !name.trim().matches("(minecraft:)?dust")) return "";
        return v >= COMPONENTS ? "{color:[1.0,0.0,0.0],scale:1.0}" : " 1 0 0 1";
    }

    static String speed(String typed) throws ItemData.Problem {
        try {
            double s = Double.parseDouble(typed.trim());
            if (s >= 0 && s <= 100) return typed.trim();
        } catch (NumberFormatException e) {
            // Said below.
        }
        throw new ItemData.Problem("Speed must be a number from 0 to 100", "Скорость: число от 0 до 100");
    }

    static String setblock(int v, String x, String y, String z, String block, String data) throws ItemData.Problem {
        String c = "setblock " + coordinate(x) + " " + coordinate(y) + " " + coordinate(z) + " " + id(block);
        // Data values went away in 1.13.
        return v < FLAT && !data.trim().isEmpty() && !data.trim().equals("0") ? c + " " + number(data, 0, 15) : c;
    }
}
