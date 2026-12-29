package rml.ingame;

import java.util.Locale;

/** Whether the player may change items, decided from what the game knows. Nothing here grants anything. */
enum Rights {
    YES, NO, UNKNOWN;

    /**
     * @param local    the world is the player's own
     * @param creative the player is in creative mode in a version whose creative inventory sets slots
     * @param op       what the server said about the commands: allowed, forbidden or (null) nothing
     * @param refused  whether this server refused a command since the player joined
     */
    static Rights of(boolean local, boolean creative, Boolean op, boolean refused) {
        if (local || creative) return YES;
        if (op != null) return op ? YES : NO;
        return refused ? NO : UNKNOWN;
    }

    /**
     * What a server's operator level says about a command, where the server tells nothing finer: a player who is no
     * operator may still have it from a plugin.
     */
    static Boolean level(boolean operator) { return operator ? Boolean.TRUE : null; }

    /** Why editing is off, short enough for the status line in the smallest window. */
    static String denied(boolean ru) { return ru ? "Нет прав: менять предметы могут только операторы. Рецепты — всем." : "No rights: only operators change items. Recipes are for everyone."; }

    /**
     * A command had no effect and no line of the chat was recognised: where the chat cannot be read, the server may
     * well have answered there.
     */
    static String unheeded(boolean ru) { return ru ? "Сервер не выполнил: похоже, нет прав (ответ может быть в чате)" : "The server did not do it: likely no rights (see the chat)"; }

    /** Whether a line of the chat says that a command was refused for lack of rights. */
    static boolean refusal(String line) {
        String s = line.toLowerCase(Locale.ROOT).replaceAll("§.", "");
        for (String p : new String[] {"permission", "not allowed", "unknown command", "no access", "must be op", "not an op", "нет прав", "недостаточно прав", "нет разрешения",
            "неизвестная команда", "не разреш"}) if (s.contains(p)) return true;
        return false;
    }
}
