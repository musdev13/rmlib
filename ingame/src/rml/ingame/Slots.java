package rml.ingame;

/** The places of the player's inventory, numbered here as the game numbers its arrays, and their other numbers. */
final class Slots {
    /** 0 to 8 are the hotbar, 9 to 35 the rest, then the armour as its array has it, then the other hand. */
    static final int ARMOUR = 36, OFFHAND = 40, COUNT = 41;

    /** How a slot can be written: in the world or by the creative inventory, by one command, or not at all. */
    enum Way { DIRECT, COMMAND, NONE }

    private Slots() {}

    /** The number in the player's own window, which the creative inventory's packet uses. */
    static int window(int slot) {
        if (slot < 9) return 36 + slot;
        if (slot < ARMOUR) return slot;
        return slot == OFFHAND ? 45 : 8 - (slot - ARMOUR);
    }

    /** The name in commands: "slot.hotbar.0" up to 1.12, "hotbar.0" later. */
    static String command(ItemData.Kind kind, int slot) {
        String n = slot < 9 ? "hotbar." + slot : slot < ARMOUR ? "inventory." + (slot - 9) : slot == OFFHAND ? "weapon.offhand"
                : "armor." + new String[] {"feet", "legs", "chest", "head"}[slot - ARMOUR];
        return kind == ItemData.Kind.MODERN ? n : "slot." + n;
    }

    static String label(int slot, boolean ru) {
        if (slot < 9) return (ru ? "панель " : "hotbar ") + (slot + 1);
        if (slot < ARMOUR) return (ru ? "инвентарь " : "inventory ") + (slot - 8);
        if (slot == OFFHAND) return ru ? "вторая рука" : "other hand";
        String[] e = {"boots", "leggings", "chestplate", "helmet"}, r = {"ботинки", "поножи", "нагрудник", "шлем"};
        return (ru ? r : e)[slot - ARMOUR];
    }

    /**
     * @param replace whether the server's command tree allows the command that writes a slot (null: it did not say)
     * @param textIds whether the items concerned have text ids, which the slot command needs up to 1.12
     */
    static Way way(ItemData.Kind kind, boolean local, boolean creative, Boolean replace, boolean textIds) {
        if (local) return Way.DIRECT;
        if (kind == ItemData.Kind.OLD) return Way.NONE;
        if (creative) return Way.DIRECT;
        if (kind == ItemData.Kind.MODERN) return Boolean.FALSE.equals(replace) ? Way.NONE : Way.COMMAND;
        return textIds ? Way.COMMAND : Way.NONE;
    }

    /** One command writes one slot; a move needs two, and if the second failed the item would be lost or doubled. */
    static boolean can(Way way, int slots) { return way == Way.DIRECT || way == Way.COMMAND && slots == 1; }
}
