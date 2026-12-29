package rml.ingame;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The enchantments of the running version with their names in the game's language. */
final class Enchants {
    /** Up to 1.12 the translation keys are not the ids. */
    private static final String[] OLD_KEYS = ("protection protect.all fire_protection protect.fire feather_falling protect.fall blast_protection protect.explosion projectile_protection protect.projectile "
            + "respiration oxygen aqua_affinity waterWorker thorns thorns depth_strider waterWalker frost_walker frostWalker binding_curse binding_curse sharpness damage.all smite damage.undead "
            + "bane_of_arthropods damage.arthropods knockback knockback fire_aspect fire looting lootBonus sweeping sweeping efficiency digging silk_touch untouching unbreaking durability "
            + "fortune lootBonusDigger power arrowDamage punch arrowKnockback flame arrowFire infinity arrowInfinite luck_of_the_sea lootBonusFishing lure fishingSpeed mending mending "
            + "vanishing_curse vanishing_curse").split(" ");

    private Enchants() {}

    /** @return id, as {@link ItemData#enchantments} writes it, to name */
    static Map<String, String> list(ItemData.Kind kind, Map<?, ?> language) {
        Map<String, String> m = new LinkedHashMap<>();
        if (kind == ItemData.Kind.OLD || language == null) return m;
        if (kind == ItemData.Kind.MIDDLE) {
            for (int i = 0; i < OLD_KEYS.length; i += 2) {
                Object n = language.get("enchantment." + OLD_KEYS[i + 1]);
                if (n != null) m.put(OLD_KEYS[i], n.toString());
            }
            return m;
        }
        Pattern key = Pattern.compile("enchantment\\.([a-z0-9_-]+)\\.([a-z0-9_/-]+)");
        List<String[]> l = new ArrayList<>();
        for (Map.Entry<?, ?> e : language.entrySet()) {
            Matcher k = key.matcher(String.valueOf(e.getKey()));
            if (k.matches() && !k.group(1).equals("level")) l.add(new String[] {k.group(1).equals("minecraft") ? k.group(2) : k.group(1) + ":" + k.group(2), String.valueOf(e.getValue())});
        }
        l.sort((a, b) -> a[1].compareToIgnoreCase(b[1]));
        for (String[] e : l) m.put(e[0], e[1]);
        return m;
    }

    /** The chosen ones of an item, in their order. */
    static Map<String, Integer> of(ItemData.Kind kind, Map<String, Object> item) {
        Map<String, Integer> m = new LinkedHashMap<>();
        for (String part : ItemData.enchantments(kind, item).split(", ")) {
            int at = part.lastIndexOf(' ');
            if (at > 0) m.put(part.substring(0, at), Integer.parseInt(part.substring(at + 1)));
        }
        return m;
    }

    /** The highest level this version keeps: it reads at most 255 since 1.13, and stores a short before. */
    static int most(ItemData.Kind kind) { return kind == ItemData.Kind.MODERN ? 255 : Short.MAX_VALUE; }

    static void set(ItemData.Kind kind, Map<String, Object> item, Map<String, Integer> chosen) throws ItemData.Problem {
        StringBuilder b = new StringBuilder();
        for (Map.Entry<String, Integer> e : chosen.entrySet()) b.append(b.length() > 0 ? ", " : "").append(e.getKey()).append(' ').append(Math.max(1, Math.min(most(kind), e.getValue())));
        ItemData.enchantments(kind, item, b.toString());
    }
}
