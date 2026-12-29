package rml.ingame;

import java.util.ArrayList;
import java.util.List;

/** Our own table of potions: the game keeps its recipes in code, in a shape that differs with every version. */
final class Brewing {
    /** key:since(minor):from:ingredient:time:longer:stronger:English:Russian:effect English:effect Russian; times in seconds, 0 is instant or none. */
    private static final String[] ROWS = {
        "awkward:0:water:nether_wart:0:0:0:Awkward:Неловкое:base for most potions:основа для большинства зелий",
        "mundane:0:water:redstone:0:0:0:Mundane:Непримечательное:no effect:без эффекта",
        "thick:0:water:glowstone_dust:0:0:0:Thick:Густое:no effect:без эффекта",
        "healing:0:awkward:glistering_melon:0:0:1:Healing:Лечение:restores health:восстанавливает здоровье",
        "fire_resistance:0:awkward:magma_cream:180:480:0:Fire Resistance:Огнестойкость:no damage from fire and lava:нет урона от огня и лавы",
        "regeneration:0:awkward:ghast_tear:45:120:22:Regeneration:Регенерация:health comes back over time:здоровье восстанавливается",
        "strength:0:awkward:blaze_powder:180:480:90:Strength:Сила:stronger melee hits:удары сильнее",
        "swiftness:0:awkward:sugar:180:480:90:Swiftness:Скорость:moves faster:быстрее бег",
        "poison:0:awkward:spider_eye:45:120:22:Poison:Отравление:health drains, not to death:отнимает здоровье, но не убивает",
        "weakness:0:water:fermented_spider_eye:90:240:0:Weakness:Слабость:weaker melee hits:удары слабее",
        "night_vision:4:awkward:golden_carrot:180:480:0:Night Vision:Ночное зрение:see in the dark:видно в темноте",
        "invisibility:4:night_vision:fermented_spider_eye:180:480:0:Invisibility:Невидимость:others cannot see you:вас не видно",
        "harming:0:poison:fermented_spider_eye:0:0:1:Harming:Урон:takes health at once:сразу отнимает здоровье",
        "slowness:0:swiftness:fermented_spider_eye:90:240:20:Slowness:Медлительность:moves slower:медленнее бег",
        "water_breathing:7:awkward:pufferfish:180:480:0:Water Breathing:Подводное дыхание:breathe under water:дышать под водой",
        "leaping:8:awkward:rabbit_foot:180:480:90:Leaping:Прыгучесть:jumps higher:выше прыжок",
        "turtle_master:13:awkward:turtle_helmet:20:40:20:Turtle Master:Черепашья мощь:resistance but very slow:защита, но очень медленно",
        "slow_falling:13:awkward:phantom_membrane:90:240:0:Slow Falling:Плавное падение:falls slowly, unhurt:медленное падение без урона",
        "wind_charged:21:awkward:breeze_rod:180:0:0:Wind Charged:Заряд ветра:a gust on death:порыв ветра при смерти",
        "weaving:21:awkward:cobweb:180:0:0:Weaving:Плетение:webs on death:паутина при смерти",
        "oozing:21:awkward:slime_block:180:0:0:Oozing:Слизистость:slimes on death:слизни при смерти",
        "infested:21:awkward:stone:180:0:0:Infested:Заражение:may release silverfish when hurt:при уроне могут появиться чешуйницы"};

    private static final String[] ITEMS = {"nether_wart:Nether Wart:Адский нарост", "redstone:Redstone Dust:Редстоун", "glowstone_dust:Glowstone Dust:Светокаменная пыль", "glistering_melon:Glistering Melon:Сверкающий арбуз",
        "magma_cream:Magma Cream:Лавовый крем", "ghast_tear:Ghast Tear:Слеза гаста", "blaze_powder:Blaze Powder:Огненный порошок", "sugar:Sugar:Сахар", "spider_eye:Spider Eye:Паучий глаз",
        "fermented_spider_eye:Fermented Spider Eye:Приготовленный паучий глаз", "golden_carrot:Golden Carrot:Золотая морковь", "pufferfish:Pufferfish:Иглобрюх", "rabbit_foot:Rabbit's Foot:Кроличья лапка",
        "turtle_helmet:Turtle Shell:Черепаший панцирь", "phantom_membrane:Phantom Membrane:Мембрана фантома", "breeze_rod:Breeze Rod:Стержень бриза", "cobweb:Cobweb:Паутина", "slime_block:Slime Block:Блок слизи",
        "stone:Stone:Камень"};

    static final class Potion {
        String name, effect;
        final List<String> steps = new ArrayList<>(), extra = new ArrayList<>();
    }

    private Brewing() {}

    static boolean has(int v) { return v >= Version.of(1, 0, 0); }

    private static String[] row(String key) {
        for (String r : ROWS) if (r.startsWith(key + ":")) return r.split(":");
        return null;
    }

    private static String item(String key, boolean ru) {
        for (String i : ITEMS) if (i.startsWith(key + ":")) return i.split(":")[ru ? 2 : 1];
        return key;
    }

    private static String time(int seconds) { return seconds / 60 + ":" + (seconds % 60 < 10 ? "0" : "") + seconds % 60; }

    /** The potions of a version, with their ingredients from the water bottle on. */
    static List<Potion> of(int v, boolean ru) {
        List<Potion> l = new ArrayList<>();
        int minor = v / 100 % 100 + (v >= Version.of(2, 0, 0) ? 100 : 0);
        for (String r : ROWS) {
            String[] p = r.split(":");
            if (!has(v) || minor < Integer.parseInt(p[1])) continue;
            Potion o = new Potion();
            o.name = p[ru ? 8 : 7];
            o.effect = p[ru ? 10 : 9];
            for (String[] s = p; s != null; s = row(s[2])) o.steps.add(0, item(s[3], ru));
            int base = Integer.parseInt(p[4]), longer = Integer.parseInt(p[5]), stronger = Integer.parseInt(p[6]);
            // Durations of the two that hurt and heal over time changed in 1.9.
            boolean old = v < Version.of(1, 9, 0);
            if (old && (p[0].equals("poison") || p[0].equals("regeneration"))) longer = 120;
            else if (p[0].equals("poison") || p[0].equals("regeneration")) longer = 90;
            boolean plain = p[0].equals("awkward") || p[0].equals("mundane") || p[0].equals("thick");
            if (!plain) {
                o.extra.add((ru ? "Действие: " : "Duration: ") + (base == 0 ? (ru ? "мгновенно" : "instant") : time(base)));
                if (longer > 0) o.extra.add((ru ? "+ Редстоун: " : "+ Redstone: ") + time(longer));
                // Level II came to leaping in 1.8 and to slowness in 1.14.
                if (stronger > 0 && !(p[0].equals("slowness") && minor < 14))
                    o.extra.add((ru ? "+ Светокаменная пыль: уровень " : "+ Glowstone Dust: level ") + (p[0].equals("slowness") ? "IV" : p[0].equals("turtle_master") ? "+" : "II") + (stronger > 1 ? ", " + time(stronger) : ""));
            }
            o.extra.add(ru ? "+ Порох: взрывающееся" : "+ Gunpowder: splash potion");
            if (v >= Version.of(1, 9, 0)) o.extra.add(ru ? "+ Дыхание дракона (из взрывающегося): туманное" : "+ Dragon's Breath (on a splash potion): lingering");
            l.add(o);
        }
        return l;
    }
}
